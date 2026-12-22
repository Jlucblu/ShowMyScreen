//! The display and the stream a client gets, from what it says about itself in HELLO and the host's options.
use crate::platform::{DisplayOptions, StreamParams};
use crate::protocol::Hello;

/// The host's options; None: whatever suits the client.
pub struct Options {
    pub display: Option<(u32, u32)>,
    pub no_hidpi: bool,
    pub encode: Option<(u32, u32)>,
    pub fps: u32,
    pub bitrate_kbps: u32,
}

/// The iPad 4's, for clients that say nothing about their screen's scale.
const DEFAULT_DISPLAY: (u32, u32) = (1024, 768);

impl Options {
    /// The display in points (drawn at double resolution on a retina screen) and the full-size stream: the
    /// screen's own pixels, or the largest size of the same shape its decoder takes.
    pub fn for_client(&self, h: &Hello) -> (DisplayOptions, StreamParams) {
        let own = h.scale.map(|s| ((h.width as u32 / s as u32) & !1, (h.height as u32 / s as u32) & !1));
        let sane = |&(w, h): &(u32, u32)| (640..=4096).contains(&w) && (480..=4096).contains(&h);
        let (width, height) = self.display.or(own.filter(sane)).unwrap_or(DEFAULT_DISPLAY);
        let hidpi = !self.no_hidpi && (self.display.is_some() || h.scale != Some(1));
        let fps = self.fps.min(h.max_fps.max(1) as u32);
        let k = if hidpi { 2 } else { 1 };
        let (w, h) = match self.encode {
            Some((w, eh)) => {
                if !fits(w, eh, fps, h.level) {
                    eprintln!("warning: {w}x{eh} @ {fps} fps is beyond the client's decoder (H.264 level {}): it may show a black screen", h.level);
                }
                (w, eh)
            }
            None => fit(width * k, height * k, fps, h.level),
        };
        (
            DisplayOptions { width, height, hidpi, refresh: self.fps },
            StreamParams { width: w & !1, height: h & !1, fps, bitrate_kbps: self.bitrate_kbps },
        )
    }
}

/// An H.264 level's limits (level × 10): macroblocks (16×16) per frame and per second.
/// The A6X hardware decoder (iPad 4) does not go beyond 4.2: at 2048x1536 the screen just turns black.
fn limits(level: u8) -> (u64, u64) {
    match level {
        ..=31 => (3600, 108_000),
        32..=39 => (5120, 216_000),
        40..=41 => (8192, 245_760),
        42..=49 => (8704, 522_240),
        50 => (22_080, 589_824),
        51 => (36_864, 983_040),
        _ => (36_864, 2_073_600),
    }
}

fn fits(w: u32, h: u32, fps: u32, level: u8) -> bool {
    let (frame, second) = limits(level);
    let mbs = (w as u64).div_ceil(16) * (h as u64).div_ceil(16);
    mbs <= frame && mbs * fps as u64 <= second
}

/// The largest size not above w×h with the same aspect ratio, a multiple of 16 on both sides
/// (no partial macroblocks, no aspect distortion), that fits the level.
fn fit(w: u32, h: u32, fps: u32, level: u8) -> (u32, u32) {
    if fits(w, h, fps, level) {
        return (w, h);
    }
    let mut ew = w / 16 * 16;
    while ew >= 16 {
        if (ew as u64 * h as u64).is_multiple_of(w as u64) {
            let eh = (ew as u64 * h as u64 / w as u64) as u32;
            if eh.is_multiple_of(16) && fits(ew, eh, fps, level) {
                return (ew, eh);
            }
        }
        ew -= 16;
    }
    // no multiple-of-16 size for this aspect ratio: halve it (keeping it even) until it fits
    let (mut w, mut h) = (w, h);
    while !fits(w, h, fps, level) && w > 16 && h > 16 {
        (w, h) = ((w / 2) & !1, (h / 2) & !1);
    }
    (w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    const O: Options = Options { display: None, no_hidpi: false, encode: None, fps: 60, bitrate_kbps: 20000 };

    /// HELLO of a w×h px screen; more: the bytes after the flags (scale, level)
    fn hello(w: u16, h: u16, more: &[u8]) -> Hello {
        let mut p = vec![0, 2];
        p.extend_from_slice(&w.to_be_bytes());
        p.extend_from_slice(&h.to_be_bytes());
        p.extend_from_slice(&[60, 0, 7]);
        p.extend_from_slice(more);
        Hello::parse(&p).unwrap()
    }

    /// points, HiDPI, stream
    fn got(o: &Options, h: &Hello) -> ((u32, u32), bool, (u32, u32)) {
        let (d, s) = o.for_client(h);
        ((d.width, d.height), d.hidpi, (s.width, s.height))
    }

    #[test]
    fn every_ipad_gets_its_own_display_and_a_stream_it_decodes() {
        let ipad4 = ((1024, 768), true, (1664, 1248));
        assert_eq!(got(&O, &hello(2048, 1536, &[])), ipad4, "an older client");
        assert_eq!(got(&O, &hello(2048, 1536, &[2, 42])), ipad4);
        assert_eq!(got(&O, &hello(2048, 1536, &[2, 41])), ((1024, 768), true, (1152, 864)), "iPad 3");
        assert_eq!(got(&O, &hello(1024, 768, &[1, 41])), ((1024, 768), false, (1024, 768)), "iPad 2");
        assert_eq!(got(&O, &hello(2048, 1536, &[2, 51])), ((1024, 768), true, (2048, 1536)), "a newer decoder: every pixel");
    }

    #[test]
    fn the_hosts_options_win_and_nonsense_gives_the_usual_display() {
        let o = Options { display: Some((1280, 960)), encode: Some((1280, 960)), ..O };
        assert_eq!(got(&o, &hello(1024, 768, &[1, 41])), ((1280, 960), true, (1280, 960)));
        assert!(!got(&Options { no_hidpi: true, ..O }, &hello(2048, 1536, &[2, 42])).1);
        assert_eq!(got(&O, &hello(0, 9, &[2, 42])).0, (1024, 768));
        assert_eq!(got(&O, &hello(2048, 1536, &[0, 0])), ((1024, 768), true, (1664, 1248)), "zeros: not known");
    }

    #[test]
    fn a_client_of_30_fps_gets_30() {
        let mut h = hello(2048, 1536, &[2, 41]);
        h.max_fps = 30;
        let (d, s) = O.for_client(&h);
        assert_eq!((d.refresh, s.fps, s.width, s.height), (60, 30, 1664, 1248)); // half the frames: more pixels fit
    }

    #[test]
    fn the_fallback_size_fits_the_level_too() {
        // no multiple-of-16 size has this aspect ratio, and half of it is still too big for level 4.2
        let (w, h) = fit(4099, 3001, 60, 42);
        assert!(fits(w, h, 60, 42), "{w}x{h}");
        assert!(!fits(2048, 1536, 30, 42)); // the frame alone exceeds 8704 macroblocks
    }
}
