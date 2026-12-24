//! Pauses between automatic connection attempts. A session that ends within seconds (the capture
//! failed, the link broke at once) is retried after 1, 2, 4… up to 30 s instead of every 300 ms: on
//! 2026-12-21 a host without Screen Recording permission rebuilt the virtual display every ~4 s, the
//! computer's screens rearranged each time, until the iPad was locked by hand.

use std::time::{Duration, Instant};

/// A session at least this long counts as a real one: the next failure starts from the first pause.
pub const SHORT: Duration = Duration::from_secs(10);
/// The longest pause between attempts.
pub const MAX: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
pub struct Backoff {
    fails: u32,
    silent: bool, // the last attempt met silence and was repeated at once
    until: Option<Instant>,
}

impl Backoff {
    /// May the next attempt go out now?
    pub fn ready(&self, now: Instant) -> bool {
        self.until.is_none_or(|u| now >= u)
    }

    /// A session ended after `lasted`: returns the pause before the next attempt (zero after a real
    /// session).
    pub fn ended(&mut self, now: Instant, lasted: Duration) -> Duration {
        if lasted >= SHORT {
            self.reset();
            return Duration::ZERO;
        }
        self.fails += 1;
        let pause = Duration::from_secs(1 << (self.fails - 1).min(5)).min(MAX);
        self.until = Some(now + pause);
        pause
    }

    /// The other side accepted and said nothing: the first time the next attempt goes out at once, after that
    /// it is a failure like any other.
    pub fn silent(&mut self, now: Instant, lasted: Duration) -> Duration {
        if !std::mem::replace(&mut self.silent, true) {
            return Duration::ZERO;
        }
        self.ended(now, lasted)
    }

    /// Forget the failures (the cable was unplugged, the permission was granted).
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    #[test]
    fn short_sessions_wait_longer_each_time_up_to_the_cap() {
        let mut b = Backoff::default();
        let t = Instant::now();
        let pauses: Vec<u64> = (0..8).map(|_| b.ended(t, secs(2)).as_secs()).collect();
        assert_eq!(pauses, [1, 2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn no_attempt_before_the_pause_is_over() {
        let mut b = Backoff::default();
        let t = Instant::now();
        assert!(b.ready(t));
        b.ended(t, secs(1));
        b.ended(t, secs(1)); // 2 s now
        assert!(!b.ready(t + Duration::from_millis(1900)));
        assert!(b.ready(t + secs(2)));
    }

    #[test]
    fn a_real_session_starts_the_pauses_over() {
        let mut b = Backoff::default();
        let t = Instant::now();
        for _ in 0..4 {
            b.ended(t, secs(1));
        }
        assert_eq!(b.ended(t, SHORT), Duration::ZERO);
        assert!(b.ready(t));
        assert_eq!(b.ended(t, secs(1)), secs(1));
    }

    #[test]
    fn silence_is_retried_at_once_but_only_once() {
        let mut b = Backoff::default();
        let t = Instant::now();
        assert_eq!(b.silent(t, secs(1)), Duration::ZERO);
        assert!(b.ready(t));
        assert_eq!(b.silent(t, secs(1)), secs(1));
        assert_eq!(b.silent(t, secs(1)), secs(2));
        b.reset(); // the cable was out
        assert_eq!(b.silent(t, secs(1)), Duration::ZERO);
        b.ended(t, SHORT); // a real session
        assert_eq!(b.silent(t, secs(1)), Duration::ZERO);
    }

    #[test]
    fn reset_forgets_the_failures() {
        let mut b = Backoff::default();
        let t = Instant::now();
        for _ in 0..5 {
            b.ended(t, secs(1));
        }
        b.reset();
        assert!(b.ready(t));
        assert_eq!(b.ended(t, secs(1)), secs(1));
    }

    /// The storm of 2026-12-21: each failed session took ~4 s (the display mode switch). With the
    /// pauses, a minute of failures is at most 8 attempts instead of ~14 (and ~200 at the 300 ms loop
    /// had the display been quick).
    #[test]
    fn a_minute_of_failures_is_a_handful_of_attempts() {
        let mut b = Backoff::default();
        let start = Instant::now();
        let mut t = start;
        let mut attempts = 0;
        while t < start + secs(60) {
            if b.ready(t) {
                attempts += 1;
                t += Duration::from_millis(300); // a fast failure
                b.ended(t, Duration::from_millis(300));
            }
            t += Duration::from_millis(300); // the USB loop's tick
        }
        assert!(attempts <= 8, "{attempts} attempts in a minute");
    }
}
