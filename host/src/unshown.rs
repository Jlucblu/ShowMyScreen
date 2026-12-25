//! Frames on their way: sent, not shown yet.
//!
//! The Wi-Fi of an old iPad stops for 0.1-0.6 s at a time. Frames sent meanwhile are not lost, they wait in the
//! router and come all at once: the iPad then plays the past at double speed. So with several frames on their
//! way the next picture is not encoded at all; the newest one goes as soon as the iPad shows something again.

use std::sync::Mutex;

/// So many frames on their way are a stopped link: a good one has two or three (20-45 ms at 60 fps).
const MOST: u32 = 5;
/// With no answer for so long one frame goes anyway: the answers may be what got lost.
const GIVE_UP_US: u64 = 500_000;

#[derive(Default)]
struct State {
    sent: u32,
    shown: u32,
    /// the last sign of progress
    since: u64,
}

/// One session's count; `on`: over Wi-Fi only, the cable has no such stops.
#[derive(Default)]
pub struct Unshown {
    on: bool,
    s: Mutex<State>,
}

impl Unshown {
    pub fn new(on: bool) -> Self {
        Unshown { on, s: Mutex::default() }
    }

    pub fn sent(&self, id: u32, now_us: u64) {
        let mut s = self.s.lock().unwrap_or_else(|e| e.into_inner());
        if s.sent <= s.shown {
            s.since = now_us;
        }
        s.sent = id;
    }

    /// A frame shown answers for those before it: they were shown too, or lost.
    pub fn shown(&self, id: u32, now_us: u64) {
        let mut s = self.s.lock().unwrap_or_else(|e| e.into_inner());
        if id > s.shown {
            s.shown = id;
            s.since = now_us;
        }
    }

    /// Whether another frame may go. Keyframes and recovery frames do not ask.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn room(&self, now_us: u64) -> bool {
        let mut s = self.s.lock().unwrap_or_else(|e| e.into_inner());
        if !self.on || s.sent.saturating_sub(s.shown) < MOST {
            return true;
        }
        let give_up = now_us.saturating_sub(s.since) >= GIVE_UP_US;
        if give_up {
            s.since = now_us;
        }
        give_up
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 60 fps over a link of 20 ms that stands still from 1.0 to 1.3 s and then delivers all at once.
    /// Returns the frames sent and how many came in one lump after the stop.
    fn run(on: bool) -> (u32, usize) {
        let u = Unshown::new(on);
        let (mut id, mut way, mut lump) = (0, Vec::new(), 0);
        for t in (0..2_000_000u64).step_by(1000) {
            let stopped = (1_000_000..1_300_000).contains(&t);
            if !stopped {
                let (came, rest): (Vec<_>, Vec<_>) = way.into_iter().partition(|(_, at)| at + 20_000 <= t);
                way = rest;
                if t == 1_300_000 {
                    lump = came.len();
                }
                came.iter().for_each(|(id, _)| u.shown(*id, t));
            }
            if t % 17_000 == 0 && u.room(t) {
                id += 1;
                u.sent(id, t);
                way.push((id, t));
            }
        }
        (id, lump)
    }

    #[test]
    fn a_stopped_link_does_not_collect_old_frames() {
        let (all, before) = run(false);
        let (sent, lump) = run(true);
        assert!(before >= 17, "{before}");
        assert!(lump <= MOST as usize, "{lump}");
        assert!(all - sent <= 18, "only frames of the stop are left out: {}", all - sent);
    }

    #[test]
    fn without_answers_a_frame_goes_twice_a_second() {
        let u = Unshown::new(true);
        (1..=5).for_each(|id| u.sent(id, 1_000_000));
        assert!(!u.room(1_400_000));
        assert!(u.room(1_500_000));
        u.sent(6, 1_500_000);
        assert!(!u.room(1_900_000));
        assert!(u.room(2_000_000));
        // one shown answers for the lost ones before it
        u.shown(6, 2_010_000);
        assert!(u.room(2_010_000));
    }

    #[test]
    fn the_cable_is_never_held() {
        let u = Unshown::new(false);
        (1..=100).for_each(|id| u.sent(id, 1_000));
        assert!(u.room(2_000));
    }
}
