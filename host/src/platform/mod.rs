//! Platform adapters: virtual display, capture + hardware H.264 encoding, input.
use crate::unshown::Unshown;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayOptions {
    /// size in points
    pub width: u32,
    pub height: u32,
    pub hidpi: bool,
    pub refresh: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamParams {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub bitrate_kbps: u32,
}

pub enum Event {
    /// H.264 parameters (SPS/PPS) — sent before the first frame and whenever they change
    Config { sps: Vec<u8>, pps: Vec<u8> },
    /// frame in AVCC format (NAL units with 4-byte lengths)
    /// ltr: the encoder's long-term reference token (acknowledge it once the client showed the frame);
    /// recovery: refers only to an acknowledged long-term reference, so it ends a client's wait like a keyframe
    Frame { data: Vec<u8>, capture_us: u64, keyframe: bool, ltr: Option<i64>, recovery: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerAction {
    Move,
    Down,
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// Where a scroll is in its gesture (SCROLL's optional phase byte; None: an older client, a mouse wheel).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrollPhase {
    None,
    Began,
    Changed,
    Ended,
    MomentumBegan,
    Momentum,
    MomentumEnded,
}

impl ScrollPhase {
    pub fn from_u8(b: Option<u8>) -> Self {
        match b {
            Some(1) => Self::Began,
            Some(2) => Self::Changed,
            Some(3) => Self::Ended,
            Some(4) => Self::MomentumBegan,
            Some(5) => Self::Momentum,
            Some(6) => Self::MomentumEnded,
            _ => Self::None,
        }
    }
}

/// A chunk of captured system audio: interleaved signed 16-bit little-endian PCM.
pub struct AudioPacket {
    pub pcm: Vec<u8>,
    pub rate: u32,
    pub channels: u8,
}

/// Running system-audio capture; stopped in Drop (which also unmutes the computer).
pub trait AudioCapture: Send + Sync {
    /// true: the computer's own output is silenced while captured audio goes to the client
    fn set_local_muted(&self, muted: bool);
}

/// Where the adapter puts encoded frames. A capture pipeline outlives sessions for a few seconds,
/// so the session's queue is attached and detached; with nothing attached frames are dropped.
pub struct Sink {
    tx: Mutex<Option<SyncSender<Event>>>,
    /// set when a frame had to be dropped
    pub overflow: AtomicBool,
    gaps: Mutex<Gaps>,
    unshown: Mutex<Arc<Unshown>>,
}

/// Where in the queue frames are missing: a keyframe ahead of such a place does not repair what comes after it.
#[derive(Default)]
struct Gaps {
    /// frames put into the queue in this session
    queued: u64,
    /// how many of them were in when a frame had to be dropped; the writer has not come to these places yet
    after: Vec<u64>,
}

impl Sink {
    pub fn new() -> Self {
        Sink { tx: Mutex::new(None), overflow: AtomicBool::new(false), gaps: Mutex::default(), unshown: Mutex::default() }
    }
    /// A session begins: its count of the frames on their way.
    pub fn count_unshown(&self, on: bool) -> Arc<Unshown> {
        let u = Arc::new(Unshown::new(on));
        *self.unshown.lock().unwrap_or_else(|e| e.into_inner()) = u.clone();
        u
    }
    /// Whether the link takes another frame, or old ones still wait on it.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn room(&self, now_us: u64) -> bool {
        let u = self.unshown.lock().unwrap_or_else(|e| e.into_inner()).clone();
        u.room(now_us)
    }
    pub fn attach(&self, tx: SyncSender<Event>) {
        let mut guard = self.tx.lock().unwrap_or_else(|e| e.into_inner());
        self.overflow.store(false, Ordering::SeqCst);
        *self.gaps.lock().unwrap_or_else(|e| e.into_inner()) = Gaps::default();
        *guard = Some(tx);
    }
    /// Whether frames were dropped between the session's `n`th queued frame (from 1) and the one looked at before it.
    pub fn gap_before(&self, n: u64) -> bool {
        let mut g = self.gaps.lock().unwrap_or_else(|e| e.into_inner());
        let ahead = g.after.len();
        g.after.retain(|after| *after >= n);
        g.after.len() < ahead
    }
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn attached(&self) -> bool {
        self.tx.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }
    pub fn detach(&self) {
        *self.tx.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    #[allow(dead_code)]
    pub fn push_frame(&self, ev: Event) {
        let guard = self.tx.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tx) = guard.as_ref() {
            let mut g = self.gaps.lock().unwrap_or_else(|e| e.into_inner());
            if tx.try_send(ev).is_ok() {
                g.queued += 1;
            } else {
                if g.after.last() != Some(&g.queued) {
                    let queued = g.queued;
                    g.after.push(queued);
                }
                self.overflow.store(true, Ordering::SeqCst);
            }
        }
    }
    #[allow(dead_code)]
    pub fn push_config(&self, ev: Event) {
        let tx = self.tx.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(tx) = tx {
            let _ = tx.send(ev);
        }
    }
}

/// A point on a stream that shows a screen of another shape fitted whole (bars on two sides, centred):
/// x, y are fractions of the stream (stream_w × stream_h), the result fractions of the screen
/// (screen_w × screen_h). A point on a bar goes to the nearest edge.
pub fn letterbox(x: f64, y: f64, stream_w: u32, stream_h: u32, screen_w: f64, screen_h: f64) -> (f64, f64) {
    let (sw, sh) = (stream_w as f64, stream_h as f64);
    if sw <= 0.0 || sh <= 0.0 || screen_w <= 0.0 || screen_h <= 0.0 {
        return (x, y);
    }
    let k = (sw / screen_w).min(sh / screen_h);
    let (cw, ch) = (screen_w * k, screen_h * k);
    let fx = (x * sw - (sw - cw) / 2.0) / cw;
    let fy = (y * sh - (sh - ch) / 2.0) / ch;
    (fx.clamp(0.0, 1.0), fy.clamp(0.0, 1.0))
}

/// A screen's frame on the desktop, in points: x, y, width, height (y grows downwards, as macOS's
/// global display coordinates).
pub type ScreenRect = (f64, f64, f64, f64);

/// Trackpad: the cursor at `p` moved by `d` (points), over all the computer's screens as the Mac's own
/// trackpad moves it: across to a screen it touches, along an edge with nothing beyond, never off every
/// screen. A cursor on no screen starts from the centre of the first one (the screen the iPad shows).
#[cfg_attr(target_os = "linux", allow(dead_code))] // Mutter moves its cursor by itself
pub fn move_across(screens: &[ScreenRect], p: (f64, f64), d: (f64, f64)) -> (f64, f64) {
    // how far inside its far edges a stopped cursor stays (the edge itself is the next screen's)
    const EDGE: f64 = 0.5;
    let on = |r: &ScreenRect, q: (f64, f64)| q.0 >= r.0 && q.0 < r.0 + r.2 && q.1 >= r.1 && q.1 < r.1 + r.3;
    let screen_at = |q: (f64, f64)| screens.iter().find(|r| on(r, q));
    let inside = |r: &ScreenRect, q: (f64, f64)| (q.0.clamp(r.0, r.0 + r.2 - EDGE), q.1.clamp(r.1, r.1 + r.3 - EDGE));
    let Some(first) = screens.first() else { return p };
    let p = if screen_at(p).is_some() { p } else { (first.0 + first.2 / 2.0, first.1 + first.3 / 2.0) };
    let q = (p.0 + d.0, p.1 + d.1);
    if screen_at(q).is_some() {
        return q;
    }
    // into an edge: the axis that can still go on does (across to a neighbour or along this screen)
    for part in [(q.0, p.1), (p.0, q.1)] {
        if let Some(r) = screen_at(part) {
            return inside(r, q);
        }
    }
    screen_at(p).map_or(p, |r| inside(r, q))
}

pub trait Display: Send + Sync {
    fn start_stream(&self, p: &StreamParams, sink: Arc<Sink>) -> anyhow::Result<Box<dyn Stream>>;
    fn describe(&self) -> String;
}

/// Active capture; stopped in Drop.
pub trait Stream: Send + Sync + crate::keys::Keys {
    /// false once the capture is gone for good (on Linux: the screen locked and GNOME closed the
    /// session); such a pipeline is not reused
    fn alive(&self) -> bool {
        true
    }
    fn request_keyframe(&self);
    /// A frame was lost: make the next frame refer to an acknowledged long-term reference (a small P-frame)
    /// instead of a keyframe. False when the encoder cannot (a keyframe was requested instead).
    fn request_recovery(&self) -> bool {
        self.request_keyframe();
        false
    }
    /// The client showed the frame that carried this long-term reference token.
    fn ack_ltr(&self, _token: i64) {}
    /// change the target bitrate without restarting the stream
    fn set_bitrate(&self, kbps: u32);
    /// Changes the stream's size in place (the session, its sound and input go on; the next frame is a
    /// keyframe of the new size). False where the platform cannot: the client then restarts the session.
    fn resize(&self, _width: u32, _height: u32) -> bool {
        false
    }
    /// x, y are screen fractions 0..1
    fn pointer(&self, action: PointerAction, button: MouseButton, x: f64, y: f64);
    /// content offset in screen fractions; dy > 0 moves content down
    fn scroll(&self, dx: f64, dy: f64);
    /// A scroll with its place in the gesture, as a trackpad reports it (fingers down, moving, lifted,
    /// momentum after them): apps then scroll in proportion instead of treating it as a mouse wheel with
    /// acceleration. Platforms without phases scroll as before (ends carry no offset).
    fn scroll_phase(&self, dx: f64, dy: f64, phase: ScrollPhase) {
        if phase != ScrollPhase::None || dx != 0.0 || dy != 0.0 {
            self.scroll(dx, dy);
        }
    }
    /// types text as characters (independent of the keyboard layout)
    fn key_text(&self, text: &str);
    /// Whether the platform moves its cursor by itself (pointer_rel); otherwise trackpad input reaches
    /// `pointer` as positions the session works out from the last one.
    fn relative_pointer(&self) -> bool {
        false
    }
    /// Trackpad: moves the cursor by dx, dy (fractions of the screen shown) from where it is, or presses
    /// and releases a button there (dx, dy 0). Only called where relative_pointer is true.
    fn pointer_rel(&self, _action: PointerAction, _button: MouseButton, _dx: f64, _dy: f64) {}
    /// Whether this platform can show the computer's own screen instead of the second display.
    fn can_mirror(&self) -> bool {
        false
    }
    /// Whether set_mirror may be called now. False for a few seconds after mirroring removed the second
    /// display (hub::DISPLAY_COOLDOWN): the caller keeps the switch and asks again, without blocking.
    fn mirror_ready(&self) -> bool {
        true
    }
    /// Shows the computer's own screen (true) or the second display (false) in the running stream; returns
    /// what is in effect afterwards.
    fn set_mirror(&self, _on: bool) -> bool {
        false
    }
    /// Mirroring: the size of the screen shown, for its shape. None: the second display, or a platform that sends
    /// the bars in the picture.
    fn mirror_shape(&self) -> Option<(f64, f64)> {
        None
    }
    /// The client's screen in pixels: it fits the picture whole into it, and its touches are fractions of it.
    fn set_view(&self, _width: u32, _height: u32) {}
    /// Whether mirroring should show another screen than it does: the one it shows was unplugged, or the
    /// chosen one is back. set_mirror(true) then moves to it.
    fn mirror_moved(&self) -> bool {
        false
    }
}

/// A screen of the computer that can be mirrored.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
#[derive(Clone, Debug, PartialEq)]
pub struct MirrorScreen {
    pub id: u32,
    /// the same after a restart and on another port
    pub key: String,
    pub main: bool,
}

/// The screen to mirror: the chosen one while it is connected, otherwise the main one. 0: none.
#[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
pub fn pick_screen(screens: &[MirrorScreen], chosen: &str) -> u32 {
    let by = |f: &dyn Fn(&MirrorScreen) -> bool| screens.iter().find(|s| f(s));
    by(&|s| !chosen.is_empty() && s.key == chosen).or_else(|| by(&|s| s.main)).or(screens.first()).map_or(0, |s| s.id)
}

/// What the menu-bar item shows (app mode only).
pub enum Status<'a> {
    Waiting,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))] // menu.rs counts the devices itself
    Connected(&'a str, &'a str),
    Error(&'a str),
    /// knocking on this iPad (from the menu)
    Knocking(&'a str),
    /// the iPad stayed with its current computer
    Declined(&'a str),
    /// the iPad could not be reached
    Unreachable(&'a str),
}

pub mod test_picture;

static TESTING: AtomicBool = AtomicBool::new(false);

/// Test mode (--test-picture): nothing of this computer is captured, muted or controlled.
pub fn set_testing() {
    TESTING.store(true, Ordering::SeqCst);
}

pub fn testing() -> bool {
    TESTING.load(Ordering::SeqCst)
}

static GUI: AtomicBool = AtomicBool::new(false);

/// Marks app mode: pairing is confirmed in a dialog, status goes to the menu bar.
pub fn set_gui() {
    GUI.store(true, Ordering::SeqCst);
}

pub fn gui() -> bool {
    GUI.load(Ordering::SeqCst)
}

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{advertise, ask_pairing, create_display, hide_pairing_code, is_app_bundle, now_us, run_app, run_main_loop, set_status, show_pairing_code, start_app_mode, start_audio, CODE_ON_SCREEN};

// Power: whether the computer's screens sleep, waking them, the lid. Platforms without support keep
// the defaults (screens always awake, lid open), so the iPad simply never goes dark with them.
#[cfg(target_os = "macos")]
pub use macos::{lid_closed, screens_asleep, wake_screens, watch_power};
#[cfg(target_os = "linux")]
pub use linux::{lid_closed, screens_asleep, wake_screens, watch_power};
#[cfg(windows)]
pub use windows_app::{lid_closed, log_to_file, screens_asleep, wake_screens, watch_power};
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub use power_default::*;
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod power_default {
    /// starts tracking sleep and wake (call once at startup)
    pub fn watch_power() {}
    /// true while the screens (or the whole computer) are going to sleep or asleep
    pub fn screens_asleep() -> bool {
        false
    }
    /// wakes the screens, like a key press on the computer
    pub fn wake_screens() {}
    /// true while a laptop's lid is closed
    pub fn lid_closed() -> bool {
        false
    }
}

// Whether this computer may capture its screen now. macOS asks the user (Screen Recording); without it
// ScreenCaptureKit fails only after the virtual display was made, so a session checks first.
// IPD_TEST_NO_CAPTURE=1 pretends the permission is missing (to try the refusal without revoking it).
pub fn capture_allowed() -> bool {
    if std::env::var_os("IPD_TEST_NO_CAPTURE").is_some_and(|v| v == "1") {
        return false;
    }
    if testing() {
        return true;
    }
    #[cfg(target_os = "macos")]
    return macos::capture_allowed();
    #[cfg(not(target_os = "macos"))]
    true
}

/// GET over HTTPS by the system's own means: the status and the text (updates.rs).
#[cfg(target_os = "macos")]
pub use macos::fetch;
#[cfg(not(target_os = "macos"))]
pub fn fetch(url: &str) -> anyhow::Result<(u16, String)> {
    http::fetch(url, "ShowMyScreen")
}
#[cfg(any(not(target_os = "macos"), test))]
mod http;

/// The size of the screen mirroring would show now, before there is a stream (see Stream::mirror_shape).
pub fn mirror_shape() -> Option<(f64, f64)> {
    if testing() {
        return Some(test_picture::SCREEN);
    }
    #[cfg(target_os = "macos")]
    return macos::mirror_shape();
    #[cfg(target_os = "linux")]
    return linux::mirror_shape();
    #[cfg(windows)]
    return windows::mirror_shape();
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    None
}

/// Whether this computer can give the iPad a display of its own; if not, it shows the computer's screen.
pub fn has_second_display() -> bool {
    if testing() {
        return true; // the made-up picture, whatever this computer has
    }
    #[cfg(windows)]
    return windows::has_second_display();
    #[cfg(not(windows))]
    true
}

/// The display cannot be created right now but can be later (Linux: GNOME inhibits screencast sessions
/// while the screen is locked); the session waits instead of ending.
pub fn display_retry_later(e: &anyhow::Error) -> bool {
    cfg!(target_os = "linux") && format!("{e:#}").contains("inhibited")
}

#[cfg(not(target_os = "macos"))]
mod mdns;

#[cfg(target_os = "linux")]
pub use linux::before_exit;
/// Last things before the process exits on a signal (Linux: unmute the computer).
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub fn before_exit() {}

/// A service found over Bonjour.
#[allow(dead_code)]
pub struct Found {
    pub name: String,
    pub addr: String,
    pub port: u16,
    pub txt: std::collections::HashMap<String, String>,
}

/// iPads announcing `_ipad-display._tcp` on the local network (with their TXT records). Each platform
/// browses its own way; without one the list is empty and the safety net (knock.rs) stays off.
pub fn find_ipads() -> Vec<Found> {
    find_ipads_within(std::time::Duration::from_secs(3))
}

pub fn find_ipads_within(wait: std::time::Duration) -> Vec<Found> {
    const TYPE: &str = "_ipad-display._tcp";
    #[cfg(target_os = "macos")]
    return macos::find_services(TYPE, wait);
    // Linux, Windows: mdns-sd
    #[cfg(not(target_os = "macos"))]
    return mdns::browse(TYPE, wait).unwrap_or_else(|e| {
        eprintln!("Bonjour browse failed: {e:#}");
        Vec::new()
    });
}

#[cfg(target_os = "linux")]
mod gst;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{advertise, create_display, is_app_bundle, now_us, run_app, run_main_loop, start_app_mode, start_audio};
#[cfg(target_os = "linux")]
mod linux_h264;
#[cfg(target_os = "linux")]
mod linux_guard;
#[cfg(target_os = "linux")]
mod linux_nvenc;
#[cfg(target_os = "linux")]
mod linux_app;
#[cfg(target_os = "linux")]
pub use linux_app::log_to_file;
#[cfg(target_os = "linux")]
mod linux_pairing;
#[cfg(target_os = "linux")]
pub use linux_pairing::{ask_pairing, hide_pairing_code, show_pairing_code, CODE_ON_SCREEN};
#[cfg(target_os = "linux")]
mod linux_menu;
#[cfg(target_os = "linux")]
pub use {linux_menu::start as start_menu, menu::set_status};
/// The menu of a host that is not an app bundle (Linux: in the desktop's top bar).
#[cfg(windows)]
pub use windows::{before_exit, install_display_driver, remove_display_driver, start_menu};
#[cfg(windows)]
pub use {menu::set_status, windows_app::without_terminal, windows_dialog::{ask_pairing, hide_pairing_code, show_pairing_code, CODE_ON_SCREEN}};
#[cfg(any(target_os = "linux", windows, test))]
#[cfg_attr(target_os = "macos", allow(dead_code))]
mod menu;
#[cfg(any(target_os = "linux", windows, test))]
mod questions;
#[cfg(windows)]
mod windows_dialog;
#[cfg(any(windows, test))]
mod windows_tray;
#[cfg(not(any(target_os = "linux", windows)))]
pub fn start_menu() {}

#[cfg(any(windows, test))]
mod windows_cursor;
#[cfg(any(windows, test))]
mod windows_app;
#[cfg(any(windows, test))]
mod windows_audio;
#[cfg(any(windows, test))]
mod windows_display;
#[cfg(any(windows, test))]
mod windows_input;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
mod windows_capture;
#[cfg(windows)]
mod windows_encoder;
#[cfg(windows)]
pub use windows::{advertise, create_display, is_app_bundle, now_us, run_app, run_main_loop, start_app_mode, start_audio};

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
#[cfg_attr(windows, allow(dead_code))]
mod unsupported;
#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub use unsupported::{advertise, ask_pairing, create_display, hide_pairing_code, is_app_bundle, now_us, run_app, run_main_loop, set_status, show_pairing_code, start_app_mode, start_audio, CODE_ON_SCREEN};

#[cfg(test)]
mod tests {
    use super::{move_across, pick_screen, MirrorScreen, ScreenRect};

    #[test]
    fn the_chosen_screen_is_mirrored_while_connected_and_the_main_one_otherwise() {
        let s = |id, key: &str, main| MirrorScreen { id, key: key.into(), main };
        let both = [s(5, "ext", false), s(1, "built-in", true)];
        assert_eq!(pick_screen(&both, ""), 1); // nothing chosen
        assert_eq!(pick_screen(&both, "ext"), 5);
        assert_eq!(pick_screen(&both[1..], "ext"), 1); // unplugged
        assert_eq!(pick_screen(&both[..1], "built-in"), 5); // no main one: the virtual display was it
        assert_eq!(pick_screen(&[s(7, "", false), s(1, "", true)], ""), 1); // screens without a key
        assert_eq!(pick_screen(&[], "ext"), 0);
    }

    // two screens side by side: the Mac's 1440×900 and the iPad's 1024×768 to its right
    const MAC: ScreenRect = (0.0, 0.0, 1440.0, 900.0);
    const IPAD: ScreenRect = (1440.0, 0.0, 1024.0, 768.0);

    #[test]
    fn a_move_on_one_screen_goes_exactly_as_far() {
        assert_eq!(move_across(&[IPAD, MAC], (1500.0, 100.0), (10.5, -20.0)), (1510.5, 80.0));
    }

    #[test]
    fn the_cursor_crosses_to_the_screen_beside() {
        // from the iPad's screen leftwards onto the Mac's, and back
        assert_eq!(move_across(&[IPAD, MAC], (1450.0, 300.0), (-30.0, 0.0)), (1420.0, 300.0));
        assert_eq!(move_across(&[IPAD, MAC], (1420.0, 300.0), (30.0, 0.0)), (1450.0, 300.0));
    }

    #[test]
    fn the_cursor_crosses_to_a_screen_below() {
        let below: ScreenRect = (0.0, 900.0, 1024.0, 768.0);
        assert_eq!(move_across(&[below, MAC], (500.0, 890.0), (0.0, 20.0)), (500.0, 910.0));
    }

    #[test]
    fn an_edge_with_no_screen_beyond_stops_the_cursor() {
        let (x, y) = move_across(&[IPAD, MAC], (2450.0, 300.0), (40.0, 0.0));
        assert!(x < 2464.0 && x >= 2463.0, "x {x}");
        assert_eq!(y, 300.0);
        let (x, y) = move_across(&[IPAD, MAC], (100.0, 5.0), (0.0, -40.0));
        assert_eq!((x, y), (100.0, 0.0));
    }

    #[test]
    fn a_slanted_move_into_an_edge_slides_along_it() {
        let (x, y) = move_across(&[IPAD, MAC], (2450.0, 300.0), (40.0, 25.0));
        assert!(x >= 2463.0 && x < 2464.0, "x {x}");
        assert_eq!(y, 325.0);
    }

    #[test]
    fn below_a_shorter_screen_the_side_is_an_edge() {
        // the Mac's screen is 900 high, the iPad's 768: at y 850 there is nothing to the right
        let (x, y) = move_across(&[IPAD, MAC], (1430.0, 850.0), (30.0, 0.0));
        assert!(x >= 1439.0 && x < 1440.0, "x {x}");
        assert_eq!(y, 850.0);
    }

    #[test]
    fn a_cursor_on_no_screen_starts_from_the_first_ones_centre() {
        assert_eq!(move_across(&[IPAD, MAC], (-500.0, -500.0), (10.0, 0.0)), (1962.0, 384.0));
        assert_eq!(move_across(&[], (5.0, 5.0), (1.0, 1.0)), (5.0, 5.0));
    }
    use super::letterbox;

    fn near(a: (f64, f64), b: (f64, f64)) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    #[test]
    fn the_same_shape_maps_one_to_one() {
        assert!(near(letterbox(0.25, 0.75, 2048, 1536, 1024.0, 768.0), (0.25, 0.75)));
    }

    #[test]
    fn a_wider_screen_has_bars_above_and_below() {
        // 1600×1000 into 1600×1200: the picture is 1000 high, 100 of bar on each side
        let f = |y: f64| letterbox(0.3, y / 1200.0, 1600, 1200, 1600.0, 1000.0);
        assert!(near(f(600.0), (0.3, 0.5)));
        assert!(near(f(100.0), (0.3, 0.0)));
        assert!(near(f(1100.0), (0.3, 1.0)));
        assert!(near(f(20.0), (0.3, 0.0)), "a touch on the bar goes to the edge");
        assert!(near(f(1190.0), (0.3, 1.0)));
    }

    #[test]
    fn a_taller_screen_has_bars_left_and_right() {
        // 1000×1000 into 1200×1000: 100 of bar on each side
        assert!(near(letterbox(600.0 / 1200.0, 0.4, 1200, 1000, 1000.0, 1000.0), (0.5, 0.4)));
        assert!(near(letterbox(350.0 / 1200.0, 0.4, 1200, 1000, 1000.0, 1000.0), (0.25, 0.4)));
        assert!(near(letterbox(0.0, 0.4, 1200, 1000, 1000.0, 1000.0), (0.0, 0.4)));
    }

    #[test]
    fn nothing_to_fit_into_passes_through() {
        assert!(near(letterbox(0.2, 0.6, 0, 0, 0.0, 0.0), (0.2, 0.6)));
    }
}
