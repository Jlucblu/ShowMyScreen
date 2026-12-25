//! Long-term references of an encoder that leaves them to us (Windows, windows_encoder.rs): two places for frames kept
//! beside the running ones. After a loss the next frame refers to one the client has shown, instead of a keyframe.
//! What the encoder really did it says with each frame; only that counts.
use std::sync::atomic::{AtomicI64, Ordering};

/// Places for frames; bits 0..=1 of the encoder's masks.
pub const PLACES: usize = 2;
/// A new frame is kept this often, counted in frames.
const EVERY: u32 = 30;
/// A kept frame the client did not show by then was lost: its place is free.
const LOST_AFTER: u32 = 60;
/// Times come back from the encoder rounded, in 100 ns.
const ROUNDING: i64 = 10_000;

#[derive(Clone, Copy, Debug)]
struct Kept {
    token: i64,
    /// the frame's number in `Refs::count`
    at: u32,
    shown: bool,
}

#[derive(Debug, Default)]
pub struct Refs {
    on: bool,
    kept: [Option<Kept>; PLACES],
    count: u32,
    marked_at: u32,
    /// the time of a keyframe that went in and is not out yet
    key: Option<i64>,
    /// the time of a frame told to refer to these places only, not out yet
    asked: Option<(i64, u32)>,
}

/// What to tell the encoder about the next frame.
#[derive(Debug, Default, PartialEq)]
pub struct Order {
    pub keyframe: bool,
    /// keep it in this place
    pub mark: Option<u32>,
    /// refer only to the places of this mask
    pub refer: Option<u32>,
}

/// What a frame that came out is.
#[derive(Debug, Default, PartialEq)]
pub struct Made {
    /// it was kept: the client has to say that it showed it
    pub token: Option<i64>,
    /// it refers only to a frame the client showed
    pub recovery: bool,
    /// it should have been one and is not: a keyframe has to follow
    pub refused: bool,
}

impl Refs {
    /// `on`: the encoder keeps frames for us.
    pub fn new(on: bool) -> Refs {
        Refs { on, ..Refs::default() }
    }

    /// The encoder does not do it after all: keyframes from here on.
    pub fn give_up(&mut self) {
        *self = Refs::new(false);
    }

    /// Before the frame of this time goes in. `recover`: the client lost a frame.
    pub fn plan(&mut self, time: i64, keyframe: bool, recover: bool) -> Order {
        self.count = self.count.wrapping_add(1);
        let best = self.best();
        if keyframe || recover && self.key.is_none() && best.is_none() {
            self.kept = Default::default(); // a keyframe empties the places
            self.key = self.on.then_some(time);
            self.asked = None;
            self.marked_at = self.count;
            return Order { keyframe: true, ..Order::default() };
        }
        if !self.on || self.key.is_some() {
            return Order::default(); // a keyframe on its way ends the wait as well
        }
        if let (true, Some(i)) = (recover, best) {
            self.asked = Some((time, 1 << i));
            return Order { refer: Some(1 << i), ..Order::default() };
        }
        if self.count.wrapping_sub(self.marked_at) < EVERY {
            return Order::default();
        }
        let age = |k: &Kept| self.count.wrapping_sub(k.at);
        let free = |k: &Option<Kept>| k.is_none_or(|k| k.shown || age(&k) >= LOST_AFTER);
        // an empty place first, then the oldest frame's; never the newest one shown
        let place = (0..PLACES).filter(|i| Some(*i) != best && free(&self.kept[*i])).max_by_key(|i| self.kept[*i].as_ref().map_or(u32::MAX, age));
        if let Some(i) = place {
            self.kept[i] = None; // the frame there is as good as gone
            self.marked_at = self.count;
        }
        Order { mark: place.map(|i| i as u32), ..Order::default() }
    }

    /// Whether a lost frame would cost only a small one now.
    pub fn can_recover(&self) -> bool {
        self.best().is_some()
    }

    /// The place of the newest frame the client showed.
    fn best(&self) -> Option<usize> {
        let age = |i: &usize| self.kept[*i].map_or(u32::MAX, |k| self.count.wrapping_sub(k.at));
        (0..PLACES).filter(|i| self.kept[*i].is_some_and(|k| k.shown)).min_by_key(age)
    }

    /// The frame of this time came out. `info`: MFSampleExtension_LongTermReferenceFrameInfo, the place it is kept in
    /// (0xffff: none) and, above it, the mask of the places it refers to.
    pub fn made(&mut self, time: i64, keyframe: bool, info: Option<u32>) -> Made {
        let mut m = Made::default();
        if !self.on {
            return m;
        }
        let reached = |t: i64| time + ROUNDING >= t;
        if let Some(t) = self.key {
            if !reached(t) {
                return m; // from before the keyframe: what it kept is gone by the time it could be used
            }
            self.key = None;
        }
        if keyframe {
            self.kept = Default::default();
        }
        let info = info.unwrap_or(0xffff);
        if let Some((_, asked)) = self.asked.filter(|(t, _)| reached(*t)) {
            self.asked = None;
            let used = info >> 16;
            m.recovery = !keyframe && used != 0 && used & !asked == 0;
            m.refused = !keyframe && !m.recovery;
        }
        if let Some(place) = self.kept.get_mut((info & 0xffff) as usize) {
            static LAST: AtomicI64 = AtomicI64::new(0); // over all encoders: an old one's frame shown late means nothing to the next
            let token = LAST.fetch_add(1, Ordering::Relaxed) + 1;
            *place = Some(Kept { token, at: self.count, shown: false });
            m.token = Some(token);
        }
        m
    }

    /// The client showed the frame of this token.
    pub fn shown(&mut self, token: i64) {
        for k in self.kept.iter_mut().flatten().filter(|k| k.token == token) {
            k.shown = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: i64 = 166_667;
    const NONE: u32 = 0xffff;

    /// An encoder that does as told, as the documentation says: at a keyframe it fills the places by itself.
    struct Fake {
        refs: Refs,
        time: i64,
        filled: usize,
    }
    impl Fake {
        fn new() -> Fake {
            Fake { refs: Refs::new(true), time: 0, filled: PLACES }
        }
        fn frame(&mut self, keyframe: bool, recover: bool) -> (Order, Made) {
            self.time += STEP;
            let o = self.refs.plan(self.time, keyframe, recover);
            if o.keyframe {
                self.filled = 0;
            }
            let place = o.mark.unwrap_or(if self.filled < PLACES { self.filled as u32 } else { NONE });
            self.filled += (self.filled < PLACES) as usize;
            let m = self.refs.made(self.time, o.keyframe, Some(place | o.refer.unwrap_or(0) << 16));
            (o, m)
        }
        /// Frames until one is kept; its place and token.
        fn until_kept(&mut self) -> (u32, i64) {
            (0..200).find_map(|_| { let (o, m) = self.frame(false, false); Some((o.mark?, m.token?)) }).expect("a kept frame")
        }
    }

    #[test]
    fn a_lost_frame_costs_a_keyframe_only_until_the_client_showed_a_kept_one() {
        let mut f = Fake::new();
        let key = f.frame(true, false).1;
        assert!(key.token.is_some() && !key.recovery);
        assert!(f.frame(false, true).0.keyframe, "nothing shown yet");
        let token = f.frame(false, false).1.token.unwrap(); // the encoder keeps the frame after a keyframe too
        f.refs.shown(token);
        let (o, m) = f.frame(false, true);
        assert_eq!((o.refer, o.keyframe), (Some(0b10), false));
        assert_eq!(m, Made { token: None, recovery: true, refused: false });
    }

    #[test]
    fn the_newest_shown_frame_stays_until_a_newer_one_is_shown() {
        let mut f = Fake::new();
        let first = f.frame(true, false).1.token.unwrap();
        let second = f.frame(false, false).1.token.unwrap();
        f.refs.shown(first);
        f.refs.shown(second); // place 1 is the newest
        let (place, token) = f.until_kept();
        assert_eq!(place, 0);
        assert_eq!(f.frame(false, true).0.refer, Some(0b10), "the one in place 0 is not shown yet");
        f.refs.shown(token);
        assert_eq!(f.frame(false, true).0.refer, Some(0b01));
        assert_eq!(f.until_kept().0, 1);
    }

    #[test]
    fn a_kept_frame_that_never_arrived_gives_its_place_back() {
        let mut f = Fake::new();
        let first = f.frame(true, false).1.token.unwrap();
        f.refs.shown(first);
        f.frame(false, false); // place 1: lost
        let start = f.refs.count;
        assert_eq!(f.until_kept().0, 1);
        assert!(f.refs.count - start >= LOST_AFTER - 1);
    }

    #[test]
    fn frames_shown_late_mean_nothing_after_a_keyframe_or_in_another_encoder() {
        let mut f = Fake::new();
        let old = f.frame(true, false).1.token.unwrap();
        f.frame(true, false);
        f.refs.shown(old);
        assert!(f.frame(false, true).0.keyframe);
        let mut next = Fake::new();
        let new = next.frame(true, false).1.token.unwrap();
        assert!(new > old);
        next.refs.shown(old);
        assert!(next.frame(false, true).0.keyframe);
    }

    #[test]
    fn frames_still_inside_the_encoder_do_not_outlive_a_keyframe() {
        let mut r = Refs::new(true);
        r.plan(1_000_000, true, false);
        r.made(1_000_000, true, Some(0));
        r.plan(2_000_000, false, false);
        r.plan(3_000_000, true, false); // goes in before the last one is out
        assert_eq!(r.made(2_000_000, false, Some(1)), Made::default());
        assert_eq!(r.plan(4_000_000, false, true), Order::default(), "the keyframe on its way is enough");
        assert!(r.made(3_000_000, true, Some(0)).token.is_some());
    }

    #[test]
    fn only_what_the_encoder_says_makes_a_recovery_frame() {
        for (info, ok) in [(Some(NONE | 0b01 << 16), true), (Some(NONE), false), (Some(NONE | 0b11 << 16), false), (None, false)] {
            let mut r = Refs::new(true);
            r.plan(1_000_000, true, false);
            let t = r.made(1_000_000, true, Some(0)).token.unwrap();
            r.shown(t);
            r.plan(2_000_000, false, true);
            r.plan(3_000_000, false, false);
            let m = r.made(1_999_996, false, info); // rounded
            assert_eq!((m.recovery, m.refused), (ok, !ok), "{info:?}");
            assert_eq!(r.made(3_000_000, false, Some(NONE)), Made::default());
        }
    }

    #[test]
    fn an_encoder_without_them_makes_keyframes() {
        let mut r = Refs::new(false);
        assert_eq!(r.plan(1, false, false), Order::default());
        assert_eq!(r.plan(2, false, true), Order { keyframe: true, ..Order::default() });
        assert_eq!(r.made(2, true, None), Made::default());
        assert_eq!(r.plan(3, false, true), Order { keyframe: true, ..Order::default() }, "asked again: again one");
        let mut silent = Refs::new(true); // says it does, but never tells of a kept frame
        silent.plan(1, true, false);
        silent.made(1, true, None);
        assert!(silent.plan(9_000_000, false, true).keyframe);
    }
}
