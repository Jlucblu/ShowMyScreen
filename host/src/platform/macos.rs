use super::{AudioCapture, AudioPacket, Display, DisplayOptions, Event, MouseButton, PointerAction, Sink, Stream, StreamParams};
use anyhow::{bail, Result};
use std::ffi::{c_char, c_void, CStr};
use std::sync::mpsc::SyncSender;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

type ConfigCb = extern "C" fn(*mut c_void, *const u8, usize, *const u8, usize);
type FrameCb = extern "C" fn(*mut c_void, *const u8, usize, u64, i32, i64, i32);
type AudioCb = extern "C" fn(*mut c_void, *const f32, usize, u32, u32);

#[repr(C)]
struct FoundC {
    name: [c_char; 128],
    addr: [c_char; 64],
    port: u16,
    txt: [c_char; 512],
}

/// Where the trackpad last put the cursor, unrounded (the system rounds its position to whole points).
static REL_AT: std::sync::Mutex<Option<(f64, f64)>> = std::sync::Mutex::new(None);

extern "C" {
    fn ipd_mac_find_services(ty: *const c_char, out: *mut FoundC, max: i32, wait_ms: i32) -> i32;
    fn ipd_mac_watch_power();
    fn ipd_mac_screens_asleep() -> i32;
    fn ipd_mac_wake_screens();
    fn ipd_mac_lid_closed() -> i32;
    fn ipd_mac_now_us() -> u64;
    fn ipd_mac_run_main_loop();
    fn ipd_mac_display_create(w: u32, h: u32, hidpi: i32, refresh: u32, info: *mut c_char, info_len: usize) -> u32;
    fn ipd_mac_display_destroy();
    fn ipd_mac_display_recreate(info: *mut c_char, info_len: usize) -> u32;
    fn ipd_mac_display_params(w: u32, h: u32, hidpi: i32, refresh: u32);
    fn ipd_mac_mirror_screens(out: *mut ScreenC, max: i32) -> i32;
    fn ipd_mac_display_size(display: u32, w: *mut f64, h: *mut f64);
    fn ipd_mac_stream_retarget(h: *mut c_void, display: u32);
    fn ipd_mac_bonjour_register(name: *const c_char, ty: *const c_char, port: u16, txt: *const u8, txt_len: u16) -> i32;
    fn ipd_mac_stream_start(
        display: u32, w: u32, h: u32, fps: u32, kbps: u32,
        cfg_cb: ConfigCb, frame_cb: FrameCb, ctx: *mut c_void,
        err: *mut c_char, err_len: usize,
    ) -> *mut c_void;
    fn ipd_mac_stream_request_keyframe(h: *mut c_void);
    fn ipd_mac_stream_request_recovery(h: *mut c_void) -> i32;
    fn ipd_mac_stream_ack_ltr(h: *mut c_void, token: i64);
    fn ipd_mac_stream_set_bitrate(h: *mut c_void, kbps: u32);
    fn ipd_mac_stream_resize(h: *mut c_void, w: u32, h_: u32) -> i32;
    fn ipd_mac_stream_stop(h: *mut c_void);
    fn ipd_mac_stream_alive(h: *mut c_void) -> i32;
    fn ipd_mac_pointer(display: u32, action: i32, button: i32, x: f64, y: f64);
    fn ipd_mac_scroll(display: u32, dx: f64, dy: f64);
    fn ipd_mac_pointer_at(display: u32, action: i32, button: i32, x: f64, y: f64);
    fn ipd_mac_cursor(x: *mut f64, y: *mut f64);
    fn ipd_mac_screens(first: u32, out: *mut f64, max: i32) -> i32;
    fn ipd_mac_scroll_phase(display: u32, dx: f64, dy: f64, phase: i32);
    fn ipd_mac_release_buttons();
    fn ipd_mac_key_event(keycode: u16, down: i32, held: i32);
    fn ipd_mac_reset_modifiers();
    fn ipd_mac_key_text(utf16: *const u16, len: usize);
    fn ipd_mac_audio_start(muted: i32, cb: AudioCb, ctx: *mut c_void, err: *mut c_char, err_len: usize) -> *mut c_void;
    fn ipd_mac_audio_set_muted(h: *mut c_void, muted: i32);
    fn ipd_mac_audio_stop(h: *mut c_void);
    fn ipd_mac_run_app();
    fn ipd_mac_redirect_log(path: *const c_char, shown: *const c_char) -> i32;
    fn ipd_mac_request_permissions();
    fn ipd_mac_capture_allowed() -> i32;
    fn ipd_mac_set_status(state: i32, device: *const c_char, link: *const c_char);
    fn ipd_mac_ask_pairing(peer: *const c_char, code: *const c_char, over: *const bool) -> i32;
    fn ipd_mac_show_code(window: u32, peer: *const c_char, code: *const c_char);
    fn ipd_mac_hide_code(window: u32);
    fn ipd_mac_fetch(url: *const c_char, agent: *const c_char, out: *mut c_char, out_len: usize) -> i32;
}

fn c(s: &str) -> std::ffi::CString {
    std::ffi::CString::new(s.replace('\0', "")).unwrap_or_default()
}

/// True when the binary runs from inside an .app bundle (the menu-bar app) rather than a terminal.
pub fn is_app_bundle() -> bool {
    std::env::current_exe().map(|p| p.to_string_lossy().contains(".app/Contents/MacOS/")).unwrap_or(false)
}

/// App mode: the log goes to ~/Library/Logs/ShowMyScreen/host-YYYY-MM-DD.log (one a day, host.log points at
/// today's, a month kept) and macOS is asked for the
/// permissions up front. Call on the main thread before run_app.
/// Screen Recording is granted to this process (macOS reads it at launch: a grant needs a restart).
pub fn capture_allowed() -> bool {
    unsafe { ipd_mac_capture_allowed() != 0 }
}

pub fn start_app_mode() -> Result<()> {
    let home = std::env::var("HOME").unwrap_or_default();
    // (the name before 0.3.3, kept for the logs there are)
    let dir = format!("{home}/Library/Logs/ShowMyScreen");
    // the project was called ipad-display: its log folder moves along once, with the logs in it
    let old = format!("{home}/Library/Logs/ipad-display");
    if !std::path::Path::new(&dir).exists() && std::path::Path::new(&old).is_dir() {
        let _ = std::fs::rename(&old, &dir);
    }
    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir).ok();
    adopt_old_logs(&dir);
    open_day_log(&dir)?;
    // a new file when the day changes; a month of them is kept. Checked once a minute rather than slept
    // until midnight: the sleep's clock stops while the Mac sleeps.
    let d = dir.clone();
    std::thread::spawn(move || {
        let mut day = crate::logfiles::local_today();
        loop {
            std::thread::sleep(std::time::Duration::from_secs(60));
            let now = crate::logfiles::local_today();
            if now != day {
                day = now;
                if let Err(e) = open_day_log(&d) {
                    eprintln!("log: {e:#}");
                }
            }
        }
    });
    super::set_gui();
    unsafe { ipd_mac_request_permissions() };
    Ok(())
}

/// Opens today's log file, points host.log at it and removes the files older than a month.
fn open_day_log(dir: &std::path::Path) -> Result<()> {
    let today = crate::logfiles::local_today();
    let name = crate::logfiles::day_file(today);
    let path = dir.join(&name);
    let link = dir.join("host.log");
    if unsafe { ipd_mac_redirect_log(c(&path.to_string_lossy()).as_ptr(), c(&link.to_string_lossy()).as_ptr()) } != 0 {
        bail!("cannot open {}", path.display());
    }
    // host.log → today's file, replaced in one step (a temporary link renamed over it)
    let tmp = dir.join(".host.log.new");
    let _ = std::fs::remove_file(&tmp);
    if std::os::unix::fs::symlink(&name, &tmp).is_ok() {
        let _ = std::fs::rename(&tmp, &link);
    }
    let names: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    for old in crate::logfiles::to_prune(&names, today, 30) {
        let _ = std::fs::remove_file(dir.join(&old));
    }
    Ok(())
}

/// The logs from before one file a day (host.log and host.log.1 as plain files) become day files, by the
/// day they were last written to, so they are kept for a month like the rest.
fn adopt_old_logs(dir: &std::path::Path) {
    for old in ["host.log.1", "host.log"] {
        let p = dir.join(old);
        let Ok(meta) = std::fs::symlink_metadata(&p) else { continue };
        if !meta.file_type().is_file() {
            continue; // already the link
        }
        let secs = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
        let day = crate::logfiles::day_file(crate::logfiles::local_day(secs));
        let stem = day.trim_end_matches(".log");
        let target = (0..).map(|i| dir.join(if i == 0 { format!("{stem}-old.log") } else { format!("{stem}-old{i}.log") })).find(|t| !t.exists());
        if let Some(t) = target {
            let _ = std::fs::rename(&p, t);
        }
    }
}

/// Runs the menu-bar app on the main thread.
pub fn run_app() -> ! {
    unsafe { ipd_mac_run_app() };
    std::process::exit(0)
}

pub fn watch_power() {
    unsafe { ipd_mac_watch_power() }
}

pub fn screens_asleep() -> bool {
    unsafe { ipd_mac_screens_asleep() != 0 }
}

pub fn wake_screens() {
    unsafe { ipd_mac_wake_screens() }
}

pub fn lid_closed() -> bool {
    unsafe { ipd_mac_lid_closed() != 0 }
}

/// Menu-bar status: Connected(device, link), Waiting or Error(message). No-op outside app mode.
pub fn set_status(s: super::Status) {
    if !super::gui() {
        return;
    }
    let (state, a, b) = match s {
        super::Status::Waiting => (0, String::new(), String::new()),
        super::Status::Connected(d, l) => (1, d.to_string(), l.to_string()),
        super::Status::Error(m) => (2, m.to_string(), String::new()),
        super::Status::Knocking(d) => (3, d.to_string(), String::new()),
        super::Status::Declined(d) => (4, d.to_string(), String::new()),
        super::Status::Unreachable(d) => (5, d.to_string(), String::new()),
    };
    let (a, b) = (c(&a), c(&b));
    unsafe { ipd_mac_set_status(state, a.as_ptr(), b.as_ptr()) };
}

/// Pairing confirmation dialog (app mode); blocks until answered;
/// `over` set meanwhile takes the question away: a no.
pub fn ask_pairing(peer: &str, code: &str, over: &AtomicBool) -> bool {
    unsafe { ipd_mac_ask_pairing(c(peer).as_ptr(), c(code).as_ptr(), over.as_ptr()) == 1 }
}

/// show_pairing_code and ask_pairing show the code: it stays out of the log.
pub const CODE_ON_SCREEN: bool = true;

/// The code for an iPad that waits for it, in a window until hide_pairing_code gets the number returned; does
/// not block. Several iPads may wait at once, each with a window of its own.
pub fn show_pairing_code(peer: &str, code: &str) -> u32 {
    static LAST: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let window = LAST.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    unsafe { ipd_mac_show_code(window, c(peer).as_ptr(), c(code).as_ptr()) }
    window
}

pub fn hide_pairing_code(window: u32) {
    unsafe { ipd_mac_hide_code(window) }
}

pub fn now_us() -> u64 {
    unsafe { ipd_mac_now_us() }
}

pub fn run_main_loop() -> ! {
    unsafe { ipd_mac_run_main_loop() };
    loop {
        std::thread::park();
    }
}

/// A C string from the shim (a filled buffer or a returned pointer); empty for NULL.
fn from_c(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
}

/// ipd_screen in macos_shim.m
#[repr(C)]
#[derive(Clone, Copy)]
struct ScreenC {
    id: u32,
    main: i32,
    key: [c_char; 40],
}

/// The computer's own screens (without the virtual display).
fn mirror_screens() -> Vec<super::MirrorScreen> {
    let mut out = [ScreenC { id: 0, main: 0, key: [0; 40] }; 16];
    let n = unsafe { ipd_mac_mirror_screens(out.as_mut_ptr(), 16) }.clamp(0, 16) as usize;
    out[..n].iter().map(|s| super::MirrorScreen { id: s.id, key: from_c(s.key.as_ptr()), main: s.main != 0 }).collect()
}

/// The screen mirroring should show now, 0: none.
fn mirror_target() -> u32 {
    super::pick_screen(&mirror_screens(), &crate::session::DISPLAY_SWITCH.screen())
}

/// A screen's size in points; None: no such screen (now).
fn screen_size(id: u32) -> Option<(f64, f64)> {
    if id == 0 {
        return None;
    }
    let (mut w, mut h) = (0.0, 0.0);
    unsafe { ipd_mac_display_size(id, &mut w, &mut h) };
    (w > 0.0 && h > 0.0).then_some((w, h))
}

pub fn mirror_shape() -> Option<(f64, f64)> {
    screen_size(mirror_target())
}

/// Which screens a pipeline uses, shared by the display and its stream: mirroring removes the virtual
/// display (virt 0) and captures the computer's screen (mirror), its end makes a new virtual display.
#[derive(Default)]
struct Screens {
    virt: AtomicU32,
    mirror: AtomicU32,
    /// when mirroring removed the virtual display
    removed: std::sync::Mutex<Option<std::time::Instant>>,
}

struct MacDisplay {
    screens: Arc<Screens>,
    info: String,
}

pub fn create_display(o: &DisplayOptions) -> Result<Box<dyn Display>> {
    unsafe { ipd_mac_reset_modifiers() }; // no modifier left held from an earlier session
    if crate::session::DISPLAY_SWITCH.get() {
        // mirroring: no virtual display to make and take away again at once, which moves the windows about and
        // has crashed WindowServer (hub::DISPLAY_COOLDOWN)
        let t = mirror_target();
        if t != 0 {
            unsafe { ipd_mac_display_params(o.width, o.height, o.hidpi as i32, o.refresh) };
            let screens = Arc::new(Screens::default());
            screens.mirror.store(t, Ordering::SeqCst);
            return Ok(Box::new(MacDisplay { screens, info: format!("not made, mirroring screen {t}") }));
        }
    }
    let mut info = [0 as c_char; 512];
    let id = unsafe { ipd_mac_display_create(o.width, o.height, o.hidpi as i32, o.refresh, info.as_mut_ptr(), info.len()) };
    if id == 0 {
        bail!("failed to create the virtual display: {}", from_c(info.as_ptr()));
    }
    let screens = Arc::new(Screens::default());
    screens.virt.store(id, Ordering::SeqCst);
    Ok(Box::new(MacDisplay { screens, info: from_c(info.as_ptr()) }))
}

impl Drop for MacDisplay {
    fn drop(&mut self) {
        unsafe { ipd_mac_display_destroy() }
    }
}

impl Display for MacDisplay {
    fn start_stream(&self, p: &StreamParams, sink: Arc<Sink>) -> Result<Box<dyn Stream>> {
        let ctx = Arc::into_raw(sink) as *mut c_void;
        let mut err = [0 as c_char; 512];
        let target = match self.screens.mirror.load(Ordering::SeqCst) {
            0 => self.screens.virt.load(Ordering::SeqCst),
            m => m,
        };
        let h = unsafe {
            ipd_mac_stream_start(target, p.width, p.height, p.fps, p.bitrate_kbps, on_config, on_frame, ctx, err.as_mut_ptr(), err.len())
        };
        if h.is_null() {
            unsafe { drop(Arc::from_raw(ctx as *const Sink)) };
            bail!("failed to start capture: {}", from_c(err.as_ptr()));
        }
        Ok(Box::new(MacStream {
            handle: h,
            ctx,
            screens: self.screens.clone(),
            view: (AtomicU32::new(p.width), AtomicU32::new(p.height)), // until set_view
        }))
    }
    fn describe(&self) -> String {
        format!("id {} — {}", self.screens.virt.load(Ordering::SeqCst), self.info)
    }
}

struct MacStream {
    handle: *mut c_void,
    ctx: *mut c_void,
    screens: Arc<Screens>,
    /// the client's screen: touches are fractions of it, a mirrored screen is fitted whole into it
    view: (AtomicU32, AtomicU32),
}

fn codes(action: PointerAction, button: MouseButton) -> (i32, i32) {
    let a = match action {
        PointerAction::Move => 0,
        PointerAction::Down => 1,
        PointerAction::Up => 2,
    };
    let b = match button {
        MouseButton::Left => 0,
        MouseButton::Right => 1,
        MouseButton::Middle => 2,
    };
    (a, b)
}

impl MacStream {
    /// The screen input goes to, and the point on it for stream fractions x, y.
    fn target(&self, x: f64, y: f64) -> (u32, f64, f64) {
        let m = self.screens.mirror.load(Ordering::SeqCst);
        if m == 0 {
            return (self.screens.virt.load(Ordering::SeqCst), x, y);
        }
        let (mut w, mut h) = (0.0, 0.0);
        unsafe { ipd_mac_display_size(m, &mut w, &mut h) };
        let (sw, sh) = (self.view.0.load(Ordering::SeqCst), self.view.1.load(Ordering::SeqCst));
        let (x, y) = super::letterbox(x, y, sw, sh, w, h);
        (m, x, y)
    }
}

// Shim functions are thread-safe; ctx lives until ipd_mac_stream_stop.
unsafe impl Send for MacStream {}
unsafe impl Sync for MacStream {}

impl Stream for MacStream {
    fn alive(&self) -> bool {
        unsafe { ipd_mac_stream_alive(self.handle) != 0 }
    }
    fn request_keyframe(&self) {
        unsafe { ipd_mac_stream_request_keyframe(self.handle) }
    }
    fn request_recovery(&self) -> bool {
        unsafe { ipd_mac_stream_request_recovery(self.handle) != 0 }
    }
    fn ack_ltr(&self, token: i64) {
        unsafe { ipd_mac_stream_ack_ltr(self.handle, token) }
    }
    fn set_bitrate(&self, kbps: u32) {
        unsafe { ipd_mac_stream_set_bitrate(self.handle, kbps) }
    }
    fn resize(&self, width: u32, height: u32) -> bool {
        unsafe { ipd_mac_stream_resize(self.handle, width, height) != 0 }
    }
    fn set_view(&self, width: u32, height: u32) {
        self.view.0.store(width, Ordering::SeqCst);
        self.view.1.store(height, Ordering::SeqCst);
    }
    fn pointer(&self, action: PointerAction, button: MouseButton, x: f64, y: f64) {
        let (a, b) = codes(action, button);
        let (d, x, y) = self.target(x, y);
        unsafe { ipd_mac_pointer(d, a, b, x, y) }
    }
    fn scroll(&self, dx: f64, dy: f64) {
        unsafe { ipd_mac_scroll(self.target(0.0, 0.0).0, dx, dy) }
    }
    fn scroll_phase(&self, dx: f64, dy: f64, phase: super::ScrollPhase) {
        use super::ScrollPhase as P;
        let n = match phase {
            P::None => return self.scroll(dx, dy), // an older client: a plain wheel, as before
            P::Began => 1,
            P::Changed => 2,
            P::Ended => 3,
            P::MomentumBegan => 4,
            P::Momentum => 5,
            P::MomentumEnded => 6,
        };
        unsafe { ipd_mac_scroll_phase(self.target(0.0, 0.0).0, dx, dy, n) }
    }
    fn key_text(&self, text: &str) {
        let units: Vec<u16> = text.encode_utf16().collect();
        unsafe { ipd_mac_key_text(units.as_ptr(), units.len()) }
    }
    fn relative_pointer(&self) -> bool {
        true
    }
    fn pointer_rel(&self, action: PointerAction, button: MouseButton, dx: f64, dy: f64) {
        let (a, b) = codes(action, button);
        let display = self.target(0.0, 0.0).0;
        let mut rects = [0f64; 64];
        let n = unsafe { ipd_mac_screens(display, rects.as_mut_ptr(), 16) }.clamp(0, 16) as usize;
        let screens: Vec<super::ScreenRect> = rects.as_chunks::<4>().0.iter().take(n).map(|r| (r[0], r[1], r[2], r[3])).collect();
        // dx, dy are fractions of the screen the iPad shows
        let Some(&(_, _, w, h)) = screens.first() else { return };
        let (mut cx, mut cy) = (0.0, 0.0);
        unsafe { ipd_mac_cursor(&mut cx, &mut cy) };
        let mut at = REL_AT.lock().unwrap();
        // our own unrounded position (sub-point moves add up), unless something else moved the cursor
        let p = match *at {
            Some(q) if (q.0 - cx).abs() < 1.5 && (q.1 - cy).abs() < 1.5 => q,
            _ => (cx, cy),
        };
        let q = super::move_across(&screens, p, (dx * w, dy * h));
        *at = Some(q);
        unsafe { ipd_mac_pointer_at(display, a, b, q.0, q.1) }
    }
    fn can_mirror(&self) -> bool {
        true
    }
    fn mirror_ready(&self) -> bool {
        // back from mirroring makes a new display: not right after the old one went
        self.screens.mirror.load(Ordering::SeqCst) == 0
            || self.screens.removed.lock().unwrap().is_none_or(|t| t.elapsed() >= crate::hub::DISPLAY_COOLDOWN)
    }
    fn set_mirror(&self, on: bool) -> bool {
        let s = &self.screens;
        let mirrored = s.mirror.load(Ordering::SeqCst) != 0;
        if on && mirrored {
            // another screen was chosen, or the one shown is gone
            let t = mirror_target();
            if t != 0 && t != s.mirror.load(Ordering::SeqCst) {
                unsafe { ipd_mac_stream_retarget(self.handle, t) };
                s.mirror.store(t, Ordering::SeqCst);
            }
            return true;
        }
        if !on && !mirrored {
            return false;
        }
        if on {
            let t = mirror_target();
            if t == 0 {
                eprintln!("mirroring: no screen to mirror");
                return false;
            }
            // capture moves first, then the virtual display goes: windows on it return to the other screens
            unsafe { ipd_mac_stream_retarget(self.handle, t) };
            s.mirror.store(t, Ordering::SeqCst);
            unsafe { ipd_mac_display_destroy() };
            *s.removed.lock().unwrap() = Some(std::time::Instant::now());
            s.virt.store(0, Ordering::SeqCst);
            true
        } else {
            let mut info = [0 as c_char; 512];
            let id = unsafe { ipd_mac_display_recreate(info.as_mut_ptr(), info.len()) };
            if id == 0 {
                eprintln!("mirroring: the virtual display could not be made again: {}", from_c(info.as_ptr()));
                return true;
            }
            eprintln!("virtual display again: id {id} — {}", from_c(info.as_ptr()));
            s.virt.store(id, Ordering::SeqCst);
            unsafe { ipd_mac_stream_retarget(self.handle, id) };
            s.mirror.store(0, Ordering::SeqCst);
            false
        }
    }
    fn mirror_shape(&self) -> Option<(f64, f64)> {
        screen_size(self.screens.mirror.load(Ordering::SeqCst))
    }
    fn mirror_moved(&self) -> bool {
        let m = self.screens.mirror.load(Ordering::SeqCst);
        if m == 0 {
            return false;
        }
        let t = mirror_target();
        t != 0 && t != m
    }
}

impl crate::keys::Keys for MacStream {
    fn key_code(&self, hid: u16) -> Option<u32> {
        mac_keycode(hid).map(u32::from)
    }
    fn modifier_code(&self, bit: u8) -> u32 {
        match bit {
            1 => 59, // left Control
            2 => 56, // left Shift
            4 => 58, // left Option
            _ => 55, // Command
        }
    }
    fn key_event(&self, code: u32, down: bool, held: u8) {
        unsafe { ipd_mac_key_event(code as u16, down as i32, held as i32) }
    }
}

impl Drop for MacStream {
    fn drop(&mut self) {
        unsafe {
            ipd_mac_release_buttons(); // client dropped mid-drag — do not leave a button held down
            ipd_mac_stream_stop(self.handle); // no more callbacks after this returns
            drop(Arc::from_raw(self.ctx as *const Sink));
        }
    }
}

extern "C" fn on_config(ctx: *mut c_void, sps: *const u8, sps_len: usize, pps: *const u8, pps_len: usize) {
    let sink = unsafe { &*(ctx as *const Sink) };
    let (sps, pps) = unsafe { (std::slice::from_raw_parts(sps, sps_len).to_vec(), std::slice::from_raw_parts(pps, pps_len).to_vec()) };
    sink.push_config(Event::Config { sps, pps });
}

extern "C" fn on_frame(ctx: *mut c_void, data: *const u8, len: usize, capture_us: u64, key: i32, ltr: i64, recovery: i32) {
    let sink = unsafe { &*(ctx as *const Sink) };
    let data = unsafe { std::slice::from_raw_parts(data, len) }.to_vec();
    sink.push_frame(Event::Frame { data, capture_us, keyframe: key != 0, ltr: (ltr >= 0).then_some(ltr), recovery: recovery != 0 });
}

// ---------- system audio ----------

struct MacAudio {
    handle: *mut c_void,
    ctx: *mut c_void, // Box<SyncSender<AudioPacket>>
}

// The shim serializes its own state; ctx lives until ipd_mac_audio_stop returns.
unsafe impl Send for MacAudio {}
unsafe impl Sync for MacAudio {}

pub fn start_audio(muted: bool, tx: SyncSender<AudioPacket>) -> Result<Box<dyn AudioCapture>> {
    let ctx = Box::into_raw(Box::new(tx)) as *mut c_void;
    let mut err = [0 as c_char; 512];
    let h = unsafe { ipd_mac_audio_start(muted as i32, on_audio, ctx, err.as_mut_ptr(), err.len()) };
    if h.is_null() {
        unsafe { drop(Box::from_raw(ctx as *mut SyncSender<AudioPacket>)) };
        bail!("failed to start audio capture: {}", from_c(err.as_ptr()));
    }
    Ok(Box::new(MacAudio { handle: h, ctx }))
}

impl AudioCapture for MacAudio {
    fn set_local_muted(&self, muted: bool) {
        unsafe { ipd_mac_audio_set_muted(self.handle, muted as i32) }
    }
}

impl Drop for MacAudio {
    fn drop(&mut self) {
        unsafe {
            ipd_mac_audio_stop(self.handle); // no more callbacks after this returns
            drop(Box::from_raw(self.ctx as *mut SyncSender<AudioPacket>));
        }
    }
}

/// Runs on the Core Audio IO thread: copy and hand off without blocking.
/// `pcm`: interleaved float samples, converted to 16 bits by the common code.
extern "C" fn on_audio(ctx: *mut c_void, pcm: *const f32, frames: usize, rate: u32, channels: u32) {
    let tx = unsafe { &*(ctx as *const SyncSender<AudioPacket>) };
    let samples = unsafe { std::slice::from_raw_parts(pcm, frames * channels as usize) };
    let pcm = crate::audio_codec::s16le_from_f32(samples);
    let _ = tx.try_send(AudioPacket { pcm, rate, channels: channels as u8 });
}

// ---------- Bonjour ----------

/// Announces a service through the system's mDNSResponder; lives until the process exits.
pub fn advertise(name: &str, service_type: &str, port: u16, txt: &[(&str, &str)]) -> Result<()> {
    // TXT record: length-prefixed "key=value" strings
    let mut rec = Vec::new();
    for (k, v) in txt {
        let item = format!("{k}={v}");
        rec.push(item.len().min(255) as u8);
        rec.extend_from_slice(&item.as_bytes()[..item.len().min(255)]);
    }
    let name = std::ffi::CString::new(name)?;
    let ty = std::ffi::CString::new(service_type)?;
    let e = unsafe { ipd_mac_bonjour_register(name.as_ptr(), ty.as_ptr(), port, rec.as_ptr(), rec.len() as u16) };
    if e != 0 {
        bail!("DNSServiceRegister failed ({e})");
    }
    Ok(())
}

// ---------- keyboard ----------

/// USB HID usage (page 7) → macOS virtual key code (ANSI layout positions).
fn mac_keycode(hid: u16) -> Option<u16> {
    const LETTERS: [u16; 26] = [0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7, 16, 6];
    const DIGITS: [u16; 10] = [18, 19, 20, 21, 23, 22, 26, 28, 25, 29]; // 1…9, 0
    const F_KEYS: [u16; 12] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111];
    Some(match hid {
        0x04..=0x1D => LETTERS[(hid - 0x04) as usize],
        0x1E..=0x27 => DIGITS[(hid - 0x1E) as usize],
        0x28 => 36,  // Enter
        0x29 => 53,  // Esc
        0x2A => 51,  // Backspace
        0x2B => 48,  // Tab
        0x2C => 49,  // Space
        0x2D => 27,  // -
        0x2E => 24,  // =
        0x2F => 33,  // [
        0x30 => 30,  // ]
        0x31 => 42,  // \
        0x33 => 41,  // ;
        0x34 => 39,  // '
        0x35 => 50,  // `
        0x36 => 43,  // ,
        0x37 => 47,  // .
        0x38 => 44,  // /
        0x3A..=0x45 => F_KEYS[(hid - 0x3A) as usize],
        0x4A => 115, // Home
        0x4B => 116, // Page Up
        0x4C => 117, // Delete (forward)
        0x4D => 119, // End
        0x4E => 121, // Page Down
        0x4F => 124, // Right
        0x50 => 123, // Left
        0x51 => 125, // Down
        0x52 => 126, // Up
        _ => return None,
    })
}

/// GET over HTTPS: the status and the text, which is cut at 1 MB.
pub fn fetch(url: &str) -> Result<(u16, String)> {
    let mut buf = vec![0u8; 1 << 20];
    let status = unsafe { ipd_mac_fetch(c(url).as_ptr(), c("altdisplay").as_ptr(), buf.as_mut_ptr() as *mut c_char, buf.len()) };
    let text = from_c(buf.as_ptr() as *const c_char);
    match u16::try_from(status) {
        Ok(s) if s > 0 => Ok((s, text)),
        _ => bail!("{text}"),
    }
}

// ---------- called from the menu (macos_app.m) ----------

/// A newer release: its version and its page into the buffers (NUL-terminated); 0: none.
#[no_mangle]
pub extern "C" fn ipd_rust_update(version: *mut c_char, version_len: usize, page: *mut c_char, page_len: usize) -> i32 {
    let Some(v) = crate::updates::UPDATES.newer() else { return 0 };
    to_c(&v.to_string(), version, version_len);
    to_c(&v.page(), page, page_len);
    1
}

/// The menu's "Check for Updates": asks and waits; 0: no answer.
#[no_mangle]
pub extern "C" fn ipd_rust_update_now() -> i32 {
    crate::updates::check() as i32
}

/// Whether it is asked once a day.
#[no_mangle]
pub extern "C" fn ipd_rust_update_check() -> u8 {
    crate::updates::UPDATES.on() as u8
}

#[no_mangle]
pub extern "C" fn ipd_rust_set_update_check(on: u8) {
    crate::updates::UPDATES.set(on != 0);
}


/// Calls `each` with the id, the name and the link (0 cable, 1 Wi-Fi) of every device shown on now.
#[no_mangle]
pub extern "C" fn ipd_rust_shown(ctx: *mut c_void, each: extern "C" fn(*mut c_void, *const c_char, *const c_char, i32)) {
    for s in crate::devices::DEVICES.shown() {
        each(ctx, c(&s.id).as_ptr(), c(&s.name).as_ptr(), (s.link == crate::hub::Link::Net) as i32);
    }
}

/// The same for devices on the cable that are left alone (link -1).
#[no_mangle]
pub extern "C" fn ipd_rust_resting(ctx: *mut c_void, each: extern "C" fn(*mut c_void, *const c_char, *const c_char, i32)) {
    for r in crate::devices::DEVICES.resting() {
        each(ctx, c(&r.id).as_ptr(), c(&r.name).as_ptr(), -1);
    }
}

/// The menu's "Disconnect", after its question; an empty id: all of them.
#[no_mangle]
pub extern "C" fn ipd_rust_end(id: *const c_char) {
    let id = from_c(id);
    crate::devices::DEVICES.end((!id.is_empty()).then_some(id.as_str()));
}

/// The menu picked a device on the cable: it is dialed again. 0: it does not rest there any more.
#[no_mangle]
pub extern "C" fn ipd_rust_wake_cable(id: *const c_char) -> i32 {
    crate::devices::DEVICES.wake(Some(&from_c(id))) as i32
}

/// A device was picked in "Show On…": connect to it.
#[no_mangle]
pub extern "C" fn ipd_rust_knock(addr: *const c_char, port: u16, name: *const c_char) {
    crate::knock::request(crate::knock::Knock { addr: from_c(addr), port, name: from_c(name) });
}

/// Paired devices as the menu names them: on one line, with the start of the id where two have one name.
fn device_labels(devices: &[(String, String)]) -> Vec<(String, String)> {
    let label = |(id, name): &(String, String)| {
        let twins = devices.iter().filter(|d| d.1 == *name).count() > 1;
        let line: String = name.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        (id.clone(), if twins { format!("{line} ({})", id.get(..4).unwrap_or(id)) } else { line })
    };
    devices.iter().map(label).collect()
}

/// Calls `each` with the id and the name of every paired device.
#[no_mangle]
pub extern "C" fn ipd_rust_devices(ctx: *mut c_void, each: extern "C" fn(*mut c_void, *const c_char, *const c_char)) {
    for (id, name) in device_labels(&crate::knock::devices()) {
        each(ctx, c(&id).as_ptr(), c(&name).as_ptr());
    }
}

/// The menu's "Forget", after its question.
#[no_mangle]
pub extern "C" fn ipd_rust_forget(id: *const c_char) {
    crate::knock::forget_device(&from_c(id));
}

/// Where system audio plays (0 computer, 1 iPad), for the menu's check marks.
#[no_mangle]
pub extern "C" fn ipd_rust_audio_mode() -> u8 {
    crate::session::AUDIO_SWITCH.get() as u8
}

/// The menu switched where audio plays: a running session applies it and tells the iPad, otherwise
/// the next session starts with it.
#[no_mangle]
pub extern "C" fn ipd_rust_set_audio_mode(mode: u8) {
    crate::session::AUDIO_SWITCH.set(crate::protocol::AudioMode::from_u8(mode));
}

/// What the iPad shows (0 the second display, 1 this computer's screen), for the menu's check marks.
#[no_mangle]
pub extern "C" fn ipd_rust_display_mode() -> u8 {
    crate::session::DISPLAY_SWITCH.get() as u8
}

/// The menu switched what the iPad shows: a running session applies it and tells the iPad, otherwise
/// the next session starts with it.
#[no_mangle]
pub extern "C" fn ipd_rust_set_display_mode(mode: u8) {
    crate::session::DISPLAY_SWITCH.set(mode == 1);
}

/// The menu picked a screen to mirror (its key from ipd_mac_screen_key).
#[no_mangle]
pub extern "C" fn ipd_rust_mirror_screen(key: *const c_char) {
    crate::session::DISPLAY_SWITCH.set_screen(&from_c(key));
}

/// The screen mirroring shows (or would show), for the menu's check marks. 0: none.
#[no_mangle]
pub extern "C" fn ipd_rust_mirror_target() -> u32 {
    mirror_target()
}

/// The input lock's flags (bit 0 the iPad's, bit 1 this computer's), for the menu's check mark.
#[no_mangle]
pub extern "C" fn ipd_rust_input_lock() -> u8 {
    crate::session::INPUT_LOCK.flags()
}

/// The menu's "Block Input from Devices": on locks input from this side; off lifts the iPad's lock as well.
#[no_mangle]
pub extern "C" fn ipd_rust_set_view_only(on: u8) {
    crate::session::INPUT_LOCK.set_host(on != 0);
}

/// 1 if a device announcing this id is paired with this computer.
#[no_mangle]
pub extern "C" fn ipd_rust_is_paired(id: *const c_char) -> i32 {
    crate::knock::is_paired(&from_c(id)) as i32
}

/// This computer's Bonjour id into buf (NUL-terminated).
#[no_mangle]
pub extern "C" fn ipd_rust_my_id(buf: *mut c_char, len: usize) {
    to_c(&crate::knock::my_id(), buf, len);
}

fn to_c(s: &str, buf: *mut c_char, len: usize) {
    let n = s.len().min(len.saturating_sub(1));
    unsafe {
        std::ptr::copy_nonoverlapping(s.as_ptr() as *const c_char, buf, n);
        *buf.add(n) = 0;
    }
}

/// Services of a type on the local network, through the system's Bonjour (mDNSResponder).
pub fn find_services(service_type: &str, wait: std::time::Duration) -> Vec<super::Found> {
    let mut buf: Vec<FoundC> = (0..32).map(|_| FoundC { name: [0; 128], addr: [0; 64], port: 0, txt: [0; 512] }).collect();
    let ty = c(service_type);
    let n = unsafe { ipd_mac_find_services(ty.as_ptr(), buf.as_mut_ptr(), buf.len() as i32, wait.as_millis() as i32) };
    let text = |p: &[c_char]| from_c(p.as_ptr());
    let mut all: Vec<super::Found> = buf.iter()
        .take(n.max(0) as usize)
        .map(|f| super::Found {
            name: text(&f.name),
            addr: text(&f.addr),
            port: f.port,
            txt: text(&f.txt)
                .lines()
                .filter_map(|l| l.split_once('='))
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        })
        .collect();
    all.sort_by_key(|f| f.addr.starts_with("169.254.")); // the cable's address last: it dies with the cable
    all
}

#[cfg(test)]
mod tests {
    #[test]
    fn paired_devices_of_one_name_are_told_apart() {
        let d = |id: &str, name: &str| (id.repeat(8), name.to_string());
        let names: Vec<_> = super::device_labels(&[d("0a", "iPad"), d("0b", "Tom's\nmini"), d("0c", "iPad")]).into_iter().map(|l| l.1).collect();
        assert_eq!(names, ["iPad (0a0a)", "Tom's mini", "iPad (0c0c)"]);
        assert!(super::device_labels(&[]).is_empty());
    }

    /// Reads the real screens, changes nothing.
    #[test]
    fn every_screen_has_a_lasting_key_and_one_is_the_main() {
        let s = super::mirror_screens();
        assert_eq!(s.iter().filter(|s| s.main).count(), usize::from(!s.is_empty()), "{s:?}");
        assert!(s.iter().all(|s| s.key.len() == 36), "{s:?}");
    }
}
