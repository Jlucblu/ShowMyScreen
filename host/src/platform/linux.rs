//! Linux host on GNOME (Wayland): Mutter's own D-Bus APIs do what the macOS adapter does with
//! private frameworks, with no portal dialogs and no root:
//! - org.gnome.Mutter.ScreenCast RecordVirtual — a virtual monitor, streamed over PipeWire;
//! - org.gnome.Mutter.RemoteDesktop — pointer, scroll and keyboard input aimed at that monitor;
//! - PipeWire directly (linux_pw.c): frames + the cursor as metadata, blended in by us; then
//!   GStreamer: appsrc → VA-API scaler + H.264 encoder (x264 as a fallback) → appsink;
//! - system audio: the default sink's monitor through PipeWire, muted locally with wpctl.
use super::gst::{self, Element, Pipeline};
use super::linux_guard::{Fault, Guarded, Job};
use super::linux_h264::{self, RefEncoder};
use super::linux_nvenc;
use super::ScrollPhase;
use super::{AudioCapture, AudioPacket, Display, DisplayOptions, Event, MouseButton, PointerAction, Sink, Stream, StreamParams};
use anyhow::{anyhow, bail, Context, Result};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use zbus::blocking::Connection;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

pub use super::mdns::advertise;

pub fn now_us() -> u64 {
    let mut ts = libc_timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { clock_gettime(1, &mut ts) }; // CLOCK_MONOTONIC: the same clock GStreamer's system clock uses
    ts.tv_sec as u64 * 1_000_000 + ts.tv_nsec as u64 / 1000
}

#[repr(C)]
struct libc_timespec {
    tv_sec: i64,
    tv_nsec: i64,
}
extern "C" {
    fn clock_gettime(clk: i32, ts: *mut libc_timespec) -> i32;
}

pub fn run_main_loop() -> ! {
    loop {
        std::thread::park();
    }
}

pub fn is_app_bundle() -> bool {
    false
}

pub fn start_app_mode() -> Result<()> {
    Ok(())
}

pub fn run_app() -> ! {
    run_main_loop()
}

// ---------- power: blanked screens, waking them, the lid ----------
// GNOME blanks the screens (DisplayConfig PowerSaveMode != 0, the screen shield active) before it
// locks, and logind announces a suspend; the lid state comes from logind too. Polled every 0.5 s on
// a thread of its own (a missed D-Bus call keeps the previous state).

static SCREENS_ASLEEP: AtomicBool = AtomicBool::new(false);
static SYSTEM_ASLEEP: AtomicBool = AtomicBool::new(false);
static LID_CLOSED: AtomicBool = AtomicBool::new(false);

pub fn watch_power() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let Ok(session) = bus() else { return };
        let system = Connection::system().ok();
        let _ = std::thread::Builder::new().name("ipd-power".into()).spawn(move || loop {
            let blanked = get_prop(&session, "org.gnome.Mutter.DisplayConfig", "/org/gnome/Mutter/DisplayConfig", "org.gnome.Mutter.DisplayConfig", "PowerSaveMode")
                .ok()
                .and_then(|v| i32::try_from(v).ok())
                .is_some_and(|m| m != 0);
            let shield = session
                .call_method(Some("org.gnome.ScreenSaver"), "/org/gnome/ScreenSaver", Some("org.gnome.ScreenSaver"), "GetActive", &())
                .ok()
                .and_then(|m| m.body().deserialize::<bool>().ok())
                .unwrap_or(false);
            SCREENS_ASLEEP.store(blanked || shield, Ordering::SeqCst);
            if let Some(sys) = &system {
                let p = |name: &str| {
                    get_prop(sys, "org.freedesktop.login1", "/org/freedesktop/login1", "org.freedesktop.login1.Manager", name)
                        .ok()
                        .and_then(|v| bool::try_from(v).ok())
                };
                if let Some(l) = p("LidClosed") {
                    LID_CLOSED.store(l, Ordering::SeqCst);
                }
                if let Some(s) = p("PreparingForSleep") {
                    SYSTEM_ASLEEP.store(s, Ordering::SeqCst);
                }
            }
            std::thread::sleep(Duration::from_millis(500));
        });
    });
}

pub fn screens_asleep() -> bool {
    SCREENS_ASLEEP.load(Ordering::SeqCst) || SYSTEM_ASLEEP.load(Ordering::SeqCst)
}

/// Like a key press: lifts the blank (the lock screen shows if the session is locked).
pub fn wake_screens() {
    if let Ok(c) = bus() {
        let _ = c.call_method(Some("org.gnome.ScreenSaver"), "/org/gnome/ScreenSaver", Some("org.gnome.ScreenSaver"), "SetActive", &(false,));
        let _ = c.call_method(
            Some("org.gnome.Mutter.DisplayConfig"),
            "/org/gnome/Mutter/DisplayConfig",
            Some("org.freedesktop.DBus.Properties"),
            "Set",
            &("org.gnome.Mutter.DisplayConfig", "PowerSaveMode", Value::I32(0)),
        );
    }
}

pub fn lid_closed() -> bool {
    LID_CLOSED.load(Ordering::SeqCst)
}

// ---------- Mutter D-Bus ----------

const RD_BUS: &str = "org.gnome.Mutter.RemoteDesktop";
const RD_SESSION: &str = "org.gnome.Mutter.RemoteDesktop.Session";
const SC_BUS: &str = "org.gnome.Mutter.ScreenCast";

fn bus() -> Result<Connection> {
    Connection::session().context("no D-Bus session bus (is this a desktop session?)")
}

fn get_prop(c: &Connection, dest: &str, path: &str, iface: &str, name: &str) -> Result<OwnedValue> {
    let m = c.call_method(Some(dest), path, Some("org.freedesktop.DBus.Properties"), "Get", &(iface, name))?;
    Ok(m.body().deserialize::<OwnedValue>()?)
}

/// A Mutter remote-desktop session with one stream: a virtual monitor (it exists as long as this) or a
/// monitor of the computer. Input goes through the same session.
struct Cast {
    conn: Connection,
    rd: OwnedObjectPath,
    stream: OwnedObjectPath,
    node: u32,
    /// we end it ourselves: its Closed signal means nothing
    closing: Arc<AtomicBool>,
}

impl Drop for Cast {
    fn drop(&mut self) {
        self.closing.store(true, Ordering::SeqCst);
        let _ = self.conn.call_method(Some(RD_BUS), self.rd.as_str(), Some(RD_SESSION), "Stop", &());
    }
}

/// What the iPad shows now.
struct Shown {
    cast: Arc<Cast>,
    /// mirroring: the connector of the computer's monitor; None: the virtual monitor
    mirror: Option<String>,
    /// size of the monitor in pixels (what PipeWire delivers)
    px: (u32, u32),
    /// the virtual monitor of the last stream and the layout before it appeared: the monitor lives as
    /// long as its cast, so a new stream on it (another stream size) finds it already there
    monitor: Option<(String, Snapshot)>,
}

/// The screens of a pipeline, shared by the display and its stream: mirroring removes the virtual monitor
/// and shows one of the computer's, its end makes a new virtual monitor.
struct Screens {
    conn: Connection,
    /// Mutter ended the session (screen locked, shell restarted): this display is gone for good
    dead: Arc<AtomicBool>,
    /// the virtual monitor's size in pixels, and its scale
    virt: (u32, u32),
    scale: u32,
    refresh: u32,
    shown: Mutex<Shown>,
}

impl Screens {
    fn shown(&self) -> std::sync::MutexGuard<'_, Shown> {
        self.shown.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn cast(&self) -> Arc<Cast> {
        self.shown().cast.clone()
    }
}

struct LinuxDisplay {
    s: Arc<Screens>,
}

/// org.gnome.desktop.interface text-scaling-factor (1.0 when unknown)
fn text_scaling() -> f64 {
    std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "text-scaling-factor"])
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok())
        .unwrap_or(1.0)
}

pub fn create_display(o: &DisplayOptions) -> Result<Box<dyn Display>> {
    gst::init();
    let conn = bus()?;
    let scale = if o.hidpi { 2 } else { 1 };
    // GNOME's "text scaling" (Accessibility → Large Text, or a tweak) enlarges every app; the default
    // 1024x768 grows by it so apps on the iPad get the room they have on a Mac host
    let (w, h) = match text_scaling() {
        f if (o.width, o.height) == (1024, 768) && f > 1.01 => {
            let (w, h) = (((o.width as f64 * f) as u32 + 7) & !7, ((o.height as f64 * f) as u32 + 7) & !7);
            eprintln!("GNOME text scaling {f}: virtual display {w}x{h} pt instead of {}x{}", o.width, o.height);
            (w, h)
        }
        _ => (o.width, o.height),
    };
    let (virt, dead) = ((w * scale, h * scale), Arc::new(AtomicBool::new(false)));
    // mirroring from the start: no virtual monitor at all, the computer's screens stay as they are
    let shown = match crate::session::DISPLAY_SWITCH.get().then(|| open_mirror(&conn, &dead, None)) {
        Some(Ok(m)) => m,
        other => {
            if let Some(Err(e)) = other {
                eprintln!("mirroring: {e:#}");
            }
            Shown { cast: Arc::new(open_cast(&conn, &dead, None)?), mirror: None, px: virt, monitor: None }
        }
    };
    Ok(Box::new(LinuxDisplay { s: Arc::new(Screens { conn, dead, virt, scale, refresh: o.refresh, shown: Mutex::new(shown) }) }))
}

/// Starts a session that streams a new virtual monitor, or the computer's monitor on this connector.
fn open_cast(conn: &Connection, dead: &Arc<AtomicBool>, monitor: Option<&str>) -> Result<Cast> {
    // a remote-desktop session owns the input devices; the screencast session is tied to it
    let rd: OwnedObjectPath = conn
        .call_method(Some(RD_BUS), "/org/gnome/Mutter/RemoteDesktop", Some(RD_BUS), "CreateSession", &())
        .context("Mutter RemoteDesktop is not available (GNOME on Wayland is required)")?
        .body()
        .deserialize()?;
    // from here on an error ends the session again (Drop)
    let closing = Arc::new(AtomicBool::new(false));
    let mut cast = Cast { conn: conn.clone(), rd: rd.clone(), stream: rd.clone(), node: 0, closing: closing.clone() };
    let id: String = get_prop(conn, RD_BUS, rd.as_str(), RD_SESSION, "SessionId")?.try_into()?;
    let mut opts: HashMap<&str, Value> = HashMap::new();
    opts.insert("remote-desktop-session-id", Value::from(id.as_str()));
    let sc: OwnedObjectPath =
        conn.call_method(Some(SC_BUS), "/org/gnome/Mutter/ScreenCast", Some(SC_BUS), "CreateSession", &(opts,))?.body().deserialize()?;
    let mut rec: HashMap<&str, Value> = HashMap::new();
    // the cursor as metadata: its real image and position come with every buffer, also when only the
    // cursor moves (embedded mode sends nothing then, and the cursor crawls on a still screen)
    rec.insert("cursor-mode", Value::U32(2));
    rec.insert("is-platform", Value::Bool(true)); // a real monitor of the desktop, not a hidden one
    const SESSION: &str = "org.gnome.Mutter.ScreenCast.Session";
    let stream: OwnedObjectPath = match monitor {
        Some(c) => {
            rec.remove("is-platform");
            conn.call_method(Some(SC_BUS), sc.as_str(), Some(SESSION), "RecordMonitor", &(c, rec))?
        }
        None => conn.call_method(Some(SC_BUS), sc.as_str(), Some(SESSION), "RecordVirtual", &(rec,))?,
    }
    .body()
    .deserialize()?;

    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.gnome.Mutter.ScreenCast.Stream")?
        .member("PipeWireStreamAdded")?
        .path(stream.as_str())?
        .build();
    let mut signals = zbus::blocking::MessageIterator::for_match_rule(rule, conn, Some(4))?;
    // GNOME closes remote-desktop sessions when the screen locks; the stream goes with it
    {
        let closed = zbus::MatchRule::builder()
            .msg_type(zbus::message::Type::Signal)
            .interface(RD_SESSION)?
            .member("Closed")?
            .path(rd.as_str())?
            .build();
        let mut it = zbus::blocking::MessageIterator::for_match_rule(closed, conn, Some(4))?;
        let dead = dead.clone();
        std::thread::Builder::new().name("ipd-closed".into()).spawn(move || {
            if let Some(Ok(_)) = it.next() {
                if !closing.load(Ordering::SeqCst) && !dead.swap(true, Ordering::SeqCst) {
                    eprintln!("Mutter closed the remote-desktop session (screen locked?)");
                    // the screen is locking: the iPad goes dark now, before its session ends (the
                    // power poll confirms it within 0.5 s); otherwise it flashes its picker first
                    SCREENS_ASLEEP.store(true, Ordering::SeqCst);
                }
            }
        })?;
    }
    conn.call_method(Some(RD_BUS), rd.as_str(), Some(RD_SESSION), "Start", &())?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Some(Ok(m)) = signals.next() {
            let _ = tx.send(m.body().deserialize::<u32>().ok());
        }
    });
    cast.stream = stream;
    cast.node = rx
        .recv_timeout(Duration::from_secs(5))
        .ok()
        .flatten()
        .ok_or_else(|| anyhow!("Mutter did not start the monitor's stream"))?;
    Ok(cast)
}

impl Drop for LinuxDisplay {
    fn drop(&mut self) {
        self.s.dead.store(true, Ordering::SeqCst); // (the cast ends with the last user of the screens)
    }
}

/// The computer's monitors that can be mirrored, and their connectors: all in use but `except` (ours).
fn mirror_screens(st: &State, except: Option<&str>) -> Vec<(super::MirrorScreen, String)> {
    let on = st.2.iter().flat_map(|l| l.5.iter().map(move |m| (l.4, m)));
    on.filter(|(_, m)| Some(m.0.as_str()) != except)
        .enumerate()
        .map(|(i, (main, m))| {
            // vendor, product and serial stay the same on another port; without a serial the connector tells
            let key = if m.3.is_empty() || m.3 == "0x00000000" { format!("{} {} {}", m.1, m.2, m.0) } else { format!("{} {} {}", m.1, m.2, m.3) };
            (super::MirrorScreen { id: i as u32 + 1, key, main }, m.0.clone())
        })
        .collect()
}

/// The connector of the monitor to mirror: the chosen one while it is connected, otherwise the main one.
fn mirror_target(st: &State, except: Option<&str>, chosen: &str) -> Option<String> {
    let (screens, names): (Vec<_>, Vec<_>) = mirror_screens(st, except).into_iter().unzip();
    names.get((super::pick_screen(&screens, chosen) as usize).checked_sub(1)?).cloned()
}

/// A monitor's size in pixels as it is turned, and in points (pointer coordinates).
fn geometry(st: &State, connector: &str) -> Option<((u32, u32), (f64, f64))> {
    let mode = st.1.iter().find(|m| m.0 .0 == connector)?.1.iter().find(|m| is_current(m))?;
    let l = st.2.iter().find(|l| l.5.iter().any(|m| m.0 == connector))?;
    let (w, h) = if l.3 % 2 == 1 { (mode.2, mode.1) } else { (mode.1, mode.2) };
    Some(((w as u32, h as u32), ((w as f64 / l.2).round(), (h as f64 / l.2).round())))
}

/// The connector of our virtual monitor (the last one), for the menu.
static OURS: Mutex<String> = Mutex::new(String::new());

/// The computer's screens for the menu.
pub fn menu_screens(conn: &Connection) -> Vec<super::menu::Screen> {
    let Ok(st) = display_state(conn) else { return Vec::new() };
    let ours = OURS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let shown = mirror_target(&st, Some(&ours), &crate::session::DISPLAY_SWITCH.screen());
    let name = |c: &str| {
        let m = st.1.iter().find(|m| m.0 .0 == c)?;
        m.2.get("display-name").and_then(|v| <&str>::try_from(v).ok()).map(str::to_string)
    };
    let screens: Vec<_> = mirror_screens(&st, Some(&ours)).into_iter().map(|(s, c)| (s.key, name(&c).unwrap_or_else(|| c.clone()), c)).collect();
    screens
        .iter()
        .map(|(key, name, c)| {
            let twins = screens.iter().filter(|s| s.1 == *name).count() > 1; // two of one model: the port tells
            let name = if twins { format!("{name} ({c})") } else { name.clone() };
            super::menu::Screen { key: key.clone(), name, shown: shown.as_deref() == Some(c) }
        })
        .collect()
}

/// The size in pixels of the screen mirroring would show now.
pub fn mirror_shape() -> Option<(f64, f64)> {
    let st = display_state(&bus().ok()?).ok()?;
    let ours = OURS.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let ((w, h), _) = geometry(&st, &mirror_target(&st, Some(&ours), &crate::session::DISPLAY_SWITCH.screen())?)?;
    Some((w as f64, h as f64))
}

fn open_mirror(conn: &Connection, dead: &Arc<AtomicBool>, ours: Option<&str>) -> Result<Shown> {
    let st = display_state(conn)?;
    let c = mirror_target(&st, ours, &crate::session::DISPLAY_SWITCH.screen()).ok_or_else(|| anyhow!("no screen to mirror"))?;
    let (px, _) = geometry(&st, &c).ok_or_else(|| anyhow!("{c} has no current mode"))?;
    Ok(Shown { cast: Arc::new(open_cast(conn, dead, Some(&c))?), mirror: Some(c), px, monitor: None })
}

/// The picture that goes to the encoder: the smallest of the stream's shape around the monitor's w×h (the
/// monitor in the middle, black bars on two sides when the shapes differ).
fn canvas((w, h): (u32, u32), (sw, sh): (u32, u32)) -> (u32, u32) {
    let (a, b) = (w as u64 * sh as u64, h as u64 * sw as u64);
    let even = |x: u64| (x as u32 + 1) & !1;
    match a.cmp(&b) {
        _ if sw == 0 || sh == 0 => (w, h),
        // the same shape but for the rounding of the stream's size (session.rs mirrored_size)
        _ if a.abs_diff(b) * 200 <= a.max(b) => (w, h),
        std::cmp::Ordering::Equal => (w, h),
        std::cmp::Ordering::Greater => (w, even(a.div_ceil(sw as u64)).max(h)),
        std::cmp::Ordering::Less => (even(b.div_ceil(sh as u64)).max(w), h),
    }
}

/// The H.264 encoders, the best first.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Enc {
    /// The NVIDIA card, called from here (linux_nvenc.rs): recovery frames.
    Nvenc,
    /// The processor, called from here (linux_h264.rs): recovery frames, on trial.
    OpenH264,
    /// The NVIDIA card through GStreamer.
    Nv,
    /// AMD and Intel.
    Va,
    X264,
}

impl Enc {
    /// Called by the pulling thread, not a part of the GStreamer pipeline.
    fn by_hand(self) -> bool {
        matches!(self, Enc::Nvenc | Enc::OpenH264)
    }
    /// This computer has what it needs.
    fn here(self) -> bool {
        let all = |names: &[&str]| names.iter().all(|e| gst::has_element(e));
        match self {
            Enc::Nvenc => linux_nvenc::available(),
            Enc::OpenH264 => linux_h264::available(),
            Enc::Nv => all(&["nvh264enc", "glupload", "glcolorconvert", "glcolorscale"]),
            Enc::Va => all(&["vah264enc", "vapostproc"]),
            Enc::X264 => true,
        }
    }
    fn make(self, w: u32, h: u32, fps: u32, kbps: u32) -> Option<Box<dyn RefEncoder>> {
        match self {
            Enc::Nvenc => Some(Box::new(linux_nvenc::Encoder::new(w, h, fps, kbps)?)),
            Enc::OpenH264 => Some(Box::new(linux_h264::Encoder::new(w, h, fps, kbps)?)),
            _ => None,
        }
    }
}

type Make = Box<dyn Fn(Enc, u32, u32, u32, u32) -> Option<Box<dyn RefEncoder>> + Send + Sync>;

/// Which encoder is used: the first one that has not failed in this process.
struct Encoders {
    order: Vec<Enc>,
    out: Mutex<Out>,
    make: Make,
    /// how long an encoder may take to be made, and for a frame (~200 ms and ~4 ms when all is well)
    limits: (Duration, Duration),
}

#[derive(Default)]
struct Out {
    /// not used again in this process
    failed: Vec<Enc>,
    /// did not answer in time; back when they do
    silent: Vec<Enc>,
    /// how many times that happened
    times: u32,
}

impl Encoders {
    /// want: IPD_ENCODER=nvenc|openh264|nv|va|x264, the one to begin with.
    fn new(want: &str, here: impl Fn(Enc) -> bool, make: Make) -> Encoders {
        let order: &[Enc] = match want {
            "" | "nvenc" => &[Enc::Nvenc, Enc::Nv, Enc::Va],
            "openh264" => &[Enc::OpenH264, Enc::Nvenc, Enc::Nv, Enc::Va],
            "nv" => &[Enc::Nv, Enc::Va],
            "va" => &[Enc::Va],
            _ => &[],
        };
        Encoders { order: order.iter().copied().filter(|&e| here(e)).collect(), out: Mutex::default(), make, limits: (Duration::from_secs(5), Duration::from_secs(2)) }
    }
    /// This computer's.
    fn real() -> Arc<Encoders> {
        static E: OnceLock<Arc<Encoders>> = OnceLock::new();
        E.get_or_init(|| Arc::new(Encoders::new(&std::env::var("IPD_ENCODER").unwrap_or_default(), Enc::here, Box::new(Enc::make)))).clone()
    }
    fn now(&self) -> Enc {
        let out = self.out();
        self.order.iter().copied().find(|e| !out.failed.contains(e) && !out.silent.contains(e)).unwrap_or(Enc::X264)
    }
    /// Not used again in this process.
    fn failed(&self, e: Enc, why: &str) {
        self.out().failed.push(e);
        eprintln!("capture: the encoder {e:?} failed ({why}) — going on with {:?}", self.now());
    }
    fn out(&self) -> std::sync::MutexGuard<'_, Out> {
        self.out.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Those that hang together: both ways to the NVIDIA card go through its driver.
    fn same_driver(e: Enc) -> Vec<Enc> {
        if e == Enc::Nvenc { vec![Enc::Nvenc, Enc::Nv] } else { vec![e] }
    }
    /// No answer: the driver is busy or hangs, which looks the same. Not used until it answers; after a second time not at all.
    fn silent(&self, e: Enc) {
        let again = {
            let mut o = self.out();
            o.times += 1;
            let again = o.times > 1;
            if again { &mut o.failed } else { &mut o.silent }.extend(Self::same_driver(e));
            again
        };
        eprintln!("capture: the encoder {e:?} does not answer{} — going on with {:?}", if again { " again" } else { "" }, self.now());
    }
    /// It has answered after all.
    fn answered(&self, e: Enc) {
        self.out().silent.retain(|x| !Self::same_driver(e).contains(x));
        eprintln!("capture: the encoder {e:?} was busy and has answered: {:?} from the next change of quality or connection on", self.now());
    }
}

/// The encoder as a part of the pipeline. NVENC takes ~3.5 ms for upload, scaling and encoding, VA-API ~12.5 ms on a Radeon 680M.
fn encoder_chain(kind: Enc, p: &StreamParams) -> String {
    let gop = (p.fps * 60).min(1024); // vah264enc allows at most 1024
    if kind == Enc::Nv {
        // scaled on the GPU through OpenGL (on the NVIDIA card, like the encoder); RGBA goes into NVENC
        // as is (it converts to YUV itself); no B-frames, a frame comes out as soon as it went in
        format!(
            "glupload ! glcolorconvert ! glcolorscale ! video/x-raw(memory:GLMemory),width={w},height={h},format=RGBA ! \
             nvh264enc name=enc preset=p1 tune=ultra-low-latency zerolatency=true bframes=0 gop-size={gop} \
             rc-mode=vbr bitrate={kbps} vbv-buffer-size={cpb} qp-min-i=22 qp-min-p=22 ! video/x-h264,profile=high",
            w = p.width, h = p.height, kbps = p.bitrate_kbps, cpb = p.bitrate_kbps / 2
        )
    } else if kind == Enc::Va {
        // no B-frames, one reference: the iPad shows each frame as soon as it is decoded
        format!(
            "vapostproc ! video/x-raw(memory:VAMemory),width={w},height={h},format=NV12 ! \
             vah264enc name=enc b-frames=0 ref-frames=1 key-int-max={gop} rate-control=vbr bitrate={kbps} min-qp=22 \
             cpb-size={cpb} target-usage=7 min-force-key-unit-interval=0",
            w = p.width, h = p.height, kbps = p.bitrate_kbps, cpb = p.bitrate_kbps / 2
        )
    } else {
        format!(
            "videoconvert ! videoscale ! video/x-raw,width={w},height={h},format=NV12 ! \
             x264enc name=enc tune=zerolatency speed-preset=ultrafast bframes=0 key-int-max={gop} bitrate={kbps} \
             vbv-buf-capacity=500 ! video/x-h264,profile=high",
            w = p.width, h = p.height, kbps = p.bitrate_kbps
        )
    }
}

/// Where the frames from linux_pw.c enter the pipeline, at most fps a second (the framerate in the caps is what the encoder
/// spreads the bitrate over). A frame that finds the encoder busy replaces the queued one.
fn frames_in(w: u32, h: u32, fps: u32) -> String {
    format!(
        "appsrc name=src is-live=true format=time do-timestamp=true max-buffers=1 leaky-type=downstream \
         caps=video/x-raw,format=BGRx,width={w},height={h},framerate={fps}/1"
    )
}

/// The picture at the stream's size for these encoders: scaled by any graphics card through OpenGL, without one on the processor.
fn raw_chain(w: u32, h: u32) -> String {
    let out = "video/x-raw,format=I420,colorimetry=bt709";
    if ["glupload", "glcolorconvert", "glcolorscale", "gldownload"].iter().all(|e| gst::has_element(e)) {
        format!(
            "glupload ! glcolorconvert ! glcolorscale ! video/x-raw(memory:GLMemory),width={w},height={h},format=RGBA ! \
             glcolorconvert name=enc ! video/x-raw(memory:GLMemory),format=I420,colorimetry=bt709 ! gldownload ! {out}"
        )
    } else {
        format!("videoconvertscale name=enc ! {out},width={w},height={h}")
    }
}

/// What the session asks of the encoder on the processor; the thread that encodes takes it before the next frame.
#[derive(Default)]
struct Asked {
    key: AtomicBool,
    recovery: AtomicBool,
    shown: Mutex<Vec<i64>>,
    /// the iPad has a picture to go on from
    can_recover: AtomicBool,
}

impl Asked {
    fn recovery(&self) -> bool {
        let can = self.can_recover.load(Ordering::SeqCst) && !self.key.load(Ordering::SeqCst);
        if can { &self.recovery } else { &self.key }.store(true, Ordering::SeqCst);
        can
    }
    /// A picture with all that was asked for.
    fn job(&self, yuv: Vec<u8>, ms: i64, kbps: u32) -> Job {
        let shown = std::mem::take(&mut *self.shown.lock().unwrap_or_else(|e| e.into_inner()));
        Job { yuv, ms, kbps, shown, recovery: self.recovery.swap(false, Ordering::SeqCst), key: self.key.swap(false, Ordering::SeqCst) }
    }
}

impl Display for LinuxDisplay {
    fn start_stream(&self, p: &StreamParams, sink: Arc<Sink>) -> Result<Box<dyn Stream>> {
        let (fps, params) = (self.s.refresh.max(p.fps), *p);
        let describe = move |kind: Enc, kbps: u32, (width, height): (u32, u32), px: (u32, u32)| {
            let (cw, ch) = canvas(px, (width, height));
            let rest = if kind.by_hand() {
                format!("{} ! appsink name=sink sync=false max-buffers=1 drop=true", raw_chain(width, height))
            } else {
                format!(
                    "{} ! h264parse ! video/x-h264,stream-format=avc,alignment=au ! appsink name=sink sync=false max-buffers=4",
                    encoder_chain(kind, &StreamParams { bitrate_kbps: kbps, width, height, ..params })
                )
            };
            format!("{} ! {rest}", frames_in(cw, ch, fps))
        };
        let start = || {
            let source = {
                let n = self.s.shown();
                PwSource { node: n.cast.node, w: n.px.0, h: n.px.1, fps, screen: n.mirror.is_some() }
            };
            Ok::<_, anyhow::Error>((Arc::new(Capture::start(Encoders::real(), Box::new(describe), source, p.bitrate_kbps, (p.width, p.height))?), source))
        };
        let mut before = snapshot(&self.s.conn);
        let new = {
            let n = self.s.shown();
            n.mirror.is_none() && still_listed(n.monitor.clone(), &before.connectors).is_none()
        };
        let mut placing = if new { Some(place_when_it_appears(&self.s, &before)?) } else { None };
        let (capture, source) = match start() {
            Err(e) if self.s.shown().mirror.is_some() => {
                // a second display is better than no session at all
                eprintln!("mirroring: {e:#} — a second display instead");
                before = snapshot(&self.s.conn);
                let cast = Arc::new(open_cast(&self.s.conn, &self.s.dead, None)?);
                let old = std::mem::replace(&mut *self.s.shown(), Shown { cast, mirror: None, px: self.s.virt, monitor: None });
                drop(old);
                placing = Some(place_when_it_appears(&self.s, &before)?);
                start()?
            }
            r => r?,
        };
        let mirror = source.screen;
        let logical = Arc::new(Mutex::new((source.w as f64, source.h as f64)));
        if mirror {
            follow_mirror(&self.s, &capture, &logical);
        } else {
            place_virtual(&self.s, before, placing, &capture, &logical)?;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let pull = {
            let (capture, stop, dead) = (capture.clone(), stop.clone(), self.s.dead.clone());
            std::thread::Builder::new().name("ipd-video".into()).spawn(move || pull_video(&capture, &sink, &stop, &dead))?
        };
        let input = Input { s: self.s.clone(), held: Mutex::new(Vec::new()) };
        let watch = {
            let (s, stop, logical, capture) = (self.s.clone(), stop.clone(), logical.clone(), capture.clone());
            std::thread::Builder::new().name("ipd-scale".into()).spawn(move || watch_monitors(&s, &capture, &logical, &stop))?
        };
        Ok(Box::new(LinuxStream { s: self.s.clone(), capture, stop, threads: Mutex::new(vec![pull, watch]), input, scroll_away: AtomicBool::new(false), logical, view: Mutex::new((p.width, p.height)) }))
    }
    fn describe(&self) -> String {
        let n = self.s.shown();
        match &n.mirror {
            Some(c) => format!("none, mirroring {c} {}x{} px, PipeWire node {}", n.px.0, n.px.1, n.cast.node),
            None => format!("Mutter virtual monitor {}x{} px (scale {}), PipeWire node {}", n.px.0, n.px.1, self.s.scale, n.cast.node),
        }
    }
}

/// Gives a new virtual monitor its scale and the others back theirs the moment it appears, while the capture still
/// waits for its first frame. Mutter gives every monitor its default scale when it comes (see Snapshot), and until
/// that is undone the computer's own screen is seen at a wrong scale: 0.5 s when this waited for the capture.
type Placing = std::thread::JoinHandle<Result<(String, f64)>>;
fn place_when_it_appears(s: &Screens, before: &Snapshot) -> Result<Placing> {
    let (conn, before, scale) = (s.conn.clone(), before.clone(), s.scale);
    Ok(std::thread::Builder::new().name("ipd-place".into()).spawn(move || setup_monitor(&conn, &before, scale))?)
}

/// The virtual monitor is there once the capture runs: gives it its scale and place (or finds it as the
/// last stream left it). `before`: the layout without it.
fn place_virtual(s: &Screens, before: Snapshot, placing: Option<Placing>, capture: &Capture, logical: &Mutex<(f64, f64)>) -> Result<()> {
    let kept = still_listed(s.shown().monitor.clone(), &connectors(&s.conn));
    let (connector, before, scale) = match kept {
        Some((c, b)) => {
            let k = scale_of(&s.conn, &c).unwrap_or(1.0);
            eprintln!("virtual monitor {c} kept at scale {k}");
            (c, b, k)
        }
        None => {
            let (c, k) = match placing {
                Some(t) => t.join().unwrap_or_else(|_| bail!("the thread that places the virtual monitor panicked"))?,
                None => setup_monitor(&s.conn, &before, s.scale)?,
            };
            eprintln!("virtual monitor {c} at scale {k}");
            (c, before, k)
        }
    };
    *OURS.lock().unwrap_or_else(|e| e.into_inner()) = connector.clone();
    s.shown().monitor = Some((connector, before));
    // pointer coordinates are in the monitor's logical size
    *logical.lock().unwrap_or_else(|e| e.into_inner()) = (s.virt.0 as f64 / scale, s.virt.1 as f64 / scale);
    // after a monitor reconfiguration Mutter hardly sends frames to a stream that was already
    // connected; a fresh connection gets the full rate again
    capture.restart();
    Ok(())
}

/// The mirrored monitor's size and scale as they are now.
fn follow_mirror(s: &Screens, capture: &Capture, logical: &Mutex<(f64, f64)>) {
    let Some(c) = s.shown().mirror.clone() else { return };
    let Some((px, pt)) = display_state(&s.conn).ok().and_then(|st| geometry(&st, &c)) else { return };
    *logical.lock().unwrap_or_else(|e| e.into_inner()) = pt;
    let mut n = s.shown();
    if n.mirror.as_deref() == Some(&c) && n.px != px {
        n.px = px;
        capture.set_source(n.cast.node, px, true);
    }
}

/// Mutter may rebuild the layout (another monitor plugged in, the lid closed, settings changed): put the
/// virtual monitor's scale back, and reconnect the capture after every reconfiguration.
fn watch_monitors(s: &Screens, capture: &Capture, logical: &Mutex<(f64, f64)>, stop: &AtomicBool) {
    let want = s.scale as f64;
    let mut serial = display_state(&s.conn).map(|s| s.0).unwrap_or(0);
    let mut wrong_since: Option<Instant> = None;
    while !stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(250));
        let Ok(state) = display_state(&s.conn) else { continue };
        if state.0 != serial {
            serial = state.0;
            eprintln!("monitor configuration changed — reconnecting the capture");
            follow_mirror(s, capture, logical);
            capture.restart();
        }
        let Some((connector, before)) = s.shown().monitor.clone() else { continue };
        let Some(k) = state.2.iter().find(|l| l.5.iter().any(|m| m.0 == connector)).map(|l| l.2) else { continue };
        *logical.lock().unwrap_or_else(|e| e.into_inner()) = (s.virt.0 as f64 / k, s.virt.1 as f64 / k);
        if (k - want).abs() < 0.01 {
            wrong_since = None;
            continue;
        }
        // act only on a wrong scale that lasts (Mutter passes through intermediate states)
        let since = *wrong_since.get_or_insert_with(Instant::now);
        if since.elapsed() > Duration::from_secs(1) {
            eprintln!("HiDPI: {connector} went to scale {k}, restoring {want}");
            if let Err(e) = apply_scale(&s.conn, &state, &connector, want, &before) {
                eprintln!("HiDPI: {e:#}");
            }
            wrong_since = Some(Instant::now() + Duration::from_secs(4)); // at most every 5 s
        }
    }
}

type Describe = Box<dyn Fn(Enc, u32, (u32, u32), (u32, u32)) -> String + Send + Sync>;

/// The capture + encoder pipeline, rebuilt on demand (see restart).
struct Capture {
    encoders: Arc<Encoders>,
    /// the pipeline for an encoder, a bitrate (kbit/s), a stream size and the monitor's size
    describe: Describe,
    /// the monitor's stream; a change is taken up by the next rebuild
    source: Mutex<PwSource>,
    /// the stream's size; a change is taken up by the next rebuild
    size: Mutex<(u32, u32)>,
    kbps: std::sync::atomic::AtomicU32,
    /// the bitrate the encoder has now, and when it was set
    applied: Mutex<(u32, Instant)>,
    cur: Mutex<Running>,
    /// set by restart(), acted on by the pulling thread between frames
    rebuild: AtomicBool,
    /// another monitor is being shown: a source that fails meanwhile is the switch's matter
    switching: AtomicBool,
    /// the encoder was left hanging: closing its pipeline could hang too
    hung: AtomicBool,
    asked: Asked,
}

struct Running {
    // the PipeWire stream goes first (fields drop in order): it pushes into the pipeline
    pw: PwStream,
    pipe: Arc<Pipeline>,
    enc: Arc<Element>,
    sink: Arc<Element>,
    kind: Enc,
    /// the pipeline gives raw pictures of this size and the pulling thread encodes them (linux_h264.rs)
    soft: Option<(u32, u32, u32)>,
    /// the PipeWire node it shows
    node: u32,
    /// goes after the pipeline
    _keep: Option<linux_nvenc::Keep>,
}

/// GStreamer's NVENC falls under the same rule as ours (linux_nvenc.rs FIRST).
fn pipeline(kind: Enc, desc: &str) -> Result<(Arc<Pipeline>, Option<linux_nvenc::Keep>)> {
    let keep = if kind == Enc::Nv { linux_nvenc::keep() } else { None };
    Ok((Arc::new(Pipeline::launch(desc)?), keep))
}

#[derive(Clone, Copy)]
struct PwSource {
    node: u32,
    w: u32,
    h: u32,
    fps: u32,
    /// a monitor of the computer: its frames may exist only in the graphics card (linux_gl.c)
    screen: bool,
}

#[repr(C)]
struct IpdPw {
    _p: [u8; 0],
}
#[cfg(test)]
#[repr(C)]
#[derive(Default)]
struct IpdPace {
    next: u64,
    came: u64,
    shifted: u64,
    waiting: u32,
}
type EmitFn = extern "C" fn(ctx: *mut std::ffi::c_void, pw: *mut IpdPw, w: i32, h: i32);
extern "C" {
    fn ipd_pw_start(node: u32, w: i32, h: i32, fps: i32, screen: i32, emit: EmitFn, ctx: *mut std::ffi::c_void, timeout_ms: i32, err: *mut u8, errlen: usize) -> *mut IpdPw;
    fn ipd_pw_stop(p: *mut IpdPw);
    fn ipd_pw_failed(p: *mut IpdPw) -> i32;
    fn ipd_pw_kick(p: *mut IpdPw);
    fn ipd_pw_cursor_left(p: *mut IpdPw) -> i32;
    #[cfg(test)]
    fn ipd_pace_came(p: *mut IpdPace, now: u64, interval: u64) -> u64;
    #[cfg(test)]
    fn ipd_pace_sent(p: *mut IpdPace, now: u64, interval: u64);
    #[cfg(test)]
    fn ipd_pw_fits(offset: u64, stride: i64, h: i64, row: u64, size: u64) -> i32;
    fn ipd_pw_compose(p: *mut IpdPw, dst: *mut u8, stride: i32, w: i32, h: i32);
}

/// What the PipeWire thread pushes into: the pipeline's appsrc and the size its caps say.
struct EmitCtx {
    appsrc: Arc<Element>,
    size: Mutex<(u32, u32)>,
    fps: u32,
    /// the stream's size: its shape is the picture's
    stream: (u32, u32),
}

extern "C" fn on_emit(ctx: *mut std::ffi::c_void, pw: *mut IpdPw, w: i32, h: i32) {
    let c = unsafe { &*(ctx as *const EmitCtx) };
    let (w, h) = canvas((w as u32, h as u32), c.stream);
    {
        let mut s = c.size.lock().unwrap_or_else(|e| e.into_inner());
        if *s != (w, h) {
            *s = (w, h);
            c.appsrc.set_caps(&format!("video/x-raw,format=BGRx,width={w},height={h},framerate={}/1", c.fps));
        }
    }
    c.appsrc.push_with(w as usize * h as usize * 4, |dst| unsafe { ipd_pw_compose(pw, dst, w as i32 * 4, w as i32, h as i32) });
}

/// A PipeWire connection to the virtual monitor (linux_pw.c), stopped on drop.
struct PwStream {
    p: *mut IpdPw,
    ctx: *mut EmitCtx,
}
unsafe impl Send for PwStream {}
unsafe impl Sync for PwStream {}

impl PwStream {
    fn start(s: PwSource, appsrc: Arc<Element>, stream: (u32, u32)) -> Result<PwStream> {
        let ctx = Box::into_raw(Box::new(EmitCtx { appsrc, size: Mutex::new(canvas((s.w, s.h), stream)), fps: s.fps, stream }));
        if cfg!(test) && s.node == 0 {
            return Ok(PwStream { p: std::ptr::null_mut(), ctx }); // tests have no virtual monitor to connect to
        }
        let mut err = [0u8; 256];
        let p = unsafe { ipd_pw_start(s.node, s.w as i32, s.h as i32, s.fps as i32, s.screen as i32, on_emit, ctx as *mut _, 5000, err.as_mut_ptr(), err.len()) };
        if p.is_null() {
            drop(unsafe { Box::from_raw(ctx) });
            let n = err.iter().position(|&b| b == 0).unwrap_or(err.len());
            bail!("PipeWire: {}", String::from_utf8_lossy(&err[..n]));
        }
        Ok(PwStream { p, ctx })
    }
    fn failed(&self) -> bool {
        unsafe { ipd_pw_failed(self.p) != 0 }
    }
    fn kick(&self) {
        unsafe { ipd_pw_kick(self.p) }
    }
}

impl Drop for PwStream {
    fn drop(&mut self) {
        unsafe {
            ipd_pw_stop(self.p); // joins the PipeWire thread (NULL: stopped already): no callback runs after this
            drop(Box::from_raw(self.ctx));
        }
    }
}

/// The picture did not come (the encoder is not to blame).
fn source_error(e: &anyhow::Error) -> bool {
    e.to_string().starts_with("PipeWire: ")
}

impl Capture {
    fn launch(encoders: &Encoders, describe: &Describe, source: PwSource, kbps: u32, size: (u32, u32)) -> Result<Running> {
        loop {
            let kind = encoders.now();
            match Self::launch_with(kind, &describe(kind, kbps, size, (source.w, source.h)), source, size) {
                Err(e) if kind != Enc::X264 && !source_error(&e) => encoders.failed(kind, &format!("{e:#}")),
                r => return r,
            }
        }
    }
    fn launch_with(kind: Enc, desc: &str, source: PwSource, size: (u32, u32)) -> Result<Running> {
        let (pipe, keep) = pipeline(kind, desc)?;
        let enc = Arc::new(pipe.by_name("enc").ok_or_else(|| anyhow!("no encoder element"))?);
        let sink = Arc::new(pipe.by_name("sink").ok_or_else(|| anyhow!("no appsink"))?);
        let src = Arc::new(pipe.by_name("src").ok_or_else(|| anyhow!("no appsrc"))?);
        // no waiting for PLAYING: the sink prerolls only on the first frame, which comes from PipeWire next
        pipe.play(Duration::ZERO)?;
        let pw = PwStream::start(source, src, size)?;
        Ok(Running { pw, pipe, enc, sink, kind, soft: kind.by_hand().then_some((size.0, size.1, source.fps)), node: source.node, _keep: keep })
    }
    fn start(encoders: Arc<Encoders>, describe: Describe, source: PwSource, kbps: u32, size: (u32, u32)) -> Result<Capture> {
        let r = Self::launch(&encoders, &describe, source, kbps, size)?;
        Ok(Capture {
            encoders,
            describe,
            source: Mutex::new(source),
            size: Mutex::new(size),
            kbps: kbps.into(),
            applied: Mutex::new((kbps, Instant::now())),
            cur: Mutex::new(r),
            rebuild: AtomicBool::new(false),
            switching: AtomicBool::new(false),
            hung: AtomicBool::new(false),
            asked: Asked::default(),
        })
    }
    fn restart(&self) {
        self.rebuild.store(true, Ordering::SeqCst);
    }
    /// Shows another monitor's stream, or the same monitor at another size.
    fn set_source(&self, node: u32, (w, h): (u32, u32), screen: bool) {
        {
            let mut s = self.source.lock().unwrap_or_else(|e| e.into_inner());
            *s = PwSource { node, w, h, screen, ..*s };
        }
        self.restart();
    }
    /// Waits until the running pipeline shows this node.
    fn shows(&self, node: u32, within: Duration) -> bool {
        let t = Instant::now();
        loop {
            if self.cur.lock().unwrap_or_else(|e| e.into_inner()).node == node {
                return true;
            }
            if t.elapsed() >= within {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20)); // the pulling thread rebuilds
        }
    }
    /// The cursor has moved from the monitor shown to another one (false while that is not known).
    fn cursor_left(&self) -> bool {
        self.cur.try_lock().is_ok_and(|r| unsafe { ipd_pw_cursor_left(r.pw.p) != 0 })
    }
    /// A new stream size: the encoder is made anew (NVENC ~30 ms), the virtual monitor and the session stay.
    fn resize(&self, width: u32, height: u32) {
        *self.size.lock().unwrap_or_else(|e| e.into_inner()) = (width, height); // before the flag: the rebuild reads it after
        self.restart();
    }
    /// Hands the target bitrate to the encoder. VA-API encoders restart their sequence (a full
    /// keyframe) on every change, which on Wi-Fi feeds the congestion the change reacts to; so
    /// there small changes wait for a keyframe that is sent anyway, and only a sharp drop (40%+)
    /// goes through at once, at most every 3 s. x264 changes the rate in place.
    fn apply_bitrate(&self, keyframe_coming: bool) {
        // the lock order is cur, then applied, as in maybe_rebuild (the other way round the two hung)
        let r = self.cur.lock().unwrap_or_else(|e| e.into_inner());
        let mut a = self.applied.lock().unwrap_or_else(|e| e.into_inner());
        let want = self.kbps.load(Ordering::SeqCst);
        if a.0 == want || r.soft.is_some() {
            return; // (the thread that encodes sees the new rate itself)
        }
        let sharp_drop = (want as u64) * 100 <= (a.0 as u64) * 60 && a.1.elapsed() > Duration::from_secs(3);
        if r.kind == Enc::Va && !keyframe_coming && !sharp_drop {
            return;
        }
        r.enc.set_uint("bitrate", want);
        *a = (want, Instant::now());
    }
    /// The PipeWire stream died (the monitor went away, PipeWire restarted).
    fn source_failed(&self) -> bool {
        let r = self.cur.lock().unwrap_or_else(|e| e.into_inner());
        !r.pw.p.is_null() && r.pw.failed()
    }
    /// Sends the current picture again now (an asked-for keyframe needs a frame to encode).
    fn kick(&self) {
        let r = self.cur.lock().unwrap_or_else(|e| e.into_inner());
        if !r.pw.p.is_null() {
            r.pw.kick();
        }
    }
    fn soft(&self) -> Option<(u32, u32, u32)> {
        self.cur.lock().unwrap_or_else(|e| e.into_inner()).soft
    }
    fn kind(&self) -> Enc {
        self.cur.lock().unwrap_or_else(|e| e.into_inner()).kind
    }
    fn running(&self) -> (Arc<Pipeline>, Arc<Element>, Arc<Element>) {
        let r = self.cur.lock().unwrap_or_else(|e| e.into_inner());
        (r.pipe.clone(), r.enc.clone(), r.sink.clone())
    }
    /// Replaces the pipeline if a restart was asked for; the old one stops first (one consumer at a time).
    fn maybe_rebuild(&self) {
        if !self.rebuild.swap(false, Ordering::SeqCst) {
            return;
        }
        let mut r = self.cur.lock().unwrap_or_else(|e| e.into_inner());
        // one consumer at a time: the old connection goes before the new one is made
        unsafe { ipd_pw_stop(std::mem::replace(&mut r.pw.p, std::ptr::null_mut())) };
        let hung = self.hung.load(Ordering::SeqCst);
        if !hung {
            let _ = r.pipe.set_null();
        }
        let kbps = self.kbps.load(Ordering::SeqCst);
        let size = *self.size.lock().unwrap_or_else(|e| e.into_inner());
        let source = *self.source.lock().unwrap_or_else(|e| e.into_inner());
        match Self::launch(&self.encoders, &self.describe, source, kbps, size) {
            Ok(n) => {
                let old = std::mem::replace(&mut *r, n);
                if hung {
                    self.hung.store(false, Ordering::SeqCst);
                    let _ = std::thread::Builder::new().name("ipd-close".into()).spawn(move || drop(old));
                }
                *self.applied.lock().unwrap_or_else(|e| e.into_inner()) = (kbps, Instant::now());
            }
            Err(e) => {
                eprintln!("capture: reconnect failed: {e:#}");
                self.rebuild.store(true, Ordering::SeqCst); // try again on the next round
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        give_memory_back();
    }
}

/// The C library keeps what a thread has freed for the next one, up to 20-40 MB (buffers of whole pictures) for each of a dozen
/// threads: the host grew with every connection. In a second, when what is ending has ended, it goes back to the system.
fn give_memory_back() {
    extern "C" {
        fn malloc_trim(pad: usize) -> i32;
    }
    static ASKED: AtomicBool = AtomicBool::new(false);
    if ASKED.swap(true, Ordering::SeqCst) {
        return;
    }
    let t = std::thread::Builder::new().name("ipd-memory".into()).spawn(|| {
        std::thread::sleep(Duration::from_secs(1));
        ASKED.store(false, Ordering::SeqCst);
        let t = Instant::now();
        unsafe { malloc_trim(0) };
        if cfg!(test) {
            println!("memory given back in {:.1} ms", t.elapsed().as_secs_f64() * 1000.0);
        }
    });
    if t.is_err() {
        ASKED.store(false, Ordering::SeqCst);
    }
}

fn pull_video(capture: &Capture, sink: &Sink, stop: &AtomicBool, dead: &AtomicBool) {
    let mut last_cfg: Option<(Vec<u8>, Vec<u8>)> = None;
    let mut force_key = false;
    let mut failing_since: Option<Instant> = None;
    let mut detached = false;
    let mut soft: Option<Guarded> = None;
    // frames that failed, and good ones since: an encoder that fails is made anew once (the card may have slept), then another is taken
    const TRIES: u32 = 3;
    let (mut bad, mut good) = (0, 0);
    // the same for a pipeline that breaks on the way: how many times, and frames since
    let (mut broken, mut whole) = (0, 0);
    let started = Instant::now();
    let mut watched = false;
    while !stop.load(Ordering::SeqCst) {
        let now = sink.attached();
        if std::mem::replace(&mut watched, now) && !now {
            give_memory_back(); // a session has ended
        }
        if dead.load(Ordering::SeqCst) {
            // end the session (its frame queue closes) so the iPad reconnects to a new display; a
            // moment first, so the session can tell the iPad the screen sleeps (it checks every 100 ms)
            if !detached {
                detached = true;
                std::thread::sleep(Duration::from_millis(300));
            }
            sink.detach();
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        if capture.rebuild.load(Ordering::SeqCst) {
            capture.maybe_rebuild();
            soft = None;
            force_key = true; // a new encoder starts with a keyframe anyway; make sure the session sees it
            // the stream itself is gone when it cannot be reconnected for a while
            if capture.rebuild.load(Ordering::SeqCst) {
                if capture.switching.load(Ordering::SeqCst) {
                    failing_since = None;
                } else if failing_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(2) {
                    eprintln!("capture: the monitor's stream is gone");
                    dead.store(true, Ordering::SeqCst);
                }
                continue;
            }
            failing_since = None;
        }
        // nobody is watching: the moment to go back to an encoder that was only busy
        if !sink.attached() && capture.encoders.now() != capture.kind() {
            capture.restart();
            continue;
        }
        if capture.source_failed() {
            eprintln!("capture: the PipeWire stream failed — reconnecting");
            capture.restart();
            continue;
        }
        let (pipe, _enc, appsink) = capture.running();
        let Some(s) = appsink.pull(Duration::from_millis(100)) else {
            let why = pipe.error().or_else(|| appsink.is_eos().then(|| "the stream ended".into()));
            if let Some(e) = why {
                let kind = capture.kind();
                (broken, whole) = (broken + 1, 0);
                eprintln!("capture: {e}");
                if kind != Enc::X264 && broken >= 2 {
                    broken = 0;
                    capture.encoders.failed(kind, "its pipeline");
                } else if broken > 3 {
                    eprintln!("capture: no encoder works, ending the session"); // the iPad connects again, to a new display
                    dead.store(true, Ordering::SeqCst);
                    continue;
                }
                std::thread::sleep(Duration::from_millis(50));
                capture.restart();
            }
            continue;
        };
        if let Some(cfg) = s.codec_data().as_deref().and_then(gst::parse_avcc) {
            last_cfg = Some(cfg);
        }
        let Some((mut data, pts, mut keyframe)) = s.read() else { continue };
        whole += 1;
        if whole >= 60 {
            broken = 0;
        }
        let (mut ltr, mut recovery) = (None, false);
        if let Some((w, h, fps)) = capture.soft() {
            let kbps = capture.kbps.load(Ordering::SeqCst);
            let (kind, was) = (capture.kind(), bad);
            let (to_make, limit) = capture.encoders.limits;
            let mut fault = None;
            if soft.is_none() {
                capture.asked.can_recover.store(false, Ordering::SeqCst);
                let (a, b) = (capture.encoders.clone(), capture.encoders.clone());
                let (g, f) = Guarded::start(move || (a.make)(kind, w, h, fps, kbps), kbps, to_make, limit, move || b.answered(kind));
                if f == Some(Fault::Failed) {
                    bad += TRIES;
                }
                fault = f;
                soft = Some(g);
            }
            let mut f = None;
            if let (Some(g), None) = (&soft, &fault) {
                match g.encode(capture.asked.job(std::mem::take(&mut data), started.elapsed().as_millis() as i64, kbps)) {
                    Ok(d) => {
                        capture.asked.can_recover.store(d.can_recover, Ordering::SeqCst);
                        if d.frame.is_some() {
                            last_cfg = d.config;
                        } else {
                            bad += 1;
                        }
                        f = d.frame;
                    }
                    Err(Fault::Failed) => bad += TRIES, // its thread is gone
                    Err(e) => fault = Some(e),
                }
            }
            if fault == Some(Fault::Silent) {
                (bad, good) = (0, 0);
                capture.encoders.silent(kind); // before it is left: it may answer at once
                if let Some(g) = soft.take() {
                    g.leave();
                }
                capture.hung.store(true, Ordering::SeqCst);
                capture.restart();
                continue;
            }
            let Some(f) = f else {
                good = 0;
                if bad / TRIES > was / TRIES {
                    soft = None;
                }
                if bad >= 2 * TRIES {
                    bad = 0;
                    capture.encoders.failed(kind, &format!("{w}x{h}"));
                    capture.restart();
                } else {
                    capture.kick(); // a screen that stands still has no next frame
                }
                continue;
            };
            good += 1;
            if good >= 60 {
                bad = 0;
            }
            (data, keyframe, ltr, recovery) = (f.data, f.keyframe, f.ltr, f.recovery);
        }
        if force_key && !keyframe {
            continue; // frames of the old encoder's GOP are useless to the decoder now
        }
        force_key = false;
        // SPS/PPS before every keyframe: a session may attach to a running pipeline at any moment,
        // and the iPad builds its decoder from them (they are not repeated inside the frames)
        if keyframe {
            if let Some((sps, pps)) = &last_cfg {
                sink.push_config(Event::Config { sps: sps.clone(), pps: pps.clone() });
            }
        }
        // age of the frame: pipeline running time now minus its timestamp (taken when PipeWire handed it over)
        let age_us = match (pts, pipe.running_time()) {
            (pts, Some(now)) if pts != gst::CLOCK_TIME_NONE => now.saturating_sub(pts) / 1000,
            _ => 0,
        };
        sink.push_frame(Event::Frame { data, capture_us: now_us().saturating_sub(age_us), keyframe, ltr, recovery });
    }
}

struct LinuxStream {
    s: Arc<Screens>,
    capture: Arc<Capture>,
    stop: Arc<AtomicBool>,
    threads: Mutex<Vec<std::thread::JoinHandle<()>>>,
    input: Input,
    /// the last scroll of the fingers was on another screen (see axis)
    scroll_away: AtomicBool,
    /// the monitor's size in logical pixels (pointer coordinates)
    logical: Arc<Mutex<(f64, f64)>>,
    /// the client's screen: touches are fractions of it, the picture is fitted whole into it
    view: Mutex<(u32, u32)>,
}

/// The iPad's whole screen in the shown monitor's logical pixels: the monitor and the bars around it.
fn whole((lw, lh): (f64, f64), (vw, vh): (u32, u32)) -> (f64, f64) {
    let shape = vw.max(1) as f64 / vh.max(1) as f64;
    (lw.max(lh * shape), lh.max(lw / shape))
}

impl LinuxStream {
    /// Presses or releases a button where the cursor is.
    fn press(&self, action: PointerAction, button: MouseButton) {
        let code = match button {
            MouseButton::Left => BTN_LEFT,
            MouseButton::Right => BTN_RIGHT,
            MouseButton::Middle => BTN_MIDDLE,
        };
        match action {
            PointerAction::Move => {}
            PointerAction::Down => self.input.button(code, true),
            PointerAction::Up => self.input.button(code, false),
        }
    }
    fn logical(&self) -> (f64, f64) {
        *self.logical.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn view(&self) -> (u32, u32) {
        *self.view.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn picture(&self) -> (f64, f64) {
        whole(self.logical(), self.view())
    }
    /// Moves the capture and the input to `next` and ends what was shown before. The old session has to
    /// end first: Mutter sends no frames of a monitor while a virtual one that was streamed is still open.
    fn show(&self, next: Shown) -> Result<()> {
        self.input.release_all(); // the button is held in the session that ends
        let (node, px) = (next.cast.node, next.px);
        self.capture.set_source(node, px, next.mirror.is_some()); // before the old one ends: the pulling thread reconnects to this
        let old = std::mem::replace(&mut *self.s.shown(), next);
        drop(old); // outside the lock: ending a session takes a while
        if !self.capture.shows(node, Duration::from_secs(6)) {
            bail!("the new stream did not start");
        }
        Ok(())
    }
    fn to_mirror(&self) -> Result<()> {
        let ours = self.s.shown().monitor.as_ref().map(|m| m.0.clone());
        self.show(open_mirror(&self.s.conn, &self.s.dead, ours.as_deref())?)?;
        follow_mirror(&self.s, &self.capture, &self.logical);
        self.capture.restart();
        Ok(())
    }
    fn to_virtual(&self) -> Result<()> {
        let before = snapshot(&self.s.conn);
        let cast = Arc::new(open_cast(&self.s.conn, &self.s.dead, None)?);
        let placing = Some(place_when_it_appears(&self.s, &before)?);
        self.show(Shown { cast, mirror: None, px: self.s.virt, monitor: None })?;
        place_virtual(&self.s, before, placing, &self.capture, &self.logical)
    }
}

impl LinuxStream {
    /// Types a character no keyboard layout has (emoji, €, é…) the way GTK and IBus take any character:
    /// Ctrl+Shift+U, its code in hex, Space. Hex letters need a Latin layout (the caller made sure).
    fn unicode_entry(&self, ch: char) {
        for (k, down) in [(KEY_LEFTCTRL, true), (KEY_LEFTSHIFT, true), (KEY_U, true), (KEY_U, false), (KEY_LEFTSHIFT, false), (KEY_LEFTCTRL, false)] {
            self.input.key(k, down);
        }
        for d in format!("{:x}", ch as u32).chars() {
            self.input.call("NotifyKeyboardKeysym", &(d as u32, true));
            self.input.call("NotifyKeyboardKeysym", &(d as u32, false));
        }
        self.input.key(KEY_SPACE, true);
        self.input.key(KEY_SPACE, false);
    }
}

impl Stream for LinuxStream {
    fn alive(&self) -> bool {
        !self.s.dead.load(Ordering::SeqCst)
    }
    fn request_keyframe(&self) {
        if self.capture.soft().is_some() {
            self.capture.asked.key.store(true, Ordering::SeqCst);
        } else {
            // a keyframe is coming anyway: the moment to apply a deferred bitrate for free
            self.capture.apply_bitrate(true);
            self.capture.running().1.force_keyframe();
        }
        self.capture.kick();
    }
    fn request_recovery(&self) -> bool {
        if self.capture.soft().is_none() {
            self.request_keyframe();
            return false;
        }
        let small = self.capture.asked.recovery();
        self.capture.kick();
        small
    }
    fn ack_ltr(&self, token: i64) {
        self.capture.asked.shown.lock().unwrap_or_else(|e| e.into_inner()).push(token);
    }
    fn set_bitrate(&self, kbps: u32) {
        self.capture.kbps.store(kbps, Ordering::SeqCst);
        self.capture.apply_bitrate(false);
    }
    fn resize(&self, width: u32, height: u32) -> bool {
        self.capture.resize(width, height);
        true
    }
    fn pointer(&self, action: PointerAction, button: MouseButton, x: f64, y: f64) {
        let ((lw, lh), (vw, vh)) = (self.logical(), self.view());
        let (x, y) = super::letterbox(x, y, vw, vh, lw, lh);
        // Mutter takes a position on a virtual monitor in points, on a real one in pixels
        let (w, h) = {
            let n = self.s.shown();
            if n.mirror.is_some() { (n.px.0 as f64, n.px.1 as f64) } else { (lw, lh) }
        };
        // just inside the edge: Mutter ignores a position exactly on the far border
        let (x, y) = (x.clamp(0.0, 1.0) * (w - 0.01), y.clamp(0.0, 1.0) * (h - 0.01));
        self.input.motion(x, y);
        self.press(action, button);
    }
    fn relative_pointer(&self) -> bool {
        true
    }
    fn pointer_rel(&self, action: PointerAction, button: MouseButton, dx: f64, dy: f64) {
        // Mutter moves the cursor on from where it is, across all screens, as the computer's own mouse does
        if dx != 0.0 || dy != 0.0 {
            let (lw, lh) = self.picture();
            self.input.call("NotifyPointerMotionRelative", &(dx * lw, dy * lh));
        }
        self.press(action, button);
    }
    fn scroll(&self, dx: f64, dy: f64) {
        self.scroll_phase(dx, dy, ScrollPhase::None);
    }
    fn scroll_phase(&self, dx: f64, dy: f64, phase: ScrollPhase) {
        if let Some(a) = axis(dx, dy, phase, self.picture(), &self.scroll_away, || self.capture.cursor_left()) {
            self.input.call("NotifyPointerAxis", &a);
        }
    }
    fn can_mirror(&self) -> bool {
        true
    }
    fn set_mirror(&self, on: bool) -> bool {
        let mirrored = self.s.shown().mirror.is_some();
        if on == mirrored && !(on && self.mirror_moved()) {
            return on;
        }
        self.capture.switching.store(true, Ordering::SeqCst);
        if let Err(e) = if on { self.to_mirror() } else { self.to_virtual() } {
            eprintln!("{}: {e:#}", if on { "mirroring" } else { "second display" });
            // the capture shows nothing now if the old session has ended: back to what worked
            let node = self.s.cast().node;
            if !self.capture.shows(node, Duration::ZERO) {
                if let Err(e) = if mirrored { self.to_mirror() } else { self.to_virtual() } {
                    eprintln!("going back: {e:#}");
                    self.s.dead.store(true, Ordering::SeqCst); // the next session starts over
                }
            }
        }
        self.capture.switching.store(false, Ordering::SeqCst);
        self.s.shown().mirror.is_some()
    }
    fn mirror_shape(&self) -> Option<(f64, f64)> {
        let n = self.s.shown();
        n.mirror.as_ref().map(|_| (n.px.0 as f64, n.px.1 as f64))
    }
    fn set_view(&self, width: u32, height: u32) {
        *self.view.lock().unwrap_or_else(|e| e.into_inner()) = (width, height);
    }
    fn mirror_moved(&self) -> bool {
        let Some(now) = self.s.shown().mirror.clone() else { return false };
        let Ok(st) = display_state(&self.s.conn) else { return false };
        mirror_target(&st, None, &crate::session::DISPLAY_SWITCH.screen()).is_some_and(|c| c != now)
    }
    fn key_text(&self, text: &str) {
        // the layout is checked once per piece of text and again whenever the kind of letter changes
        let mut layout: Option<Script> = None;
        for ch in text.chars() {
            let need = script_of(ch).or(if layout_types(ch) { None } else { Some(Script::Latin) });
            if let Some(s) = need {
                if layout != Some(s) {
                    ensure_layout(&self.input, s);
                    layout = Some(s);
                }
            }
            if layout_types(ch) {
                if let Some(ks) = keysym(ch) {
                    self.input.call("NotifyKeyboardKeysym", &(ks, true));
                    self.input.call("NotifyKeyboardKeysym", &(ks, false));
                }
            } else {
                self.unicode_entry(ch);
            }
        }
    }
}

// The order of a shortcut (modifiers down, key, modifiers up) is the host's common code (keys.rs).
impl crate::keys::Keys for LinuxStream {
    fn key_code(&self, hid: u16) -> Option<u32> {
        evdev_key(hid)
    }
    fn modifier_code(&self, bit: u8) -> u32 {
        match bit {
            1 => KEY_LEFTCTRL,
            2 => KEY_LEFTSHIFT,
            4 => KEY_LEFTALT,
            _ => KEY_LEFTMETA,
        }
    }
    fn key_event(&self, code: u32, down: bool, _held: u8) {
        self.input.key(code, down);
    }
    // The iPad's three-finger swipes arrive as macOS shortcuts (Ctrl+arrows: desktops, Mission
    // Control, App Exposé); GNOME's own: Super+PageUp/PageDown switch workspaces, Super opens
    // the overview, Super+A the app grid. (Ctrl+arrow typed on the iPad's keyboard bar maps too.)
    fn shortcut(&self, hid: u16, mods: u8) -> (Option<u16>, u8) {
        match (hid, mods) {
            (0x50, 1) => (Some(0x4B), 8), // Ctrl+← → Super+PageUp: previous workspace
            (0x4F, 1) => (Some(0x4E), 8), // Ctrl+→ → Super+PageDown: next workspace
            (0x52, 1) => (None, 8),       // Ctrl+↑ → Super alone: the overview
            (0x51, 1) => (Some(0x04), 8), // Ctrl+↓ → Super+A: the app grid
            other => (Some(other.0), other.1),
        }
    }
}

impl Drop for LinuxStream {
    fn drop(&mut self) {
        self.input.release_all(); // client dropped mid-drag — do not leave a button held down
        self.stop.store(true, Ordering::SeqCst);
        for t in std::mem::take(&mut *self.threads.lock().unwrap_or_else(|e| e.into_inner())) {
            let _ = t.join();
        }
    }
}

// ---------- monitor scale (HiDPI) ----------

const DC_BUS: &str = "org.gnome.Mutter.DisplayConfig";
const DC_PATH: &str = "/org/gnome/Mutter/DisplayConfig";

type MonitorSpec = (String, String, String, String);
type ModeInfo = (String, i32, i32, f64, f64, Vec<f64>, HashMap<String, OwnedValue>);
type MonitorInfo = (MonitorSpec, Vec<ModeInfo>, HashMap<String, OwnedValue>);
type LogicalInfo = (i32, i32, f64, u32, bool, Vec<MonitorSpec>, HashMap<String, OwnedValue>);
type State = (u32, Vec<MonitorInfo>, Vec<LogicalInfo>, HashMap<String, OwnedValue>);

fn display_state(c: &Connection) -> Result<State> {
    Ok(c.call_method(Some(DC_BUS), DC_PATH, Some(DC_BUS), "GetCurrentState", &())?.body().deserialize()?)
}

fn is_current(m: &ModeInfo) -> bool {
    m.6.get("is-current").and_then(|v| bool::try_from(v).ok()).unwrap_or(false)
}

/// The layout before the virtual monitor appeared: Mutter gives the virtual monitor a new serial
/// every time, treats the set of monitors as unknown and resets every screen to its defaults
/// (scale, refresh rate). This is what gets put back.
#[derive(Clone, Default)]
struct Snapshot {
    /// connectors present
    connectors: Vec<String>,
    /// (x, y, scale, transform, primary, [(connector, mode id)])
    logical: Vec<(i32, i32, f64, u32, bool, Vec<(String, String)>)>,
}

fn snapshot(c: &Connection) -> Snapshot {
    let Ok((_, monitors, logical, _)) = display_state(c) else { return Snapshot::default() };
    let mode_of = |conn: &str| monitors.iter().find(|m| m.0 .0 == conn).and_then(|m| m.1.iter().find(|x| is_current(x))).map(|m| m.0.clone());
    Snapshot {
        connectors: monitors.iter().map(|m| m.0 .0.clone()).collect(),
        logical: logical
            .iter()
            .map(|l| (l.0, l.1, l.2, l.3, l.4, l.5.iter().filter_map(|s| Some((s.0.clone(), mode_of(&s.0)?))).collect()))
            .collect(),
    }
}

/// The virtual monitor of the last stream on this display, if Mutter still lists it: then a new stream
/// (another size) reuses it — the monitor lives as long as the display and keeps its name, so waiting
/// for a new connector would wait in vain.
fn still_listed<T>(kept: Option<(String, T)>, now: &[String]) -> Option<(String, T)> {
    kept.filter(|(c, _)| now.contains(c))
}

/// Connectors of all monitors right now (to tell which one the virtual monitor is).
fn connectors(c: &Connection) -> Vec<String> {
    display_state(c).map(|s| s.1.into_iter().map(|m| m.0 .0).collect()).unwrap_or_default()
}

/// Current scale of a monitor's logical monitor.
fn scale_of(c: &Connection, connector: &str) -> Option<f64> {
    let s = display_state(c).ok()?;
    s.2.iter().find(|l| l.5.iter().any(|m| m.0 == connector)).map(|l| l.2)
}

/// (x, y, scale, transform, primary, [(connector, mode id, properties)]), as ApplyMonitorsConfig takes them
type Layout<'a> = Vec<(i32, i32, f64, u32, bool, Vec<(String, String, HashMap<String, Value<'a>>)>)>;

/// The layout that gives the virtual monitor its scale and puts it to the right of the other monitors, which get the
/// settings they had before it appeared (see Snapshot).
fn layout(state: &State, connector: &str, scale: f64, before: &Snapshot) -> Result<Layout<'static>> {
    let (_, monitors, logical, props) = state;
    let layout_logical = props.get("layout-mode").and_then(|v| u32::try_from(v).ok()).unwrap_or(1) == 1;
    let modes_of = |conn: &str| -> Option<&Vec<ModeInfo>> { Some(&monitors.iter().find(|m| m.0 .0 == conn)?.1) };
    let ours = modes_of(connector).and_then(|v| v.iter().find(|m| is_current(m))).ok_or_else(|| anyhow!("{connector} has no current mode"))?;
    if !ours.5.iter().any(|s| (s - scale).abs() < 0.01) {
        bail!("scale {scale} is not supported for {}x{} (supported: {:?})", ours.1, ours.2, ours.5);
    }
    let mode_now = |conn: &str| Some(modes_of(conn)?.iter().find(|m| is_current(m))?.0.clone());
    let as_now = |l: &LogicalInfo| (l.0, l.1, l.2, l.3, l.4, l.5.iter().filter_map(|s| Some((s.0.clone(), mode_now(&s.0)?))).collect::<Vec<_>>());
    // the other monitors: as they were before, if they are all still there; otherwise as they are now
    let saved_ok = !before.logical.is_empty()
        && before.logical.iter().all(|l| l.5.iter().all(|(conn, mode)| modes_of(conn).is_some_and(|v| v.iter().any(|m| &m.0 == mode))));
    let others: Vec<(i32, i32, f64, u32, bool, Vec<(String, String)>)> = if saved_ok {
        before.logical.clone()
    } else {
        logical.iter().filter(|l| !l.5.iter().any(|m| m.0 == connector)).map(as_now).collect()
    };
    // plugged in since then: as they are now, to the right of the others (where they stand now may be taken again)
    let later = logical.iter().filter(|l| saved_ok && l.5.iter().all(|m| m.0 != connector && !before.connectors.contains(&m.0)));
    let later: Vec<_> = later.map(as_now).collect();
    let mut out: Layout = Vec::new();
    let mut right = 0i32;
    for (l, x) in others.iter().map(|l| (l, Some(l.0))).chain(later.iter().map(|l| (l, None))) {
        let left = x.unwrap_or(right);
        for (conn, mode) in &l.5 {
            let m = modes_of(conn).and_then(|v| v.iter().find(|m| &m.0 == mode)).ok_or_else(|| anyhow!("{conn}: mode {mode} gone"))?;
            let w = if l.3 % 2 == 1 { m.2 } else { m.1 };
            let w = if layout_logical { (w as f64 / l.2).round() as i32 } else { w };
            right = right.max(left + w);
        }
        let (y, main) = if x.is_some() { (l.1, l.4) } else { (0, false) };
        out.push((left, y, l.2, l.3, main, l.5.iter().map(|(c, m)| (c.clone(), m.clone(), HashMap::new())).collect()));
    }
    let primary = out.is_empty();
    out.push((right, 0, scale, 0, primary, vec![(connector.to_string(), ours.0.clone(), HashMap::new())]));
    Ok(out)
}

/// Puts that layout in effect. Temporary: nothing is written to monitors.xml and GNOME asks no "keep these settings?"
/// question. `state`: as it is now; an older one is refused.
fn apply_scale(c: &Connection, state: &State, connector: &str, scale: f64, before: &Snapshot) -> Result<()> {
    let none: HashMap<String, Value> = HashMap::new();
    let args = (state.0, 1u32, layout(state, connector, scale, before)?, none);
    c.call_method(Some(DC_BUS), DC_PATH, Some(DC_BUS), "ApplyMonitorsConfig", &args).context("ApplyMonitorsConfig")?;
    Ok(())
}

/// The monitor that was not there before.
fn appeared(state: &State, before: &Snapshot) -> Option<String> {
    state.1.iter().map(|m| &m.0 .0).find(|n| !before.connectors.contains(n)).cloned()
}

/// Waits for the virtual monitor to show up (it exists once PipeWire is streaming) and sets its scale.
/// Returns the connector and the scale in effect.
fn setup_monitor(c: &Connection, before: &Snapshot, want: u32) -> Result<(String, f64)> {
    let t = Instant::now();
    let (connector, state) = loop {
        if let Some(found) = display_state(c).ok().and_then(|st| Some((appeared(&st, before)?, st))) {
            break found;
        }
        if t.elapsed() > Duration::from_secs(6) {
            bail!("the virtual monitor did not appear"); // (the capture itself waits 5 s for a frame)
        }
        std::thread::sleep(Duration::from_millis(4)); // every one of them is seen: the screens are at wrong scales
    };
    if want > 1 {
        // At once, from the state that showed the monitor: Mutter does this before it draws the next frame only if it
        // comes in time. Otherwise the panel really goes to 60 Hz first, and GNOME stands still for a second (2026-12-24).
        let done = apply_scale(c, &state, &connector, want as f64, before)
            .or_else(|_| apply_scale(c, &display_state(c)?, &connector, want as f64, before)); // it changed once more
        if let Err(e) = done {
            eprintln!("HiDPI: {e:#}");
        }
    }
    let s = scale_of(c, &connector).unwrap_or(1.0);
    Ok((connector, s))
}

// ---------- input ----------

const BTN_LEFT: i32 = 0x110;
const BTN_RIGHT: i32 = 0x111;
const BTN_MIDDLE: i32 = 0x112;
const AXIS_WHEEL: u32 = 1 << 1;
/// Mutter's pixels per pixel the page should move: a wheel's click is 10 of them, and apps move the page
/// about 100 px for it (GTK 97, Firefox 138; measured 2026-12-22).
const WHEEL_SCALE: f64 = 0.1;
const KEY_LEFTCTRL: u32 = 29;
const KEY_LEFTSHIFT: u32 = 42;
const KEY_LEFTALT: u32 = 56;
const KEY_LEFTMETA: u32 = 125;
const KEY_SPACE: u32 = 57;
const KEY_U: u32 = 22;

struct Input {
    s: Arc<Screens>,
    /// buttons currently pressed, released when the stream ends
    held: Mutex<Vec<i32>>,
}

impl Input {
    fn call<B: serde::Serialize + zbus::zvariant::DynamicType>(&self, method: &str, body: &B) {
        let c = self.s.cast();
        if let Err(e) = c.conn.call_method(Some(RD_BUS), c.rd.as_str(), Some(RD_SESSION), method, body) {
            static LAST: OnceLock<Mutex<Instant>> = OnceLock::new();
            let mut l = LAST.get_or_init(|| Mutex::new(Instant::now() - Duration::from_secs(60))).lock().unwrap();
            if l.elapsed() > Duration::from_secs(5) {
                eprintln!("input: {method}: {e}");
                *l = Instant::now();
            }
        }
    }
    fn motion(&self, x: f64, y: f64) {
        self.call("NotifyPointerMotionAbsolute", &(self.s.cast().stream.as_str(), x, y));
    }
    fn button(&self, code: i32, down: bool) {
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        held.retain(|&b| b != code);
        if down {
            held.push(code);
        }
        drop(held);
        self.call("NotifyPointerButton", &(code, down));
    }
    fn key(&self, code: u32, down: bool) {
        self.call("NotifyKeyboardKeycode", &(code, down));
    }
    fn release_all(&self) {
        let held = std::mem::take(&mut *self.held.lock().unwrap_or_else(|e| e.into_inner()));
        for b in held {
            self.call("NotifyPointerButton", &(b, false));
        }
    }
}

/// A scroll as NotifyPointerAxis takes it: positive dy scrolls down (the opposite of the protocol), and
/// flags. Sent as a smooth wheel, not as a touchpad (2026-12-22): as a touchpad, terminals (VTE 0.84) took
/// every pixel for a wheel click in full-screen programs, Firefox and GTK multiplied the way by 4 and 2.5
/// and added momentum of their own, and Firefox ignored all scrolls after a gesture without an end.
/// None: nothing to send. The client's momentum goes on after the fingers lift; once the mouse has moved the
/// cursor to another screen it would scroll a window there. `away`: the fingers themselves scrolled on another
/// screen (trackpad mode takes the cursor there), then the momentum belongs there too.
fn axis(dx: f64, dy: f64, phase: ScrollPhase, (lw, lh): (f64, f64), away: &AtomicBool, cursor_left: impl Fn() -> bool) -> Option<(f64, f64, u32)> {
    if dx == 0.0 && dy == 0.0 {
        return None;
    }
    match phase {
        ScrollPhase::Began | ScrollPhase::Changed => away.store(cursor_left(), Ordering::SeqCst),
        ScrollPhase::MomentumBegan | ScrollPhase::Momentum if cursor_left() && !away.load(Ordering::SeqCst) => return None,
        _ => {}
    }
    Some((-dx * lw * WHEEL_SCALE, -dy * lh * WHEEL_SCALE, AXIS_WHEEL))
}

/// A character → X keysym: Latin-1 as is, Cyrillic as the legacy keysyms keyboard layouts use (Mutter
/// types a keysym only if the current layout has it, and the ru layout lists Cyrillic_a, not U+0430),
/// Unicode keysyms for the rest.
fn keysym(ch: char) -> Option<u32> {
    let c = ch as u32;
    Some(match ch {
        '\n' | '\r' => 0xff0d, // Return
        '\t' => 0xff09,
        '\u{8}' => 0xff08, // BackSpace
        '\u{7f}' => 0xffff, // Delete
        _ if c < 0x20 => return None,
        _ if (0x20..0x7f).contains(&c) || (0xa0..=0xff).contains(&c) => c,
        _ => cyrillic_keysym(ch).unwrap_or(0x0100_0000 | c),
    })
}

/// X keysyms 0x6c0..0x6ff follow KOI8-R order: lowercase at 0x6c0, uppercase at 0x6e0.
fn cyrillic_keysym(ch: char) -> Option<u32> {
    const KOI8: &str = "юабцдефгхийклмнопярстужвьызшэщчъ";
    match ch {
        'ё' => return Some(0x6a3),
        'Ё' => return Some(0x6b3),
        _ => {}
    }
    let lower = ch.to_lowercase().next()?;
    let i = KOI8.chars().position(|k| k == lower)? as u32;
    Some(if lower == ch { 0x6c0 + i } else { 0x6e0 + i })
}

/// Whether keyboard layouts type this character directly (ASCII, Cyrillic, control keys); anything
/// else goes through Unicode entry.
fn layout_types(ch: char) -> bool {
    (ch as u32) < 0x7f || ('\u{400}'..='\u{4ff}').contains(&ch)
}

/// Which kind of layout types a letter; digits, punctuation and spaces are in every layout.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Script {
    Latin,
    Cyrillic,
}

fn script_of(ch: char) -> Option<Script> {
    if ch.is_ascii_alphabetic() {
        Some(Script::Latin)
    } else if ('\u{400}'..='\u{4ff}').contains(&ch) {
        Some(Script::Cyrillic)
    } else {
        None
    }
}

fn layout_script(layout: &str) -> Script {
    let base = layout.split('+').next().unwrap_or(layout);
    if ["ru", "ua", "by", "bg", "kz", "mk", "rs", "kg", "tj", "mn"].contains(&base) {
        Script::Cyrillic
    } else {
        Script::Latin
    }
}

/// GNOME's input sources, most recently used first: [0] is the active one.
fn input_sources_mru() -> Vec<String> {
    let out = std::process::Command::new("gsettings").args(["get", "org.gnome.desktop.input-sources", "mru-sources"]).output();
    let Ok(out) = out else { return Vec::new() };
    // [('xkb', 'ru'), ('xkb', 'us')]: every second quoted string is a layout
    String::from_utf8_lossy(&out.stdout).split('\'').skip(1).step_by(2).collect::<Vec<_>>().chunks(2)
        .filter(|p| p.len() == 2 && p[0] == "xkb")
        .map(|p| p[1].to_string())
        .collect()
}

/// Makes the computer's active layout one that types this kind of letter, switching the way the user
/// would (Super+Space, held for as many steps as the layout is down the most-recently-used list).
fn ensure_layout(input: &Input, want: Script) {
    let mru = input_sources_mru();
    if mru.first().is_none_or(|l| layout_script(l) == want) {
        return;
    }
    let Some(steps) = mru.iter().position(|l| layout_script(l) == want) else { return }; // no such layout
    input.key(KEY_LEFTMETA, true);
    for _ in 0..steps {
        input.key(KEY_SPACE, true);
        input.key(KEY_SPACE, false);
    }
    input.key(KEY_LEFTMETA, false);
    // the shell switches asynchronously; keysyms sent before it has would still miss
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(25));
        if input_sources_mru().first().is_some_and(|l| layout_script(l) == want) {
            break;
        }
    }
}

/// USB HID usage (page 7) → Linux evdev key code.
fn evdev_key(hid: u16) -> Option<u32> {
    const LETTERS: [u32; 26] = [30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44];
    const F_KEYS: [u32; 12] = [59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 87, 88];
    Some(match hid {
        0x04..=0x1D => LETTERS[(hid - 0x04) as usize],
        0x1E..=0x27 => (hid - 0x1E) as u32 + 2, // 1…9, 0
        0x28 => 28,  // Enter
        0x29 => 1,   // Esc
        0x2A => 14,  // Backspace
        0x2B => 15,  // Tab
        0x2C => 57,  // Space
        0x2D => 12,  // -
        0x2E => 13,  // =
        0x2F => 26,  // [
        0x30 => 27,  // ]
        0x31 => 43,  // \
        0x33 => 39,  // ;
        0x34 => 40,  // '
        0x35 => 41,  // \`
        0x36 => 51,  // ,
        0x37 => 52,  // .
        0x38 => 53,  // /
        0x3A..=0x45 => F_KEYS[(hid - 0x3A) as usize],
        0x4A => 102, // Home
        0x4B => 104, // Page Up
        0x4C => 111, // Delete (forward)
        0x4D => 107, // End
        0x4E => 109, // Page Down
        0x4F => 106, // Right
        0x50 => 105, // Left
        0x51 => 108, // Down
        0x52 => 103, // Up
        _ => return None,
    })
}

// ---------- system audio ----------

struct LinuxAudio {
    stop: Arc<AtomicBool>,
    threads: Mutex<Vec<std::thread::JoinHandle<()>>>,
    muted: Arc<AtomicBool>,
    /// the outputs silent since we started: muted by us, or by the user before
    silent: Arc<Mutex<Vec<u32>>>,
}

fn wpctl(args: &[&str]) -> Option<String> {
    let out = std::process::Command::new("wpctl").args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

const DEFAULT_SINK: &str = "@DEFAULT_AUDIO_SINK@";

fn sink_muted() -> Option<bool> {
    Some(wpctl(&["get-volume", DEFAULT_SINK])?.contains("[MUTED]"))
}

/// The PipeWire id of the default output, from `wpctl inspect` ("id 84, type PipeWire:Interface:Node").
fn sink_id(inspect: &str) -> Option<u32> {
    inspect.trim_start().strip_prefix("id ")?.split(',').next()?.trim().parse().ok()
}

fn set_muted(id: u32, m: bool) {
    if wpctl(&["set-mute", &id.to_string(), if m { "1" } else { "0" }]).is_none() {
        eprintln!("audio: wpctl set-mute failed");
    }
}

/// What the default output says while the sound plays on the iPad.
#[derive(Clone, Copy, Debug, PartialEq)]
enum SinkCheck {
    Silent,
    /// another output became the default (headphones, HDMI): silence it as well
    New,
    /// the user turned the sound on here: it plays here from now on, not on both
    TurnedOn,
}

fn check_sink(silent: &[u32], id: u32, muted: bool) -> SinkCheck {
    match (muted, silent.contains(&id)) {
        (true, _) => SinkCheck::Silent,
        (false, true) => SinkCheck::TurnedOn,
        (false, false) => SinkCheck::New,
    }
}

/// The outputs we muted: unmuted when the sound comes back here, also by a host stopped by a signal
/// (no destructors run then).
static MUTED_BY_US: Mutex<Vec<u32>> = Mutex::new(Vec::new());

fn silence(silent: &Mutex<Vec<u32>>) {
    let Some(id) = wpctl(&["inspect", DEFAULT_SINK]).as_deref().and_then(sink_id) else { return };
    if sink_muted() == Some(false) {
        MUTED_BY_US.lock().unwrap_or_else(|e| e.into_inner()).push(id);
        set_muted(id, true);
    }
    silent.lock().unwrap_or_else(|e| e.into_inner()).push(id);
}

fn unmute_ours() {
    for id in std::mem::take(&mut *MUTED_BY_US.lock().unwrap_or_else(|e| e.into_inner())) {
        set_muted(id, false);
    }
}

/// Last things before the process exits on a signal.
pub fn before_exit() {
    unmute_ours();
}

/// Once a second while the computer is silent for the iPad: has the user turned the sound on here, or has
/// another output taken over?
fn watch_sink(stop: &AtomicBool, muted: &AtomicBool, silent: &Mutex<Vec<u32>>) {
    let mut last = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(100));
        if last.elapsed() < Duration::from_secs(1) || !muted.load(Ordering::SeqCst) {
            continue;
        }
        last = Instant::now();
        if sink_muted() != Some(false) {
            continue;
        }
        let Some(id) = wpctl(&["inspect", DEFAULT_SINK]).as_deref().and_then(sink_id) else { continue };
        let known = silent.lock().unwrap_or_else(|e| e.into_inner()).clone();
        match check_sink(&known, id, false) {
            SinkCheck::Silent => {}
            SinkCheck::New => {
                eprintln!("audio: another output on this computer: muted as well");
                silence(silent);
            }
            SinkCheck::TurnedOn => {
                eprintln!("audio: turned on at this computer: playing here, not on the iPad");
                crate::session::AUDIO_SWITCH.set(crate::protocol::AudioMode::Computer); // the session applies it and tells the iPad
                return;
            }
        }
    }
}

const AUDIO_RATE: u32 = 48000;
const AUDIO_CHANNELS: u8 = 2;

pub fn start_audio(muted: bool, tx: SyncSender<AudioPacket>) -> Result<Box<dyn AudioCapture>> {
    // the default output's monitor: what is playing, before the sink's volume and mute
    let desc = format!(
        "pipewiresrc stream-properties=\"props,stream.capture.sink=true,node.name=ipd-audio\" ! audioconvert ! audioresample ! \
         audio/x-raw,format=S16LE,rate={AUDIO_RATE},channels={AUDIO_CHANNELS},layout=interleaved ! appsink name=sink sync=false max-buffers=50"
    );
    let pipe = Pipeline::launch(&desc)?;
    let appsink = pipe.by_name("sink").ok_or_else(|| anyhow!("no appsink"))?;
    pipe.play(Duration::from_secs(5))?;
    let stop = Arc::new(AtomicBool::new(false));
    let thread = {
        let stop = stop.clone();
        std::thread::Builder::new().name("ipd-audio".into()).spawn(move || {
            const CHUNK: usize = (AUDIO_RATE as usize / 200) * AUDIO_CHANNELS as usize * 2; // 5 ms
            let mut buf: Vec<u8> = Vec::new();
            while !stop.load(Ordering::SeqCst) {
                let Some(s) = appsink.pull(Duration::from_millis(100)) else {
                    if let Some(e) = pipe.error() {
                        eprintln!("audio: {e}");
                    }
                    continue;
                };
                let Some((data, _, _)) = s.read() else { continue };
                buf.extend_from_slice(&data);
                while buf.len() >= CHUNK {
                    let pcm: Vec<u8> = buf.drain(..CHUNK).collect();
                    let _ = tx.try_send(AudioPacket { pcm, rate: AUDIO_RATE, channels: AUDIO_CHANNELS });
                }
            }
        })?
    };
    let (silent, is_muted) = (Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicBool::new(false)));
    let watch = {
        let (stop, muted, silent) = (stop.clone(), is_muted.clone(), silent.clone());
        std::thread::Builder::new().name("ipd-sink".into()).spawn(move || watch_sink(&stop, &muted, &silent))?
    };
    let a = LinuxAudio { stop, threads: Mutex::new(vec![thread, watch]), muted: is_muted, silent };
    a.set_local_muted(muted);
    Ok(Box::new(a))
}

impl AudioCapture for LinuxAudio {
    fn set_local_muted(&self, muted: bool) {
        if self.muted.load(Ordering::SeqCst) == muted {
            return;
        }
        if muted {
            silence(&self.silent);
        }
        self.muted.store(muted, Ordering::SeqCst); // the watcher looks only once the output is silent
        if !muted {
            unmute_ours(); // an output the user had muted stays muted
        }
    }
}

impl Drop for LinuxAudio {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        for t in std::mem::take(&mut *self.threads.lock().unwrap_or_else(|e| e.into_inner())) {
            let _ = t.join();
        }
        self.set_local_muted(false);
    }
}

#[cfg(test)]
mod keysym_tests {
    use super::*;

    #[test]
    fn kept_monitor_is_reused_only_while_listed() {
        let names = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // the stream size changed: Mutter still lists our Meta-0 — reuse it (it comes back under the same name)
        assert_eq!(still_listed(Some(("Meta-0".to_string(), 7)), &names(&["eDP-1", "Meta-0"])), Some(("Meta-0".to_string(), 7)));
        // gone (screen locked, shell restarted): set up a new one
        assert_eq!(still_listed(Some(("Meta-0".to_string(), 7)), &names(&["eDP-1"])), None);
        // first stream on this display
        assert_eq!(still_listed::<i32>(None, &names(&["eDP-1", "Meta-0"])), None);
    }

    fn only_x264() -> Arc<Encoders> {
        Arc::new(Encoders::new("x264", |_| true, Box::new(|_, _, _, _, _| None)))
    }

    #[test]
    fn a_failed_encoder_gives_way_to_the_next_one() {
        let order = |want: &str, here: fn(Enc) -> bool| {
            let e = Encoders::new(want, here, Box::new(|_, _, _, _, _| None));
            let mut v = vec![e.now()];
            while v.last() != Some(&Enc::X264) {
                e.failed(*v.last().unwrap(), "test");
                v.push(e.now());
            }
            v
        };
        assert_eq!(order("", |_| true), [Enc::Nvenc, Enc::Nv, Enc::Va, Enc::X264]);
        assert_eq!(order("nvenc", |_| true), order("", |_| true));
        assert_eq!(order("", |e| e == Enc::Va), [Enc::Va, Enc::X264], "no NVIDIA card");
        assert_eq!(order("openh264", |_| true), [Enc::OpenH264, Enc::Nvenc, Enc::Nv, Enc::Va, Enc::X264]);
        assert_eq!(order("nv", |_| true), [Enc::Nv, Enc::Va, Enc::X264]);
        assert_eq!(order("va", |_| true), [Enc::Va, Enc::X264]);
        assert_eq!(order("x264", |_| true), [Enc::X264]);
    }

    /// Gives frames until it has given its number of them.
    struct Dying(u32);
    impl RefEncoder for Dying {
        fn request_keyframe(&mut self) {}
        fn request_recovery(&mut self) -> bool {
            false
        }
        fn can_recover(&self) -> bool {
            false
        }
        fn ack(&mut self, _: i64) {}
        fn set_bitrate(&mut self, _: u32) {}
        fn config(&self) -> Option<&(Vec<u8>, Vec<u8>)> {
            None
        }
        fn encode(&mut self, _: &[u8], _: i64) -> Option<linux_h264::Encoded> {
            self.0 = self.0.checked_sub(1)?;
            Some(linux_h264::Encoded { data: b"by hand".to_vec(), keyframe: true, ltr: None, recovery: false })
        }
    }

    /// What reaches the session while encoders with these numbers of frames are made one after another (then none can be):
    /// frames made by hand before the first one of x264, whether x264 took over, and how many times an encoder was asked for.
    fn with_dying(lives: &[u32], broken_pipeline: bool) -> (usize, bool, usize) {
        let made = Arc::new(Mutex::new((lives.to_vec().into_iter(), 0)));
        let m = made.clone();
        let make: Make = Box::new(move |_, _, _, _, _| {
            let mut m = m.lock().unwrap();
            m.1 += 1;
            m.0.next().map(|n| Box::new(Dying(n)) as Box<dyn RefEncoder>)
        });
        let encoders = Arc::new(Encoders::new("", |e| e == Enc::Nvenc, make));
        let describe = move |kind: Enc, kbps: u32, _: (u32, u32), _: (u32, u32)| {
            let rest = match kind {
                Enc::Nvenc if broken_pipeline => "nosuchelement name=enc".into(),
                Enc::Nvenc => "identity name=enc".into(),
                _ => format!("x264enc name=enc tune=zerolatency bitrate={kbps} ! h264parse ! video/x-h264,stream-format=avc,alignment=au"),
            };
            format!("videotestsrc name=src is-live=true ! video/x-raw,format=I420,width=64,height=64,framerate=60/1 ! {rest} ! appsink name=sink sync=false")
        };
        let c = Capture::start(encoders, Box::new(describe), PwSource { node: 0, w: 64, h: 64, fps: 60, screen: false }, 8000, (64, 64)).unwrap();
        let (sink, stop, dead) = (Sink::new(), AtomicBool::new(false), AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::sync_channel(1000);
        sink.attach(tx);
        let (mut by_hand, mut x264, mut config) = (0, false, false);
        std::thread::scope(|s| {
            s.spawn(|| pull_video(&c, &sink, &stop, &dead));
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(10) && !x264 && by_hand < 100 {
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(Event::Config { .. }) => config = true,
                    Ok(Event::Frame { data, .. }) if data == b"by hand" => by_hand += 1,
                    Ok(Event::Frame { keyframe, .. }) => x264 = keyframe && config,
                    _ => {}
                }
            }
            stop.store(true, Ordering::SeqCst);
        });
        let n = made.lock().unwrap().1;
        (by_hand, x264, n)
    }

    #[test]
    fn the_picture_goes_on_when_the_encoder_fails() {
        assert_eq!(with_dying(&[], false), (0, true, 2), "it does not start");
        assert_eq!(with_dying(&[], true), (0, true, 0), "its pipeline does not start");
        assert_eq!(with_dying(&[5, 5, 5], false), (10, true, 2), "it stops, and the new one too");
        let (by_hand, x264, made) = with_dying(&[5, 1000], false);
        assert!(by_hand >= 100 && !x264 && made == 2, "after a hitch it is made anew and stays: {by_hand} {x264} {made}");
    }

    /// Hangs in one frame, until it is let go.
    struct Hanging(Dying, Arc<AtomicBool>);
    impl RefEncoder for Hanging {
        fn request_keyframe(&mut self) {}
        fn request_recovery(&mut self) -> bool {
            false
        }
        fn can_recover(&self) -> bool {
            false
        }
        fn ack(&mut self, _: i64) {}
        fn set_bitrate(&mut self, _: u32) {}
        fn config(&self) -> Option<&(Vec<u8>, Vec<u8>)> {
            None
        }
        fn encode(&mut self, yuv: &[u8], ms: i64) -> Option<linux_h264::Encoded> {
            let f = self.0.encode(yuv, ms);
            if f.is_none() {
                hang(&self.1);
            }
            f.or(Some(linux_h264::Encoded { data: b"late".to_vec(), keyframe: true, ltr: None, recovery: false }))
        }
    }
    fn hang(go: &AtomicBool) {
        while !go.swap(false, Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_busy_driver_is_waited_for_aside_and_a_hung_one_left() {
        let go = Arc::new(AtomicBool::new(false)); // lets the one that hangs go on
        let made = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let (g, m) = (go.clone(), made.clone());
        let make: Make = Box::new(move |_, _, _, _, _| {
            // the first hangs in its sixth frame, the second lives, the third hangs while it is made
            match m.fetch_add(1, Ordering::SeqCst) {
                0 => Some(Box::new(Hanging(Dying(5), g.clone()))),
                1 => Some(Box::new(Dying(100_000))),
                _ => {
                    hang(&g);
                    None
                }
            }
        });
        let mut encoders = Encoders::new("", |e| matches!(e, Enc::Nvenc | Enc::Nv), make);
        encoders.limits = (Duration::from_millis(300), Duration::from_millis(300));
        let encoders = Arc::new(encoders);
        let describe = |kind: Enc, kbps: u32, _: (u32, u32), _: (u32, u32)| {
            assert!(kind != Enc::Nv, "the same driver");
            let rest = match kind {
                Enc::Nvenc => "identity name=enc".into(),
                _ => format!("x264enc name=enc tune=zerolatency bitrate={kbps} ! h264parse ! video/x-h264,stream-format=avc,alignment=au"),
            };
            format!("videotestsrc name=src is-live=true ! video/x-raw,format=I420,width=64,height=64,framerate=60/1 ! {rest} ! appsink name=sink sync=false")
        };
        let c = Capture::start(encoders.clone(), Box::new(describe), PwSource { node: 0, w: 64, h: 64, fps: 60, screen: false }, 8000, (64, 64)).unwrap();
        let (sink, stop, dead) = (Sink::new(), AtomicBool::new(false), AtomicBool::new(false));
        let attach = || {
            let (tx, rx) = std::sync::mpsc::sync_channel(10_000);
            sink.attach(tx);
            rx
        };
        struct Stop<'a>(&'a AtomicBool);
        impl Drop for Stop<'_> {
            fn drop(&mut self) {
                self.0.store(true, Ordering::SeqCst); // also when an assertion fails
            }
        }
        std::thread::scope(|s| {
            let _stop = Stop(&stop);
            s.spawn(|| pull_video(&c, &sink, &stop, &dead));
            let mut rx = attach();
            // the next frames of one kind; the longest wait for a frame until then
            let until = |rx: &std::sync::mpsc::Receiver<Event>, by_hand: bool| {
                let (t, mut last, mut gap, mut n) = (Instant::now(), Instant::now(), Duration::ZERO, 0);
                while n < 20 {
                    assert!(t.elapsed() < Duration::from_secs(8), "no frames, by hand: {by_hand}");
                    if let Ok(Event::Frame { data, .. }) = rx.recv_timeout(Duration::from_millis(100)) {
                        assert!(data != b"late", "a frame from the one that was left");
                        gap = gap.max(last.elapsed());
                        last = Instant::now();
                        n = if (data == b"by hand") == by_hand { n + 1 } else { 0 };
                    }
                }
                gap
            };
            let wait = |want: Enc| {
                let t = Instant::now();
                while c.kind() != want || encoders.now() != want {
                    assert!(t.elapsed() < Duration::from_secs(5), "{:?} {:?} instead of {want:?}", c.kind(), encoders.now());
                    std::thread::sleep(Duration::from_millis(5));
                }
            };
            // it hangs: another one goes on
            let gap = until(&rx, false);
            assert!(gap > Duration::from_millis(250) && gap < Duration::from_secs(2), "{gap:?}");
            assert_eq!((encoders.now(), made.load(Ordering::SeqCst)), (Enc::X264, 1));
            // it was busy: usable again, but not in the middle of the picture
            go.store(true, Ordering::SeqCst);
            let t = Instant::now();
            while encoders.now() != Enc::Nvenc {
                assert!(t.elapsed() < Duration::from_secs(2), "not taken back");
                std::thread::sleep(Duration::from_millis(5));
            }
            until(&rx, false);
            assert_eq!(c.kind(), Enc::X264);
            // the session ends: back to it before the next one
            sink.detach();
            wait(Enc::Nvenc);
            rx = attach();
            until(&rx, true);
            // a second time, while it is made: not taken back even when it answers
            c.resize(64, 64);
            until(&rx, false);
            go.store(true, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!((encoders.now(), made.load(Ordering::SeqCst)), (Enc::X264, 3));
            until(&rx, false);
        });
    }

    /// Changes on the screen (µs) through linux_pw.c's pace, whose timer fires 0.3 ms late: when each picture was sent and which change it showed.
    fn paced(changes: impl Iterator<Item = u64>) -> Vec<(u64, u64)> {
        let (t, mut p, mut out) = (1_000_000_000 / 60, IpdPace::default(), Vec::new());
        let mut timer: Option<u64> = None;
        let mut last = 0;
        for c in changes.map(|c| (c + 1_000_000) * 1000).chain([u64::MAX]) {
            if let Some(at) = timer.filter(|&at| at < c) {
                out.push((at / 1000, last / 1000));
                unsafe { ipd_pace_sent(&mut p, at, t) };
                timer = None;
            }
            if c == u64::MAX {
                break;
            }
            last = c;
            timer = match unsafe { ipd_pace_came(&mut p, c, t) } {
                0 => {
                    out.push((c / 1000, c / 1000));
                    unsafe { ipd_pace_sent(&mut p, c, t) };
                    None
                }
                wait => Some(c + wait + 300_000),
            };
        }
        out
    }

    /// Seen on 2026-12-25: a video of 60 fps went out with 56-59, and 3 ms later than needed, also over the cable.
    #[test]
    fn a_60_hz_screen_loses_no_frame_and_no_time() {
        let mut x = 7u32;
        let mut wobble = move |most: u32| { x ^= x << 13; x ^= x >> 17; x ^= x << 5; (x % most) as u64 };
        for most in [1, 1500, 4000] {
            let sent = paced((0..3600u64).map(|i| i * 50_000 / 3 + wobble(most)));
            let late = sent.iter().map(|(at, c)| at - c).sum::<u64>() / sent.len() as u64;
            println!("wobble {most} µs: {} of 3600, {late} µs late", sent.len());
            assert!(sent.len() >= 3598 && late < 300, "wobble {most} µs: {} of 3600, {late} µs late", sent.len());
        }
        // one late picture must not hold up all that follow
        let sent = paced((0..600u64).map(|i| i * 50_000 / 3 + if i == 100 { 9_000 } else { 0 }));
        assert!(sent.len() == 600 && sent[110..].iter().all(|(at, c)| at - c < 1000), "{:?}", &sent[98..112]);
    }

    #[test]
    fn a_faster_screen_is_held_to_60_pictures() {
        for hz in [75, 120, 144, 165, 1000] {
            let sent = paced((0..hz * 10).map(|i| i * 1_000_000 / hz));
            assert!((595..=612).contains(&sent.len()), "{hz} Hz: {}", sent.len());
            assert!(sent.windows(2).all(|w| w[1].0 - w[0].0 >= 4_000), "{hz} Hz: too close together");
        }
        let after_a_pause = paced([0, 2_000_000, 2_004_000].into_iter());
        assert_eq!(after_a_pause.len(), 3, "the last change is never lost");
        assert_eq!(after_a_pause[1].0, after_a_pause[1].1, "at once");
        let newer = paced([0, 2_000_000, 2_004_000, 2_016_700].into_iter());
        assert_eq!((newer.len(), newer[2]), (3, (3_016_700, 3_016_700)), "the newest picture goes, on time");
    }

    #[test]
    fn a_picture_past_the_end_of_its_buffer_is_not_read() {
        let fits = |offset, stride, h, size| unsafe { ipd_pw_fits(offset, stride, h, 40, size) == 1 };
        assert!(fits(0, 40, 10, 400) && fits(100, 40, 10, 500), "exactly");
        assert!(fits(0, 64, 10, 9 * 64 + 40), "the last row needs no padding");
        assert!(!fits(0, 64, 10, 9 * 64 + 39) && !fits(1, 40, 10, 400));
        assert!(!fits(401, 40, 10, 400) && !fits(u32::MAX as u64, 40, 1, 400), "it begins past the end");
        assert!(!fits(0, -40, 1, 400) && !fits(0, -40, 10, 400) && !fits(0, 0, 10, 400) && !fits(0, 39, 10, 400), "rows over each other");
        assert!(!fits(0, 40, 0, 400) && !fits(0, 40, -1, 400));
        assert!(!fits(0, i32::MAX as i64, i32::MAX as i64, u32::MAX as u64), "no overflow");
    }

    #[test]
    fn a_busy_encoder_gets_the_newest_frame_next() {
        let pipe = Pipeline::launch(&format!("{} ! identity sleep-time=60000 ! appsink name=sink sync=false", frames_in(16, 16, 60))).unwrap();
        let (src, sink) = (pipe.by_name("src").unwrap(), pipe.by_name("sink").unwrap());
        pipe.play(Duration::ZERO).unwrap();
        for i in 0..10u8 {
            let side = if i < 5 { 16 } else { 32 }; // the monitor changes its size on the way
            if i == 5 {
                src.set_caps("video/x-raw,format=BGRx,width=32,height=32,framerate=60/1");
            }
            src.push_with(side * side * 4, |p| unsafe { p.write_bytes(i, side * side * 4) });
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut got = vec![];
        while let Some(s) = sink.pull(Duration::from_millis(500)) {
            let d = s.read().unwrap().0;
            got.push((d[0], d.len()));
        }
        assert!(pipe.error().is_none());
        assert_eq!(got.last(), Some(&(9, 32 * 32 * 4)), "{got:?}");
    }

    /// The pipeline of an encoder breaks on the way, times `times` (then it is whole). What is used in the end, whether the session was given
    /// up, and how many frames came after the last break.
    fn breaking(first: Enc, how: &'static str, times: u32) -> (Enc, bool, usize) {
        let encoders = Arc::new(Encoders::new(if first == Enc::X264 { "x264" } else { "va" }, |_| true, Box::new(|_, _, _, _, _| None)));
        let left = Arc::new(std::sync::atomic::AtomicU32::new(times));
        let l = left.clone();
        let describe = move |kind: Enc, _: u32, _: (u32, u32), _: (u32, u32)| {
            let breaks = kind == first && l.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok();
            let fault = if breaks { format!("identity {how}") } else { "identity".into() };
            format!(
                "videotestsrc name=src is-live=true ! video/x-raw,format=I420,width=64,height=64,framerate=60/1 ! {fault} ! \
                 x264enc name=enc tune=zerolatency ! h264parse ! video/x-h264,stream-format=avc,alignment=au ! appsink name=sink sync=false"
            )
        };
        let c = Capture::start(encoders, Box::new(describe), PwSource { node: 0, w: 64, h: 64, fps: 60, screen: false }, 8000, (64, 64)).unwrap();
        let (sink, stop, dead) = (Sink::new(), AtomicBool::new(false), AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::sync_channel(1000);
        sink.attach(tx);
        let mut n = 0;
        std::thread::scope(|s| {
            s.spawn(|| pull_video(&c, &sink, &stop, &dead));
            let (t, mut last) = (Instant::now(), times);
            while t.elapsed() < Duration::from_secs(6) && !dead.load(Ordering::SeqCst) && n < 100 {
                let now = left.load(Ordering::SeqCst);
                if now != last {
                    (last, n) = (now, 0);
                }
                n += matches!(rx.recv_timeout(Duration::from_millis(50)), Ok(Event::Frame { .. })) as usize;
            }
            stop.store(true, Ordering::SeqCst);
        });
        (c.kind(), dead.load(Ordering::SeqCst), n)
    }

    #[test]
    fn a_pipeline_that_breaks_on_the_way_does_not_leave_a_still_picture() {
        for how in ["error-after=20", "eos-after=20"] {
            let (kind, dead, n) = breaking(Enc::Va, how, 1);
            assert!(kind == Enc::Va && !dead && n >= 100, "{how}: once, a new one goes on: {kind:?} {dead} {n}");
            let (kind, dead, n) = breaking(Enc::Va, how, 99);
            assert!(kind == Enc::X264 && !dead && n >= 100, "{how}: again and again, x264 goes on: {kind:?} {dead} {n}");
        }
        let (_, dead, n) = breaking(Enc::X264, "error-after=20", 2);
        assert!(!dead && n >= 100, "x264 has more tries: {dead} {n}");
        let (_, dead, _) = breaking(Enc::X264, "error-after=20", 99);
        assert!(dead, "nothing is left: the session ends and the iPad connects again");
    }

    #[test]
    fn a_bitrate_change_during_a_rebuild_does_not_hang() {
        let describe = |_: Enc, kbps: u32, _: (u32, u32), _: (u32, u32)| {
            format!(
                "appsrc name=src is-live=true format=time caps=video/x-raw,format=I420,width=64,height=64,framerate=60/1 ! \
                 x264enc name=enc tune=zerolatency bitrate={kbps} ! appsink name=sink sync=false"
            )
        };
        let c = Arc::new(Capture::start(only_x264(), Box::new(describe), PwSource { node: 0, w: 64, h: 64, fps: 60, screen: false }, 8000, (64, 64)).unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        let (a, ta) = (c.clone(), tx.clone());
        std::thread::spawn(move || {
            for _ in 0..200 {
                a.restart();
                a.maybe_rebuild();
            }
            ta.send(()).unwrap();
        });
        let b = c.clone();
        std::thread::spawn(move || {
            for i in 0..200_000u32 {
                b.kbps.store(8000 + i % 7, Ordering::SeqCst);
                b.apply_bitrate(false);
            }
            tx.send(()).unwrap();
        });
        for _ in 0..2 {
            rx.recv_timeout(Duration::from_secs(20)).expect("the rebuild and the bitrate change wait for each other");
        }
    }

    #[test]
    fn a_new_stream_size_reaches_the_encoder_without_a_new_stream() {
        let made = Arc::new(Mutex::new(Vec::new()));
        let describe = {
            let made = made.clone();
            move |_: Enc, kbps: u32, size: (u32, u32), _: (u32, u32)| {
                made.lock().unwrap().push((kbps, size));
                format!("appsrc name=src ! x264enc name=enc bitrate={kbps} ! appsink name=sink sync=false")
            }
        };
        let c = Capture::start(only_x264(), Box::new(describe), PwSource { node: 0, w: 64, h: 64, fps: 60, screen: false }, 8000, (1408, 1056)).unwrap();
        c.kbps.store(14000, Ordering::SeqCst);
        // quick taps: only the last size is built
        c.resize(1280, 960);
        c.resize(1664, 1248);
        c.maybe_rebuild();
        c.maybe_rebuild(); // nothing asked for: nothing made
        assert_eq!(*made.lock().unwrap(), [(8000, (1408, 1056)), (14000, (1664, 1248))]);
        // a reconnect of the capture later on keeps the size
        c.restart();
        c.maybe_rebuild();
        assert_eq!(made.lock().unwrap().last(), Some(&(14000, (1664, 1248))));
    }

    #[test]
    fn a_scroll_is_a_smooth_wheel_and_its_momentum_stays_on_the_ipad() {
        use ScrollPhase as P;
        let size = (1280.0, 960.0);
        let away = AtomicBool::new(false);
        // 96 px of the fingers' way: about one click of a wheel (10)
        for p in [P::None, P::Began, P::Changed, P::MomentumBegan, P::Momentum] {
            let (x, y, flags) = axis(0.0, -0.1, p, size, &away, || false).unwrap();
            assert!(x == 0.0 && (y - 9.6).abs() < 1e-9 && flags == AXIS_WHEEL, "{p:?}: {x} {y} {flags}");
        }
        // the ends carry no offset, and a wheel has none to report
        assert_eq!(axis(0.0, 0.0, P::Ended, size, &away, || false), None);
        assert_eq!(axis(0.0, 0.0, P::MomentumEnded, size, &away, || false), None);
        // the mouse took the cursor to another screen: the rest of the momentum must not scroll there
        assert_eq!(axis(0.0, -0.1, P::MomentumBegan, size, &away, || true), None);
        assert_eq!(axis(0.0, -0.1, P::Momentum, size, &away, || true), None);
        // fingers on the glass bring the cursor back: they always count
        assert!(axis(0.0, -0.1, P::Changed, size, &away, || true).is_some());
    }

    #[test]
    fn momentum_goes_on_where_the_fingers_scrolled() {
        use ScrollPhase as P;
        let away = AtomicBool::new(false);
        let sent = |p, left: bool| axis(0.0, -0.1, p, (1280.0, 960.0), &away, || left).is_some();
        // trackpad mode: the cursor was on the computer's screen all along
        assert!(sent(P::Began, true) && sent(P::Changed, true) && sent(P::MomentumBegan, true) && sent(P::Momentum, true));
        // the next one on the iPad's screen; then the mouse takes the cursor away
        assert!(sent(P::Began, false) && sent(P::Momentum, false));
        assert!(!sent(P::Momentum, true));
    }

    #[test]
    fn sound_turned_on_at_the_computer_leaves_the_ipad() {
        assert_eq!(sink_id("id 84, type PipeWire:Interface:Node\n    alsa.card = \"1\"\n"), Some(84));
        assert_eq!(sink_id("Object '-1' not found"), None);
        assert_eq!(check_sink(&[84], 84, true), SinkCheck::Silent);
        assert_eq!(check_sink(&[84], 84, false), SinkCheck::TurnedOn); // the user unmuted it
        assert_eq!(check_sink(&[84], 91, false), SinkCheck::New); // headphones plugged in: not the user's switch
        assert_eq!(check_sink(&[84, 91], 91, false), SinkCheck::TurnedOn);
        assert_eq!(check_sink(&[84], 91, true), SinkCheck::Silent);
    }

    fn state(screens: &[(&str, &str, (i32, i32), f64, u32, bool)]) -> State {
        let spec = |c: &str, serial: &str| (c.to_string(), "BOE".to_string(), "Panel".to_string(), serial.to_string());
        let current = || HashMap::from([("is-current".to_string(), OwnedValue::from(true))]);
        let monitors = screens.iter().map(|&(c, serial, (w, h), ..)| (spec(c, serial), vec![("m".into(), w, h, 60.0, 1.0, vec![], current())], HashMap::new()));
        let logical = screens.iter().map(|&(c, serial, _, scale, turn, main)| (0, 0, scale, turn, main, vec![spec(c, serial)], HashMap::new()));
        (1, monitors.collect(), logical.collect(), HashMap::new())
    }

    /// cargo test --release -- --ignored --nocapture memory_live: the memory (RAM) of past sessions goes back to the system. Seen on
    /// 2026-12-25: 213 MB after the first ones, 307 after eight more; 48 and 296 here.
    #[test]
    #[ignore]
    fn memory_live() {
        let anon = || {
            let s = std::fs::read_to_string("/proc/self/status").unwrap();
            let kb: u32 = s.lines().find_map(|l| l.strip_prefix("RssAnon:")).unwrap().trim().trim_end_matches(" kB").parse().unwrap();
            kb / 1024
        };
        let round = |restarts: usize| {
            let describe = |kind: Enc, _: u32, (w, h): (u32, u32), _: (u32, u32)| {
                assert!(kind.by_hand());
                format!("videotestsrc name=src is-live=true ! video/x-raw,format=BGRx,width=2560,height=1920,framerate=60/1 ! {} ! appsink name=sink sync=false max-buffers=1 drop=true", raw_chain(w, h))
            };
            let c = Capture::start(Encoders::real(), Box::new(describe), PwSource { node: 0, w: 2560, h: 1920, fps: 60, screen: false }, 8000, (1664, 1248)).unwrap();
            let (sink, stop, dead) = (Sink::new(), AtomicBool::new(false), AtomicBool::new(false));
            std::thread::scope(|s| {
                s.spawn(|| pull_video(&c, &sink, &stop, &dead));
                for i in 0..=restarts {
                    // a session that comes and goes: its own thread takes the frames
                    let (tx, rx) = std::sync::mpsc::sync_channel(8);
                    sink.attach(tx);
                    std::thread::spawn(move || (0..40).for_each(|_| drop(rx.recv_timeout(Duration::from_secs(5))))).join().unwrap();
                    sink.detach();
                    if i < restarts {
                        c.restart();
                    }
                }
                stop.store(true, Ordering::SeqCst);
            });
        };
        round(0);
        std::thread::sleep(Duration::from_secs(3));
        let first = anon();
        for (what, restarts) in [("a new capture", 0), ("a new encoder x5", 5)] {
            for i in 0..6 {
                round(restarts);
                println!("{what} {i}: {} MB", anon());
            }
        }
        std::thread::sleep(Duration::from_secs(3));
        println!("after the first {first} MB, after all {} MB", anon());
        assert!(anon() < first + 40);
    }

    /// Two sessions through GStreamer's NVENC, the first one ends: libnvcuvid crashed with the whole process.
    #[test]
    fn the_first_nvenc_pipeline_may_be_closed_while_another_runs() {
        if !Enc::Nv.here() || !linux_nvenc::available() {
            return;
        }
        let new = || {
            for _ in 0..30 {
                let p = pipeline(Enc::Nv, "videotestsrc is-live=true ! video/x-raw,width=640,height=480,framerate=60/1 ! nvh264enc ! appsink name=sink sync=false max-buffers=4").unwrap();
                let sink = p.0.by_name("sink").unwrap();
                if p.0.play(Duration::ZERO).is_ok() && sink.pull(Duration::from_secs(2)).is_some() {
                    return (p, sink);
                }
                std::thread::sleep(Duration::from_millis(500)); // the other tests' encoders reach the driver's limit
            }
            panic!("no picture");
        };
        let (first, second) = (new(), new());
        drop(first);
        for _ in 0..180 {
            assert!(second.1.pull(Duration::from_secs(5)).is_some());
        }
    }

    /// Putting the scale back must not switch off a monitor that was plugged in meanwhile.
    #[test]
    fn a_monitor_plugged_in_later_stays_on() {
        let mut st = state(&[
            ("eDP-1", "", (2560, 1600), 1.333, 0, false),
            ("Meta-0", "0x01", (2560, 1920), 1.0, 0, false),
            ("DP-2", "A1", (3840, 2160), 2.0, 0, true),
            ("HDMI-1", "B2", (1920, 1080), 1.0, 0, false),
        ]);
        st.1[0].1.push(("165".into(), 2560, 1600, 165.0, 1.0, vec![1.0], HashMap::new()));
        st.1[1].1[0].5 = vec![1.0, 2.0];
        // HDMI-1 was there but off; Mutter's defaults have switched it on
        let before =
            Snapshot { connectors: vec!["eDP-1".into(), "HDMI-1".into()], logical: vec![(0, 0, 1.0, 0, true, vec![("eDP-1".into(), "165".into())])] };
        let l = layout(&st, "Meta-0", 2.0, &before).unwrap();
        let short: Vec<_> = l.iter().map(|m| (m.0, m.1, m.2, m.4, m.5[0].0.as_str(), m.5[0].1.as_str())).collect();
        assert_eq!(short, [(0, 0, 1.0, true, "eDP-1", "165"), (2560, 0, 2.0, false, "DP-2", "m"), (4480, 0, 2.0, false, "Meta-0", "m")]);
    }

    #[test]
    fn mirroring_picks_the_chosen_screen_or_the_main_one() {
        let laptop = ("eDP-1", "0x00000000", (2560, 1600), 1.0, 0, true);
        let desk = ("DP-2", "A1", (3840, 2160), 2.0, 0, false);
        let ours = ("Meta-0", "0x000001", (2560, 1920), 2.0, 0, false);
        let st = state(&[ours, desk, laptop]);
        assert_eq!(mirror_target(&st, Some("Meta-0"), ""), Some("eDP-1".into()));
        assert_eq!(mirror_target(&st, Some("Meta-0"), "BOE Panel A1"), Some("DP-2".into()));
        assert_eq!(mirror_target(&state(&[laptop]), None, "BOE Panel A1"), Some("eDP-1".into())); // unplugged
        assert_eq!(mirror_target(&state(&[ours]), Some("Meta-0"), ""), None);
    }

    /// One state is enough to find the new monitor and to put the others back: asking again costs the race with Mutter's
    /// next frame.
    #[test]
    fn the_state_that_shows_the_new_monitor_gives_the_layout() {
        let mut st = state(&[("eDP-1", "", (2560, 1600), 1.333, 0, true), ("Meta-0", "0x01", (2560, 1920), 1.0, 0, false)]);
        st.1[0].1.push(("165".into(), 2560, 1600, 165.0, 1.0, vec![1.0], HashMap::new()));
        st.1[1].1[0].5 = vec![1.0, 2.0];
        let before = Snapshot { connectors: vec!["eDP-1".into()], logical: vec![(0, 0, 1.0, 0, true, vec![("eDP-1".into(), "165".into())])] };
        assert_eq!(appeared(&st, &before).as_deref(), Some("Meta-0"));
        assert_eq!(appeared(&state(&[("eDP-1", "", (2560, 1600), 1.0, 0, true)]), &before), None);
        let l = layout(&st, "Meta-0", 2.0, &before).unwrap();
        let short: Vec<_> = l.iter().map(|m| (m.0, m.1, m.2, m.4, m.5[0].0.as_str(), m.5[0].1.as_str())).collect();
        assert_eq!(short, [(0, 0, 1.0, true, "eDP-1", "165"), (2560, 0, 2.0, false, "Meta-0", "m")]);
        assert!(layout(&st, "Meta-0", 3.0, &before).is_err()); // not a scale of this monitor
    }

    #[test]
    fn a_recovery_is_asked_for_only_when_the_ipad_has_a_picture() {
        let a = Asked::default();
        assert!(!a.recovery() && a.key.load(Ordering::SeqCst), "a keyframe instead");
        a.can_recover.store(true, Ordering::SeqCst);
        assert!(!a.recovery(), "the keyframe is on its way");
        a.key.store(false, Ordering::SeqCst);
        assert!(a.recovery() && a.recovery.load(Ordering::SeqCst) && !a.key.load(Ordering::SeqCst));
    }

    /// From the screen's picture to H.264 and back, with the graphics card scaling. Writes IPD_TEST_OUT.h264 to look at.
    /// `cargo test --release ... -- --ignored --nocapture ref_encoder_live`
    #[test]
    #[ignore]
    fn ref_encoder_live() {
        let kind = Encoders::real().now();
        assert!(kind.by_hand(), "set IPD_ENCODER to nvenc or openh264");
        let (w, h) = (1664, 1248);
        let pipe = Pipeline::launch(&format!(
            "videotestsrc pattern=smpte num-buffers=600 ! textoverlay text=\"The quick brown fox 0123456789\" font-desc=\"Sans 12\" ! timeoverlay ! \
             video/x-raw,format=BGRx,width=2560,height=1920,framerate=60/1 ! identity sync=true drop-allocation=true ! {} ! appsink name=sink sync=false max-buffers=1 drop=true",
            raw_chain(w, h)
        ))
        .unwrap();
        let sink = pipe.by_name("sink").unwrap();
        pipe.play(Duration::ZERO).unwrap();
        let t = Instant::now();
        let (asked, mut e) = (Asked::default(), kind.make(w, h, 60, 20000).unwrap());
        println!("the encoder is ready after {} ms", t.elapsed().as_millis());
        let (mut ms, mut out, mut kinds) = (vec![], vec![], [0; 3]);
        let mut n = 0i64;
        while let Some(s) = sink.pull(Duration::from_secs(3)) {
            let (yuv, ..) = s.read().unwrap();
            let y = &yuv[..(w * h) as usize];
            assert!(y.iter().any(|&p| p > 150) && y.iter().any(|&p| p < 60), "frame {n} is empty: the graphics card lost the picture");
            let t = Instant::now();
            if n % 100 == 99 {
                asked.recovery();
            }
            let f = asked.job(yuv, n * 16, 20000).encode(e.as_mut()).unwrap();
            asked.can_recover.store(e.can_recover(), Ordering::SeqCst);
            ms.push(t.elapsed().as_secs_f64() * 1000.0);
            asked.shown.lock().unwrap().extend(f.ltr);
            kinds[if f.keyframe { 0 } else if f.recovery { 1 } else { 2 }] += 1;
            if f.keyframe {
                let (sps, pps) = e.config().cloned().unwrap();
                out.extend([&[0, 0, 0, 1][..], &sps, &[0, 0, 0, 1], &pps].concat());
            }
            let mut i = 0;
            while i < f.data.len() {
                let len = u32::from_be_bytes(f.data[i..i + 4].try_into().unwrap()) as usize;
                out.extend([&[0, 0, 0, 1][..], &f.data[i + 4..i + 4 + len]].concat());
                i += 4 + len;
            }
            n += 1;
        }
        ms.sort_by(f64::total_cmp);
        println!("{n} frames, keyframes/recovery/other {kinds:?}, encoding {:.1} ms in the middle, {:.1} ms at 95 %, {} kB", ms[ms.len() / 2], ms[ms.len() * 95 / 100], out.len() / 1000);
        assert!(n > 500 && kinds[0] == 1 && kinds[1] >= 5);
        if let Ok(p) = std::env::var("IPD_TEST_OUT") {
            std::fs::write(format!("{p}.h264"), out).unwrap();
        }
    }

    #[test]
    fn a_missing_picture_is_not_the_encoders_fault() {
        assert!(source_error(&anyhow!("PipeWire: no frame from the monitor")));
        assert!(!source_error(&anyhow!("no element nvh264enc")));
    }

    #[test]
    fn a_monitor_is_measured_as_it_is_turned_and_scaled() {
        let st = state(&[("eDP-1", "", (2560, 1600), 1.25, 0, true), ("DP-2", "", (3840, 2160), 2.0, 1, false)]);
        assert_eq!(geometry(&st, "eDP-1"), Some(((2560, 1600), (2048.0, 1280.0))));
        assert_eq!(geometry(&st, "DP-2"), Some(((2160, 3840), (1080.0, 1920.0))));
        assert_eq!(geometry(&st, "HDMI-1"), None);
    }

    #[test]
    fn the_picture_keeps_the_monitors_shape_with_bars_around_it() {
        assert_eq!(canvas((2560, 1920), (1664, 1248)), (2560, 1920)); // the virtual monitor: no bars
        assert_eq!(canvas((2560, 1600), (1664, 1248)), (2560, 1920)); // 16:10: above and below
        assert_eq!(canvas((1080, 1920), (1664, 1248)), (2560, 1920)); // upright: on the sides
        let (w, h) = canvas((1366, 768), (1408, 1056));
        assert!(w == 1366 && h >= 1024 && h % 2 == 0);
        // a stream of the monitor's own shape but for the rounding of its size: no thin bars
        assert_eq!(canvas((1366, 768), (1664, 936)), (1366, 768));
        assert_eq!(canvas((1080, 1920), (702, 1248)), (1080, 1920));
    }

    #[test]
    fn a_finger_moves_by_the_ipads_whole_screen_bars_included() {
        assert_eq!(whole((1280.0, 960.0), (2048, 1536)), (1280.0, 960.0)); // the second display
        assert_eq!(whole((2560.0, 1600.0), (2048, 1536)), (2560.0, 1920.0)); // mirroring: bars above and below
        assert_eq!(whole((900.0, 1600.0), (2000, 1000)), (3200.0, 1600.0)); // ... on the sides
    }

    /// Needs GNOME (a separate headless one): the second display → the computer's screen → back. Writes the
    /// video to IPD_TEST_OUT-1..3.h264 to look at.
    #[test]
    #[ignore]
    fn mirroring_live() {
        let conn = bus().unwrap();
        let names = || connectors(&conn);
        let start = names();
        let p = StreamParams { width: 1664, height: 1248, fps: 60, bitrate_kbps: 20000 };
        let d = create_display(&DisplayOptions { width: 1024, height: 768, hidpi: true, refresh: 60 }).unwrap();
        println!("{}", d.describe());
        let sink = Arc::new(Sink::new());
        let (tx, rx) = std::sync::mpsc::sync_channel(600);
        sink.attach(tx);
        let st = d.start_stream(&p, sink.clone()).unwrap();
        st.set_view(2048, 1536);
        assert_eq!(st.mirror_shape(), None);
        // what a session does after a switch
        let reshape = |st: &dyn Stream| {
            let (w, h) = crate::session::mirrored_size((p.width, p.height), st.mirror_shape());
            println!("stream {w}x{h}");
            assert!(st.resize(w, h));
        };
        let out = std::env::var("IPD_TEST_OUT").unwrap();
        let watch = |part: u32| {
            let (mut file, mut n, mut keys, t) = (Vec::new(), 0, 0, Instant::now());
            while t.elapsed() < Duration::from_secs(3) {
                match rx.recv_timeout(Duration::from_millis(100)) {
                    Ok(Event::Config { sps, pps }) => [sps, pps].iter().for_each(|x| { file.extend([0, 0, 0, 1]); file.extend(x) }),
                    Ok(Event::Frame { data, keyframe, .. }) => {
                        (n, keys) = (n + 1, keys + keyframe as u32);
                        let mut at = 0;
                        while at + 4 <= data.len() {
                            let len = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
                            file.extend([0, 0, 0, 1]);
                            file.extend(&data[at + 4..at + 4 + len]);
                            at += 4 + len;
                        }
                    }
                    _ => {}
                }
            }
            std::fs::write(format!("{out}-{part}.h264"), file).unwrap();
            println!("part {part}: {n} frames, {keys} keyframes, monitors {:?}", names());
            assert!(n > 0 && keys > 0);
        };
        std::thread::sleep(Duration::from_secs(1));
        st.pointer(PointerAction::Move, MouseButton::Left, 0.5, 0.5);
        watch(1);
        assert_eq!(names().len(), start.len() + 1);
        for (part, on) in [(2, true), (3, false)] {
            let t = Instant::now();
            assert_eq!(st.set_mirror(on), on);
            println!("mirror {on}: {} ms", t.elapsed().as_millis());
            assert_eq!(st.mirror_shape().is_some(), on);
            assert!(!on || st.mirror_shape() == mirror_shape());
            reshape(&*st);
            while rx.try_recv().is_ok() {}
            st.request_keyframe();
            std::thread::sleep(Duration::from_millis(1500)); // (the capture reconnects once more)
            st.pointer(PointerAction::Move, MouseButton::Left, 0.5, 0.5);
            st.pointer(PointerAction::Down, MouseButton::Left, 0.25, 0.25);
            st.pointer(PointerAction::Up, MouseButton::Left, 0.25, 0.25);
            watch(part);
            assert_eq!(names().len(), start.len() + !on as usize);
            assert!(st.alive());
        }
        drop((st, d));
        std::thread::sleep(Duration::from_secs(1));
        assert_eq!(names(), start);

        // mirroring from the start makes no virtual monitor
        crate::session::DISPLAY_SWITCH.set(true);
        let d = create_display(&DisplayOptions { width: 1024, height: 768, hidpi: true, refresh: 60 }).unwrap();
        println!("{}", d.describe());
        let (width, height) = crate::session::mirrored_size((p.width, p.height), mirror_shape());
        let st = d.start_stream(&StreamParams { width, height, ..p }, sink.clone()).unwrap();
        st.set_view(2048, 1536);
        st.pointer(PointerAction::Move, MouseButton::Left, 0.75, 0.75);
        watch(4);
        assert_eq!(names(), start);
        assert!(!st.set_mirror(false));
        reshape(&*st);
        watch(5);
        assert_eq!(names().len(), start.len() + 1);
    }

    #[test]
    fn cyrillic_keysyms() {
        assert_eq!(keysym('а'), Some(0x6c1)); // Cyrillic_a
        assert_eq!(keysym('А'), Some(0x6e1));
        assert_eq!(keysym('в'), Some(0x6d7)); // Cyrillic_ve
        assert_eq!(keysym('я'), Some(0x6d1));
        assert_eq!(keysym('ъ'), Some(0x6df));
        assert_eq!(keysym('Ю'), Some(0x6e0));
        assert_eq!(keysym('ё'), Some(0x6a3));
        assert_eq!(keysym('f'), Some(0x66));
        assert_eq!(keysym('€'), Some(0x0100_20ac));
        assert_eq!(script_of('ж'), Some(Script::Cyrillic));
        assert_eq!(script_of('7'), None);
        assert_eq!(layout_script("ru"), Script::Cyrillic);
        assert_eq!(layout_script("us"), Script::Latin);
        assert!(layout_types('q') && layout_types('ы') && layout_types('\n'));
        assert!(!layout_types('😄') && !layout_types('€') && !layout_types('é'));
    }
}
