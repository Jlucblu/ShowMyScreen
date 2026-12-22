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
