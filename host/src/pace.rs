//! Frame pacing: the screen is captured asking for frames twice as often as the stream's fps (asking for
//! exactly 1/fps, ScreenCaptureKit drops a frame that comes a little early: the logs peaked at 58 fps, not
//! 60), and frames are let through here at most at fps, by their capture time.

/// Whether a frame captured at `t_us` goes out at `period_us` per frame; `next_us` (0 at first) is the state.
/// A frame up to a quarter period early counts as on time (the display's own timing wobbles); after a pause
/// the schedule starts over from the next frame.
pub fn accept(next_us: &mut u64, t_us: u64, period_us: u64) -> bool {
    let slack = period_us / 4;
    if *next_us != 0 && t_us + slack < *next_us {
        return false;
    }
    *next_us = if *next_us == 0 || t_us > *next_us + period_us { t_us + period_us } else { *next_us + period_us };
    true
}

/// From when on `accept` lets a frame through.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn due(next_us: u64, period_us: u64) -> u64 {
    next_us.saturating_sub(period_us / 4)
}

/// When frames go out where the pointer comes apart from the pictures (Windows). A mouse reports hundreds of times a
/// second: sent as they came, its moves set a beat of their own, and the picture under the pointer was up to a whole
/// frame old, by an amount that wandered (windows swam behind the pointer). So the screen's pictures set the beat and
/// the pointer goes with them; alone only when no picture comes.
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Beat {
    period: u64,
    /// `accept`'s state, for what has no beat of its own
    next: u64,
    sent: u64,
    /// when the pictures sent are used up at 64 a second
    paid: u64,
    /// the last picture, and the time from one to the next (0: not known, there was a pause)
    picture: u64,
    interval: u64,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Beat {
    pub fn new(period_us: u64) -> Self {
        Beat { period: period_us, next: 0, sent: 0, paid: 0, picture: 0, interval: 0 }
    }

    /// The screen showed a new picture at `t_us`, `count` of them since the last one we saw.
    pub fn picture(&mut self, t_us: u64, count: u32) {
        let since = t_us.saturating_sub(self.picture);
        if since > self.period * 6 {
            self.interval = 0;
        } else {
            let one = since / count.max(1) as u64;
            self.interval = if self.interval == 0 { one } else { (self.interval * 3 + one) / 4 };
        }
        self.picture = t_us;
    }

    /// The screen shows more pictures than may go out.
    fn fast(&self) -> bool {
        self.interval != 0 && self.interval < self.period * 9 / 10
    }

    /// When what has changed may go: a picture, or the pointer alone.
    pub fn due(&self, picture: bool) -> u64 {
        if self.fast() {
            due(self.next, self.period)
        } else if picture {
            // at once: they come unevenly, but hardly faster on the whole than they may go. Only if they do for a while
            // (a window's 60 and other changes between them) some wait: an old iPad decodes no more than 60
            (self.sent + self.period / 2).max(self.paid.saturating_sub(self.period))
        } else if self.interval != 0 && self.sent < self.picture + self.period * 6 {
            // a picture about to come takes the pointer along; Windows shows a 60 Hz screen beside one of 165 Hz in
            // steps of the faster one, 12 or 18 ms
            let (turn, next) = (self.sent + self.period, self.picture + self.interval);
            let late = next + self.period * 3 / 8;
            if turn + self.period / 2 > next && turn < late { late } else { turn }
        } else {
            due(self.next, self.period)
        }
    }

    pub fn went(&mut self, now_us: u64, picture: bool) {
        let own = !picture || self.fast();
        self.next = if own && self.next != 0 && now_us <= self.next + self.period { self.next + self.period } else { now_us + self.period };
        self.sent = now_us;
        if picture {
            self.paid = self.paid.max(now_us) + self.period * 15 / 16;
        }
    }
}

/// A still screen (capture sends nothing) gets its last picture encoded again, 120 ms apart: the low-latency
/// rate control left it soft while it moved and sharpens it a step per frame. Twice always; then on while the
/// last one was still large (the encoder had much to add), up to REST_REFRESHES_MAX (R4 029, rest_check.m:
/// a busy picture at 8 Mbit/s went 27.7 -> 32.3 dB in two steps and on to 40.2 dB in six, each frame no larger
/// than a moving one; one frame made sharp at once was 150-220 KB, a keyframe's size, and the next was dropped).
pub const REST_REFRESHES_MAX: u32 = 10;
const SETTLED_BYTES: usize = 4096;

pub fn refresh_more(done: u32, last_bytes: usize) -> bool {
    done < 2 || (done < REST_REFRESHES_MAX && last_bytes >= SETTLED_BYTES)
}

#[no_mangle]
pub extern "C" fn ipd_rest_refresh_more(done: u32, last_bytes: u64) -> i32 {
    refresh_more(done, last_bytes as usize) as i32
}

/// For the macOS capture (macos_shim.m).
#[no_mangle]
pub extern "C" fn ipd_pace_accept(next_us: *mut u64, t_us: u64, period_us: u64) -> i32 {
    if next_us.is_null() {
        return 1;
    }
    accept(unsafe { &mut *next_us }, t_us, period_us) as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    const P60: u64 = 16_667;

    fn run(times: impl Iterator<Item = u64>, period: u64) -> Vec<u64> {
        let mut next = 0;
        times.filter(|&t| accept(&mut next, t, period)).collect()
    }

    #[test]
    fn a_frame_is_let_through_from_its_due_time_on() {
        let mut next = 0;
        assert_eq!(due(next, P60), 0, "nothing sent yet: at once");
        assert!(accept(&mut next, 1_000_000, P60));
        let at = due(next, P60);
        assert!(!accept(&mut next.clone(), at - 1, P60));
        assert!(accept(&mut next, at, P60));
    }

    /// Runs a screen whose pictures come at `pictures` and a mouse that reports every `mouse` µs (0: it rests) through
    /// the beat, looking every half a millisecond. Returns each frame: when it went and the picture in it.
    fn beat(pictures: &[u64], mouse: u64, end: u64) -> Vec<(u64, u64)> {
        let mut b = Beat::new(P60);
        let (mut shown, mut out) = (0, Vec::new());
        let (mut new, mut moved, mut i) = (false, false, 0);
        for t in (1_000_000..end).step_by(500) {
            while i < pictures.len() && pictures[i] <= t {
                b.picture(pictures[i], 1);
                (shown, new) = (pictures[i], true);
                i += 1;
            }
            moved |= mouse != 0 && t % mouse < 500;
            if (new || moved) && t >= b.due(new) {
                b.went(t, new);
                out.push((t, shown));
                (new, moved) = (false, false);
            }
        }
        out
    }

    #[test]
    fn with_the_mouse_moving_every_picture_goes_at_once_and_none_twice() {
        // a screen a little slower than our clock and one a little faster, each picture up to 1 ms late
        for period in [16_800u64, 16_500] {
            let pictures: Vec<u64> = (0..600).map(|i| 1_003_000 + i * period + i % 3 * 500).collect();
            let out = &beat(&pictures, 2_000, pictures[599])[10..];
            let oldest = out.iter().map(|(t, p)| t - p).max().unwrap();
            assert!(oldest <= 1_000, "a picture {oldest} µs old");
            assert!(out.windows(2).all(|w| w[0].1 != w[1].1), "the same picture twice");
            assert!((580..=591).contains(&out.len()), "{}", out.len());
        }
    }

    #[test]
    fn the_pointer_moves_at_the_full_rate_over_a_still_screen_and_a_30_fps_video() {
        assert!((295..=302).contains(&beat(&[1_000_000], 2_000, 6_000_000).len()));
        let video: Vec<u64> = (0..150).map(|i| 1_000_000 + i * 33_333).collect();
        let out = beat(&video, 2_000, 6_000_000);
        assert!((290..=305).contains(&out.len()), "{}", out.len());
        // each picture of the video goes at once
        assert!(video[5..].iter().all(|v| out.iter().any(|(t, p)| p == v && t - v <= 1_000)));
    }

    /// 67 a second went out to an iPad that shows 60 (2026-12-26): a window's 60 and other changes between them.
    #[test]
    fn pictures_a_little_too_often_are_held_to_the_rate() {
        for period in [15_010u64, 15_300, 15_700] {
            let pictures: Vec<u64> = (0..330).map(|i| 1_000_000 + i * period).collect();
            let out = beat(&pictures, 0, 1_000_000 + 330 * period);
            let rate = out.len() as f64 / (330.0 * period as f64 / 1e6);
            assert!((59.0..=64.8).contains(&rate), "{period}: {rate}");
        }
    }

    #[test]
    fn a_165_hz_screen_is_held_to_the_rate() {
        let pictures: Vec<u64> = (0..825).map(|i| 1_000_000 + i * 6_060).collect();
        for mouse in [0, 2_000] {
            let out = beat(&pictures, mouse, 6_000_000);
            assert!((297..=304).contains(&out.len()), "{}", out.len());
            assert!(out.iter().all(|(t, p)| t - p <= 6_600));
        }
    }

    #[test]
    fn a_60_hz_display_passes_whole_even_when_frames_wobble() {
        // 60 frames, each up to 1 ms early or late: all go
        let t = (0..60u64).map(|i| 1_000_000 + i * P60 + if i % 2 == 0 { 0 } else { 1_000 } - if i % 3 == 0 { 0 } else { 900 });
        assert_eq!(run(t, P60).len(), 60);
    }

    #[test]
    fn frames_twice_as_often_are_halved_evenly() {
        // 120 Hz for a second → 60, every other one
        let out = run((0..120u64).map(|i| i * 8_333), P60);
        assert!((59..=61).contains(&out.len()), "{}", out.len());
        assert!(out.windows(2).all(|w| w[1] - w[0] >= 16_000), "uneven");
    }

    #[test]
    fn a_slightly_fast_source_is_held_to_the_rate() {
        // 60.6 Hz for 10 s: at most 60 fps (plus the first frame)
        let out = run((0..606u64).map(|i| i * 16_500), P60);
        assert!(out.len() <= 601 && out.len() >= 590, "{}", out.len());
    }

    #[test]
    fn after_a_pause_the_next_frame_goes_at_once() {
        let mut next = 0;
        assert!(accept(&mut next, 1_000_000, P60));
        assert!(accept(&mut next, 3_000_000, P60)); // 2 s of a still screen
        assert!(!accept(&mut next, 3_004_000, P60)); // 4 ms later: too early
        assert!(accept(&mut next, 3_016_700, P60));
    }

    #[test]
    fn a_still_screen_is_refined_while_the_encoder_has_more_to_say() {
        assert!(refresh_more(0, 0) && refresh_more(1, 0), "two refreshes, as always");
        assert!(!refresh_more(2, 900), "text is sharp already: its refreshes are tiny, stop");
        // a busy picture over Wi-Fi (rest_check: 20, 43, 43, 54, 67, 72 KB, 27.7 -> 40.2 dB in 0.7 s)
        assert!(refresh_more(2, 43_585) && refresh_more(5, 66_924));
        assert!(!refresh_more(4, 3_897), "settled: a small frame means little is left to sharpen");
        assert!(!refresh_more(REST_REFRESHES_MAX, 70_000), "at most this many");
    }

    #[test]
    fn thirty_fps_from_sixty() {
        let out = run((0..60u64).map(|i| i * P60), 33_333);
        assert_eq!(out.len(), 30);
    }
}
