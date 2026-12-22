//! The automatic bitrate cap (STREAM_RATE 255): the cap follows what the link carries.
//!
//! The rate control (session.rs) goes below the cap on congestion and climbs back to it within seconds; here
//! the cap itself moves, a step at a time. Up: the picture fills the cap and the link has been calm. Each step
//! up is on trial: if the link turns bad under the larger stream, the step is taken back and tried again later,
//! each time after a longer wait, so the picture does not swing. The size of the picture stays the user's.

/// Over Wi-Fi from the default cap to the highest one offered; over the cable the iPad 4's decoder is the limit
/// (decode-bench 2026-12-22: 1664×1248 keeps up at 40 Mbit/s, not at 50), the link itself carries it.
const WIFI: [u32; 5] = [8_000, 11_000, 14_000, 17_000, 20_000];
const CABLE: [u32; 1] = [40_000];

/// Calm seconds with a full stream before a step up, and full seconds until it counts as carried.
const CALM: u32 = 10;
const TRIAL: u32 = 10;
/// Bad seconds among the last WINDOW that take a step back: on trial, and later. Single ones are ordinary Wi-Fi.
const TRIAL_BAD: u32 = 2;
const WINDOW: u32 = 10;
const WINDOW_BAD: u32 = 3;
/// The wait before the next try, s: doubled by every failed one.
const HOLD: u32 = 60;
const HOLD_MAX: u32 = 600;

pub struct AutoCap {
    steps: &'static [u32],
    at: usize,
    calm: u32,
    /// full seconds the last step up still has to carry (0: not on trial)
    trial: u32,
    /// the last WINDOW judged seconds at this step, one bit each: bad or not
    recent: u32,
    hold: u32,
    next_hold: u32,
}

impl AutoCap {
    pub fn new(wifi: bool) -> Self {
        let steps: &'static [u32] = if wifi { &WIFI } else { &CABLE };
        AutoCap { steps, at: 0, calm: 0, trial: 0, recent: 0, hold: 0, next_hold: HOLD }
    }

    /// The cap now, kbit/s.
    pub fn cap(&self) -> u32 {
        self.steps[self.at]
    }

    /// A second with nothing to judge (a still screen, the app in the background).
    pub fn idle(&mut self) {
        self.hold = self.hold.saturating_sub(1);
    }

    /// A second with video: what was sent, and whether the link was bad (a queue, lost frames).
    pub fn second(&mut self, sent_kbps: u32, bad: bool) {
        self.hold = self.hold.saturating_sub(1);
        self.recent = (self.recent << 1 | bad as u32) & ((1 << WINDOW) - 1);
        if bad {
            self.calm = 0;
            let n = self.recent.count_ones();
            if self.trial > 0 && n >= TRIAL_BAD {
                self.down(self.next_hold);
                self.next_hold = (self.next_hold * 2).min(HOLD_MAX);
            } else if self.trial == 0 && n >= WINDOW_BAD {
                self.down(HOLD);
            }
            return;
        }
        // a light picture proves nothing about the link: only a stream above the step before counts
        if self.trial > 0 && self.at > 0 && sent_kbps > self.steps[self.at - 1] {
            self.trial -= 1;
            if self.trial == 0 {
                self.next_hold = HOLD;
            }
        }
        if sent_kbps >= self.cap() / 10 * 8 {
            self.calm += 1;
        }
        if self.calm >= CALM && self.trial == 0 && self.hold == 0 && self.at + 1 < self.steps.len() {
            self.at += 1;
            self.calm = 0;
            self.trial = TRIAL;
            self.recent = 0;
        }
    }

    fn down(&mut self, hold: u32) {
        self.at = self.at.saturating_sub(1);
        self.calm = 0;
        self.trial = 0;
        self.recent = 0; // the next step down needs its own evidence
        self.hold = hold;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Seconds of a link that carries `room` kbit/s and a picture that wants `want`.
    fn run(a: &mut AutoCap, secs: u32, want: u32, room: u32) -> Vec<u32> {
        (0..secs)
            .map(|_| {
                let sent = want.min(a.cap());
                a.second(sent, sent > room);
                a.cap()
            })
            .collect()
    }

    #[test]
    fn a_good_link_gets_to_the_top_in_about_a_minute() {
        let mut a = AutoCap::new(true);
        assert_eq!(a.cap(), 8_000);
        run(&mut a, 60, 40_000, 100_000);
        assert_eq!(a.cap(), 20_000);
        assert!(run(&mut a, 600, 40_000, 100_000).iter().all(|&c| c == 20_000), "and stays");
    }

    #[test]
    fn a_light_picture_does_not_raise_the_cap() {
        let mut a = AutoCap::new(true);
        run(&mut a, 600, 4_000, 100_000);
        assert_eq!(a.cap(), 8_000);
    }

    #[test]
    fn a_step_the_link_does_not_carry_is_taken_back_and_tried_less_and_less() {
        let mut a = AutoCap::new(true);
        let caps = run(&mut a, 3600, 40_000, 12_000); // room for 11, not for 14
        let tries: Vec<usize> = (1..caps.len()).filter(|&i| caps[i] == 14_000 && caps[i - 1] == 11_000).collect();
        assert!(caps.iter().all(|&c| c <= 14_000));
        assert!(caps.iter().filter(|&&c| c == 14_000).count() <= 2 * tries.len(), "two seconds a try");
        assert!((5..=10).contains(&tries.len()), "{} tries in an hour", tries.len());
        assert!(tries[1] - tries[0] >= 60 && tries[2] - tries[1] >= 120, "{tries:?}");
    }

    #[test]
    fn a_link_that_gets_worse_brings_the_cap_down_to_the_lowest_step() {
        let mut a = AutoCap::new(true);
        run(&mut a, 120, 40_000, 100_000);
        assert_eq!(a.cap(), 20_000);
        run(&mut a, 20, 40_000, 9_000);
        assert_eq!(a.cap(), 8_000);
        run(&mut a, 30, 40_000, 9_000);
        assert_eq!(a.cap(), 8_000, "held for a while");
    }

    #[test]
    fn single_bad_seconds_do_not_lower_it() {
        let mut a = AutoCap::new(true);
        run(&mut a, 120, 40_000, 100_000);
        for i in 0..600 {
            a.second(20_000, i % 6 == 0);
        }
        assert_eq!(a.cap(), 20_000);
    }

    #[test]
    fn a_still_screen_lets_the_wait_run_out_but_raises_nothing() {
        let mut a = AutoCap::new(true);
        for _ in 0..1000 {
            a.idle();
        }
        assert_eq!(a.cap(), 8_000);
    }

    #[test]
    fn the_cable_has_the_decoders_limit() {
        let mut a = AutoCap::new(false);
        assert_eq!(a.cap(), 40_000);
        run(&mut a, 100, 60_000, 10_000);
        assert_eq!(a.cap(), 40_000, "a jam is the rate control's");
    }
}
