//! Windows: a second display (windows_display.rs) or the computer's own screen on the iPad, and input from it.
//! The sound is in windows_audio.rs.
use super::windows_capture::{output, Converter, Got, Gpu, Output, Screen};
use super::windows_display as second;
use super::windows_encoder::Encoder;
use super::windows_input::{self as input, Input};
use super::*;
use crate::pace;
use anyhow::{anyhow, Context, Result};
use std::sync::atomic::AtomicU32;
use std::sync::{mpsc, Once};
use std::time::{Duration, Instant};
use ::windows::Win32::System::Console::SetConsoleCtrlHandler;
use ::windows::Win32::Media::MediaFoundation::{MFStartup, MFSTARTUP_FULL, MF_VERSION};
use ::windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use ::windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

pub use super::windows_display::{install as install_display_driver, remove as remove_display_driver};
pub use super::unsupported::{advertise, is_app_bundle, now_us, run_app, run_main_loop, start_app_mode};
pub use super::windows_audio::start_audio;

/// Once, before anything asks for a screen's size: real pixels, not scaled ones.
fn init() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        if let Err(e) = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) } {
            eprintln!("real pixel sizes refused: {e}");
        }
    });
}

pub fn mirror_shape() -> Option<(f64, f64)> {
    init();
    output(None).ok().map(|o| (o.size.0 as f64, o.size.1 as f64))
}

/// Whether there can be a second display: without the driver the iPad shows the computer's own screen.
pub fn has_second_display() -> bool {
    second::find().is_some()
}

/// At the start: what a killed host left behind goes, a display on the desktop and a muted output; ours go when the
/// console closes. Then the icon beside the clock.
pub fn start_menu() {
    init();
    second::tidy();
    super::windows_audio::unmute_left();
    unsafe extern "system" fn closing(_: u32) -> ::windows::core::BOOL {
        before_exit();
        false.into() // the rest as usual
    }
    if let Err(e) = unsafe { SetConsoleCtrlHandler(Some(closing), true) } {
        eprintln!("closing the window will not be noticed: {e}");
    }
    super::windows_tray::start();
}

pub fn before_exit() {
    super::windows_tray::remove();
    super::windows_audio::unmute_ours();
    second::detach();
}

pub fn create_display(o: &DisplayOptions) -> Result<Box<dyn Display>> {
    init();
    let d = Desk { want: o.clone(), shown: Mutex::new(None) };
    let what = if crate::session::DISPLAY_SWITCH.get() {
        "not needed, mirroring".to_string()
    } else {
        // without it the computer's own screen is better than nothing
        d.second().unwrap_or_else(|e| format!("none, mirroring instead: {e:#}"))
    };
    Ok(Box::new(WinDisplay { desk: Arc::new(d), what }))
}

struct WinDisplay {
    desk: Arc<Desk>,
    what: String,
}

/// What the iPad shows: the second display while it is on the desktop, else the computer's main screen.
struct Desk {
    want: DisplayOptions,
    /// the second display's name
    shown: Mutex<Option<String>>,
}

impl Desk {
    fn shown(&self) -> Option<String> {
        self.shown.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn show(&self, name: Option<String>) {
        *self.shown.lock().unwrap_or_else(|e| e.into_inner()) = name;
    }

    /// Puts the second display on the desktop; returns what it is like.
    fn second(&self) -> Result<String> {
        let k = if self.want.hidpi { 2 } else { 1 };
        let (name, what) = second::attach((self.want.width * k, self.want.height * k), self.want.hidpi)?;
        // the graphics card has it a little later
        let end = Instant::now() + Duration::from_secs(3);
        while let Err(e) = output(Some(&name)) {
            if Instant::now() > end {
                second::detach();
                return Err(e);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        self.show(Some(name));
        Ok(what)
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        if self.shown().is_some() {
            second::detach(); // windows on it return to the other screens
        }
    }
}

struct State {
    stop: AtomicBool,
    key: AtomicBool,
    /// the client lost a frame
    recover: AtomicBool,
    /// a small frame would mend that (the encoder's word after each frame)
    can_recover: AtomicBool,
    /// tokens of kept frames the client showed, for the encoder
    shown: Mutex<Vec<i64>>,
    kbps: AtomicU32,
    size: Mutex<(u32, u32)>,
    /// the screen shown, on the desktop; empty before the first
    screen: Mutex<ScreenRect>,
    desk: Arc<Desk>,
}

impl State {
    fn screen(&self) -> ScreenRect {
        *self.screen.lock().unwrap_or_else(|e| e.into_inner())
    }
}

struct WinStream {
    s: Arc<State>,
    input: Input,
    /// the iPad's screen in pixels (set_view)
    view: Mutex<(u32, u32)>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Display for WinDisplay {
    fn start_stream(&self, p: &StreamParams, sink: Arc<Sink>) -> Result<Box<dyn Stream>> {
        let s = Arc::new(State {
            stop: AtomicBool::new(false),
            key: AtomicBool::new(true),
            recover: AtomicBool::new(false),
            can_recover: AtomicBool::new(false),
            shown: Mutex::new(Vec::new()),
            kbps: AtomicU32::new(p.bitrate_kbps),
            size: Mutex::new((p.width, p.height)),
            screen: Mutex::new((0.0, 0.0, 0.0, 0.0)),
            desk: self.desk.clone(),
        });
        let (tx, rx) = mpsc::channel();
        let (st, fps) = (s.clone(), p.fps.clamp(1, 60));
        let thread = std::thread::Builder::new().name("capture".into()).spawn(move || capture(&st, &sink, fps, tx))?;
        let stream = WinStream { s, input: Input::default(), view: Mutex::new((p.width, p.height)), thread: Some(thread) }; // stops the thread if the start failed
        rx.recv_timeout(Duration::from_secs(10)).map_err(|_| anyhow!("the capture did not start within 10 s"))??;
        Ok(Box::new(stream))
    }
    fn describe(&self) -> String {
        self.what.clone()
    }
}

/// Everything that belongs to one screen on one graphics card.
struct Pipe {
    /// what the desk showed as this was opened
    shown: Option<String>,
    gpu: Gpu,
    output: Output,
    screen: Screen,
    size: (u32, u32),
    fps: u32,
    kbps: u32,
    converter: Converter,
    encoder: Encoder,
}

impl Pipe {
    fn open(s: &State, sink: &Arc<Sink>, fps: u32) -> Result<Pipe> {
        let shown = s.desk.shown();
        let output = output(shown.as_deref())?;
        let gpu = Gpu::on(&output)?;
        let screen = Screen::open(&gpu, &output)?;
        let size = *s.size.lock().unwrap();
        let kbps = s.kbps.load(Ordering::SeqCst);
        let converter = Converter::new(&gpu, &screen, size, fps)?;
        let encoder = Encoder::new(&gpu, output.luid, size, fps, kbps, sink.clone())?;
        let (at, (w, h)) = (output.at, screen.size);
        *s.screen.lock().unwrap_or_else(|e| e.into_inner()) = (at.0 as f64, at.1 as f64, w as f64, h as f64);
        eprintln!("capture: {} {}x{} on {}, encoder: {} {}x{}", output.name, screen.size.0, screen.size.1, output.card, encoder.name, size.0, size.1);
        Ok(Pipe { shown, gpu, output, screen, size, fps, kbps, converter, encoder })
    }

    /// The stream's new size, on the same screen.
    fn resize(&mut self, size: (u32, u32), sink: &Arc<Sink>) -> Result<()> {
        self.converter = Converter::new(&self.gpu, &self.screen, size, self.fps)?;
        self.encoder = Encoder::new(&self.gpu, self.output.luid, size, self.fps, self.kbps, sink.clone())?;
        self.size = size;
        eprintln!("encoder: {} {}x{}", self.encoder.name, size.0, size.1);
        Ok(())
    }
}

fn capture(s: &State, sink: &Arc<Sink>, fps: u32, started: mpsc::Sender<Result<()>>) {
    let ready = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().and_then(|_| MFStartup(MF_VERSION, MFSTARTUP_FULL)) };
    if let Err(e) = ready {
        let _ = started.send(Err(e).context("Media Foundation (Windows N needs the Media Feature Pack)"));
        return;
    }
    let mut started = Some(started);
    let mut last = String::new();
    let mut gone = 0;
    while !s.stop.load(Ordering::SeqCst) {
        let r = Pipe::open(s, sink, fps).and_then(|mut p| {
            if let Some(tx) = started.take() {
                let _ = tx.send(Ok(()));
            }
            last.clear();
            s.key.store(true, Ordering::SeqCst); // a new encoder: the client needs a whole picture
            run(s, sink, &mut p)
        });
        if let Err(e) = r {
            if let Some(tx) = started.take() {
                let _ = tx.send(Err(e));
                return;
            }
            // the second display itself went (its driver was removed or restarted): the next session makes another
            gone = if s.desk.shown().is_some_and(|n| output(Some(&n)).is_err()) { gone + 1 } else { 0 };
            if gone > 20 {
                eprintln!("the second display is gone: {e:#}");
                return;
            }
            // the lock screen and the administrator prompt cannot be captured: until they are gone
            let e = format!("{e:#}");
            if e != last {
                eprintln!("capture interrupted: {e}");
                last = e;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

/// Until the stream stops (Ok), or the screen has to be opened again.
fn run(s: &State, sink: &Arc<Sink>, p: &mut Pipe) -> Result<()> {
    let period = 1_000_000 / p.fps as u64;
    let (mut next, mut sent_at, mut refreshes) = (0u64, 0u64, 0u32);
    let mut changed_at = None; // a change that has not gone out yet
    while !s.stop.load(Ordering::SeqCst) {
        if s.desk.shown() != p.shown {
            return Ok(()); // the other screen from here on
        }
        let size = *s.size.lock().unwrap();
        if size != p.size {
            p.resize(size, sink)?;
            s.key.store(true, Ordering::SeqCst);
        }
        let kbps = s.kbps.load(Ordering::SeqCst);
        if kbps != p.kbps {
            p.encoder.set_bitrate(kbps);
            p.kbps = kbps;
        }
        // a change waiting for its turn: look again soon
        match p.screen.next(if changed_at.is_some() { 1 } else { 10 })? {
            Got::Lost => return Ok(()),
            Got::Change => {
                changed_at = Some(now_us());
                refreshes = 0;
            }
            Got::Nothing => {}
        }
        if !p.screen.has_picture() {
            continue;
        }
        for token in std::mem::take(&mut *s.shown.lock().unwrap_or_else(|e| e.into_inner())) {
            p.encoder.shown(token);
        }
        if p.encoder.key_due() {
            s.key.store(true, Ordering::SeqCst);
        }
        let now = now_us();
        let key = s.key.load(Ordering::SeqCst) || s.recover.load(Ordering::SeqCst); // either goes at once
        let turn = next; // kept if the encoder turns out to be busy
        let refresh = changed_at.is_none() && now - sent_at >= 120_000 && pace::refresh_more(refreshes, p.encoder.last_bytes());
        if !key && !refresh && !(changed_at.is_some() && pace::accept(&mut next, now, period)) {
            continue;
        }
        if !p.encoder.ready(Duration::from_millis(100))? {
            changed_at.get_or_insert(now); // busy: the newest picture goes as soon as it can
            next = turn;
            continue;
        }
        let (key, recover) = (s.key.swap(false, Ordering::SeqCst), s.recover.swap(false, Ordering::SeqCst));
        p.screen.compose()?;
        let picture = p.converter.convert()?;
        p.encoder.encode(&picture, changed_at.take().unwrap_or(now), key, recover)?;
        s.can_recover.store(p.encoder.can_recover(), Ordering::SeqCst);
        refreshes += refresh as u32;
        sent_at = now;
    }
    Ok(())
}

impl Drop for WinStream {
    fn drop(&mut self) {
        self.s.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Stream for WinStream {
    fn alive(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }
    fn request_keyframe(&self) {
        self.s.key.store(true, Ordering::SeqCst);
    }
    fn request_recovery(&self) -> bool {
        self.s.recover.store(true, Ordering::SeqCst); // a keyframe where there is nothing to refer to (ltr.rs)
        self.s.can_recover.load(Ordering::SeqCst)
    }
    fn ack_ltr(&self, token: i64) {
        self.s.shown.lock().unwrap_or_else(|e| e.into_inner()).push(token);
    }
    fn set_bitrate(&self, kbps: u32) {
        self.s.kbps.store(kbps, Ordering::SeqCst);
    }
    fn resize(&self, width: u32, height: u32) -> bool {
        *self.s.size.lock().unwrap() = (width, height);
        true
    }
    fn can_mirror(&self) -> bool {
        true
    }
    fn set_mirror(&self, on: bool) -> bool {
        let desk = &self.s.desk;
        match (on, desk.shown().is_some()) {
            (true, true) => {
                desk.show(None); // the capture moves first
                second::detach();
                true
            }
            (false, false) => match desk.second() {
                Ok(what) => {
                    eprintln!("virtual display again: {what}");
                    false
                }
                Err(e) => {
                    eprintln!("second display: {e:#}");
                    true
                }
            },
            _ => on,
        }
    }
    fn mirror_shape(&self) -> Option<(f64, f64)> {
        if self.s.desk.shown().is_some() {
            return None;
        }
        mirror_shape()
    }
    fn set_view(&self, width: u32, height: u32) {
        *self.view.lock().unwrap_or_else(|e| e.into_inner()) = (width, height);
    }
    fn pointer(&self, action: PointerAction, button: MouseButton, x: f64, y: f64) {
        let view = *self.view.lock().unwrap_or_else(|e| e.into_inner());
        self.input.pointer(action, button, x, y, view, self.s.screen());
    }
    fn relative_pointer(&self) -> bool {
        true
    }
    fn pointer_rel(&self, action: PointerAction, button: MouseButton, dx: f64, dy: f64) {
        self.input.pointer_rel(action, button, dx, dy, self.s.screen());
    }
    fn scroll(&self, dx: f64, dy: f64) {
        self.scroll_phase(dx, dy, ScrollPhase::None);
    }
    fn scroll_phase(&self, dx: f64, dy: f64, phase: ScrollPhase) {
        self.input.scroll(dx, dy, phase, self.s.screen());
    }
    fn key_text(&self, text: &str) {
        self.input.text(text);
    }
}

impl crate::keys::Keys for WinStream {
    fn key_code(&self, hid: u16) -> Option<u32> {
        input::scan_code(hid)
    }
    fn modifier_code(&self, bit: u8) -> u32 {
        input::modifier_scan_code(bit)
    }
    fn key_event(&self, code: u32, down: bool, _held: u8) {
        self.input.key(code, down);
    }
    fn shortcut(&self, hid: u16, mods: u8) -> (Option<u16>, u8) {
        input::shortcut(hid, mods)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The real second display, without an iPad (on the Windows machine, with the driver installed, no host running):
    ///   cargo test the_second_display_comes_and_goes -- --ignored --nocapture
    #[test]
    #[ignore = "changes the real desktop for a few seconds"]
    fn the_second_display_comes_and_goes() {
        crate::session::DISPLAY_SWITCH.set(false);
        start_menu();
        let attached = || second::find().is_some_and(|n| output(Some(&n)).is_ok());
        assert!(has_second_display(), "the driver is not installed");
        assert!(!attached(), "off the desktop between sessions");
        let display = create_display(&DisplayOptions { width: 1024, height: 768, hidpi: true, refresh: 60 }).unwrap();
        println!("display: {}", display.describe());
        let name = second::find().unwrap();
        assert_eq!(output(Some(&name)).unwrap().size, (2048, 1536));
        let sink = Arc::new(Sink::new());
        let stream = display.start_stream(&StreamParams { width: 1664, height: 1248, fps: 60, bitrate_kbps: 20_000 }, sink.clone()).unwrap();
        let (tx, rx) = mpsc::sync_channel(64);
        sink.attach(tx);
        let keyframe = |what: &str| {
            while rx.try_recv().is_ok() {}
            stream.request_keyframe();
            let end = Instant::now() + Duration::from_secs(5);
            while let Ok(e) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                if let Event::Frame { keyframe: true, data, .. } = e {
                    println!("{what}: a keyframe of {} KB", data.len() / 1000);
                    return;
                }
            }
            panic!("{what}: no keyframe");
        };
        keyframe("second display");
        assert_eq!(stream.mirror_shape(), None);
        assert!(stream.set_mirror(true) && !attached());
        keyframe("mirroring");
        assert!(stream.mirror_shape().is_some());
        assert!(!stream.set_mirror(false) && attached(), "back to the second display");
        keyframe("second display again");
        drop(stream);
        assert!(attached(), "it stays for the next stream");
        drop(display);
        assert!(!attached(), "gone with the session");
    }

    /// The real screen and encoder, without an iPad (on the Windows machine):
    ///   cargo test the_screen_goes_through_the_encoder -- --ignored --nocapture
    /// Leaves the stream in the temporary folder as showmyscreen-test.h264 (VLC plays it).
    #[test]
    #[ignore = "needs a real screen and graphics card"]
    fn the_screen_goes_through_the_encoder() {
        crate::session::DISPLAY_SWITCH.set(true); // the computer's own screen
        let shown = mirror_shape().expect("a screen");
        let display = create_display(&DisplayOptions { width: 1024, height: 768, hidpi: false, refresh: 60 }).unwrap();
        println!("display: {}", display.describe());
        let sink = Arc::new(Sink::new());
        let stream = display.start_stream(&StreamParams { width: 1664, height: 1248, fps: 60, bitrate_kbps: 20_000 }, sink.clone()).unwrap();
        assert_eq!(stream.mirror_shape(), Some(shown));
        // as a session does: attached to a stream that already runs
        std::thread::sleep(Duration::from_millis(500));
        let (tx, rx) = mpsc::sync_channel(64);
        sink.attach(tx);
        let mut file = Vec::new();
        for size in [(1664, 1248), (1280, 960)] {
            assert!(stream.resize(size.0, size.1));
            stream.request_keyframe();
            let (mut configs, mut keys, mut frames, mut bytes, mut slowest) = (0, 0, 0, 0, 0);
            let end = Instant::now() + Duration::from_secs(3);
            while let Ok(e) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                let mut unit = |u: &[u8]| {
                    file.extend_from_slice(&[0, 0, 0, 1]);
                    file.extend_from_slice(u);
                };
                match e {
                    Event::Config { sps, pps } => {
                        configs += 1;
                        unit(&sps);
                        unit(&pps);
                    }
                    Event::Frame { data, capture_us, keyframe, .. } => {
                        assert!(!keyframe || configs > 0, "a keyframe without SPS and PPS");
                        frames += 1;
                        keys += keyframe as u32;
                        bytes += data.len();
                        slowest = slowest.max(now_us().saturating_sub(capture_us));
                        let mut rest = &data[..];
                        while let Some((len, tail)) = rest.split_first_chunk::<4>() {
                            let (u, next) = tail.split_at(u32::from_be_bytes(*len) as usize);
                            unit(u);
                            rest = next;
                        }
                    }
                }
            }
            println!("{}x{}: {frames} frames, {keys} keyframes, {} KB, slowest {} ms from capture to frame", size.0, size.1, bytes / 1000, slowest / 1000);
            assert!(keys > 0, "no keyframe at {}x{}", size.0, size.1);
        }
        let path = std::env::temp_dir().join("showmyscreen-test.h264");
        std::fs::write(&path, &file).unwrap();
        println!("written: {}", path.display());
    }
}
