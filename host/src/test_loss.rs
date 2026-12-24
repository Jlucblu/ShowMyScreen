//! A test mode: IPD_TEST_LOSE=5 loses a few video frames every 5 s on purpose (over UDP), repairs included, and logs what
//! brought the picture back. Wi-Fi losses are mostly repaired by resending, so recovery frames are hard to see otherwise.
use std::sync::OnceLock;

/// Frames lost in a row.
const RUN: u32 = 3;

/// Every how many µs frames are lost; None in normal use.
fn every_us() -> Option<u64> {
    static E: OnceLock<Option<u64>> = OnceLock::new();
    *E.get_or_init(|| parse(std::env::var("IPD_TEST_LOSE").ok()?.as_str()))
}

fn parse(s: &str) -> Option<u64> {
    s.parse::<u64>().ok().filter(|s| (1..=3600).contains(s)).map(|s| s * 1_000_000)
}

pub fn on() -> bool {
    every_us().is_some()
}

#[derive(Default)]
pub struct TestLoss {
    every: Option<u64>,
    next: u64,
    left: u32,
    /// the first frame lost, until something repaired it
    since: Option<u64>,
    /// the frame that repaired it, until the iPad has shown it: id, when the loss began, what it was
    repair: Option<(u32, u64, &'static str)>,
}

impl TestLoss {
    pub fn new() -> TestLoss {
        TestLoss::every(every_us())
    }
    fn every(every: Option<u64>) -> TestLoss {
        TestLoss { every, ..TestLoss::default() }
    }

    /// This frame, about to be sent, is to be lost. What to log comes with it.
    pub fn frame(&mut self, now: u64, id: u32, keyframe: bool, recovery: bool, bytes: usize) -> (bool, Option<String>) {
        let Some(every) = self.every else { return (false, None) };
        if keyframe || recovery {
            self.left = 0;
            let Some(since) = self.since.take() else { return (false, None) };
            let what = if keyframe { "keyframe" } else { "recovery frame" };
            self.repair = Some((id, since, what));
            return (false, Some(format!("test loss: {what} {id} ({bytes} B) sent {} ms after the loss", (now - since) / 1000)));
        }
        if self.next == 0 {
            self.next = now + every; // the session starts whole
        }
        if self.since.is_none() && self.repair.is_none() && now >= self.next {
            self.next = now + every;
            self.left = RUN;
            self.since = Some(now);
        }
        if self.left == 0 {
            return (false, None);
        }
        self.left -= 1;
        (true, Some(format!("test loss: frame {id} not sent")))
    }

    /// The iPad has shown a frame.
    pub fn shown(&mut self, now: u64, id: u32) -> Option<String> {
        let (_, since, what) = self.repair.take_if(|r| r.0 == id)?;
        Some(format!("test loss: the iPad shows the {what} {id}, {} ms after the loss", (now - since) / 1000))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_of_frames_is_lost_and_the_repair_is_followed() {
        let mut t = TestLoss::every(Some(1_000_000));
        let mut lost = vec![];
        for id in 1..=100u32 {
            if t.frame(id as u64 * 16_000, id, false, false, 10).0 {
                lost.push(id);
            }
        }
        assert_eq!(lost, [64, 65, 66], "one run; no other before the first is repaired");
        let (gone, said) = t.frame(1_700_000, 101, false, true, 900);
        assert!(!gone && said.unwrap().contains("recovery frame 101 (900 B)"));
        assert_eq!(t.shown(1_710_000, 100), None);
        assert!(!t.frame(2_500_000, 102, false, false, 10).0, "not before the iPad has shown the repair");
        assert!(t.shown(2_600_000, 101).unwrap().contains("shows the recovery frame"));
        assert!(t.frame(2_700_000, 103, false, false, 10).0);
    }

    #[test]
    fn in_normal_use_nothing_is_lost() {
        let mut t = TestLoss::every(None);
        assert!((1..10_000u32).all(|id| t.frame(id as u64 * 16_000, id, false, false, 10) == (false, None)));
        assert_eq!((parse("5"), parse("0"), parse("x"), parse("")), (Some(5_000_000), None, None, None));
    }
}
