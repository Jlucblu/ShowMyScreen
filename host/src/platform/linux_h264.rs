//! H.264 on the processor with long-term references (OpenH264, linux_h264.c): after a lost frame the next one refers only
//! to a picture the iPad has shown, instead of a whole keyframe (PROTOCOL.md, Recovery frames). Any graphics card will do.
use std::ffi::c_void;
use std::sync::atomic::{AtomicI64, Ordering};

extern "C" {
    fn ipd_oh_load() -> i32;
    fn ipd_oh_new(w: i32, h: i32, fps: i32, kbps: i32, ltr_every: i32, threads: i32) -> *mut c_void;
    fn ipd_oh_free(h: *mut c_void);
    fn ipd_oh_encode(h: *mut c_void, planes: *const *const u8, stride: *const i32, w: i32, hh: i32, ms: i64, key: i32, emit: extern "C" fn(*mut c_void, *const u8, usize), ctx: *mut c_void) -> i32;
    fn ipd_oh_bitrate(h: *mut c_void, kbps: i32);
    fn ipd_oh_marked(h: *mut c_void, idr: u32, frame_num: i32, ok: i32);
    fn ipd_oh_recover(h: *mut c_void, idr: u32, good: i32, last: i32);
}

/// Where GStreamer puts the planes of an I420 picture: (row lengths of Y and of U/V, starts of U and V, the whole).
pub fn planes(w: usize, h: usize) -> ([usize; 2], [usize; 2], usize) {
    let (sy, sc) = (w.next_multiple_of(4), w.next_multiple_of(2).div_ceil(2).next_multiple_of(4));
    let (y, c) = (sy * h.next_multiple_of(2), sc * (h.next_multiple_of(2) / 2));
    ([sy, sc], [y, y + c], y + 2 * c)
}

/// The library is there, in the version the headers are of.
pub fn available() -> bool {
    static HERE: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); // (loading it is not made for two threads)
    *HERE.get_or_init(|| unsafe { ipd_oh_load() == 0 })
}

// ---------- reading what the encoder made ----------

/// Bits of a NAL unit, without the bytes that keep start codes out of it (00 00 03).
struct Bits {
    d: Vec<u8>,
    i: usize,
}

impl Bits {
    /// The start of a NAL unit after its first byte: headers are short.
    fn new(nal: &[u8]) -> Bits {
        let (mut d, mut zeros) = (Vec::with_capacity(80), 0);
        for &b in nal.iter().skip(1).take(80) {
            if b == 3 && zeros >= 2 {
                zeros = 0;
                continue;
            }
            zeros = if b == 0 { zeros + 1 } else { 0 };
            d.push(b);
        }
        Bits { d, i: 0 }
    }
    fn u(&mut self, n: u32) -> Option<u32> {
        let mut v = 0;
        for _ in 0..n {
            v = v << 1 | (*self.d.get(self.i / 8)? >> (7 - self.i % 8) & 1) as u32;
            self.i += 1;
        }
        Some(v)
    }
    fn flag(&mut self) -> Option<bool> {
        Some(self.u(1)? == 1)
    }
    fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while !self.flag()? {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1u32 << zeros) - 1 + self.u(zeros)?)
    }
}

/// What the slice headers need from the parameter sets.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sets {
    frame_num_bits: u32,
    poc_type: u32,
    poc_bits: u32,
    /// pic_order_present
    poc_delta: bool,
}

fn read_sps(nal: &[u8], s: &mut Sets) -> Option<()> {
    let mut b = Bits::new(nal);
    let profile = b.u(8)?;
    b.u(16)?;
    b.ue()?;
    if profile >= 100 {
        return None; // not a profile this encoder is asked for
    }
    s.frame_num_bits = b.ue()? + 4;
    s.poc_type = b.ue()?;
    if s.poc_type == 0 {
        s.poc_bits = b.ue()? + 4;
    }
    (s.poc_type != 1).then_some(())
}

fn read_pps(nal: &[u8], s: &mut Sets) -> Option<()> {
    let mut b = Bits::new(nal);
    b.ue()?;
    b.ue()?;
    b.flag()?;
    s.poc_delta = b.flag()?;
    Some(())
}

#[derive(Debug, PartialEq)]
struct Slice {
    idr: Option<u32>,
    frame_num: u32,
    /// it refers to a long-term reference and nothing else (the encoder uses one reference a frame)
    from_long: bool,
    /// it makes a long-term reference: the frame_num of that picture (this one or the one before)
    marks: Option<u32>,
}

fn read_slice(nal: &[u8], s: &Sets) -> Option<Slice> {
    let idr = nal.first()? & 0x1F == 5;
    let mut b = Bits::new(nal);
    b.ue()?; // first macroblock
    let p = b.ue()? % 5 == 0;
    b.ue()?;
    let frame_num = b.u(s.frame_num_bits)?;
    let idr = if idr { Some(b.ue()?) } else { None };
    if s.poc_type == 0 {
        b.u(s.poc_bits)?;
        if s.poc_delta {
            b.ue()?;
        }
    }
    let mut from_long = false;
    if p {
        if b.flag()? {
            b.ue()?;
        }
        if b.flag()? {
            let mut first = true;
            loop {
                let op = b.ue()?;
                if op == 3 {
                    break;
                }
                b.ue()?;
                if first {
                    from_long = op == 2;
                }
                first = false;
            }
        }
    }
    let mut marks = None;
    if idr.is_some() {
        b.flag()?;
        if b.flag()? {
            marks = Some(frame_num);
        }
    } else if b.flag()? {
        loop {
            match b.ue()? {
                0 => break,
                3 => {
                    let back = b.ue()? + 1;
                    b.ue()?;
                    marks = Some(frame_num.wrapping_sub(back) & ((1 << s.frame_num_bits) - 1));
                }
                6 => {
                    b.ue()?;
                    marks = Some(frame_num);
                }
                1 | 2 | 4 => {
                    b.ue()?;
                }
                _ => return None,
            }
        }
    }
    Some(Slice { idr, frame_num, from_long, marks })
}

/// The NAL units of an Annex B stream.
fn nals(d: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new(); // (where the start code begins, where the NAL unit does)
    let mut i = 0;
    while i + 3 <= d.len() {
        if d[i..i + 3] == [0, 0, 1] {
            starts.push((if i > 0 && d[i - 1] == 0 { i - 1 } else { i }, i + 3));
            i += 3;
        } else {
            i += 1;
        }
    }
    (0..starts.len()).map(|k| &d[starts[k].1..starts.get(k + 1).map_or(d.len(), |n| n.0)]).filter(|n| !n.is_empty()).collect()
}

// ---------- the encoder ----------

/// Tokens are never used twice in this process: one of an encoder that is gone means nothing to the next.
static TOKEN: AtomicI64 = AtomicI64::new(1);

/// A long-term reference is made this many frames after the last one was confirmed.
const LTR_EVERY: i32 = 30;
/// One not confirmed after so many frames is given up: the encoder makes no other before.
const LTR_LOST_AFTER: u64 = 180;

/// An encoder that can refer to pictures the iPad has shown.
pub trait RefEncoder: Send {
    fn request_keyframe(&mut self);
    /// The next frame refers only to a picture the iPad has. False: it has none, a keyframe comes instead.
    fn request_recovery(&mut self) -> bool;
    fn can_recover(&self) -> bool;
    /// The iPad has shown the frame with this token.
    fn ack(&mut self, token: i64);
    fn set_bitrate(&mut self, kbps: u32);
    /// SPS and PPS of the last keyframe.
    fn config(&self) -> Option<&(Vec<u8>, Vec<u8>)>;
    /// Encodes an I420 picture as GStreamer lays it out. None: nothing came out, the next one is a keyframe.
    fn encode(&mut self, yuv: &[u8], ms: i64) -> Option<Encoded>;
}

/// The next token.
pub fn token() -> i64 {
    TOKEN.fetch_add(1, Ordering::Relaxed)
}

/// An Annex B frame as AVCC, and its SPS and PPS apart.
pub fn avcc(out: &[u8]) -> (Vec<u8>, Option<(Vec<u8>, Vec<u8>)>) {
    let mut data = Vec::with_capacity(out.len() + 16);
    let (mut sps, mut pps) = (None, None);
    for n in nals(out) {
        match n[0] & 0x1F {
            7 => sps = Some(n.to_vec()),
            8 => pps = Some(n.to_vec()),
            _ => {
                data.extend_from_slice(&(n.len() as u32).to_be_bytes());
                data.extend_from_slice(n);
            }
        }
    }
    (data, sps.zip(pps))
}

pub struct Encoded {
    /// AVCC: NAL units with 4-byte lengths, without SPS and PPS
    pub data: Vec<u8>,
    pub keyframe: bool,
    pub ltr: Option<i64>,
    pub recovery: bool,
}

struct Mark {
    token: i64,
    /// frame_num of the picture; of the frame that made it a reference (that one or the next)
    picture: u32,
    by: u32,
    /// Encoder::frames then
    at: u64,
}

pub struct Encoder {
    h: *mut c_void,
    w: u32,
    hh: u32,
    sets: Sets,
    config: Option<(Vec<u8>, Vec<u8>)>,
    idr: u32,
    last: u32,
    frames: u64,
    /// frames since the last keyframe
    since_key: u64,
    /// the reference on its way to the iPad
    pending: Option<Mark>,
    /// the newest frame shown on the iPad that made a reference, since the last keyframe
    good: Option<u32>,
    key: bool,
    recover: bool,
}

unsafe impl Send for Encoder {}

extern "C" fn collect(ctx: *mut c_void, p: *const u8, n: usize) {
    let v = unsafe { &mut *(ctx as *mut Vec<u8>) };
    v.extend_from_slice(unsafe { std::slice::from_raw_parts(p, n) });
}

impl Encoder {
    pub fn new(w: u32, h: u32, fps: u32, kbps: u32) -> Option<Encoder> {
        let p = unsafe { ipd_oh_new(w as i32, h as i32, fps as i32, kbps as i32, LTR_EVERY, 4) };
        (!p.is_null()).then(|| Encoder { h: p, w, hh: h, sets: Sets::default(), config: None, idr: 0, last: 0, frames: 0, since_key: 0, pending: None, good: None, key: true, recover: false })
    }
}

impl RefEncoder for Encoder {
    fn request_keyframe(&mut self) {
        self.key = true;
    }
    fn request_recovery(&mut self) -> bool {
        // the encoder can refer to a keyframe only after one more frame
        if self.can_recover() && !self.key {
            self.recover = true;
        } else {
            self.key = true;
        }
        self.recover
    }
    fn can_recover(&self) -> bool {
        self.good.is_some() && self.since_key > 0
    }
    fn ack(&mut self, token: i64) {
        if let Some(m) = self.pending.take_if(|m| m.token == token) {
            self.good = Some(m.by);
            unsafe { ipd_oh_marked(self.h, self.idr, m.picture as i32, 1) };
        }
    }
    fn set_bitrate(&mut self, kbps: u32) {
        unsafe { ipd_oh_bitrate(self.h, kbps as i32) }
    }
    fn config(&self) -> Option<&(Vec<u8>, Vec<u8>)> {
        self.config.as_ref()
    }

    fn encode(&mut self, yuv: &[u8], ms: i64) -> Option<Encoded> {
        let (rows, starts, whole) = planes(self.w as usize, self.hh as usize);
        if yuv.len() < whole {
            return None;
        }
        let asked_key = std::mem::take(&mut self.key);
        let recover = std::mem::take(&mut self.recover) && !asked_key;
        match (self.good, recover) {
            (Some(good), true) => {
                unsafe { ipd_oh_recover(self.h, self.idr, good as i32, self.last as i32) };
                self.pending = None; // the encoder forgets a reference that is not confirmed by now
            }
            _ => {
                if let Some(m) = self.pending.take_if(|m| self.frames - m.at > LTR_LOST_AFTER) {
                    unsafe { ipd_oh_marked(self.h, self.idr, m.picture as i32, 0) };
                }
            }
        }
        let mut out: Vec<u8> = Vec::new();
        let planes = [yuv.as_ptr(), yuv[starts[0]..].as_ptr(), yuv[starts[1]..].as_ptr()];
        let stride = [rows[0] as i32, rows[1] as i32];
        let r = unsafe { ipd_oh_encode(self.h, planes.as_ptr(), stride.as_ptr(), self.w as i32, self.hh as i32, ms, asked_key as i32, collect, &mut out as *mut _ as *mut c_void) };
        self.frames += 1;
        if r != 0 {
            self.key = true;
            return None;
        }
        let f = self.read(&out);
        self.key |= f.is_none(); // a frame that does not go out is a lost one
        f
    }
}

impl Encoder {
    /// Takes apart what the encoder made and notes its references.
    fn read(&mut self, out: &[u8]) -> Option<Encoded> {
        let mut data = Vec::with_capacity(out.len() + 16);
        let (mut sps, mut pps, mut slices) = (None, None, Vec::new());
        for n in nals(out) {
            match n[0] & 0x1F {
                7 => {
                    read_sps(n, &mut self.sets)?;
                    sps = Some(n.to_vec());
                }
                8 => {
                    read_pps(n, &mut self.sets)?;
                    pps = Some(n.to_vec());
                }
                t => {
                    if t == 1 || t == 5 {
                        slices.push(read_slice(n, &self.sets)?);
                    }
                    data.extend_from_slice(&(n.len() as u32).to_be_bytes());
                    data.extend_from_slice(n);
                }
            }
        }
        if let (Some(s), Some(p)) = (sps, pps) {
            self.config = Some((s, p));
        }
        let s = slices.first()?;
        self.last = s.frame_num;
        self.since_key += 1;
        if let Some(id) = s.idr {
            (self.idr, self.good, self.pending, self.since_key) = (id, None, None, 0);
        }
        let ltr = s.marks.map(|picture| {
            let token = token();
            self.pending = Some(Mark { token, picture, by: s.frame_num, at: self.frames });
            token
        });
        Some(Encoded { data, keyframe: s.idr.is_some(), ltr, recovery: s.idr.is_none() && slices.iter().all(|s| s.from_long) })
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe { ipd_oh_free(self.h) }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{gst, linux_nvenc};
    use super::*;
    use std::time::Duration;

    const W: usize = 320;
    const H: usize = 240;

    /// A stream for libavcodec: OpenH264's own decoder does not follow NVENC's long-term references.
    #[derive(Default)]
    struct Stream(Vec<u8>);
    impl Stream {
        fn add(&mut self, e: &Encoded, cfg: &(Vec<u8>, Vec<u8>)) {
            let mut put = |n: &[u8]| self.0.extend([&[0, 0, 0, 1], n].concat());
            if e.keyframe {
                put(&cfg.0);
                put(&cfg.1);
            }
            let mut i = 0;
            while i < e.data.len() {
                let n = u32::from_be_bytes(e.data[i..i + 4].try_into().unwrap()) as usize;
                put(&e.data[i + 4..i + 4 + n]);
                i += 4 + n;
            }
        }
        /// Every picture in order, handed to f.
        fn decode(&self, mut f: impl FnMut(Vec<u8>)) {
            static N: AtomicI64 = AtomicI64::new(0);
            let path = std::env::temp_dir().join(format!("ipd-h264-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
            std::fs::write(&path, &self.0).unwrap();
            let pipe = gst::Pipeline::launch(&format!(
                "filesrc location={} ! h264parse ! avdec_h264 max-threads=1 output-corrupt=true ! videoconvert ! video/x-raw,format=I420 ! appsink name=sink sync=false",
                path.display()
            ))
            .unwrap();
            let sink = pipe.by_name("sink").unwrap();
            pipe.play(Duration::ZERO).unwrap();
            while let Some(s) = sink.pull(Duration::from_secs(5)) {
                f(s.read().unwrap().0);
            }
            let _ = std::fs::remove_file(path);
        }
    }

    /// A page of noise that scrolls, with a square that moves the other way: every frame differs everywhere.
    fn picture(n: usize) -> Vec<u8> {
        let mut v = vec![128; W * H * 3 / 2];
        for y in 0..H {
            for x in 0..W {
                let (a, b) = (x / 3, (y + 2 * n) / 5);
                v[y * W + x] = if (a * 7919 ^ b * 104_729) % 7 < 3 { 40 } else { 210 };
                if (x + n) % W < 40 && (60..100).contains(&y) {
                    v[y * W + x] = 120;
                }
            }
        }
        v
    }

    type Ref = Box<dyn RefEncoder>;

    /// The encoders this computer has.
    fn encoders(w: usize, h: usize, fps: u32, kbps: u32) -> Vec<(&'static str, Ref)> {
        let (w, h) = (w as u32, h as u32);
        let mut v: Vec<(&str, Ref)> = vec![];
        if !gst::has_element("avdec_h264") {
            eprintln!("no avdec_h264 (gst-libav) here: not tested");
            return v;
        }
        if available() {
            v.push(("OpenH264", Box::new(Encoder::new(w, h, fps, kbps).unwrap())));
        }
        if linux_nvenc::available() {
            v.push(("NVENC", Box::new(linux_nvenc::Encoder::when_there_is_room(w, h, fps, kbps))));
        }
        v
    }
    fn small() -> Vec<(&'static str, Ref)> {
        encoders(W, H, 60, 2000)
    }

    /// The mean difference of two pictures' brightness.
    fn error(a: &[u8], b: &[u8]) -> f64 {
        a[..W * H].iter().zip(b).map(|(a, b)| a.abs_diff(*b) as f64).sum::<f64>() / (W * H) as f64
    }

    /// Runs frames through the encoder and an iPad that shows (and confirms, 3 frames later) all but the lost ones. After a
    /// loss it shows nothing until a keyframe or a recovery frame. Returns the sizes of keyframes and recovery frames.
    fn run(e: &mut Ref, frames: usize, lost: impl Fn(usize) -> bool) -> (Vec<usize>, Vec<usize>) {
        let (mut all, mut ipad) = (Stream::default(), Stream::default());
        let (mut keys, mut recoveries) = (vec![], vec![]);
        let mut acks: Vec<(usize, i64)> = vec![];
        let mut broken = false;
        let mut given = vec![]; // the frames the iPad was given
        for n in 0..frames {
            acks.retain(|&(at, t)| at > n || { e.ack(t); false });
            let f = e.encode(&picture(n), n as i64 * 16).unwrap();
            let cfg = e.config().cloned().unwrap();
            all.add(&f, &cfg);
            if f.keyframe {
                keys.push(f.data.len());
            }
            if f.recovery {
                recoveries.push(f.data.len());
            }
            if lost(n) {
                broken = true;
                e.request_recovery();
                continue;
            }
            broken &= !(f.keyframe || f.recovery);
            if broken {
                e.request_recovery();
                continue;
            }
            ipad.add(&f, &cfg);
            given.push((n, f.recovery));
            acks.extend(f.ltr.map(|t| (n + 3, t)));
        }
        // the pictures by a checksum
        let sum = |p: Vec<u8>| p.iter().fold(0u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
        let (mut whole, mut seen) = (vec![], vec![]);
        let mut n = 0;
        all.decode(|p| {
            let e = error(&p, &picture(n));
            assert!(e < 25.0, "frame {n}: not the picture that went in ({e:.1})");
            n += 1;
            whole.push(sum(p));
        });
        ipad.decode(|p| seen.push(sum(p)));
        assert_eq!((whole.len(), seen.len()), (frames, given.len()), "every frame gives a picture");
        for (&(n, recovery), s) in given.iter().zip(seen) {
            assert!(s == whole[n], "frame {n}: another picture on the iPad (recovery {recovery})");
        }
        (keys, recoveries)
    }

    #[test]
    fn after_a_loss_a_recovery_frame_brings_the_right_picture_back() {
        for (name, mut e) in small() {
            println!("{name}:");
            let (keys, recoveries) = run(&mut e, 600, |n| matches!(n, 100..=104 | 250 | 251 | 400 | 555));
            assert_eq!(keys.len(), 1, "no keyframe but the first");
            assert!(recoveries.len() >= 4, "{recoveries:?}");
            println!("keyframe {} B, recovery frames {recoveries:?} B", keys[0]);
        }
    }

    /// On a screen where little changes it is a small one, which is the point of it.
    #[test]
    fn a_recovery_frame_is_small_when_little_changed() {
        for (name, mut e) in small() {
            println!("{name}:");
            let still = |n: usize| {
                let mut v = picture(0);
                v[100 * W + n % W] = 0;
                v
            };
            // the iPad confirms each reference at once; then the same loss answered both ways
            let mut after = |ask: fn(&mut Ref)| {
                for n in 0..100 {
                    if let Some(t) = e.encode(&still(n), n as i64 * 16).unwrap().ltr {
                        e.ack(t);
                    }
                }
                ask(&mut e);
                e.encode(&still(100), 1600).unwrap()
            };
            let small = after(|e| assert!(e.request_recovery()));
            let key = after(|e| e.request_keyframe());
            assert!(small.recovery && key.keyframe);
            assert!(small.data.len() * 10 < key.data.len(), "{} B instead of {} B", small.data.len(), key.data.len());
        }
    }

    #[test]
    fn planes_lie_as_gstreamer_puts_them() {
        assert_eq!(planes(1664, 1248), ([1664, 832], [1664 * 1248, 1664 * 1248 * 5 / 4], 1664 * 1248 * 3 / 2));
        assert_eq!(planes(702, 1248), ([704, 352], [704 * 1248, 704 * 1248 + 352 * 624], 704 * 1248 + 2 * 352 * 624));
    }

    /// Seen on the iPad 2026-12-24: after scrolling, traces of the old text stayed for a second, as the rate control had spent
    /// its bits on the movement.
    #[test]
    fn a_page_is_clean_soon_after_it_stops_scrolling() {
        for (name, mut e) in small() {
            println!("{name}:");
            e.set_bitrate(1000);
            let mut d = Stream::default();
            let mut sent = vec![];
            for n in 0..150 {
                let p = picture(if n < 30 { 0 } else { (n - 30).min(60) * 9 });
                let f = e.encode(&p, n as i64 * 16).unwrap();
                d.add(&f, &e.config().cloned().unwrap());
                sent.push(p);
            }
            let mut errors = vec![];
            d.decode(|p| errors.push(error(&p, &sent[errors.len()])));
            assert_eq!(errors.len(), sent.len());
            let after = errors[90..].iter().position(|&e| e < 2.0);
            println!("mean error while scrolling {:.1}, at the stop {:.1}, clean after {after:?} frames", errors[30..90].iter().sum::<f64>() / 60.0, errors[90]);
            assert!(after.is_some_and(|n| n <= 30), "{:.1?}", &errors[90..]);
        }
    }

    /// Any frame may be the lost one: also those that make a long-term reference, and the recovery frame itself.
    #[test]
    fn losses_anywhere_end_in_the_right_picture() {
        for (name, mut e) in small() {
            println!("{name}:");
            let mut x = 7u32;
            let gone: Vec<bool> = (0..1500).map(|_| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; x % 12 == 0 }).collect();
            let (keys, recoveries) = run(&mut e, gone.len(), |n| gone[n]);
            println!("{} keyframes, {} recovery frames", keys.len(), recoveries.len());
            assert!(recoveries.len() > 50 && keys.len() <= 3);
        }
    }

    #[test]
    fn without_a_confirmed_picture_a_keyframe_comes() {
        for (name, mut e) in small() {
            println!("{name}:");
            let first = e.encode(&picture(0), 0).unwrap();
            assert!(first.keyframe && first.ltr.is_some());
            assert!(!e.request_recovery(), "the iPad has shown nothing yet");
            let second = e.encode(&picture(1), 16).unwrap();
            assert!(second.keyframe);
            e.ack(first.ltr.unwrap()); // late: of the sequence before
            assert!(!e.request_recovery());
            let third = e.encode(&picture(2), 32).unwrap();
            e.ack(third.ltr.unwrap());
            assert!(!e.encode(&picture(3), 48).unwrap().keyframe);
            assert!(e.request_recovery());
            assert!(e.encode(&picture(4), 64).unwrap().recovery);
        }
    }

    /// The iPad said which level it decodes and the stream's size was chosen for it: the stream must not claim more.
    #[test]
    fn the_level_is_what_the_size_needs() {
        for (w, h, fps, level) in [(1664, 1248, 60, 42), (1280, 960, 30, 40), (1024, 768, 60, 40)] {
            for (name, mut e) in encoders(w, h, fps, 10_000) {
                e.encode(&vec![128; planes(w, h).2], 0).unwrap();
                let said = e.config().unwrap().0[3];
                assert!(said <= level, "{name}, {w}x{h}@{fps}: level {said}");
            }
        }
    }

    #[test]
    fn a_token_of_another_encoder_means_nothing() {
        let before: Vec<i64> = small().into_iter().map(|(_, mut a)| a.encode(&picture(0), 0).unwrap().ltr.unwrap()).collect();
        for ((_, mut b), t) in small().into_iter().zip(before) {
            b.encode(&picture(0), 0).unwrap();
            b.ack(t);
            assert!(!b.request_recovery());
        }
    }

    #[test]
    fn a_stream_is_cut_into_its_units() {
        assert_eq!(nals(&[0, 0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 2, 3, 0, 0, 0, 1, 0x65]), [&[0x67, 1][..], &[0x68, 2, 3], &[0x65]]);
        let mut b = Bits::new(&[0x67, 0, 0, 3, 1, 0b0010_1000]);
        assert_eq!((b.u(24), b.ue()), (Some(1), Some(4))); // the 3 is not part of it
    }
}
