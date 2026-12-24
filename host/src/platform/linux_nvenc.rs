//! NVENC with long-term references (linux_nvenc.c): the graphics card's sharp picture, and recovery frames after a loss
//! (PROTOCOL.md) instead of whole keyframes.
use super::linux_h264::{avcc, planes, token, Encoded, RefEncoder};
use std::ffi::c_void;

extern "C" {
    fn ipd_nv_load() -> i32;
    fn ipd_nv_new(w: i32, h: i32, fps: i32, kbps: i32) -> *mut c_void;
    fn ipd_nv_free(h: *mut c_void);
    fn ipd_nv_encode(h: *mut c_void, planes: *const *const u8, stride: *const i32, key: i32, mark: i32, use_: i32, emit: extern "C" fn(*mut c_void, *const u8, usize), ctx: *mut c_void) -> i32;
    fn ipd_nv_bitrate(h: *mut c_void, kbps: i32);
}

/// Only one at a time in the process: with two of them alive in different threads the driver's library (libnvcuvid 595.112)
/// crashed in half of the test runs, some time after one was closed.
static ALIVE: (std::sync::Mutex<bool>, std::sync::Condvar) = (std::sync::Mutex::new(false), std::sync::Condvar::new());
/// How long a new one waits for the last one to go (a test uses its own for seconds).
const WAIT: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 120 } else { 1 });

/// The right to have one.
struct Slot;
impl Slot {
    fn take() -> Option<Slot> {
        let g = ALIVE.0.lock().unwrap_or_else(|e| e.into_inner());
        let (mut g, _) = ALIVE.1.wait_timeout_while(g, WAIT, |alive| *alive).unwrap_or_else(|e| e.into_inner());
        (!std::mem::replace(&mut *g, true)).then(|| Slot)
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        *ALIVE.0.lock().unwrap_or_else(|e| e.into_inner()) = false;
        ALIVE.1.notify_one();
    }
}

pub fn available() -> bool {
    static HERE: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); // (loading it is not made for two threads)
    *HERE.get_or_init(|| unsafe { ipd_nv_load() == 0 })
}

/// Which pictures the encoder keeps (it has two places) and which of them the iPad has shown.
#[derive(Default)]
struct Kept {
    /// place and token of the reference on its way to the iPad, and the frame that made it
    pending: Option<(usize, i64, u64)>,
    /// the place of the newest one the iPad has shown
    good: Option<usize>,
    last_mark: u64,
}

impl Kept {
    /// A new one is made this many frames after the last.
    const EVERY: u64 = 15;
    /// One not confirmed after so many frames is given up and its place taken.
    const LOST_AFTER: u64 = 60;

    /// Where frame n is to be kept, if at all. Never where the good one is.
    fn place(&self, n: u64, keyframe: bool) -> Option<usize> {
        if keyframe {
            return Some(0);
        }
        let wait = if self.pending.is_some() { Kept::LOST_AFTER } else { Kept::EVERY };
        (n - self.last_mark >= wait).then(|| self.good.map_or(0, |g| 1 - g))
    }
    fn made(&mut self, n: u64, keyframe: bool, place: Option<usize>, token: i64) {
        if keyframe {
            *self = Kept::default(); // it clears all references
        }
        if let Some(p) = place {
            self.pending = Some((p, token, n));
            self.last_mark = n;
        }
    }
    fn shown(&mut self, token: i64) {
        if let Some((p, ..)) = self.pending.take_if(|p| p.1 == token) {
            self.good = Some(p);
        }
    }
}

pub struct Encoder {
    h: *mut c_void,
    _slot: Slot, // given back after drop() has closed it
    w: usize,
    hh: usize,
    config: Option<(Vec<u8>, Vec<u8>)>,
    kept: Kept,
    n: u64,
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
        if !available() {
            return None;
        }
        let slot = Slot::take()?;
        let p = unsafe { ipd_nv_new(w as i32, h as i32, fps as i32, kbps as i32) };
        (!p.is_null()).then(|| Encoder { h: p, _slot: slot, w: w as usize, hh: h as usize, config: None, kept: Kept::default(), n: 0, key: true, recover: false })
    }
}

impl RefEncoder for Encoder {
    fn request_keyframe(&mut self) {
        self.key = true;
    }
    fn request_recovery(&mut self) -> bool {
        self.recover = self.can_recover() && !self.key;
        self.key |= !self.recover;
        self.recover
    }
    fn can_recover(&self) -> bool {
        self.kept.good.is_some()
    }
    fn ack(&mut self, token: i64) {
        self.kept.shown(token);
    }
    fn set_bitrate(&mut self, kbps: u32) {
        unsafe { ipd_nv_bitrate(self.h, kbps as i32) }
    }
    fn config(&self) -> Option<&(Vec<u8>, Vec<u8>)> {
        self.config.as_ref()
    }
    fn encode(&mut self, yuv: &[u8], _ms: i64) -> Option<Encoded> {
        let (rows, starts, whole) = planes(self.w, self.hh);
        if yuv.len() < whole {
            return None;
        }
        let key = std::mem::take(&mut self.key);
        let from = self.kept.good.filter(|_| std::mem::take(&mut self.recover) && !key);
        self.n += 1;
        let place = self.kept.place(self.n, key);
        let mut out: Vec<u8> = Vec::new();
        let planes = [yuv.as_ptr(), yuv[starts[0]..].as_ptr(), yuv[starts[1]..].as_ptr()];
        let stride = [rows[0] as i32, rows[1] as i32];
        let int = |p: Option<usize>| p.map_or(-1, |p| p as i32);
        let r = unsafe { ipd_nv_encode(self.h, planes.as_ptr(), stride.as_ptr(), key as i32, int(place), int(from), collect, &mut out as *mut _ as *mut c_void) };
        if r < 0 || out.is_empty() {
            self.key = true; // a frame that does not go out is a lost one
            return None;
        }
        let keyframe = r == 1;
        let (data, config) = avcc(&out);
        if config.is_some() {
            self.config = config;
        }
        let token = token();
        self.kept.made(self.n, keyframe, place, token);
        Some(Encoded { data, keyframe, ltr: place.map(|_| token), recovery: from.is_some() && !keyframe })
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe { ipd_nv_free(self.h) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_the_ipad_has_is_never_written_over() {
        let mut k = Kept::default();
        k.made(1, true, k.place(1, true), 10);
        assert_eq!((k.good, k.place(20, false)), (None, None), "waits for the answer");
        assert_eq!(k.place(61, false), Some(0), "no answer: its place is free");
        k.shown(10);
        assert_eq!((k.good, k.place(15, false), k.place(16, false)), (Some(0), None, Some(1)));
        k.made(16, false, Some(1), 11);
        k.shown(9); // an old one
        assert_eq!((k.good, k.place(76, false)), (Some(0), Some(1)), "lost: the same place again");
        k.shown(11);
        assert_eq!((k.good, k.place(40, false)), (Some(1), Some(0)));
        k.made(41, true, k.place(41, true), 12);
        assert_eq!(k.good, None, "a keyframe clears them");
    }
}
