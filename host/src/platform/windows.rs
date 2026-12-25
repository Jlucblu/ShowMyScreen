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
use std::sync::{mpsc, Once, OnceLock};
use std::time::{Duration, Instant};
use ::windows::Win32::System::Console::SetConsoleCtrlHandler;
use ::windows::Win32::Media::MediaFoundation::{MFStartup, MFSTARTUP_FULL, MF_VERSION};
use ::windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use ::windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use ::windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

pub use super::windows_display::{install as install_display_driver, remove as remove_display_driver};
pub use super::unsupported::{advertise, is_app_bundle, run_app, run_main_loop, start_app_mode};
pub use super::windows_audio::start_audio;

/// The performance counter in microseconds: the clock Windows stamps the screen's pictures with.
pub fn now_us() -> u64 {
    let mut t = 0;
    let _ = unsafe { QueryPerformanceCounter(&mut t) }; // cannot fail since Windows XP
    counter_us(t)
}

/// A moment of the performance counter as `now_us` tells it.
pub fn counter_us(t: i64) -> u64 {
    static PER_SECOND: OnceLock<i64> = OnceLock::new();
    let f = *PER_SECOND.get_or_init(|| {
        let mut f = 0;
        let _ = unsafe { QueryPerformanceFrequency(&mut f) };
        f.max(1)
    });
    (t.max(0) as u128 * 1_000_000 / f as u128) as u64
}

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
    shape_of(mirror_target().as_deref())
}

fn shape_of(screen: Option<&str>) -> Option<(f64, f64)> {
    output(screen).or_else(|_| output(None)).ok().map(|o| (o.size.0 as f64, o.size.1 as f64))
}

/// The screen mirroring should show now: the chosen one while it is connected, otherwise the main one.
pub fn mirror_target() -> Option<String> {
    let own = second::own_screens();
    let list: Vec<_> = own.iter().zip(1..).map(|(s, id)| MirrorScreen { id, key: s.key.clone(), main: s.main }).collect();
    let id = pick_screen(&list, &crate::session::DISPLAY_SWITCH.screen());
    own.into_iter().nth((id as usize).checked_sub(1)?).map(|s| s.device)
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
    let d = Desk { want: o.clone(), shown: Mutex::new(None), mirrored: Mutex::new(mirror_target()) };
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

/// What the iPad shows: the second display while it is on the desktop, else a screen of the computer.
struct Desk {
    want: DisplayOptions,
    /// the second display's name
    shown: Mutex<Option<String>>,
    /// the computer's screen shown without it; None: the main one
    mirrored: Mutex<Option<String>>,
}

impl Desk {
    fn mirrored(&self) -> Option<String> {
        self.mirrored.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The screen the capture should be on.
    fn source(&self) -> Option<String> {
        self.shown().or_else(|| self.mirrored())
    }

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
        let shown = s.desk.source();
        let output = match output(shown.as_deref()) {
            // the mirrored screen went: the main one until the session chooses again (mirror_moved)
            Err(_) if s.desk.shown().is_none() => output(None)?,
            o => o?,
        };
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

/// What went out of the screen's pictures, for the log: the frame rate alone does not show pictures sent late or not at all.
#[derive(Default)]
struct Seen {
    since: u64,
    pictures: u32,
    ages: Vec<u64>,
    /// frames in which only the pointer moved, and refreshes
    alone: u32,
    /// how often and how long pictures waited because the link had stopped, and since when one waits
    held: (u32, u64),
    holding: Option<u64>,
}

impl Seen {
    fn sent(&mut self, now: u64, picture: Option<u64>) {
        if let Some(t) = self.holding.take() {
            self.held = (self.held.0 + 1, self.held.1 + now - t);
        }
        match picture {
            Some(at) => self.ages.push(now.saturating_sub(at)),
            None => self.alone += 1,
        }
        if self.since == 0 {
            self.since = now;
        }
        if now - self.since < 10_000_000 {
            return;
        }
        self.ages.sort_unstable();
        let at = |p: usize| self.ages.get(self.ages.len() * p / 100).map_or(0.0, |&u| u as f64 / 1000.0);
        eprintln!(
            "capture: {} s: the screen showed {} pictures, sent {}, {:.1} ms old (p95 {:.1}, p99 {:.1}); {} frames without a new one; held back for the network {} times, {} ms",
            (now - self.since) / 1_000_000, self.pictures, self.ages.len(), at(50), at(95), at(99), self.alone, self.held.0, self.held.1 / 1000
        );
        *self = Seen { since: now, ..Seen::default() };
    }
}

/// Until the stream stops (Ok), or the screen has to be opened again.
fn run(s: &State, sink: &Arc<Sink>, p: &mut Pipe) -> Result<()> {
    let period = 1_000_000 / p.fps as u64;
    let (mut beat, mut sent_at, mut refreshes) = (pace::Beat::new(period), 0u64, 0u32);
    let mut picture = false; // among what changed
    let mut seen = Seen::default();
    let mut changed_at = None; // a change that has not gone out yet
    while !s.stop.load(Ordering::SeqCst) {
        if s.desk.source() != p.shown {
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
        // a change waiting for its turn: sleep until then and take the newest picture (a wait in the capture itself
        // is as coarse as Windows' timer, up to 15 ms)
        if changed_at.is_some() {
            // the pointer alone looks out for a picture meanwhile: they go together
            let most = if picture { period } else { 500 };
            std::thread::sleep(Duration::from_micros(beat.due(picture).saturating_sub(now_us()).min(most)));
        }
        // Waiting for the screen holds the Direct3D device's lock, which the encoder needs to finish a frame: it came
        // out only when this thread slept or waited for something else, often with the next picture. So no wait in
        // there while a frame is being made
        let working = p.encoder.working();
        let got = p.screen.next(if changed_at.is_some() || working { 0 } else { 10 })?;
        if working && got == Got::Nothing && changed_at.is_none() {
            std::thread::sleep(Duration::from_micros(500));
        }
        match got {
            Got::Lost => return Ok(()),
            Got::Change => {
                if let Some((at, count)) = p.screen.new_picture() {
                    beat.picture(at, count);
                    seen.pictures += count;
                    (picture, changed_at) = (true, Some(at)); // the picture's time: the pointer's would hide its age
                } else if !picture {
                    changed_at = Some(p.screen.changed_us());
                }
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
        let refresh = changed_at.is_none() && now - sent_at >= 120_000 && pace::refresh_more(refreshes, p.encoder.last_bytes());
        if !key && !refresh && !(changed_at.is_some() && now >= beat.due(picture)) {
            continue;
        }
        if !key && !sink.room(now) {
            // the link has stopped: a frame sent now would only be shown late, the newest one goes after the stop
            seen.holding.get_or_insert(now);
            std::thread::sleep(Duration::from_millis(1));
            continue;
        }
        if !p.encoder.ready(Duration::from_millis(100))? {
            changed_at.get_or_insert(now); // busy: the newest picture goes as soon as it can
            continue;
        }
        let (key, recover) = (s.key.swap(false, Ordering::SeqCst), s.recover.swap(false, Ordering::SeqCst));
        #[cfg(test)]
        let began = now_us();
        p.screen.compose()?;
        #[cfg(test)]
        let composed = now_us();
        #[cfg(test)]
        if tests::TAGS.load(Ordering::SeqCst) {
            if let Some(n) = p.screen.read_tag(200, 200) {
                tests::SENT.lock().unwrap().push((now, n));
            }
        }
        let nv12 = p.converter.convert()?;
        #[cfg(test)]
        let converted = now_us();
        let captured = changed_at.take();
        p.encoder.encode(&nv12, captured.unwrap_or(now), key, recover)?;
        #[cfg(test)]
        if let Some(c) = captured {
            tests::STAGES.lock().unwrap().push([began.saturating_sub(c), composed - began, converted - composed, now_us() - converted]);
        }
        s.can_recover.store(p.encoder.can_recover(), Ordering::SeqCst);
        beat.went(now, picture);
        seen.sent(now, picture.then_some(captured).flatten());
        picture = false;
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
        if on {
            // before the second display goes: the capture then moves to the right one at once
            *desk.mirrored.lock().unwrap_or_else(|e| e.into_inner()) = mirror_target();
        }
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
        shape_of(self.s.desk.mirrored().as_deref())
    }
    fn mirror_moved(&self) -> bool {
        let desk = &self.s.desk;
        desk.shown().is_none() && mirror_target().is_some_and(|t| desk.mirrored() != Some(t))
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
    use ::windows::core::w;
    use ::windows::Win32::Foundation::{FILETIME, HWND, LPARAM, LRESULT, WPARAM};
    use ::windows::Win32::Graphics::Gdi::*;
    use ::windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentThread, GetProcessTimes, GetThreadTimes};
    use ::windows::Win32::UI::WindowsAndMessaging::*;

    /// Whether the frames' tags are read (Screen::read_tag), what was read as each frame went, and when each was drawn.
    pub static TAGS: AtomicBool = AtomicBool::new(false);
    pub static SENT: Mutex<Vec<(u64, u32)>> = Mutex::new(Vec::new());
    static DRAWN: Mutex<Vec<u64>> = Mutex::new(Vec::new());

    /// For each frame that went out, in µs: from the screen's change to its turn, the pointer, scaling, handing over.
    pub static STAGES: Mutex<Vec<[u64; 4]>> = Mutex::new(Vec::new());

    fn cpu_us(times: impl Fn(*mut FILETIME, *mut FILETIME, *mut FILETIME, *mut FILETIME)) -> u64 {
        let mut t = [FILETIME::default(); 4];
        let p = t.as_mut_ptr();
        unsafe { times(p, p.add(1), p.add(2), p.add(3)) };
        t[2..].iter().map(|t| ((t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64) / 10).sum()
    }

    /// A picture that moves `fps` times a second in the middle of the main screen for `d`; clicks go through it.
    /// Returns the pictures drawn and the processor time this took.
    fn moving_window(fps: u32, d: Duration, (left, top): (i32, i32)) -> (u32, u64) {
        unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            unsafe { DefWindowProcW(h, m, w, l) }
        }
        const W: i32 = 1280;
        const H: i32 = 800;
        unsafe {
            let class = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("ipd-profile"), ..Default::default() };
            RegisterClassW(&class); // the second time it is there already
            let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT | WS_EX_LAYERED;
            let h = CreateWindowExW(style, w!("ipd-profile"), w!("profile"), WS_POPUP, left + 200, top + 200, W, H, None, None, None, None).unwrap();
            SetLayeredWindowAttributes(h, Default::default(), 255, LWA_ALPHA).unwrap();
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            let dc = GetDC(Some(h));
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: W, biHeight: -H, biPlanes: 1, biBitCount: 32, ..Default::default() },
                ..Default::default()
            };
            // twice as wide as the window: it slides along
            let mut px: Vec<u32> = (0..H).flat_map(|y| (0..W * 2).map(move |x| ((x / 9 * 37 + y / 7 * 91) as u32 % 251) * 0x010301 & 0xffffff)).collect();
            let wide = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biWidth: W * 2, ..info.bmiHeader }, ..info };
            let (start, mut n) = (Instant::now(), 0u32);
            while start.elapsed() < d {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                let x = (n as i32 * 6) % W;
                if TAGS.load(Ordering::SeqCst) {
                    for i in 0..16 {
                        let v = if n >> i & 1 == 1 { 0xffffff } else { 0 };
                        for y in 0..16 {
                            let at = (y * W * 2 + x + i * 16) as usize;
                            px[at..at + 16].fill(v);
                        }
                    }
                }
                SetDIBitsToDevice(dc, 0, 0, W as u32, H as u32, x, 0, 0, H as u32, px.as_ptr().cast(), &wide, DIB_RGB_COLORS);
                let _ = GdiFlush();
                if TAGS.load(Ordering::SeqCst) {
                    DRAWN.lock().unwrap().push(now_us());
                }
                n += 1;
                std::thread::sleep((start + Duration::from_secs(1) * n / fps).saturating_duration_since(Instant::now()));
            }
            ReleaseDC(Some(h), dc);
            let _ = DestroyWindow(h);
            (n, cpu_us(|a, b, c, d| drop(GetThreadTimes(GetCurrentThread(), a, b, c, d))))
        }
    }

    /// The second display with a moving picture while the mouse moves over it, as when a window is dragged (on the Windows
    /// machine, no host running, nobody at the mouse). Prints how old the picture was as each frame went and
    /// how evenly it moved; one run in six or so is uneven, when the drawing falls on the edge of the screen's beat:
    ///   cargo test --release the_picture_keeps_up_with_the_mouse -- --ignored --nocapture
    #[test]
    #[ignore = "moves the real mouse pointer over the second display"]
    fn the_picture_keeps_up_with_the_mouse() {
        crate::session::DISPLAY_SWITCH.set(false);
        start_menu();
        TAGS.store(true, Ordering::SeqCst);
        let display = create_display(&DisplayOptions { width: 1024, height: 768, hidpi: true, refresh: 60 }).unwrap();
        let at = output(Some(&second::find().expect("the driver"))).unwrap().at;
        let sink = Arc::new(Sink::new());
        let stream = display.start_stream(&StreamParams { width: 1664, height: 1248, fps: 60, bitrate_kbps: 40_000 }, sink.clone()).unwrap();
        let (tx, rx) = mpsc::sync_channel(4096);
        sink.attach(tx);
        let mut before = ::windows::Win32::Foundation::POINT::default();
        unsafe { GetCursorPos(&mut before) }.unwrap();
        let window = std::thread::spawn(move || moving_window(60, Duration::from_secs(7), at));
        let start = Instant::now();
        while !window.is_finished() {
            let a = start.elapsed().as_secs_f64() * 3.0;
            stream.pointer(PointerAction::Move, MouseButton::Left, 0.5 + 0.3 * a.cos(), 0.5 + 0.3 * a.sin());
            std::thread::sleep(Duration::from_millis(2));
            while rx.try_recv().is_ok() {}
        }
        let _ = unsafe { SetCursorPos(before.x, before.y) };
        report();
    }

    fn report() {
        let (sent, drawn) = (std::mem::take(&mut *SENT.lock().unwrap()), std::mem::take(&mut *DRAWN.lock().unwrap()));
        // the screen is still being set up for the first seconds, and the window is gone at the end
        let (from, to) = (drawn[0] + 3_000_000, drawn[drawn.len() - 5]);
        let sent: Vec<_> = sent.into_iter().filter(|s| (from..to).contains(&s.0)).collect();
        let uneven = sent.windows(2).filter(|w| w[1].1 != w[0].1 + 1).count() as f64 * 100.0 / sent.len() as f64;
        let mut ages: Vec<u64> = sent.iter().filter_map(|(t, n)| t.checked_sub(*drawn.get(*n as usize)?)).collect();
        ages.sort_unstable();
        let at = |p: usize| ages[(ages.len() * p / 100).min(ages.len() - 1)] as f64 / 1000.0;
        println!("{} frames, drawn until sent: median {:.1} ms, p95 {:.1}, max {:.1}; uneven steps {uneven:.1} %", sent.len(), at(50), at(95), at(100));
        assert!(sent.len() > 200);
    }

    /// Where the time goes from the screen to the encoded frame (on the Windows machine, nobody at the computer):
    ///   cargo test --release where_the_time_goes -- --ignored --nocapture
    #[test]
    #[ignore = "shows a moving picture on the real screen for half a minute"]
    fn where_the_time_goes() {
        init();
        crate::session::DISPLAY_SWITCH.set(true);
        let (w, h) = crate::session::mirrored_size((1664, 1248), mirror_shape());
        let display = create_display(&DisplayOptions { width: 1024, height: 768, hidpi: false, refresh: 60 }).unwrap();
        let sink = Arc::new(Sink::new());
        let _stream = display.start_stream(&StreamParams { width: w, height: h, fps: 60, bitrate_kbps: 20_000 }, sink.clone()).unwrap();
        let (tx, rx) = mpsc::sync_channel(256);
        sink.attach(tx);
        std::thread::sleep(Duration::from_secs(2)); // the refreshes of the still screen
        let show = |what: &str, mut v: Vec<u64>| {
            v.sort_unstable();
            let at = |p: usize| v.get((v.len() * p / 100).min(v.len().saturating_sub(1))).map_or(0.0, |&u| u as f64 / 1000.0);
            println!("  {what:<34} median {:6.2}  p95 {:6.2}  p99 {:6.2}  max {:6.2} ms", at(50), at(95), at(99), at(100));
        };
        for (name, fps) in [("a still screen", 0), ("30 pictures a second", 30), ("60 pictures a second", 60), ("as fast as the screen", 165)] {
            while rx.try_recv().is_ok() {}
            STAGES.lock().unwrap().clear();
            let secs = if fps == 0 { 4 } else { 8 };
            let before = unsafe { cpu_us(|a, b, c, d| drop(GetProcessTimes(GetCurrentProcess(), a, b, c, d))) };
            let start = Instant::now();
            let load = std::thread::spawn(move || {
                if fps == 0 {
                    std::thread::sleep(Duration::from_secs(secs));
                    return (0, 0);
                }
                moving_window(fps, Duration::from_secs(secs), (0, 0))
            });
            let (mut whole, mut gaps, mut last, mut bytes) = (Vec::new(), Vec::new(), None, 0);
            while !load.is_finished() {
                if let Ok(Event::Frame { data, capture_us, .. }) = rx.recv_timeout(Duration::from_millis(20)) {
                    let now = now_us();
                    whole.push(now.saturating_sub(capture_us));
                    if let Some(l) = last.replace(now) {
                        gaps.push(now - l);
                    }
                    bytes += data.len();
                }
            }
            let secs = start.elapsed().as_secs_f64();
            let (drawn, own) = load.join().unwrap();
            let cpu = unsafe { cpu_us(|a, b, c, d| drop(GetProcessTimes(GetCurrentProcess(), a, b, c, d))) } - before - own;
            println!("{name}: {:.1} drawn, {:.1} sent a second, {:.1} Mbit/s, processor {:.1} % of one core", drawn as f64 / secs, whole.len() as f64 / secs, bytes as f64 * 8e-6 / secs, cpu as f64 / secs / 10_000.0);
            show("from the screen to the frame", whole);
            show("between frames", gaps);
            let stages = std::mem::take(&mut *STAGES.lock().unwrap());
            for (i, what) in ["waiting for its turn", "the pointer", "scaling (handing over)", "to the encoder (handing over)"].iter().enumerate() {
                show(what, stages.iter().map(|s| s[i]).collect());
            }
        }
    }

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
