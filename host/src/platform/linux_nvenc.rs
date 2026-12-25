//! NVENC with long-term references (linux_nvenc.c): the graphics card's sharp picture, and recovery frames after a loss
//! (PROTOCOL.md) instead of whole keyframes.
use super::linux_h264::{avcc, planes, token, Encoded, RefEncoder};
use std::ffi::c_void;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

extern "C" {
    fn ipd_nv_load() -> i32;
    fn ipd_nv_new(with: *mut c_void, w: i32, h: i32, fps: i32, kbps: i32) -> *mut c_void;
    fn ipd_nv_free(h: *mut c_void);
    fn ipd_nv_encode(h: *mut c_void, planes: *const *const u8, stride: *const i32, key: i32, mark: i32, use_: i32, emit: extern "C" fn(*mut c_void, *const u8, usize), ctx: *mut c_void) -> i32;
    fn ipd_nv_bitrate(h: *mut c_void, kbps: i32);
}

/// Something made for the first who needs it and closed a while after the last has gone.
struct Lasting<T: 'static> {
    held: Mutex<Held<T>>,
    make: fn() -> Option<T>,
    close: fn(T),
    linger: Duration,
}
struct Held<T> {
    it: Option<T>,
    users: usize,
    /// counts the times it was let go by all
    left: u64,
}

impl<T: Copy + Send> Lasting<T> {
    const fn new(make: fn() -> Option<T>, close: fn(T), linger: Duration) -> Self {
        Lasting { held: Mutex::new(Held { it: None, users: 0, left: 0 }), make, close, linger }
    }
    fn held(&self) -> MutexGuard<'_, Held<T>> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// None: it cannot be made.
    fn take(&'static self) -> Option<Taken<T>> {
        let mut h = self.held();
        if h.it.is_none() {
            h.it = (self.make)();
        }
        let it = h.it?;
        h.users += 1;
        Some(Taken { of: self, it })
    }
}

struct Taken<T: Copy + Send + 'static> {
    of: &'static Lasting<T>,
    it: T,
}
impl<T: Copy + Send> Drop for Taken<T> {
    fn drop(&mut self) {
        let of = self.of;
        let mut h = of.held();
        h.users -= 1;
        if h.users > 0 {
            return;
        }
        if of.linger.is_zero() {
            h.it.take().into_iter().for_each(of.close);
            return;
        }
        h.left += 1;
        let mine = h.left;
        drop(h);
        // (no thread for it: it stays until the next time)
        let _ = std::thread::Builder::new().name("ipd-linger".into()).spawn(move || {
            std::thread::sleep(of.linger);
            let mut h = of.held();
            if h.users == 0 && h.left == mine {
                h.it.take().into_iter().for_each(of.close); // still locked: the next one is made when this one is gone
            }
        });
    }
}

/// A small encoder that is the first of the process and closed after all others. The driver's library (libnvcuvid 595.112)
/// crashes when the first one is closed while another lives, also with GStreamer's (measured 2026-12-24, BACKLOG.md). It lives on
/// for a while, so a change of quality does not make it anew, but not for good: it keeps a laptop's card awake.
#[derive(Clone, Copy)]
struct First(*mut c_void);
unsafe impl Send for First {}
static FIRST: Lasting<First> = Lasting::new(
    || {
        let h = available().then(|| unsafe { ipd_nv_new(std::ptr::null_mut(), 160, 128, 60, 500) })?;
        (!h.is_null()).then(|| First(h))
    },
    |f| unsafe { ipd_nv_free(f.0) },
    // (a test program ends with exit(): the library's exit handler hangs when an encoder is still alive or being closed. The host uses _exit)
    if cfg!(test) { Duration::ZERO } else { Duration::from_secs(10) },
);

/// Held for as long as there is an NVENC encoder, whoever makes it.
pub struct Keep(Taken<First>);
/// None: this driver has no use for us, and only GStreamer's encoder may work.
pub fn keep() -> Option<Keep> {
    FIRST.take().map(Keep)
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
    _keep: Keep, // let go after drop() has closed the encoder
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
        let keep = keep()?;
        let p = unsafe { ipd_nv_new(keep.0.it.0, w as i32, h as i32, fps as i32, kbps as i32) };
        (!p.is_null()).then(|| Encoder { h: p, _keep: keep, w: w as usize, hh: h as usize, config: None, kept: Kept::default(), n: 0, key: true, recover: false })
    }
}

#[cfg(test)]
impl Encoder {
    /// Waits for room: the tests running side by side and a host with a session reach the driver's limit.
    pub fn when_there_is_room(w: u32, h: u32, fps: u32, kbps: u32) -> Encoder {
        let t = std::time::Instant::now();
        loop {
            if let Some(e) = Encoder::new(w, h, fps, kbps) {
                return e;
            }
            assert!(t.elapsed() < Duration::from_secs(60), "NVENC makes no encoder");
            std::thread::sleep(Duration::from_millis(200));
        }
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
    use std::sync::atomic::{AtomicU32, Ordering::SeqCst};

    #[test]
    fn it_is_made_once_and_closed_a_while_after_the_last() {
        static MADE: AtomicU32 = AtomicU32::new(0);
        static CLOSED: AtomicU32 = AtomicU32::new(0);
        static IT: Lasting<u32> = Lasting::new(|| Some(MADE.fetch_add(1, SeqCst) + 1), |n| CLOSED.store(n, SeqCst), Duration::from_millis(300));
        let now = || (MADE.load(SeqCst), CLOSED.load(SeqCst));
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
        let (a, b) = (IT.take().unwrap(), IT.take().unwrap());
        drop(a);
        wait(500);
        assert_eq!((b.it, now()), (1, (1, 0)), "one still needs it");
        drop(b);
        wait(200);
        let c = IT.take(); // a change of quality
        wait(300);
        assert_eq!(now(), (1, 0), "taken again in time");
        drop(c);
        wait(500);
        assert_eq!(now(), (1, 1));
        drop(IT.take());
        assert_eq!(now(), (2, 1), "made anew");
    }

    #[test]
    fn what_cannot_be_made_is_not_held() {
        static IT: Lasting<u32> = Lasting::new(|| None, |_| (), Duration::ZERO);
        assert!(IT.take().is_none());
        assert_eq!(IT.held().users, 0);
    }

    fn in_a_thread<T: Send>(f: impl FnOnce() -> T + Send) -> T {
        std::thread::scope(|s| s.spawn(f).join().unwrap())
    }

    /// The order that crashed libnvcuvid, with the whole process, every time.
    #[test]
    fn the_first_encoder_may_be_closed_while_another_lives() {
        if !available() {
            return;
        }
        let (w, h) = (640, 480);
        let grey = vec![128u8; w * h * 3 / 2];
        let new = || in_a_thread(|| Encoder::when_there_is_room(w as u32, h as u32, 60, 2000));
        let (first, mut second) = (new(), new());
        in_a_thread(move || drop(first));
        for _ in 0..3 {
            in_a_thread(|| (0..60).for_each(|i| assert!(second.encode(&grey, i * 16).is_some())));
            std::thread::sleep(Duration::from_millis(500)); // it came some time later, in a thread of the library
        }
    }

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
