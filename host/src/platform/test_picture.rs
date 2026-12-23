//! A display that exists only in memory, for tests of the whole path without a screen or an iPad
//! (`--test-picture`, tests/bench.rs). Its "frames" are not H.264: each names the frame it refers to and
//! carries a checksum, so the receiving end (ipd-probe --check) can tell a picture that a decoder could
//! show from one with a missing reference or damaged bytes.
use super::*;
use std::sync::atomic::{AtomicI64, AtomicU32};
use std::time::{Duration, Instant};

/// The computer's screen that mirroring pretends to show: 16:10, not the iPad's shape.
pub const SCREEN: (f64, f64) = (1440.0, 900.0);

pub struct TestDisplay;

/// Every so many frames one is a long-term reference.
const LTR_EVERY: u32 = 10;

struct State {
    stop: AtomicBool,
    key: AtomicBool,
    recovery: AtomicBool,
    /// the newest long-term reference the client showed since the last keyframe; 0: none
    acked: AtomicI64,
    last_key: AtomicU32,
    kbps: AtomicU32,
    size: Mutex<(u32, u32)>,
    mirror: AtomicBool,
}

struct TestStream {
    s: Arc<State>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Display for TestDisplay {
    fn start_stream(&self, p: &StreamParams, sink: Arc<Sink>) -> anyhow::Result<Box<dyn Stream>> {
        let s = Arc::new(State {
            stop: AtomicBool::new(false),
            key: AtomicBool::new(true),
            recovery: AtomicBool::new(false),
            acked: AtomicI64::new(0),
            last_key: AtomicU32::new(0),
            kbps: AtomicU32::new(p.bitrate_kbps),
            size: Mutex::new((p.width, p.height)),
            mirror: AtomicBool::new(false),
        });
        let (st, fps) = (s.clone(), p.fps.max(1));
        let thread = std::thread::spawn(move || produce(&st, &sink, fps));
        Ok(Box::new(TestStream { s, thread: Some(thread) }))
    }
    fn describe(&self) -> String {
        "test picture (no display is made)".into()
    }
}

fn produce(s: &State, sink: &Sink, fps: u32) {
    let step = Duration::from_micros(1_000_000 / fps as u64);
    let mut due = Instant::now();
    let mut seq = 0u32;
    while !s.stop.load(Ordering::SeqCst) {
        seq += 1;
        let keyframe = s.key.swap(false, Ordering::SeqCst);
        let mut refers_to = seq - 1;
        let mut recovery = false;
        if keyframe {
            refers_to = 0;
            s.last_key.store(seq, Ordering::SeqCst);
            s.acked.store(0, Ordering::SeqCst);
            s.recovery.store(false, Ordering::SeqCst);
            let (w, h) = *s.size.lock().unwrap();
            let size = [(w >> 8) as u8, w as u8, (h >> 8) as u8, h as u8];
            sink.push_config(Event::Config { sps: [&[0x67, 0x64, 0, 0x2a][..], &size].concat(), pps: vec![0x68, 0xee] });
        } else if s.recovery.swap(false, Ordering::SeqCst) {
            let acked = s.acked.load(Ordering::SeqCst);
            if acked > 0 {
                refers_to = acked as u32;
                recovery = true;
            }
        }
        let bytes = (s.kbps.load(Ordering::SeqCst) as usize * 125 / fps as usize).max(64) * if keyframe { 4 } else { 1 };
        let ltr = (keyframe || seq.is_multiple_of(LTR_EVERY)).then_some(seq as i64);
        sink.push_frame(Event::Frame { data: picture(seq, refers_to, keyframe, bytes), capture_us: now_us(), keyframe, ltr, recovery });
        due += step;
        match due.checked_duration_since(Instant::now()) {
            Some(d) => std::thread::sleep(d),
            None => due = Instant::now(), // the machine stopped for a while: no burst to catch up
        }
    }
}

/// One NAL unit with its AVCC length: type · "IPDT" · seq u32 · the frame it refers to u32 (0: none) ·
/// checksum u32 of the filler · filler. Read by ipd-probe --check.
fn picture(seq: u32, refers_to: u32, keyframe: bool, bytes: usize) -> Vec<u8> {
    let mut x = seq.wrapping_mul(0x9e37_79b9) | 1;
    let filler: Vec<u8> = std::iter::repeat_with(|| {
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        x as u8
    })
    .take(bytes)
    .collect();
    let sum = filler.iter().fold(0x811c_9dc5u32, |h, b| (h ^ *b as u32).wrapping_mul(0x0100_0193));
    let mut nal = vec![if keyframe { 0x65 } else { 0x41 }];
    nal.extend_from_slice(b"IPDT");
    for v in [seq, refers_to, sum] {
        nal.extend_from_slice(&v.to_be_bytes());
    }
    nal.extend_from_slice(&filler);
    let mut out = (nal.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(&nal);
    out
}

impl Stream for TestStream {
    fn request_keyframe(&self) {
        self.s.key.store(true, Ordering::SeqCst);
    }
    fn request_recovery(&self) -> bool {
        if self.s.acked.load(Ordering::SeqCst) == 0 {
            self.request_keyframe();
            return false;
        }
        self.s.recovery.store(true, Ordering::SeqCst);
        true
    }
    fn ack_ltr(&self, token: i64) {
        if token >= self.s.last_key.load(Ordering::SeqCst) as i64 {
            self.s.acked.fetch_max(token, Ordering::SeqCst);
        }
    }
    fn set_bitrate(&self, kbps: u32) {
        self.s.kbps.store(kbps, Ordering::SeqCst);
    }
    fn resize(&self, width: u32, height: u32) -> bool {
        *self.s.size.lock().unwrap() = (width, height);
        self.request_keyframe();
        true
    }
    fn pointer(&self, action: PointerAction, button: MouseButton, x: f64, y: f64) {
        if action != PointerAction::Move {
            eprintln!("test input: {action:?} {button:?} at {x:.2}, {y:.2}");
        }
    }
    fn scroll(&self, dx: f64, dy: f64) {
        eprintln!("test input: scroll {dx:.3}, {dy:.3}");
    }
    fn can_mirror(&self) -> bool {
        true
    }
    fn set_mirror(&self, on: bool) -> bool {
        self.s.mirror.store(on, Ordering::SeqCst);
        self.request_keyframe();
        on
    }
    fn mirror_shape(&self) -> Option<(f64, f64)> {
        self.s.mirror.load(Ordering::SeqCst).then_some(SCREEN)
    }
    fn key_text(&self, text: &str) {
        eprintln!("test input: text {text}");
    }
}

impl crate::keys::Keys for TestStream {
    fn key_code(&self, hid: u16) -> Option<u32> {
        Some(hid as u32)
    }
    fn modifier_code(&self, bit: u8) -> u32 {
        0xe0 + bit.trailing_zeros()
    }
    fn key_event(&self, code: u32, down: bool, held: u8) {
        eprintln!("test input: key {code:#x} {} held {held:#x}", if down { "down" } else { "up" });
    }
}

impl Drop for TestStream {
    fn drop(&mut self) {
        self.s.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
