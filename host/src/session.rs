use crate::autorate::AutoCap;
use crate::conn::Conn;
use crate::devices::DEVICES;
use crate::platform::{
    now_us, start_audio, AudioCapture, AudioPacket, Event, MouseButton, PointerAction, Sink, Stream, StreamParams,
};
use crate::protocol::{c2h, h2c, read_msg, AudioMode, Hello, VERSION};
use crate::hub::{Hub, Link};
use crate::secure::{Rx, Security, Tx};
use crate::input::PointerPath;
use crate::udp::{self, UdpTx};

/// The iPad answered "charge only" to this computer's USB connection, or declined a knock over Wi-Fi.
#[derive(Debug)]
pub struct Declined;

impl std::fmt::Display for Declined {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the iPad stays with its current session")
    }
}

impl std::error::Error for Declined {}

/// Nothing came over a cable connection just opened. The iPad's app introduces itself within milliseconds; right after the
/// cable goes in, iOS now and then loses a connection it has accepted ("AppleUSBDeviceMux: session structure lost" in
/// usbmuxd's log, 3 times on 2026-12-23) and both ends would wait for each other. A new connection works.
#[derive(Debug)]
pub struct Silent;

/// How long the iPad's first message over the cable may take.
const FIRST_WORD: Duration = Duration::from_secs(1);

impl std::fmt::Display for Silent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the iPad said nothing on the new connection")
    }
}

impl std::error::Error for Silent {}

/// The iPad left this session for another computer (picked by its user): over the cable, leave it alone
/// until it is plugged in again.
#[derive(Debug)]
pub struct Left;

impl std::fmt::Display for Left {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the iPad switched to another computer")
    }
}

impl std::error::Error for Left {}

/// The session was ended from this computer's menu: over the cable, leave the device alone until it is plugged in again
/// or picked in the menu.
#[derive(Debug)]
pub struct EndedHere;

impl std::fmt::Display for EndedHere {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("disconnected from this computer's menu")
    }
}

impl std::error::Error for EndedHere {}

/// This computer may not capture its screen (macOS: Screen Recording not granted). The session ended
/// before making a virtual display; trying again changes nothing until the user grants it.
#[derive(Debug)]
pub struct NotAllowed;

impl std::fmt::Display for NotAllowed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Screen Recording is not allowed: turn on ShowMyScreen Host in System Settings → Privacy & Security → Screen Recording, then reopen it")
    }
}

impl std::error::Error for NotAllowed {}
use anyhow::{bail, Result};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::sync::Mutex;
use std::time::Duration;

/// Frame queue between the encoder and the socket. Deliberately small: if the link falls behind,
/// it is better to drop frames and request a keyframe than to accumulate latency.
const QUEUE_DEPTH: usize = 3;
/// Over the cable a stop is short and leaves the link free: the computer itself freezes for 60-150 ms when
/// busy (measured 2026-12-22: a program apart from USB and the iPad stopped at the same moments). ~130 ms of
/// frames wait it out and go at once after it, instead of 4-5 lost ones; while all is well the queue is empty.
const QUEUE_DEPTH_USB: usize = 8;

fn queue_depth(link: crate::hub::Link) -> usize {
    match link {
        crate::hub::Link::Usb => QUEUE_DEPTH_USB,
        crate::hub::Link::Net => QUEUE_DEPTH,
    }
}
/// ~5 ms per packet: about 0.3 s of slack before audio is dropped.
const AUDIO_QUEUE_DEPTH: usize = 64;
/// When to ping the client. Over Wi-Fi tiny pings keep the iPad's radio from dozing (a dozing radio
/// delays the next frame by up to its wake interval), but only when nothing else went out: frames and
/// audio keep it awake as well, so while they flow a ping only refreshes the RTT and proves the link (the
/// silence gate wants a PONG within 1 s). Over USB there is no radio: a ping now and then is enough.
/// Every ping costs the iPad a wake-up and a PONG (backlog 9, 10.3).
#[derive(Clone, Copy, Debug)]
struct PingPlan {
    /// ping when nothing went out for this long (Wi-Fi), 0 = never just for that (USB)
    keep_awake_us: u64,
    /// ping at least this often anyway
    every_us: u64,
    last_ping_us: u64,
}

impl PingPlan {
    fn wifi() -> Self {
        PingPlan { keep_awake_us: 100_000, every_us: 100_000, last_ping_us: 0 }
    }
    fn usb() -> Self {
        PingPlan { keep_awake_us: 0, every_us: 500_000, last_ping_us: 0 }
    }
    /// `last_media_us`: when a frame or an audio packet last went to the client.
    fn due(&self, now_us: u64, last_media_us: u64) -> bool {
        let since_ping = now_us.saturating_sub(self.last_ping_us);
        if since_ping >= self.every_us {
            return true;
        }
        self.keep_awake_us > 0 && since_ping >= self.keep_awake_us && now_us.saturating_sub(last_media_us) >= self.keep_awake_us
    }
    fn sent(&mut self, now_us: u64) {
        self.last_ping_us = now_us;
    }
}

/// Adaptive bitrate: back off fast when frames pile up, creep back up when the link is calm.
/// Over USB the link hardly ever congests: one bad second is the computer's own hiccup, and cutting the rate
/// only blurs the picture for seconds after it; only `bad_needed` bad seconds in a row back off.
///
/// Wi-Fi tells congestion from radio bursts by the RTT: a queue (ours, the router's, the iPad's) slows the
/// pings down with the video, while a burst of interference loses packets and leaves the pings fast. Lost
/// frames with a low RTT only hold the rate (a mild cut if they go on, never below half the cap): cutting
/// it does not stop interference, it only blurs the picture. Latency alone is not a signal on Wi-Fi either:
/// NACK repairs push p95 to 50–100 ms on a link with spare room.
struct RateControl {
    max: u32,
    cur: u32,
    calm: u32,
    /// p95 above this backs off, below `calm_ms` counts as calm (Wi-Fi is noisier than USB)
    congested_ms: f64,
    calm_ms: f64,
    /// back off to cur * backoff / 100; after `calm_needed` calm seconds grow by `grow` percent
    backoff: u32,
    grow: u32,
    calm_needed: u32,
    /// congested seconds in a row, and how many it takes to back off
    bad: u32,
    bad_needed: u32,
    /// Wi-Fi: RTT medians of the last windows (the baseline is their minimum) and which of the last
    /// windows lost a frame
    wifi: bool,
    rtts: VecDeque<f64>,
    losses: VecDeque<bool>,
    /// the cap moves by itself (STREAM_RATE 255): `max` follows it
    auto: Option<AutoCap>,
}

impl RateControl {
    const MIN_KBPS: u32 = 2000;
    /// Wi-Fi: the RTT baseline is the lowest window median over this many seconds
    const RTT_BASE_SECS: usize = 30;
    /// median RTT this far above the baseline is a queue; with a p95 above `congested_ms` a smaller rise is
    const QUEUE_MS: f64 = 40.0;
    const SLOW_QUEUE_MS: f64 = 15.0;
    /// a p95 above this counts against the automatic cap, not against the rate: the iPad 4 at 17-20 Mbit/s had it in
    /// every fourth second, at 8-14 in every tenth (2026-12-25), with the pings between the stops as fast as ever
    const SPIKE_MS: f64 = 60.0;
    /// lost frames in at least LOSS_SECS of the last LOSS_WINDOW seconds cost a mild cut
    const LOSS_WINDOW: usize = 8;
    const LOSS_SECS: usize = 4;

    fn new(max: u32) -> Self {
        RateControl {
            max,
            cur: max,
            calm: 0,
            congested_ms: 80.0,
            calm_ms: 35.0,
            backoff: 70,
            grow: 15,
            calm_needed: 2,
            bad: 0,
            bad_needed: 3,
            wifi: false,
            rtts: VecDeque::new(),
            losses: VecDeque::new(),
            auto: None,
        }
    }

    /// The lowest the rate goes: MIN_KBPS, or the cap if that is lower (--bitrate below it).
    fn floor(&self) -> u32 {
        Self::MIN_KBPS.min(self.max)
    }

    fn for_wifi(max: u32) -> Self {
        // Wi-Fi blips are frequent and short: back off gently and climb back quickly
        RateControl { congested_ms: 100.0, calm_ms: 50.0, backoff: 80, grow: 20, calm_needed: 1, bad_needed: 1, wifi: true, ..Self::new(max) }
    }

    /// The user chose another cap: it takes effect at once, a jam brings the rate down again.
    fn set_max(&mut self, max: u32) {
        self.max = max;
        self.cur = max;
        self.calm = 0;
        self.bad = 0;
    }

    /// The automatic cap on (from its lowest step) or off; true: `max` changed. Asked again, it goes on as it is.
    fn set_auto(&mut self, on: bool, cap: u32) -> bool {
        if on && self.auto.is_some() {
            return false;
        }
        self.auto = on.then(|| AutoCap::new(self.wifi));
        let cap = self.auto.as_ref().map_or(cap, AutoCap::cap);
        if cap == self.max {
            return false;
        }
        self.set_max(cap);
        true
    }

    /// Called once per second with the window just measured; returns a new target if it changed. With the
    /// automatic cap `max` may change too.
    fn update(&mut self, w: Window) -> Option<u32> {
        let before = self.cur;
        let judged = self.judge(w);
        if let Some(auto) = self.auto.as_mut() {
            match judged {
                // single late seconds are ordinary; several mean that the link stops more often under this stream
                Some(bad) => auto.second(w.kbps, bad || (self.wifi && w.p95_ms > Self::SPIKE_MS)),
                None => auto.idle(),
            }
            self.max = auto.cap();
            self.cur = self.cur.min(self.max); // a raised cap is climbed to as after a jam
        }
        (self.cur != before).then_some(self.cur)
    }

    /// Sets `cur` for the second just measured: was the link bad in it? None: nothing to judge.
    fn judge(&mut self, w: Window) -> Option<bool> {
        if w.frames < 10 {
            return None; // static screen: nothing to judge
        }
        // The iPad answers but confirms no frame at all: it shows no video now (the app is in the background).
        // Nothing to judge: the rate stays for its return (it sank to 2 Mbit/s, and the picture was soft for
        // half a minute after coming back, 2026-12-22 13:46).
        if w.acked == 0 && w.overflow == 0 && w.pong_age_ms <= 1000.0 {
            self.bad = 0;
            self.calm = 0;
            return None;
        }
        // silence is congestion too: few frames confirmed, or pings no longer answered
        let starving = w.acked * 2 < w.frames || w.pong_age_ms > 1000.0;
        let mut bad = w.dropped > 0 || w.overflow > 0 || starving;
        self.cur = if self.wifi && w.rtt_ms > 0.0 {
            let (next, congested) = self.wifi_next(w, starving);
            bad |= congested;
            next
        } else if w.dropped > 0 || w.overflow > 0 || w.p95_ms > self.congested_ms || starving {
            self.calm = 0;
            self.bad += 1;
            if self.bad >= self.bad_needed { (self.cur * self.backoff / 100).max(self.floor()) } else { self.cur }
        } else if w.p95_ms < self.calm_ms {
            self.bad = 0;
            self.calm += 1;
            if self.calm >= self.calm_needed { (self.cur * (100 + self.grow) / 100).min(self.max) } else { self.cur }
        } else {
            self.bad = 0;
            self.calm = 0;
            self.cur
        };
        Some(bad)
    }

    /// The next rate, and whether the link was congested.
    fn wifi_next(&mut self, w: Window, starving: bool) -> (u32, bool) {
        self.rtts.push_back(w.rtt_ms);
        if self.rtts.len() > Self::RTT_BASE_SECS {
            self.rtts.pop_front();
        }
        self.losses.push_back(w.dropped > 0);
        if self.losses.len() > Self::LOSS_WINDOW {
            self.losses.pop_front();
        }
        let base = self.rtts.iter().copied().fold(f64::INFINITY, f64::min);
        let queue = w.rtt_ms - base;
        let congested = starving
            || w.overflow > 0
            || queue > Self::QUEUE_MS
            || (w.p95_ms > self.congested_ms && queue > Self::SLOW_QUEUE_MS);
        let next = if congested {
            self.calm = 0;
            (self.cur * self.backoff / 100).max(self.floor())
        } else if w.dropped > 0 {
            self.calm = 0;
            if self.losses.iter().filter(|&&l| l).count() >= Self::LOSS_SECS {
                (self.cur * 90 / 100).max(self.max / 2).min(self.cur)
            } else {
                self.cur
            }
        } else {
            self.calm += 1;
            if self.calm >= self.calm_needed { (self.cur * (100 + self.grow) / 100).min(self.max) } else { self.cur }
        };
        (next, congested)
    }
}

/// The steps of the bitrate cap the client offers, Mbit/s. Over Wi-Fi lower ones: at 20 the rate held only half
/// of the time with the computer on Wi-Fi too (measured 2026-12-22), a better network may carry it.
fn rate_steps(wifi: bool) -> [u8; 3] {
    if wifi { [8, 14, 20] } else { [8, 20, 40] }
}

/// STREAM_RATE from the client: the cap follows the link (autorate.rs).
const RATE_AUTO: u8 = 255;

/// STREAM_RATE for the client: the cap in effect, the highest step, the steps, 1 if the cap is automatic.
fn rate_msg(cap: u32, wifi: bool, auto: bool) -> [u8; 6] {
    let [a, b, c] = rate_steps(wifi);
    [(cap / 1000).min(255) as u8, c, a, b, c, auto as u8]
}

/// The user's bitrate cap (STREAM_RATE), handed from the reader to the writer; 0: not chosen.
#[derive(Default)]
struct RateAsk {
    want: AtomicU8,
    changed: AtomicBool,
}

/// The bitrate cap in kbit/s for what the user wants: a step of this link, or the options' own cap (0: nothing
/// chosen; or a step of the other link).
fn rate_cap(want: u8, wifi: bool, kbps: u32, wifi_kbps: u32) -> u32 {
    if rate_steps(wifi).contains(&want) {
        want as u32 * 1000
    } else if wifi {
        kbps.min(wifi_kbps)
    } else {
        kbps
    }
}

/// The client fell silent (a radio blackout, a locked iPad): video into the void only fills the air and
/// the queues that the first answer has to get through. Hold it after 2 s with nothing from the iPad (no
/// PONG, confirmation, NACK or input, over TCP or UDP); the first word resumes it with a recovery frame.
#[derive(Default)]
struct SilenceGate {
    silent: bool,
}

#[derive(Debug, PartialEq)]
enum Silence {
    Began,
    Ended,
}

impl SilenceGate {
    /// The iPad's radio often pauses for a second or so with nothing wrong (90 % of the holds on 2026-12-20
    /// ended within 2 s at a normal RTT, each costing a keyframe): hold only after 2 s.
    const AFTER_US: u64 = 2_000_000;

    /// `last_heard_us` is 0 before anything came. Returns a change, once.
    fn update(&mut self, now_us: u64, last_heard_us: u64) -> Option<Silence> {
        let silent = last_heard_us != 0 && now_us.saturating_sub(last_heard_us) > Self::AFTER_US;
        if silent == self.silent {
            return None;
        }
        self.silent = silent;
        Some(if silent { Silence::Began } else { Silence::Ended })
    }

    fn silent(&self) -> bool {
        self.silent
    }
}

/// Median of RTT samples in µs, as ms (the upper one of an even count); 0 without samples.
fn median_ms(v: &mut Vec<u64>) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_unstable();
    v[v.len() / 2] as f64 / 1000.0
}

#[derive(Default)]
struct Stats {
    inflight: HashMap<u32, u64>,
    /// tells the capture when the link has stopped
    on_the_way: std::sync::Arc<crate::unshown::Unshown>,
    rtt_us: u64,
    /// every RTT measured in this window, µs
    rtts: Vec<u64>,
    latency: Vec<u64>,
    encode: Vec<u64>,
    frames: u32,
    bytes: u64,
    dropped: u32,
    /// frames the host itself dropped because the socket fell behind
    overflow: u32,
    /// current encoder target, kbit/s
    target_kbps: u32,
    /// "USB" or "Wi-Fi", shown first in the overlay
    link: &'static str,
    /// "TCP" or "UDP": how video travels right now
    transport: &'static str,
    /// the stream's size in pixels, shown after the transport (it depends on the client's low-latency choice)
    size: (u32, u32),
    acked: u32,
    last_pong_us: u64,
    /// when anything came from the iPad (TCP or UDP): the silence gate's proof of life. A PONG alone
    /// is not enough: it rides TCP, which a Wi-Fi hiccup holds back while UDP confirmations get through.
    last_heard_us: u64,
    /// the window that the last report() summarized, for the bitrate controller
    last: Window,
    /// the touch path: how pointer moves arrive and how soon a frame shows them
    input: crate::input_meter::InputMeter,
    /// frame_id → long-term reference token of frames not yet confirmed by the client
    ltr: HashMap<u32, i64>,
    /// tokens of long-term references the client showed, for the encoder (the writer hands them over)
    ltr_acks: Vec<i64>,
    /// frames lost on purpose (IPD_TEST_LOSE)
    test_loss: crate::test_loss::TestLoss,
    /// audio bytes sent in this window (the host log shows the real audio bitrate)
    audio_bytes: u64,
    /// the loudest captured sample in this window: packets go out for silence as well
    audio_peak: u16,
    /// when a frame or an audio packet last went to the client (pings fill only the gaps)
    last_media_us: u64,
}

#[derive(Default, Clone, Copy)]
struct Window {
    frames: u32,
    p95_ms: f64,
    dropped: u32,
    /// the host's queue to the socket overflowed
    overflow: u32,
    /// frames the client confirmed in this window
    acked: u32,
    /// time since anything came from the iPad, ms
    pong_age_ms: f64,
    /// median RTT of the window, ms (0: no pong came back)
    rtt_ms: f64,
    /// video sent, kbit/s
    kbps: u32,
}

impl Stats {
    fn heard(&mut self, now_us: u64) {
        self.last_heard_us = now_us;
    }

    /// Returns the line for the host log (English) and for the client overlay (in its language).
    fn report(&mut self, client_ru: bool) -> (String, String) {
        fn avg(v: &[u64]) -> f64 {
            if v.is_empty() { 0.0 } else { v.iter().sum::<u64>() as f64 / v.len() as f64 / 1000.0 }
        }
        self.latency.sort_unstable();
        let p95 = self.latency.get(self.latency.len() * 95 / 100).copied().unwrap_or(0) as f64 / 1000.0;
        let (fps, mbps, lat, enc, rtt, dropped) = (
            self.frames,
            self.bytes as f64 * 8.0 / 1e6,
            avg(&self.latency),
            avg(&self.encode),
            self.rtt_us as f64 / 1000.0,
            self.dropped,
        );
        let tgt = self.target_kbps as f64 / 1000.0;
        let link = self.link;
        let transport = self.transport;
        let (w, h) = self.size;
        let ru = format!(
            "{link} · {transport} · {w}×{h} · {fps} fps  {mbps:.1}/{tgt:.0} Мбит/с  задержка {lat:.1} мс (p95 {p95:.1})  захват+кодер {enc:.1} мс  rtt {rtt:.1} мс  пропущено {dropped}"
        );
        let en = format!(
            "{link} · {transport} · {w}×{h} · {fps} fps  {mbps:.1}/{tgt:.0} Mbit/s  latency {lat:.1} ms (p95 {p95:.1})  capture+encode {enc:.1} ms  rtt {rtt:.1} ms  dropped {dropped}"
        );
        // the touch-path and audio measurements go to the host log only: the overlay stays short
        let en_audio = if self.audio_bytes > 0 { format!("{en}  audio {} kbit/s, {}", self.audio_bytes * 8 / 1000, loudness(self.audio_peak)) } else { en.clone() };
        self.audio_bytes = 0;
        self.audio_peak = 0;
        let log = match self.input.take() {
            Some(i) => format!(
                "{en_audio}  touch {} moves, gap max {:.0} ms, uplink p95 +{:.0} ms, to capture {:.1} ms, to shown {:.0} ms",
                i.moves, i.max_gap_ms, i.uplink_p95_ms, i.to_capture_ms, i.to_shown_ms
            ),
            None => en_audio,
        };
        let pong_age_ms = if self.last_heard_us == 0 { 0.0 } else { now_us().saturating_sub(self.last_heard_us) as f64 / 1000.0 };
        let rtt_ms = median_ms(&mut self.rtts);
        self.rtts.clear();
        self.last =
            Window { frames: self.frames, p95_ms: p95, dropped: self.dropped, overflow: self.overflow, acked: self.acked, pong_age_ms, rtt_ms, kbps: (mbps * 1000.0) as u32 };
        self.overflow = 0;
        self.acked = 0;
        let s = (log, if client_ru { ru } else { en });
        self.latency.clear();
        self.encode.clear();
        self.frames = 0;
        self.bytes = 0;
        self.dropped = 0;
        s
    }
}

/// Where system audio plays, kept across sessions. The client (AUDIO_MODE) and the computer's menu both
/// switch it; the running session applies a switch and tells the client (AUDIO_STATE).
pub struct AudioSwitch {
    mode: AtomicU8,
    generation: std::sync::atomic::AtomicU64,
}

impl AudioSwitch {
    pub const fn new(mode: AudioMode) -> Self {
        AudioSwitch { mode: AtomicU8::new(mode as u8), generation: std::sync::atomic::AtomicU64::new(0) }
    }
    pub fn set(&self, mode: AudioMode) {
        self.mode.store(mode as u8, Ordering::SeqCst);
        self.generation.fetch_add(1, Ordering::SeqCst);
    }
    pub fn get(&self) -> AudioMode {
        AudioMode::from_u8(self.mode.load(Ordering::SeqCst))
    }
    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }
    /// True once per switch since `seen` (a switch to the same mode counts: the client waits for an answer).
    fn changed(&self, seen: &mut u64) -> bool {
        let g = self.generation();
        let c = g != *seen;
        *seen = g;
        c
    }
}

pub static AUDIO_SWITCH: AudioSwitch = AudioSwitch::new(AudioMode::Computer);

/// What the iPad shows: the second display (false) or the computer's own screen (true, mirroring). Kept
/// across sessions; the client (DISPLAY_MODE) and the computer's menu both switch it, the last switch wins.
pub struct DisplaySwitch {
    mirror: AtomicBool,
    /// the screen to mirror as the platform names it for good ("": the main one); chosen in the computer's menu
    screen: Mutex<String>,
    /// where the choice is kept for the host's next start (None: it is not)
    file: Mutex<Option<std::path::PathBuf>>,
    generation: std::sync::atomic::AtomicU64,
}

impl DisplaySwitch {
    pub const fn new() -> Self {
        DisplaySwitch {
            mirror: AtomicBool::new(false),
            screen: Mutex::new(String::new()),
            file: Mutex::new(None),
            generation: std::sync::atomic::AtomicU64::new(0),
        }
    }
    pub fn set(&self, mirror: bool) {
        self.mirror.store(mirror, Ordering::SeqCst);
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.save();
    }
    /// Mirror this screen from now on.
    pub fn set_screen(&self, screen: &str) {
        *self.screen.lock().unwrap() = screen.to_string();
        self.set(true);
    }
    pub fn get(&self) -> bool {
        self.mirror.load(Ordering::SeqCst)
    }
    pub fn screen(&self) -> String {
        self.screen.lock().unwrap().clone()
    }
    /// Takes the choice kept in this file, if any, and keeps every later one there.
    /// Two lines: "mirror" or "second", then the screen.
    pub fn remember(&self, file: std::path::PathBuf) {
        if let Ok(text) = std::fs::read_to_string(&file) {
            let mut lines = text.lines();
            self.mirror.store(lines.next() == Some("mirror"), Ordering::SeqCst);
            *self.screen.lock().unwrap() = lines.next().unwrap_or("").to_string();
        }
        *self.file.lock().unwrap() = Some(file);
    }
    fn save(&self) {
        let file = self.file.lock().unwrap(); // held while writing: the menu and a session may both switch
        let Some(path) = file.as_ref() else { return };
        let text = format!("{}\n{}\n", if self.get() { "mirror" } else { "second" }, self.screen());
        let tmp = path.with_extension("tmp");
        if let Err(e) = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path)) {
            eprintln!("cannot keep the display mode in {}: {e}", path.display());
        }
    }
    /// True once per switch since `seen` (u64::MAX: not applied yet; a switch to the same mode counts).
    fn changed(&self, seen: &mut u64) -> bool {
        let g = self.generation.load(Ordering::SeqCst);
        let c = g != *seen;
        *seen = g;
        c
    }
}

pub static DISPLAY_SWITCH: DisplaySwitch = DisplaySwitch::new();

/// View only: input from the iPad is dropped while either side has locked it. The iPad (INPUT_LOCK) sets
/// and lifts only its own lock; the computer's menu sets its own, and lifting it lifts the iPad's too.
pub struct InputLock {
    client: AtomicBool,
    host: AtomicBool,
    generation: std::sync::atomic::AtomicU64,
    /// the latest session's number: only its end clears the iPad's lock (a cable session takes over from
    /// Wi-Fi before the Wi-Fi one has ended)
    session: Mutex<u64>,
}

impl InputLock {
    pub const fn new() -> Self {
        InputLock {
            client: AtomicBool::new(false),
            host: AtomicBool::new(false),
            generation: std::sync::atomic::AtomicU64::new(0),
            session: Mutex::new(0),
        }
    }
    /// A session starts with the iPad's lock off (the iPad sends it again); returns the session's number.
    pub fn begin_session(&self) -> u64 {
        let mut s = self.session.lock().unwrap_or_else(|e| e.into_inner());
        *s += 1;
        self.set_client(false);
        *s
    }
    /// The session ended: its iPad's lock goes with it, unless a newer session has begun.
    pub fn end_session(&self, id: u64) {
        let s = self.session.lock().unwrap_or_else(|e| e.into_inner());
        if *s == id && self.client.load(Ordering::SeqCst) {
            self.set_client(false);
        }
    }
    pub fn set_client(&self, on: bool) {
        self.client.store(on, Ordering::SeqCst);
        self.generation.fetch_add(1, Ordering::SeqCst);
    }
    /// The computer's menu: off lifts both locks.
    pub fn set_host(&self, on: bool) {
        self.host.store(on, Ordering::SeqCst);
        if !on {
            self.client.store(false, Ordering::SeqCst);
        }
        self.generation.fetch_add(1, Ordering::SeqCst);
    }
    /// bit 0: locked on the iPad, bit 1: locked on the computer (INPUT_LOCK to the client)
    pub fn flags(&self) -> u8 {
        self.client.load(Ordering::SeqCst) as u8 | (self.host.load(Ordering::SeqCst) as u8) << 1
    }
    pub fn locked(&self) -> bool {
        self.flags() != 0
    }
    /// True once per change since `seen` (u64::MAX: not reported yet).
    fn changed(&self, seen: &mut u64) -> bool {
        let g = self.generation.load(Ordering::SeqCst);
        let c = g != *seen;
        *seen = g;
        c
    }
}

pub static INPUT_LOCK: InputLock = InputLock::new();

/// System audio for one session: starts/stops capture as the mode changes.
struct Audio<'a> {
    wanted: bool,
    mode: &'a AudioSwitch,
    tx: SyncSender<AudioPacket>,
    capture: Mutex<Option<Box<dyn AudioCapture>>>,
}

impl Audio<'_> {
    /// Applies the current mode and returns what is actually in effect.
    fn apply(&self) -> AudioMode {
        let mode = self.mode.get();
        let mut cap = self.capture.lock().unwrap();
        if !self.wanted || mode == AudioMode::Computer {
            *cap = None; // dropping the capture unmutes the computer
            return if self.wanted { AudioMode::Computer } else { mode };
        }
        match cap.as_ref() {
            Some(c) => c.set_local_muted(true),
            None => match start_audio(true, self.tx.clone()) {
                Ok(c) => *cap = Some(c),
                Err(e) => {
                    eprintln!("audio: {e:#}");
                    return AudioMode::Computer;
                }
            },
        }
        mode
    }
}

/// The stream size for a client that prefers low latency: at most 1280×960 worth of pixels, the same
/// aspect ratio, multiples of 16 (whole macroblocks). The iPad 4 decodes a 1664×1248 frame in ~14 ms and
/// a 1280×960 one in ~10.5 ms (keyframes 33 → 16 ms; BACKLOG 10.1), at the cost of a softer picture.
/// The balanced stream: the largest size with the screen's exact aspect ratio, whole macroblocks on both
/// sides, of at most 1440×1080 pixels (the iPad 4: 1408×1056, decoded steadily at 60 fps — 2026-12-21,
/// 1440×1080 p95 13.2 ms against 1664×1248's 15.3). No exact size: as low_latency_size, at that limit.
fn balanced_size(w: u32, h: u32) -> (u32, u32) {
    const MAX_PIXELS: u64 = 1440 * 1080;
    if w as u64 * h as u64 <= MAX_PIXELS {
        return (w, h);
    }
    let mut ew = w / 16 * 16;
    while ew >= 16 {
        if (ew as u64 * h as u64).is_multiple_of(w as u64) {
            let eh = (ew as u64 * h as u64 / w as u64) as u32;
            if eh.is_multiple_of(16) && ew as u64 * eh as u64 <= MAX_PIXELS {
                return (ew, eh);
            }
        }
        ew -= 16;
    }
    let k = (MAX_PIXELS as f64 / (w as f64 * h as f64)).sqrt();
    let round16 = |v: f64| ((v / 16.0).floor() as u32 * 16).max(16);
    (round16(w as f64 * k), round16(h as f64 * k))
}

/// The stream size of a mode (HELLO flags or STREAM_MODE): 0 full sharpness, 1 balance, 2 low latency.
fn mode_size(full: (u32, u32), mode: u8) -> (u32, u32) {
    match mode {
        1 => balanced_size(full.0, full.1),
        2 => low_latency_size(full.0, full.1),
        _ => full,
    }
}

/// The largest size inside `within` with a mirrored screen's shape: the bars of a screen of another shape are not
/// sent, the client draws them (its layer fits any picture whole). Whole macroblocks where that keeps the shape.
pub(crate) fn mirrored_size(within: (u32, u32), screen: Option<(f64, f64)>) -> (u32, u32) {
    let (w, h) = (within.0 as f64, within.1 as f64);
    let Some((sw, sh)) = screen.filter(|s| s.0 > 0.0 && s.1 > 0.0) else { return within };
    let round = |v: f64, most: u32| {
        let whole = (v / 16.0).round() * 16.0;
        let v = if (whole - v).abs() <= v * 0.004 { whole } else { (v / 2.0).round() * 2.0 };
        (v as u32).clamp(16, most)
    };
    let k = (w / sw).min(h / sh);
    (round(sw * k, within.0), round(sh * k, within.1))
}

/// The stream's current size, shared by the reader (STREAM_MODE changes it), the thread that follows the mirrored
/// screen's shape (follow_shape) and the writer (CONFIG over TCP).
struct StreamSize {
    full: (u32, u32),
    /// the client's stream mode (mode_size)
    mode: AtomicU8,
    /// one change at a time; never taken by the writer, which must go on taking frames during a change
    changing: Mutex<()>,
    cur: Mutex<(u32, u32)>,
    /// set by the reader when the size changed: the writer waits for the new keyframe
    changed: AtomicBool,
}

impl StreamSize {
    fn want(&self, stream: &dyn Stream) -> (u32, u32) {
        mirrored_size(mode_size(self.full, self.mode.load(Ordering::SeqCst)), stream.mirror_shape())
    }

    /// Brings the running stream to the size it should have now. Returns that size and whether it is in effect.
    fn apply(&self, stream: &dyn Stream) -> ((u32, u32), bool) {
        let _one = self.changing.lock().unwrap();
        let want = self.want(stream);
        let cur = *self.cur.lock().unwrap();
        // the writer learns of the change before the new encoder makes its keyframe: told after, it
        // could pass that keyframe and then wait for another that never comes (a frozen picture), or
        // forget the new SPS/PPS that came just before (a keyframe decoded with the old ones: green
        // garbage until the next change; both seen 2026-12-22 with quick taps)
        let applied = want == cur || {
            *self.cur.lock().unwrap() = want;
            self.changed.store(true, Ordering::SeqCst);
            let ok = stream.resize(want.0, want.1);
            if !ok {
                *self.cur.lock().unwrap() = cur;
                stream.request_keyframe(); // the writer waits for one: the old size's then
            }
            ok
        };
        (want, applied)
    }
}

/// Resizes the stream when the writer says the mirrored screen's shape may have changed; ends with the writer.
/// Not on the writer's own thread: the encoder may wait for room in the queue the writer empties.
fn follow_shape(size: &StreamSize, stream: &dyn Stream, asked: Receiver<()>) {
    while asked.recv().is_ok() {
        let before = *size.cur.lock().unwrap();
        let ((w, h), ok) = size.apply(stream);
        if (w, h) != before {
            eprintln!("{} stream: {w}x{h}{}", wall_clock(), if ok { ", the shape of the screen shown" } else { " refused, the size stays" });
        }
    }
}

fn low_latency_size(w: u32, h: u32) -> (u32, u32) {
    const MAX_PIXELS: f64 = 1280.0 * 960.0;
    let px = w as f64 * h as f64;
    if px <= MAX_PIXELS {
        return (w, h);
    }
    let k = (MAX_PIXELS / px).sqrt();
    let round16 = |v: f64| ((v / 16.0).floor() as u32 * 16).max(16);
    (round16(w as f64 * k), round16(h as f64 * k))
}

/// A device's id as it announces it over Bonjour: the start of its key.
fn device_id(key: &[u8; 32]) -> String {
    crate::secure::hex(&key[..8])
}

fn send(w: &Mutex<Tx>, ty: u8, parts: &[&[u8]]) -> std::io::Result<()> {
    w.lock().unwrap().send(ty, parts)
}

pub fn run(
    conn: Box<dyn Conn>,
    make_display: crate::hub::Make,
    options: &crate::fit::Options,
    sec: &Security,
    require_secure: bool,
    link: Link,
    hub: &Hub,
    wifi_kbps: u32,
) -> Result<()> {
    let t0 = std::time::Instant::now();
    conn.tune();
    conn.set_read_timeout_conn(Some(Duration::from_secs(5)))?;
    let mut reader = conn.try_clone_conn()?;
    let cancel = conn.try_clone_conn()?;
    let cut = conn.try_clone_conn()?;
    // closes the link when the reader stops, so a writer blocked on a dead link (seen over USB: 36 s
    // until the send timed out) gives up at once instead of holding the session
    let closer = Mutex::new(conn.try_clone_conn()?);
    let peer_addr = conn.peer_addr_conn();
    let mut udp_key: Option<[u8; 32]> = None;
    let mut up_key: Option<[u8; 32]> = None; // datagrams from the client (input)
    let mut writer = conn;

    // Over the network the client opens with the secure handshake; over USB it introduces itself
    // (IDENTITY) and then decides whether to take this computer or stay with the current one.
    if link == Link::Usb {
        reader.set_read_timeout_conn(Some(FIRST_WORD))?;
        DEVICES.met(None, "device");
    }
    let (mut ty, mut payload) = read_msg(&mut *reader).map_err(|e| match e.downcast_ref::<std::io::Error>().map(|e| e.kind()) {
        Some(std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) if link == Link::Usb => Silent.into(),
        _ => e,
    })?;
    if link == Link::Usb {
        reader.set_read_timeout_conn(Some(Duration::from_secs(5)))?;
    }
    let mut peer: Option<[u8; 32]> = None;
    let mut device = String::from("device");
    if ty == c2h::IDENTITY && link == Link::Usb {
        peer = payload.get(..32).and_then(|k| k.try_into().ok());
        let name = String::from_utf8_lossy(payload.get(32..).unwrap_or_default()).into_owned();
        device = name.clone();
        DEVICES.met(peer.map(|k| device_id(&k)), &name);
        crate::protocol::write_msg(&mut *writer, h2c::IDENTITY, &[&sec.public_key(), sec.name.as_bytes()])?;
        // the iPad may ask its user first
        reader.set_read_timeout_conn(Some(Duration::from_secs(60)))?;
        (ty, payload) = read_msg(&mut *reader)?;
        reader.set_read_timeout_conn(Some(Duration::from_secs(5)))?;
        if ty == c2h::BUSY {
            return Err(Declined.into());
        }
        eprintln!("USB device '{name}'");
    }
    let (mut link_rx, link_tx, ty, payload) = if ty == c2h::SEC_HELLO {
        let (txc, rxc, name, key) = sec.handshake(&mut reader, &mut writer, &payload)?;
        peer = Some(key);
        device = name.clone();
        udp_key = Some(txc.udp_key());
        up_key = Some(rxc.udp_key());
        eprintln!("link: encrypted, device '{name}'");
        let mut rx = Rx { conn: reader, cipher: Some(rxc) };
        // the iPad may be showing another computer and ask its user first (up to 30 s)
        rx.conn.set_read_timeout_conn(Some(Duration::from_secs(60)))?;
        let (ty, payload) = rx.recv()?;
        // the iPad's Wi-Fi drops out for seconds at a time; ride that out instead of ending the session
        rx.conn.set_read_timeout_conn(Some(Duration::from_secs(15)))?;
        if ty == c2h::BUSY {
            return Err(Declined.into());
        }
        (rx, Tx { conn: writer, cipher: Some(txc) }, ty, payload)
    } else {
        if require_secure {
            bail!("the client did not start an encrypted session (update the iPad app)");
        }
        eprintln!("link: plain (USB)");
        (Rx { conn: reader, cipher: None }, Tx { conn: writer, cipher: None }, ty, payload)
    };
    let writer = Mutex::new(link_tx);
    if ty != c2h::HELLO {
        bail!("expected HELLO, got {ty:#x}");
    }
    let mut hello = Hello::parse(&payload)?;
    hello.wants_audio &= !crate::platform::testing(); // the test picture has no sound, and must not mute this computer
    eprintln!(
        "client: protocol v{}, screen {}x{}{}, H.264 level {}, up to {} fps, language {}, audio {}",
        hello.version,
        hello.width,
        hello.height,
        hello.scale.map(|s| format!(" @{s}x")).unwrap_or_default(),
        hello.level,
        hello.max_fps,
        if hello.russian { "ru" } else { "en" },
        if hello.wants_audio { "yes" } else { "no" }
    );
    if hello.version != VERSION {
        bail!("incompatible protocol version {} (need {VERSION})", hello.version);
    }
    let (shape, mut params) = options.for_client(&hello);
    let full = (params.width, params.height);
    let mode = if hello.balanced { 1 } else if hello.low_latency { 2 } else { 0 };
    let mirrored = (DISPLAY_SWITCH.get() || !crate::platform::has_second_display()).then(crate::platform::mirror_shape).flatten();
    (params.width, params.height) = mirrored_size(mode_size(full, mode), mirrored);

    // without the permission the capture fails only after the virtual display was made (the computer's
    // screens rearrange each time): tell the iPad why and end here
    if !crate::platform::capture_allowed() {
        let _ = send(&writer, h2c::NOT_ALLOWED, &[&[1]]);
        return Err(NotAllowed.into());
    }
    // one session at a time: USB takes over from Wi-Fi, otherwise the newcomer is told we are busy
    let _holding = match hub.claim(link, peer, cancel) {
        Ok(h) => h,
        Err(e) => {
            let _ = writer.lock().unwrap().send(h2c::BUSY, &[b"busy"]);
            return Err(e);
        }
    };
    eprintln!("session ready to stream after {} ms (handshake + HELLO)", t0.elapsed().as_millis());
    crate::knock::session_started();
    let left = AtomicBool::new(false); // the iPad said it is leaving for another computer
    let shown = DEVICES.begin(peer.map(|k| device_id(&k)), &device, link, cut);
    let _ended = Ended { peer, device: &device, link, left: &left, shown: &shown };
    crate::platform::set_status(crate::platform::Status::Connected(&device, link.label()));
    // GNOME refuses new screencast sessions while the screen is locked: keep the link, let the iPad go
    // dark (SLEEP) and try again every second until the screen is unlocked or the iPad goes away
    let mut waiting = false;
    let mut pipe = hub.lend(loop {
        match hub.take_pipeline(&params, &shape, make_display) {
            Ok(p) => break p,
            Err(e) if crate::platform::display_retry_later(&e) => {
                if !waiting {
                    waiting = true;
                    eprintln!("{} screen locked: waiting for it to be unlocked (the iPad stays dark)", wall_clock());
                    send(&writer, h2c::SLEEP, &[&[1]])?;
                }
                if shown.ended() {
                    send(&writer, h2c::ENDED, &[])?;
                    std::thread::sleep(Duration::from_millis(300)); // it closes the connection when it has read this
                    return Err(EndedHere.into());
                }
                send(&writer, h2c::PING, &[&now_us().to_be_bytes()])?; // a gone iPad ends the wait
                std::thread::sleep(Duration::from_secs(1));
            }
            Err(e) => return Err(e),
        }
    });
    if waiting {
        eprintln!("{} screen unlocked: starting the stream", wall_clock());
    }
    let (tx, rx) = sync_channel(queue_depth(link));
    pipe.sink.attach(tx);
    let on_the_way = pipe.sink.count_unshown(link == crate::hub::Link::Net);
    pipe.stream.set_view(hello.width as u32, hello.height as u32);
    pipe.stream.request_keyframe(); // a reused pipeline re-sends its last image as a keyframe
    let (sink, stream): (&Sink, &dyn Stream) = (&pipe.sink, &*pipe.stream);
    eprintln!(
        "display: {}x{}{}, stream: {}x{} @ {} fps, {} kbit/s{}",
        shape.width,
        shape.height,
        if shape.hidpi { " HiDPI" } else { "" },
        params.width,
        params.height,
        params.fps,
        params.bitrate_kbps,
        if hello.balanced { " (balanced: the client asked for a medium stream)" } else if hello.low_latency { " (low latency: the client asked for a smaller stream)" } else { "" }
    );

    let (atx, arx) = sync_channel::<AudioPacket>(AUDIO_QUEUE_DEPTH);
    let audio = Audio { wanted: hello.wants_audio, mode: &AUDIO_SWITCH, tx: atx, capture: Mutex::new(None) };
    let mut audio_seen = AUDIO_SWITCH.generation(); // applied just below: later switches come from the writer
    if hello.wants_audio {
        let m = audio.apply();
        send(&writer, h2c::AUDIO_STATE, &[&[m as u8]])?;
    }

    // video and audio over UDP once the client asks for it (network sessions only)
    let udp: Mutex<Option<UdpTx>> = Mutex::new(None);
    let (pointer, pointer_rx) = PointerPath::new();
    let media = Media {
        udp: &udp,
        udp_seq: udp::Seq::default(),
        key: udp_key,
        up_key,
        peer: peer_addr,
        input: pointer,
        size: StreamSize { full, mode: AtomicU8::new(mode), changing: Mutex::new(()), cur: Mutex::new((params.width, params.height)), changed: AtomicBool::new(false) },
        rate: RateAsk::default(),
    };
    let alive = AtomicBool::new(true);
    let stats = Mutex::new(Stats {
        test_loss: crate::test_loss::TestLoss::new(),
        link: link.label(),
        size: (params.width, params.height),
        on_the_way,
        ..Default::default()
    });
    let lock_session = INPUT_LOCK.begin_session(); // before the writer's first report
    let res = std::thread::scope(|sc| {
        let rd = sc.spawn(|| {
            let r = reader_loop(&mut link_rx, stream, &stats, &audio, &writer, &media, &left, hello.recovery);
            alive.store(false, Ordering::SeqCst);
            closer.lock().unwrap_or_else(|e| e.into_inner()).shutdown_conn();
            r
        });
        let au = sc.spawn(|| {
            let r = audio_loop(arx, &writer, &alive, &udp, hello.opus, &stats);
            alive.store(false, Ordering::SeqCst);
            r
        });
        let inp = sc.spawn(|| input_loop(&media, &stats, &writer, &alive));
        let post = sc.spawn(|| crate::input::post(pointer_rx, stream, &alive));
        let (reshape, asked) = sync_channel(1);
        let shape = sc.spawn(|| follow_shape(&media.size, stream, asked));
        let res = writer_loop(&writer, rx, sink, stream, &stats, &alive, &params, &media.size, reshape, &media.rate, hello.russian, &udp, wifi_kbps, &audio, &mut audio_seen, &shown);
        alive.store(false, Ordering::SeqCst);
        writer.lock().unwrap().conn.shutdown_conn();
        let rres = rd.join().unwrap_or_else(|_| bail!("reader thread panicked"));
        let ares = au.join().unwrap_or_else(|_| bail!("audio thread panicked"));
        let _ = inp.join();
        let _ = post.join();
        let _ = shape.join();
        res.and(rres).and(ares)
    });
    INPUT_LOCK.end_session(lock_session);
    *audio.capture.lock().unwrap() = None; // stop audio first: it unmutes the computer
    let (sw, sh) = *media.size.cur.lock().unwrap();
    pipe.set_size(sw, sh); // a reconnect reuses the pipeline only at its current size
    drop(pipe); // kept briefly so a reconnect is quick (any early return above hands it back too)
    if shown.ended() {
        return Err(EndedHere.into());
    }
    if left.load(Ordering::SeqCst) {
        return Err(Left.into());
    }
    res
}

/// Local time as HH:MM:SS for the log, so moments the user remembers can be found.
pub(crate) fn wall_clock() -> String {
    let (h, m, s) = crate::logfiles::local_clock();
    format!("{h:02}:{m:02}:{s:02}")
}

/// Whether a frame goes to the client. After a lost frame (`waiting_key`) only a keyframe repairs the
/// stream; resuming after a hold the client lost nothing, so a recovery frame (from a long-term reference it
/// showed) will do as well.
fn pass_frame(waiting_key: bool, resuming: bool, keyframe: bool, recovery: bool) -> bool {
    !waiting_key || keyframe || (resuming && recovery)
}

/// What the writer sends of the frames in its queue.
struct Gate {
    /// frames are missing: nothing goes until one that needs none of them
    waiting_key: bool,
    /// ... after a silence: skipped frames are not losses
    resuming: bool,
    /// ... for the keyframe of a new stream size: the same, but no recovery frame
    resized: bool,
    /// frames taken from the queue, those of a silence too
    taken: u64,
}

impl Gate {
    fn new() -> Gate {
        Gate { waiting_key: true, resuming: false, resized: false, taken: 0 }
    }

    /// The next frame of the queue: whether one was lost to a full queue since the last look (the picture is broken until
    /// a keyframe, to be asked for), and whether this one goes to the client. A keyframe that was in the queue before the
    /// loss goes, but the wait begins again where the lost frame is missing.
    fn frame(&mut self, sink: &Sink, keyframe: bool, recovery: bool) -> (bool, bool) {
        let lost = sink.overflow.swap(false, Ordering::SeqCst);
        self.waiting_key |= lost | sink.gap_before(self.taken);
        let pass = pass_frame(self.waiting_key, self.resuming, keyframe, recovery);
        if pass {
            *self = Gate { waiting_key: false, resuming: false, resized: false, taken: self.taken };
        }
        (lost, pass)
    }
}

/// UDP carries frames and audio only: on a still screen without audio nothing may go for seconds, and the
/// client could not tell that from a dead UDP path. A probe once a second when nothing else went keeps
/// it hearing from us (and falling back to TCP only when UDP really stopped).
fn udp_keepalive_due(now_us: u64, last_media_us: u64, last_probe_us: u64) -> bool {
    now_us.saturating_sub(last_media_us.max(last_probe_us)) >= 1_000_000
}

/// Tells the safety net that the session ended, however it ends (an early error too): a session that
/// cleared it at its start must arm it again (see knock).
struct Ended<'a> {
    peer: Option<[u8; 32]>,
    device: &'a str,
    link: Link,
    left: &'a AtomicBool,
    shown: &'a crate::devices::Session<'a>,
}

impl Drop for Ended<'_> {
    fn drop(&mut self) {
        crate::knock::session_ended(self.peer, self.device, self.link, self.left.load(Ordering::SeqCst) || self.shown.ended());
    }
}

/// What a session needs to move media to UDP.
struct Media<'a> {
    udp: &'a Mutex<Option<UdpTx>>,
    /// the seq (nonce) of datagrams to the client, across all the session's UDP sockets
    udp_seq: udp::Seq,
    key: Option<[u8; 32]>,
    /// key of the client's datagrams (None on USB)
    up_key: Option<[u8; 32]>,
    peer: Option<std::net::SocketAddr>,
    /// pointer input arriving over UDP and TCP, merged
    input: PointerPath,
    /// the stream's size (STREAM_MODE changes it during the session)
    size: StreamSize,
    /// the bitrate cap the user wants (STREAM_RATE)
    rate: RateAsk,
}

/// Datagrams from the client on the media socket: pointer moves, frame acknowledgements and NACKs. They
/// ride UDP so that one lost packet does not hold up everything behind it, as it would on TCP.
fn input_loop(media: &Media, stats: &Mutex<Stats>, w: &Mutex<Tx>, alive: &AtomicBool) {
    let Some(key) = media.up_key else { return };
    let mut sock: Option<(u64, std::net::UdpSocket)> = None;
    let mut confirmed = false;
    let mut buf = [0u8; 2048];
    while alive.load(Ordering::SeqCst) {
        let current = media.udp.lock().unwrap().as_ref().map(|u| u.id);
        if sock.as_ref().map(|s| s.0) != current {
            sock = media.udp.lock().unwrap().as_ref().and_then(|u| u.socket().ok().map(|s| (u.id, s)));
            if let Some((_, s)) = &sock {
                let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
            }
            confirmed = false;
        }
        let Some((_, s)) = &sock else {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        };
        let Ok(n) = s.recv(&mut buf) else { continue }; // timeout, or the port refused for a moment
        let Some((seq, body)) = crate::secure::open_datagram(&key, &buf[..n]) else { continue };
        stats.lock().unwrap().heard(now_us());
        let Some((&kind, p)) = body.split_first() else { continue };
        if !confirmed {
            confirmed = true;
            // The client keeps its moves, acknowledgements and NACKs on TCP until it hears this. Any datagram
            // of its proves the path (it sends a probe as UDP starts): a session nobody touches used to keep
            // all of them on TCP, whose retransmissions after a loss silenced the iPad for 13 s (2026-12-20).
            // flags: bit 0 = "shown at" datagrams understood
            if send(w, h2c::INPUT_UDP, &[&[1u8]]).is_ok() {
                eprintln!("input over UDP");
            }
        }
        match kind {
            crate::input::KIND_INPUT => {
                let (sent, released) = media.input.datagram(seq, p);
                {
                    let mut s = stats.lock().unwrap();
                    if sent.is_some() {
                        s.input.on_move(now_us(), sent);
                    }
                    if released {
                        s.input.on_release();
                    }
                }
            }
            crate::input::KIND_SHOWN => {
                for id in p.chunks_exact(4) {
                    frame_shown(stats, u32::from_be_bytes([id[0], id[1], id[2], id[3]]), None);
                }
            }
            crate::input::KIND_SHOWN_AT => {
                for c in p.chunks_exact(8) {
                    let id = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
                    frame_shown(stats, id, Some(u32::from_be_bytes([c[4], c[5], c[6], c[7]])));
                }
            }
            crate::input::KIND_NACK => {
                let _ = nack(media, p);
            }
            _ => {}
        }
    }
}

/// The client handed a frame to its display (FRAME_SHOWN over TCP or UDP), at `client_ms` on its clock
/// if it said.
fn frame_shown(stats: &Mutex<Stats>, id: u32, client_ms: Option<u32>) {
    let now = now_us();
    let mut s = stats.lock().unwrap();
    if let Some(ms) = client_ms {
        s.input.on_shown(id, ms);
    }
    s.on_the_way.shown(id, now);
    if let Some(cap) = s.inflight.remove(&id) {
        s.acked += 1;
        let one_way = s.rtt_us / 2;
        s.latency.push(now.saturating_sub(cap).saturating_sub(one_way));
    }
    if let Some(token) = s.ltr.remove(&id) {
        s.ltr_acks.push(token);
    }
    if let Some(l) = s.test_loss.shown(now, id) {
        eprintln!("{} {l}", wall_clock());
    }
}

/// Missing chunks of a frame: u32 frame_id · u16 count · count × u16 index (NACK over TCP or UDP).
fn nack(media: &Media, p: &[u8]) -> std::io::Result<()> {
    let Some((frame, idx)) = nack_list(p) else { return Ok(()) };
    if let Some(u) = media.udp.lock().unwrap().as_mut() {
        u.resend(frame, &idx)?;
    }
    Ok(())
}

/// A NACK's frame and chunk list; None when it is cut short (an empty list would ask for the whole frame).
fn nack_list(p: &[u8]) -> Option<(u32, Vec<u16>)> {
    let frame = u32::from_be_bytes(p.get(..4)?.try_into().ok()?);
    let n = u16::from_be_bytes(p.get(4..6)?.try_into().ok()?) as usize;
    let list = p.get(6..6 + 2 * n)?;
    Some((frame, list.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect()))
}

/// A peak of 16-bit samples for the log.
fn loudness(peak: u16) -> String {
    match peak {
        0 => "silent".into(),
        p => format!("peak {:.0} dB", 20.0 * (p as f64 / 32768.0).log10()),
    }
}

/// Sends captured audio as it arrives; the format goes out first and whenever it changes.
fn audio_loop(rx: Receiver<AudioPacket>, w: &Mutex<Tx>, alive: &AtomicBool, udp: &Mutex<Option<UdpTx>>, opus: bool, stats: &Mutex<Stats>) -> Result<()> {
    let mut format = (0u32, 0u8);
    let mut enc: Option<crate::audio_codec::OpusEnc> = None; // None: PCM (an older client, or a rate Opus does not take)
    while alive.load(Ordering::SeqCst) {
        let pkt = match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(p) => p,
            Err(_) => continue, // timeout, or no capture running (all senders gone)
        };
        if (pkt.rate, pkt.channels) != format {
            format = (pkt.rate, pkt.channels);
            enc = if opus { crate::audio_codec::OpusEnc::new(pkt.rate, pkt.channels) } else { None };
            let codec = if enc.is_some() { crate::audio_codec::CODEC_OPUS } else { crate::audio_codec::CODEC_PCM };
            eprintln!("audio out: {} Hz, {} ch, {}", pkt.rate, pkt.channels, if enc.is_some() { "Opus" } else { "PCM" });
            send(w, h2c::AUDIO_CONFIG, &[&pkt.rate.to_be_bytes(), &[pkt.channels, codec]])?;
        }
        let peak = pkt.pcm.as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b).unsigned_abs()).max().unwrap_or(0);
        let packets = match enc.as_mut() {
            Some(e) => e.push(&pkt.pcm),
            None => vec![pkt.pcm],
        };
        {
            let mut s = stats.lock().unwrap();
            s.audio_peak = s.audio_peak.max(peak);
            s.audio_bytes += packets.iter().map(|p| p.len() as u64).sum::<u64>();
            if !packets.is_empty() {
                s.last_media_us = now_us();
            }
        }
        for p in packets {
            let mut u = udp.lock().unwrap();
            match u.as_mut() {
                Some(u) => u.send_audio(&p)?,
                None => {
                    drop(u);
                    send(w, h2c::AUDIO, &[&p])?;
                }
            }
        }
    }
    Ok(())
}

/// Runs a step that holds up the writer loop, with `ping` called `every` so often meanwhile (until it says false).
fn kept_alive<T>(every: Duration, ping: impl Fn() -> bool + Send, step: impl FnOnce() -> T) -> T {
    std::thread::scope(|s| {
        let (done, wait) = std::sync::mpsc::channel::<()>();
        s.spawn(move || while wait.recv_timeout(every) == Err(RecvTimeoutError::Timeout) && ping() {});
        let r = step();
        drop(done);
        r
    })
}

/// Mirroring on or off. Leaving it makes the virtual display again, 2 s and more: without pings the iPad
/// would take the cable for dead.
fn switch_mirror(w: &Mutex<Tx>, stream: &dyn Stream, on: bool) -> bool {
    kept_alive(Duration::from_millis(500), || send(w, h2c::PING, &[&now_us().to_be_bytes()]).is_ok(), || stream.set_mirror(on))
}

fn writer_loop(
    w: &Mutex<Tx>,
    rx: Receiver<Event>,
    sink: &Sink,
    stream: &dyn Stream,
    stats: &Mutex<Stats>,
    alive: &AtomicBool,
    p: &StreamParams,
    size: &StreamSize,
    reshape: SyncSender<()>,
    rate_ask: &RateAsk,
    client_ru: bool,
    udp: &Mutex<Option<UdpTx>>,
    wifi_kbps: u32,
    audio: &Audio,
    audio_seen: &mut u64,
    shown: &crate::devices::Session,
) -> Result<()> {
    let mut config: Option<(Vec<u8>, Vec<u8>)> = None; // latest SPS/PPS, prefixed to keyframes over UDP
    let mut udp_sock: Option<(u64, std::net::UdpSocket)> = None; // paced sending happens outside the lock
    let mut frame_id: u32 = 0;
    let mut gate = Gate::new();
    let mut next_report = now_us() + 1_000_000;
    let mut last_probe_us = 0u64; // UDP keepalive (udp_keepalive_due)
    let wifi = stats.lock().unwrap().link == Link::Net.label();
    let mut ping = if wifi { PingPlan::wifi() } else { PingPlan::usb() };
    let t_start = std::time::Instant::now();
    let mut first_frame = true;
    let cap = rate_cap(0, wifi, p.bitrate_kbps, wifi_kbps);
    let mut rate = if wifi { RateControl::for_wifi(cap) } else { RateControl::new(cap) };
    send(w, h2c::STREAM_RATE, &[&rate_msg(cap, wifi, false)])?; // the client answers with its user's choice, if any
    stream.set_bitrate(rate.cur); // Wi-Fi starts at its own cap (the pipeline may come from a USB session)

    let mut silence = SilenceGate::default(); // Wi-Fi: no video while the client does not answer
    let mut asleep: Option<bool> = None; // what the client was last told
    let mut next_power = 0u64;
    let mut display_seen = u64::MAX; // the display mode is applied on the first pass
    let mut next_mirror = 0u64;
    let mut moved = false; // the last look found another screen to mirror
    let mut misfit = false; // ... or a stream of another shape than the screen shown
    let mut lock_seen = u64::MAX; // the input lock is reported on the first pass
    while alive.load(Ordering::SeqCst) {
        if shown.ended() {
            // the client closes the connection when it has read this; closed from here at once, it might be lost with it
            send(w, h2c::ENDED, &[])?;
            let until = std::time::Instant::now() + Duration::from_secs(1);
            while alive.load(Ordering::SeqCst) && std::time::Instant::now() < until {
                std::thread::sleep(Duration::from_millis(10));
            }
            break;
        }
        let now = now_us();
        if now >= next_power {
            // the computer's screens went to sleep (or woke): the iPad goes dark with them
            let a = crate::platform::screens_asleep();
            if asleep != Some(a) {
                if asleep.is_some() || a {
                    eprintln!("{} screens {}", wall_clock(), if a { "asleep: telling the iPad" } else { "awake" });
                }
                send(w, h2c::SLEEP, &[&[a as u8]])?;
                asleep = Some(a);
            }
            next_power = now + 100_000;
        }
        let acks = std::mem::take(&mut stats.lock().unwrap().ltr_acks);
        for token in acks {
            stream.ack_ltr(token); // the client showed it: the encoder may refer recovery frames to it
        }
        if stream.can_mirror() && stream.mirror_ready() && DISPLAY_SWITCH.changed(&mut display_seen) {
            // at the start and when switched on the iPad or in the computer's menu: apply, tell the iPad
            let want = DISPLAY_SWITCH.get();
            let m = switch_mirror(w, stream, want);
            eprintln!("{} display: {}{}", wall_clock(), if m { "mirroring the computer's screen" } else { "second display" },
                if m != want { " (the switch failed)" } else { "" });
            send(w, h2c::DISPLAY_MODE, &[&[m as u8]])?;
            let _ = reshape.try_send(()); // full: a look is due anyway
        }
        if now >= next_mirror && asleep == Some(false) {
            // the mirrored screen was unplugged (the main one takes its place) or the chosen one is back;
            // seen twice in a row, so a layout in the middle of a change moves nothing
            next_mirror = now + 1_000_000;
            let m = stream.mirror_moved();
            if m && moved {
                eprintln!("{} display: the screens changed, mirroring another one", wall_clock());
                switch_mirror(w, stream, true);
            }
            moved = m && !moved;
            // the mirrored screen's resolution changed, or it is another one now
            let odd = size.want(stream) != *size.cur.lock().unwrap();
            if odd && misfit {
                let _ = reshape.try_send(());
            }
            misfit = odd && !misfit;
        }
        if rate_ask.changed.swap(false, Ordering::SeqCst) {
            let want = rate_ask.want.load(Ordering::SeqCst);
            let cap = rate_cap(want, wifi, p.bitrate_kbps, wifi_kbps);
            let auto = want == RATE_AUTO;
            if rate.set_auto(auto, cap) {
                stream.set_bitrate(rate.cur);
            }
            eprintln!("{} bitrate cap: {} Mbit/s ({})", wall_clock(), rate.max / 1000, if auto { "automatic".into() } else { format!("asked {want}") });
            send(w, h2c::STREAM_RATE, &[&rate_msg(rate.max, wifi, auto)])?;
        }
        if INPUT_LOCK.changed(&mut lock_seen) {
            let f = INPUT_LOCK.flags();
            eprintln!("{} input: {}", wall_clock(), match f {
                0 => "open",
                1 => "view only (locked on the iPad)",
                _ => "view only (locked on this computer)",
            });
            send(w, h2c::INPUT_LOCK, &[&[f]])?;
        }
        if AUDIO_SWITCH.changed(audio_seen) {
            // switched on the iPad or in the computer's menu: apply here, tell the iPad what is in effect
            let m = audio.apply();
            eprintln!("audio mode: {m:?}");
            send(w, h2c::AUDIO_STATE, &[&[m as u8]])?;
        }
        let last_media = stats.lock().unwrap().last_media_us;
        if ping.due(now, last_media) {
            send(w, h2c::PING, &[&now.to_be_bytes()])?;
            ping.sent(now);
        }
        if udp_keepalive_due(now, last_media, last_probe_us) {
            if let Some(u) = udp.lock().unwrap().as_mut() {
                let _ = u.send_probe();
                last_probe_us = now;
            }
        }
        if size.changed.swap(false, Ordering::SeqCst) {
            // STREAM_MODE changed the size: frames of the old size still in flight are dropped, the encoder's
            // next frame is a keyframe of the new size with its SPS/PPS
            gate.waiting_key = true;
            gate.resuming = false; // only a keyframe of the new size: a recovery frame of the old encoder must not pass
            gate.resized = true;
            // config stays: the new encoder's SPS/PPS come just before its keyframe and may be here already
            stats.lock().unwrap().size = *size.cur.lock().unwrap();
        }
        if wifi {
            let last_heard = stats.lock().unwrap().last_heard_us;
            match silence.update(now, last_heard) {
                Some(Silence::Began) => eprintln!("{} iPad silent for 2 s: holding video, pinging", wall_clock()),
                Some(Silence::Ended) => {
                    // the decoder still has the long-term references it showed: a small recovery frame
                    // from one of them resumes the picture (a keyframe only where the encoder has none)
                    let recovery = stream.request_recovery();
                    eprintln!("{} iPad answers again: resuming with a {}", wall_clock(), if recovery { "recovery frame" } else { "keyframe" });
                    gate.waiting_key = true;
                    gate.resuming = true;
                }
                None => {}
            }
        }
        if now >= next_report {
            let clock = wall_clock();
            let (log, text, window) = {
                let mut s = stats.lock().unwrap();
                s.target_kbps = rate.cur;
                s.transport = if udp.lock().unwrap().is_some() { "UDP" } else { "TCP" };
                let (log, text) = s.report(client_ru);
                (log, text, s.last)
            };
            let mut window = window;
            if let Some(u) = udp.lock().unwrap().as_mut() {
                let (sent, resent) = u.take_counts();
                // Wi-Fi loses packets at random (interference); FEC and NACKs repair that, so resends are
                // not congestion. Only an extreme share counts; lost frames (keyframe requests) and
                // latency are the real signals.
                if resent >= 50 && resent * 3 > sent {
                    window.dropped += 1;
                }
            }
            let cap = rate.max;
            if let Some(kbps) = rate.update(window) {
                stream.set_bitrate(kbps);
            }
            eprintln!("{clock} {log}");
            if rate.max != cap {
                eprintln!("{clock} bitrate cap: {} → {} Mbit/s (automatic)", cap / 1000, rate.max / 1000);
                send(w, h2c::STREAM_RATE, &[&rate_msg(rate.max, wifi, true)])?;
            }
            send(
                    w, h2c::STATS, &[text.as_bytes()])?;
            next_report = now + 1_000_000;
        }
        let ev = match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(ev) => ev,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => bail!("encoder stopped"),
        };
        match ev {
            Event::Config { sps, pps } => {
                let over_udp = udp.lock().unwrap().is_some();
                config = Some((sps.clone(), pps.clone()));
                if over_udp {
                    continue; // goes out with the keyframe that follows
                }
                // read once: two locks in one expression hold the first guard while taking the second (a
                // deadlock that froze every cable session, 2026-12-21)
                let (sw, sh) = *size.cur.lock().unwrap();
                send(
                    w,
                    h2c::CONFIG,
                    &[
                        &(sw as u16).to_be_bytes(),
                        &(sh as u16).to_be_bytes(),
                        &(sps.len() as u16).to_be_bytes(),
                        &sps,
                        &(pps.len() as u16).to_be_bytes(),
                        &pps,
                    ],
                )?;
            }
            Event::Frame { data, capture_us, keyframe, ltr, recovery } => {
                gate.taken += 1;
                if silence.silent() {
                    continue; // nobody listens; the overflow flag waits for the resume (a keyframe anyway)
                }
                let (lost, pass) = gate.frame(sink, keyframe, recovery);
                if lost {
                    stream.request_keyframe();
                    let mut s = stats.lock().unwrap();
                    s.dropped += 1;
                    s.overflow += 1;
                }
                if !pass {
                    if !gate.resuming && !gate.resized {
                        stats.lock().unwrap().dropped += 1; // shown in the overlay; rate control counted the overflow
                    }
                    continue;
                }
                if first_frame {
                    first_frame = false;
                    eprintln!("first frame sent {} ms after capture setup", t_start.elapsed().as_millis());
                }
                frame_id = frame_id.wrapping_add(1);
                {
                    let mut s = stats.lock().unwrap();
                    if s.inflight.len() > 256 {
                        s.inflight.clear();
                    }
                    s.inflight.insert(frame_id, capture_us);
                    s.on_the_way.sent(frame_id, now_us());
                    if let Some(token) = ltr {
                        if s.ltr.len() > 64 {
                            s.ltr.clear(); // never confirmed (lost): the encoder makes new ones
                        }
                        s.ltr.insert(frame_id, token);
                    }
                    s.input.on_frame(capture_us, frame_id);
                    s.encode.push(now_us().saturating_sub(capture_us));
                    s.frames += 1;
                    s.bytes += data.len() as u64;
                    s.last_media_us = now_us();
                }
                let over_udp = udp.lock().unwrap().is_some(); // a lock of its own: never held with that of stats
                let mut lose = false;
                if over_udp {
                    let said;
                    (lose, said) = stats.lock().unwrap().test_loss.frame(now_us(), frame_id, keyframe, recovery, data.len());
                    if let Some(l) = said {
                        eprintln!("{} {l}", wall_clock());
                    }
                }
                let prepared = {
                    let mut u = udp.lock().unwrap();
                    match u.as_mut() {
                        Some(u) => {
                            let cfg = if keyframe { config.as_ref().map(|(s, p)| (s.as_slice(), p.as_slice())) } else { None };
                            udp::follow_socket(&mut udp_sock, u);
                            let mut dgs = u.prepare_frame(frame_id, keyframe, recovery, cfg, &data);
                            if lose {
                                u.forget(frame_id);
                                dgs.clear();
                            }
                            Some(dgs)
                        }
                        None => {
                            if udp_sock.take().is_some() && !keyframe {
                                // UDP was given up a moment ago: this frame refers to ones lost with it. The
                                // keyframe asked for then starts the picture over TCP.
                                gate.waiting_key = true;
                                gate.resized = true; // the frames skipped until it are not losses
                                continue;
                            }
                            None
                        }
                    }
                };
                match (prepared, udp_sock.as_ref().map(|s| &s.1)) {
                    // pace at ~4× the current target (at least 40 Mbit/s): fast enough not to add much delay
                    (Some(dgs), Some(sock)) => udp::send_paced(sock, &dgs, (rate.cur * 4).max(40_000))?,
                    _ => send(w, h2c::FRAME, &[&frame_id.to_be_bytes(), &[keyframe as u8 | (recovery as u8) << 2], &data])?,
                }
            }
        }
    }
    Ok(())
}

/// The iPad's bar sends two modifiers by their place on the keyboard (bit 4: the key next to Ctrl, bit 5:
/// the one after), so one bar fits every computer; this turns them into this system's keys
/// (bit 2 Alt/Option, bit 3 Cmd/Win/Super): a Mac's ⌥ and ⌘, a PC's Win/Super and Alt.
fn positional_mods(m: u8) -> u8 {
    let (second, third) = if cfg!(target_os = "macos") { (4, 8) } else { (8, 4) };
    let mut out = m & 0x0f;
    if m & 0x10 != 0 {
        out |= second;
    }
    if m & 0x20 != 0 {
        out |= third;
    }
    out
}

fn reader_loop(
    r: &mut Rx,
    stream: &dyn Stream,
    stats: &Mutex<Stats>,
    audio: &Audio,
    w: &Mutex<Tx>,
    media: &Media,
    left: &AtomicBool,
    recovery_ok: bool,
) -> Result<()> {
    let mut typed = false;
    loop {
        let (ty, p) = r.recv()?;
        stats.lock().unwrap().heard(now_us());
        match ty {
            c2h::FRAME_SHOWN if p.len() >= 4 => {
                let ms = (p.len() >= 8).then(|| u32::from_be_bytes([p[4], p[5], p[6], p[7]]));
                frame_shown(stats, u32::from_be_bytes([p[0], p[1], p[2], p[3]]), ms)
            }
            c2h::PONG if p.len() >= 8 => {
                let sent = u64::from_be_bytes(p[..8].try_into().unwrap());
                let mut s = stats.lock().unwrap();
                let now = now_us();
                s.rtt_us = now.saturating_sub(sent);
                let rtt = s.rtt_us;
                s.rtts.push(rtt);
                s.last_pong_us = now;
            }
            c2h::KEYFRAME_REQ => {
                // payload 1: the client's decoder was reset and has no references left
                if recovery_ok && p.first() != Some(&1) {
                    stream.request_recovery(); // a small P-frame from a shown long-term reference
                } else {
                    stream.request_keyframe();
                }
                if !crate::test_loss::on() {
                    stats.lock().unwrap().dropped += 1; // the client lost a frame: counts for rate control
                }
            }
            c2h::POINTER if p.len() >= 6 => {
                let action = match p[0] {
                    0 => PointerAction::Move,
                    1 => PointerAction::Down,
                    _ => PointerAction::Up,
                };
                let button = match p[1] {
                    1 => MouseButton::Right,
                    2 => MouseButton::Middle,
                    _ => MouseButton::Left,
                };
                let x = u16::from_be_bytes([p[2], p[3]]) as f64 / 65535.0;
                let y = u16::from_be_bytes([p[4], p[5]]) as f64 / 65535.0;
                // newer clients number presses and send them over UDP too: apply whichever copy came first
                let number = p.get(10..12).map(|b| u16::from_be_bytes([b[0], b[1]]));
                if !media.input.tcp(action, button, x, y, number) {
                    continue; // its UDP copy came first
                }
                {
                    // optional client clock (ms) after the coordinates, for the touch-path measurement
                    let sent = p.get(6..10).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]));
                    let mut s = stats.lock().unwrap();
                    match action {
                        PointerAction::Move => s.input.on_move(now_us(), sent),
                        PointerAction::Up => s.input.on_release(),
                        _ => {}
                    }
                }
            }
            c2h::POINTER_REL if p.len() >= 6 => {
                let dx = i16::from_be_bytes([p[0], p[1]]) as f64 / 32767.0;
                let dy = i16::from_be_bytes([p[2], p[3]]) as f64 / 32767.0;
                let action = match p[4] {
                    0 => PointerAction::Move,
                    1 => PointerAction::Down,
                    _ => PointerAction::Up,
                };
                let button = match p[5] {
                    1 => MouseButton::Right,
                    2 => MouseButton::Middle,
                    _ => MouseButton::Left,
                };
                media.input.rel(action, button, dx, dy);
            }
            // view only: pointer input is held back where it is posted (input::post), scrolls and keys here
            c2h::SCROLL | c2h::KEY_TEXT | c2h::KEY if INPUT_LOCK.locked() => {}
            c2h::SCROLL if p.len() >= 4 => {
                let dx = i16::from_be_bytes([p[0], p[1]]) as f64 / 32767.0;
                let dy = i16::from_be_bytes([p[2], p[3]]) as f64 / 32767.0;
                stream.scroll_phase(dx, dy, crate::platform::ScrollPhase::from_u8(p.get(4).copied()));
            }
            c2h::UDP if p.len() >= 2 => {
                let port = u16::from_be_bytes([p[0], p[1]]);
                if let (Some(key), Some(mut addr)) = (media.key, media.peer) {
                    addr.set_port(port);
                    match UdpTx::new(addr, key, media.udp_seq.clone()) {
                        Ok(mut u) => {
                            // tell the client over TCP (it starts its "is UDP getting through?" clock
                            // only now) and send a first datagram right away
                            send(w, h2c::UDP_READY, &[])?;
                            let _ = u.send_probe();
                            *media.udp.lock().unwrap() = Some(u);
                            stream.request_keyframe(); // the client starts decoding from UDP
                            eprintln!("media over UDP to {addr}");
                        }
                        Err(e) => eprintln!("UDP unavailable: {e}"),
                    }
                }
            }
            c2h::UDP_OFF => {
                if media.udp.lock().unwrap().take().is_some() {
                    stream.request_keyframe();
                    eprintln!("no UDP reached the client: media back over TCP");
                }
            }
            c2h::NACK if p.len() >= 6 => nack(media, &p)?,
            c2h::LEAVING => {
                eprintln!("iPad: switching to another computer");
                left.store(true, Ordering::SeqCst);
            }
            c2h::WAKE => {
                eprintln!("{} iPad touched: waking the screens", wall_clock());
                crate::platform::wake_screens();
            }
            c2h::STREAM_MODE if !p.is_empty() => {
                // the session, its sound and input go on: only the stream changes size (decided 2026-12-21)
                media.size.mode.store(p[0], Ordering::SeqCst);
                let (want, applied) = media.size.apply(stream);
                eprintln!("stream mode {}: {}x{} {}", p[0], want.0, want.1, if applied { "in place" } else { "needs a new session" });
                send(w, h2c::STREAM_MODE, &[&[p[0], applied as u8]])?;
            }
            c2h::LOG => eprintln!("iPad: {}", String::from_utf8_lossy(&p)),
            c2h::KEY_TEXT => {
                if !typed {
                    typed = true;
                    eprintln!("keyboard: first input of the session (text)"); // contents never logged: passwords
                }
                if let Ok(text) = std::str::from_utf8(&p) {
                    stream.key_text(text);
                }
            }
            c2h::KEY if p.len() >= 3 => {
                if !typed {
                    typed = true;
                    eprintln!("keyboard: first input of the session (key)");
                }
                let (hid, mods) = (u16::from_be_bytes([p[0], p[1]]), positional_mods(p[2]));
                if mods != 0 {
                    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_millis()); // the wall clock's own
                    eprintln!("{}.{ms:03} key: hid 0x{hid:02x} with {}{}{}{}", wall_clock(), if mods & 1 != 0 { "ctrl " } else { "" },
                        if mods & 2 != 0 { "shift " } else { "" }, if mods & 4 != 0 { "alt " } else { "" },
                        if mods & 8 != 0 { "cmd" } else { "" });
                }
                crate::keys::press(stream, hid, mods);
            }
            c2h::STREAM_RATE if !p.is_empty() => {
                media.rate.want.store(p[0], Ordering::SeqCst); // the writer applies it and answers
                media.rate.changed.store(true, Ordering::SeqCst);
            }
            c2h::INPUT_LOCK if !p.is_empty() => {
                INPUT_LOCK.set_client(p[0] == 1); // the writer tells the iPad what is in effect
            }
            c2h::DISPLAY_MODE if !p.is_empty() => {
                DISPLAY_SWITCH.set(p[0] == 1); // the writer applies it and answers
            }
            c2h::AUDIO_MODE if !p.is_empty() => {
                audio.mode.set(AudioMode::from_u8(p[0])); // the writer applies it and answers
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The iPad gives a cable up after 2 s of silence; making the virtual display takes about as long.
    #[test]
    fn pings_go_on_during_a_long_step() {
        let sent = std::sync::atomic::AtomicU32::new(0);
        let every = Duration::from_millis(20);
        let ping = || {
            sent.fetch_add(1, Ordering::SeqCst);
            true
        };
        let r = kept_alive(every, ping, || {
            std::thread::sleep(Duration::from_millis(300));
            7
        });
        assert_eq!(r, 7);
        let n = sent.load(Ordering::SeqCst);
        assert!((3..=15).contains(&n), "{n} pings in 300 ms");
        // a short step sends nothing and does not wait for the next ping
        let t = std::time::Instant::now();
        kept_alive(Duration::from_secs(5), ping, || ());
        assert!(t.elapsed() < Duration::from_secs(1));
        assert_eq!(sent.load(Ordering::SeqCst), n);
        // a dead link: one try, the step itself is finished
        let tries = std::sync::atomic::AtomicU32::new(0);
        kept_alive(every, || { tries.fetch_add(1, Ordering::SeqCst); false }, || std::thread::sleep(Duration::from_millis(200)));
        assert_eq!(tries.load(Ordering::SeqCst), 1);
    }

    /// Wi-Fi: 10 pings a second on a still screen (the radio must not doze), 4 while frames or audio flow.
    #[test]
    fn wifi_pings_fill_the_gaps() {
        let count = |media_every_us: Option<u64>| {
            let mut p = PingPlan::wifi();
            let (mut n, mut last_media) = (0, 0);
            for t in (1_000_000..2_000_000u64).step_by(1_000) {
                if let Some(e) = media_every_us {
                    if t % e == 0 {
                        last_media = t;
                    }
                }
                if p.due(t, last_media) {
                    p.sent(t);
                    n += 1;
                }
            }
            n
        };
        // 10/s whatever flows: at 4/s during video the iPad's radio dozed (silences of 1 s went from
        // ~0–11 to 50–120 an hour on 2026-12-16, one PONG came back 9.8 s late); no battery gain to lose
        assert_eq!(count(None), 10); // still screen, audio on the computer
        assert_eq!(count(Some(10_000)), 10); // audio every 10 ms
        assert_eq!(count(Some(40_000)), 10); // 25 fps
        assert_eq!(count(Some(200_000)), 10); // 5 fps
    }

    #[test]
    fn usb_pings_twice_a_second() {
        let mut p = PingPlan::usb();
        let n = (1_000_000..3_000_000u64).step_by(1_000).filter(|&t| p.due(t, 0) && { p.sent(t); true }).count();
        assert_eq!(n, 4);
    }

    #[test]
    fn the_overlay_shows_the_stream_size_after_the_transport() {
        let mut s = Stats { link: "Wi-Fi", transport: "UDP", size: (1280, 960), ..Default::default() };
        let (log, overlay) = s.report(false);
        assert!(overlay.starts_with("Wi-Fi · UDP · 1280×960 · 0 fps"), "{overlay}");
        assert!(log.starts_with("Wi-Fi · UDP · 1280×960 · "), "{log}");
        assert!(s.report(true).1.starts_with("Wi-Fi · UDP · 1280×960 · "));
    }

    #[test]
    fn low_latency_stream_size() {
        assert_eq!(low_latency_size(1664, 1248), (1280, 960)); // the iPad 4
        assert_eq!(low_latency_size(1280, 960), (1280, 960));
        assert_eq!(low_latency_size(1024, 768), (1024, 768)); // already small: kept
        let (w, h) = low_latency_size(1920, 1080);
        assert!(w % 16 == 0 && h % 16 == 0 && w * h <= 1280 * 960, "{w}x{h}");
        assert!((w as f64 / h as f64 - 16.0 / 9.0).abs() < 0.03, "{w}x{h}");
    }

    #[test]
    fn a_mode_picks_the_size_from_the_full_one() {
        let full = (1664, 1248);
        assert_eq!(mode_size(full, 0), (1664, 1248)); // full sharpness
        assert_eq!(mode_size(full, 1), (1408, 1056)); // balance
        assert_eq!(mode_size(full, 2), (1280, 960)); // low latency
        assert_eq!(mode_size(full, 9), (1664, 1248)); // unknown: full
    }

    #[test]
    fn a_mirrored_screen_is_sent_without_bars() {
        let mac = Some((1440.0, 900.0));
        assert_eq!(mirrored_size((1664, 1248), mac), (1664, 1040));
        assert_eq!(mirrored_size((1408, 1056), mac), (1408, 880)); // balance
        assert_eq!(mirrored_size((1280, 960), mac), (1280, 800)); // low latency
        assert_eq!(mirrored_size((1664, 1248), Some((1920.0, 1080.0))), (1664, 936)); // not whole macroblocks: exact
        assert_eq!(mirrored_size((1664, 1248), Some((900.0, 1440.0))), (780, 1248)); // on its side
        assert_eq!(mirrored_size((1664, 1248), Some((1024.0, 768.0))), (1664, 1248)); // the iPad's own shape
        assert_eq!(mirrored_size((1664, 1248), None), (1664, 1248)); // the second display
        assert_eq!(mirrored_size((1664, 1248), Some((0.0, 0.0))), (1664, 1248)); // no screen
    }

    #[test]
    fn balanced_stream_size() {
        // the iPad 4: exact 4:3, whole macroblocks, within 1440×1080 (decoded at p95 13.2 ms, steady for
        // 10 min on 2026-12-21; 1664×1248 15.3 ms, not)
        assert_eq!(balanced_size(1664, 1248), (1408, 1056));
        assert_eq!(balanced_size(1280, 960), (1280, 960)); // already smaller: kept
        let (w, h) = balanced_size(1920, 1080);
        assert!(w % 16 == 0 && h % 16 == 0 && w * h <= 1440 * 1080, "{w}x{h}");
        assert!((w as f64 / h as f64 - 16.0 / 9.0).abs() < 0.03, "{w}x{h}");
    }

    fn w(frames: u32, p95_ms: f64, dropped: u32) -> Window {
        Window { frames, p95_ms, dropped, acked: frames, pong_age_ms: 100.0, ..Default::default() }
    }

    #[test]
    fn positional_modifiers() {
        let mac = cfg!(target_os = "macos");
        assert_eq!(positional_mods(1 | 0x10), if mac { 1 | 4 } else { 1 | 8 }); // ctrl + ⊞/⌥
        assert_eq!(positional_mods(0x20), if mac { 8 } else { 4 }); // ⌘ / Alt
        assert_eq!(positional_mods(8), 8); // older clients: unchanged
    }

    #[test]
    fn rate_control_backs_off_and_recovers() {
        let mut rc = RateControl::new(20000);
        assert_eq!(rc.update(w(58, 20.0, 0)), None); // already at max
        assert_eq!(rc.update(w(58, 150.0, 0)), None); // one bad second, or two: held
        assert_eq!(rc.update(w(58, 150.0, 0)), None);
        assert_eq!(rc.update(w(58, 150.0, 0)), Some(14000));
        assert_eq!(rc.update(w(58, 30.0, 2)), Some(9800)); // dropped frames, still going on
        assert_eq!(rc.update(w(3, 500.0, 0)), None); // too few frames to judge
        assert_eq!(rc.update(w(58, 20.0, 0)), None); // first calm second
        assert_eq!(rc.update(w(58, 20.0, 0)), Some(11270));
        for _ in 0..40 {
            rc.update(w(58, 20.0, 0));
        }
        assert_eq!(rc.cur, 20000);
        for _ in 0..40 {
            rc.update(w(58, 300.0, 0));
        }
        assert_eq!(rc.cur, RateControl::MIN_KBPS);
    }

    /// 2026-12-22, the cable at 40 Mbit/s: a freeze of the computer every 55 s cost 4-5 frames and a cut each
    #[test]
    fn a_hiccup_over_the_cable_keeps_the_rate_and_a_steady_jam_cuts_it() {
        let mut rc = RateControl::new(40000);
        let hiccup = Window { overflow: 1, ..w(55, 5.0, 5) };
        for _ in 0..10 {
            assert_eq!(rc.update(hiccup), None);
            assert_eq!(rc.update(hiccup), None); // split over two seconds
            for _ in 0..3 {
                assert_eq!(rc.update(w(60, 1.0, 0)), None);
            }
        }
        assert_eq!(rc.cur, 40000);
        for _ in 0..5 {
            rc.update(hiccup);
        }
        assert_eq!(rc.cur, 13720, "from the third bad second on, a cut each");
    }

    #[test]
    fn an_app_in_the_background_keeps_the_rate() {
        let hidden = Window { acked: 0, rtt_ms: 1.5, ..w(60, 0.0, 0) };
        for mut rc in [RateControl::new(20000), RateControl::for_wifi(8000)] {
            let before = rc.cur;
            for _ in 0..30 {
                assert_eq!(rc.update(hidden), None);
            }
            assert_eq!(rc.cur, before);
            // a dead link is another matter: no answers either
            for _ in 0..5 {
                rc.update(Window { pong_age_ms: 2500.0, ..hidden });
            }
            assert!(rc.cur < before);
        }
        // and so is a jam that still lets a few frames through
        let mut rc = RateControl::new(20000);
        for _ in 0..4 {
            rc.update(Window { acked: 5, ..hidden });
        }
        assert!(rc.cur < 20000);
    }

    #[test]
    fn the_users_bitrate_cap_is_a_step_of_the_link() {
        // the cable: its steps; the options without a choice or with an unknown one
        for (want, cap) in [(0, 20000), (8, 8000), (20, 20000), (40, 40000), (14, 20000), (200, 20000)] {
            assert_eq!(rate_cap(want, false, 20000, 8000), cap, "asked {want}");
        }
        // Wi-Fi: its own; a choice made for the cable (an older client sends it) gives the default
        for (want, cap) in [(0, 8000), (8, 8000), (14, 14000), (20, 20000), (40, 8000), (200, 8000)] {
            assert_eq!(rate_cap(want, true, 20000, 8000), cap, "asked {want}");
        }
        assert_eq!(rate_msg(8000, true, false), [8, 20, 8, 14, 20, 0]);
        assert_eq!(rate_msg(20000, false, false), [20, 40, 8, 20, 40, 0]);
        assert_eq!(rate_msg(11000, true, true), [11, 20, 8, 14, 20, 1]);
    }

    /// Wi-Fi with room for 20 Mbit/s, then for 9: the cap follows, and the rate never leaves it
    #[test]
    fn the_automatic_cap_follows_the_link() {
        let mut rc = RateControl::for_wifi(14000);
        assert!(rc.set_auto(true, 8000));
        assert_eq!((rc.max, rc.cur), (8000, 8000));
        let second = |rc: &mut RateControl, room: u32| {
            let full = Window { kbps: rc.cur, ..if rc.cur > room { wf(180.0, 1, 70.0) } else { wf(30.0, 0, 6.0) } };
            rc.update(full);
            assert!(rc.cur <= rc.max);
        };
        for _ in 0..90 {
            second(&mut rc, 100_000);
        }
        assert_eq!((rc.max, rc.cur), (20000, 20000));
        assert!(!rc.set_auto(true, 8000), "asked again: it goes on");
        assert_eq!(rc.max, 20000);
        for _ in 0..120 {
            second(&mut rc, 9_000);
        }
        assert!(rc.max <= 11000, "the cap stayed at {}", rc.max);
        assert!(rc.set_auto(false, 14000));
        assert_eq!((rc.max, rc.cur), (14000, 14000));
        // the cable: at once what the decoder takes
        let mut rc = RateControl::new(20000);
        rc.set_auto(true, 20000);
        assert_eq!((rc.max, rc.cur), (40000, 40000));
    }

    #[test]
    fn a_new_cap_takes_effect_at_once() {
        let mut rc = RateControl::new(20000);
        rc.set_max(40000);
        assert_eq!(rc.cur, 40000);
        assert_eq!(rc.update(w(60, 1.0, 0)), None);
        rc.set_max(8000);
        assert_eq!(rc.cur, 8000);
        for _ in 0..10 {
            rc.update(w(60, 1.0, 0));
        }
        assert_eq!(rc.cur, 8000, "never above the cap");
    }

    #[test]
    fn the_cable_waits_out_a_longer_stop_than_wifi() {
        assert_eq!(queue_depth(crate::hub::Link::Net), 3);
        let ms = queue_depth(crate::hub::Link::Usb) * 1000 / 60;
        assert!((120..=150).contains(&ms), "{ms} ms");
    }

    #[test]
    fn wifi_rate_control_recovers_at_typical_wifi_latency() {
        let mut rc = RateControl::for_wifi(20000);
        assert_eq!(rc.update(w(50, 200.0, 0)), Some(16000)); // a blip: gentle back-off
        for _ in 0..3 {
            rc.update(w(50, 45.0, 0)); // ordinary Wi-Fi p95
        }
        assert_eq!(rc.cur, 20000); // back at the top within a few seconds
        for _ in 0..20 {
            rc.update(w(50, 300.0, 0));
        }
        assert_eq!(rc.cur, RateControl::MIN_KBPS);
        let mut secs = 0;
        while rc.cur < 20000 {
            rc.update(w(50, 45.0, 0));
            secs += 1;
        }
        assert!(secs <= 14, "2 → 20 Mbit/s took {secs} s");
    }

    /// A Wi-Fi second: the client lost `lost` frames, pongs came back in `rtt_ms` (median)
    fn wf(p95_ms: f64, lost: u32, rtt_ms: f64) -> Window {
        Window { frames: 35, p95_ms, dropped: lost, acked: 35, pong_age_ms: 100.0, rtt_ms, ..Default::default() }
    }

    /// 17:42:47–17:44:21 on 2026-12-15: radio bursts (a lost frame every few seconds, repairs pushing p95 to
    /// 50–400 ms) while pings came back in 4–8 ms. The old controller sat at 2 Mbit/s for 2.5 minutes.
    #[test]
    fn wifi_radio_bursts_with_a_low_rtt_keep_the_rate() {
        let mut rc = RateControl::for_wifi(12000);
        for _ in 0..10 {
            rc.update(wf(30.0, 0, 6.0)); // calm baseline
        }
        let bursts = [
            (408.9, 2), (252.2, 3), (239.2, 2), (146.3, 1), (211.9, 0), (227.4, 1), (214.1, 0), (174.8, 0),
            (218.1, 1), (232.8, 1), (295.5, 1), (231.9, 1), (363.6, 2), (93.7, 0), (48.2, 0), (81.0, 0),
            (133.7, 0), (154.6, 1), (232.3, 0), (265.5, 2), (88.0, 0), (79.5, 0), (70.7, 0), (59.8, 0),
        ];
        let mut lowest = rc.cur;
        for (i, &(p95, lost)) in bursts.iter().enumerate() {
            rc.update(wf(p95, lost, if i % 7 == 0 { 9.0 } else { 5.0 }));
            lowest = lowest.min(rc.cur);
        }
        assert!(lowest >= 6000, "fell to {lowest} kbit/s on bursts with a low RTT");
        // repairs keep p95 at 50–100 ms once the bursts stop: still no congestion, back to the cap quickly
        let mut secs = 0;
        while rc.cur < 12000 {
            rc.update(wf(80.0, 0, 6.0));
            secs += 1;
            assert!(secs <= 5, "stuck at {} kbit/s", rc.cur);
        }
    }

    #[test]
    fn wifi_rising_rtt_is_congestion() {
        let mut rc = RateControl::for_wifi(12000);
        for _ in 0..10 {
            rc.update(wf(30.0, 0, 6.0));
        }
        // a queue builds up: pings slow down with the video, frames are not lost yet
        assert_eq!(rc.update(wf(140.0, 0, 70.0)), Some(9600));
        assert_eq!(rc.update(wf(120.0, 0, 55.0)), Some(7680));
        // high latency with a moderately raised RTT counts too
        assert_eq!(rc.update(wf(150.0, 0, 25.0)), Some(6144));
        // a single slow pong among fast ones does not move the median: not congestion
        assert_eq!(rc.update(wf(40.0, 0, 7.0)), Some(7372));
        // the baseline is a minimum over the last half-minute, so a long queue does not become "normal"
        for _ in 0..20 {
            rc.update(wf(200.0, 0, 90.0));
        }
        assert_eq!(rc.cur, RateControl::MIN_KBPS);
    }

    #[test]
    fn wifi_steady_loss_cuts_gently_and_not_below_half() {
        let mut rc = RateControl::for_wifi(12000);
        for _ in 0..10 {
            rc.update(wf(30.0, 0, 6.0));
        }
        // one lost frame: hold, do not cut
        assert_eq!(rc.update(wf(200.0, 1, 6.0)), None);
        assert_eq!(rc.cur, 12000);
        // a loss nearly every second for a minute: a mild cut, but never into the blur zone
        for _ in 0..60 {
            rc.update(wf(200.0, 2, 6.0));
        }
        assert!(rc.cur < 12000, "a loss every second should cost something");
        assert!(rc.cur >= 6000, "fell to {} kbit/s on loss alone", rc.cur);
    }

    #[test]
    fn wifi_host_queue_overflow_is_congestion() {
        let mut rc = RateControl::for_wifi(12000);
        rc.update(wf(30.0, 0, 6.0));
        let w = Window { overflow: 1, ..wf(30.0, 0, 6.0) };
        assert_eq!(rc.update(w), Some(9600));
    }

    #[test]
    fn wifi_without_rtt_samples_falls_back_to_latency() {
        // no pong in the window (rtt 0) but pongs not overdue either: judge by p95 as before
        let mut rc = RateControl::for_wifi(12000);
        assert_eq!(rc.update(wf(300.0, 0, 0.0)), Some(9600));
    }

    #[test]
    fn median_of_rtt_samples() {
        assert_eq!(median_ms(&mut vec![]), 0.0);
        assert_eq!(median_ms(&mut vec![5000, 400_000, 6000]), 6.0);
        assert_eq!(median_ms(&mut vec![8000, 4000]), 8.0);
    }

    #[test]
    fn udp_keepalive_only_when_nothing_else_went() {
        // a frame or audio packet within the last second: nothing to add
        assert!(!udp_keepalive_due(10_000_000, 9_500_000, 0));
        // a still screen without audio: a probe once a second, not more
        assert!(udp_keepalive_due(10_000_000, 8_000_000, 0));
        assert!(!udp_keepalive_due(10_500_000, 8_000_000, 10_000_000));
        assert!(udp_keepalive_due(11_000_000, 8_000_000, 10_000_000));
    }

    #[test]
    fn a_nack_cut_short_asks_for_nothing() {
        // frame 7, 2 chunks listed: 3 and 5
        assert_eq!(nack_list(&[0, 0, 0, 7, 0, 2, 0, 3, 0, 5]), Some((7, vec![3, 5])));
        assert_eq!(nack_list(&[0, 0, 0, 7, 0, 0]), Some((7, vec![]))); // none listed: the whole frame
        // says 2 but carries 1: ignored, not read as "the whole frame"
        assert_eq!(nack_list(&[0, 0, 0, 7, 0, 2, 0, 3]), None);
        assert_eq!(nack_list(&[0, 0, 7]), None);
    }

    #[test]
    fn a_cap_below_the_floor_is_never_exceeded() {
        // --bitrate 1500: congestion must not push the rate up to the 2000 floor
        let congested = Window { frames: 30, p95_ms: 500.0, dropped: 3, acked: 30, pong_age_ms: 100.0, ..Default::default() };
        let mut usb = RateControl::new(1500);
        assert_eq!(usb.update(congested), None); // already at the lowest it may go
        assert_eq!(usb.cur, 1500);
        let mut wifi = RateControl::for_wifi(1500);
        let queued = Window { rtt_ms: 300.0, ..congested };
        wifi.update(Window { rtt_ms: 5.0, ..congested }); // a baseline
        wifi.update(queued);
        assert!(wifi.cur <= 1500, "{}", wifi.cur);
    }

    #[test]
    fn the_log_tells_silence_from_sound() {
        assert_eq!(loudness(0), "silent");
        assert_eq!(loudness(32768), "peak 0 dB");
        assert_eq!(loudness(3277), "peak -20 dB");
    }

    #[test]
    fn anything_from_the_ipad_counts_as_an_answer() {
        // a PONG stuck behind TCP while confirmations and NACKs keep coming over UDP: not silent
        let mut s = Stats { last_pong_us: 1, ..Default::default() };
        s.heard(now_us());
        assert!(s.last_heard_us > 1);
        let mut g = SilenceGate::default();
        assert_eq!(g.update(s.last_heard_us + 500_000, s.last_heard_us), None);
        s.report(false);
        assert!(s.last.pong_age_ms < 1000.0);
    }

    #[test]
    fn after_a_hold_a_recovery_frame_resumes_like_a_keyframe() {
        // nothing to wait for: every frame goes
        assert!(pass_frame(false, false, false, false));
        // a lost frame: only a keyframe repairs the stream
        assert!(!pass_frame(true, false, false, false));
        assert!(!pass_frame(true, false, false, true));
        assert!(pass_frame(true, false, true, false));
        // resuming after a hold: the decoder still has the long-term references it showed, so a small
        // recovery frame from one of them will do (no 260 KB keyframe over a Wi-Fi that just paused)
        assert!(!pass_frame(true, true, false, false));
        assert!(pass_frame(true, true, false, true));
        assert!(pass_frame(true, true, true, false));
    }

    /// Frames as an encoder makes them (each needs the one before it, 'K' needs none) through a queue of 3. A lower-case step
    /// is one frame taken by the writer. What the client gets, and which of it could not be decoded.
    fn through_a_queue(steps: &str) -> (Vec<u32>, Vec<u32>) {
        let sink = Sink::new();
        let (tx, rx) = sync_channel(QUEUE_DEPTH);
        sink.attach(tx);
        let (mut gate, mut seq) = (Gate::new(), 0u32);
        let (mut got, mut broken) = (vec![], vec![]);
        for step in steps.chars() {
            if step != 't' {
                seq += 1;
                sink.push_frame(Event::Frame { data: seq.to_be_bytes().to_vec(), capture_us: 0, keyframe: step == 'K', ltr: None, recovery: false });
                continue;
            }
            let Ok(Event::Frame { data, keyframe, .. }) = rx.try_recv() else { panic!("nothing in the queue") };
            gate.taken += 1;
            if !gate.frame(&sink, keyframe, false).1 {
                continue;
            }
            let n = u32::from_be_bytes(data.try_into().unwrap());
            if !keyframe && got.last() != Some(&(n - 1)) {
                broken.push(n);
            }
            got.push(n);
        }
        (got, broken)
    }

    #[test]
    fn a_keyframe_queued_before_a_lost_frame_does_not_repair_it() {
        // the writer is late at the start of a session: 4 is lost, 5 needs it
        assert_eq!(through_a_queue("KPPPtttPtKPtt"), (vec![1, 2, 3, 6, 7], vec![]));
        // a keyframe already asked for waits in the full queue: 5 is lost, 6 needs it
        assert_eq!(through_a_queue("KtPKPPtttPtKPtt"), (vec![1, 3, 4, 7, 8], vec![]));
        // two losses with a keyframe before both: 5 is lost, then 7; 6 between them needs 5
        assert_eq!(through_a_queue("KtPKPPtPPtttKPtt"), (vec![1, 3, 4, 8, 9], vec![]));
        // nothing lost: everything goes
        assert_eq!(through_a_queue("KPPtttPtPt"), (vec![1, 2, 3, 4, 5], vec![]));
    }

    #[test]
    fn silence_gate_holds_video_until_the_client_answers_again() {
        let mut g = SilenceGate::default();
        // no pong yet (session start): never silent
        assert_eq!(g.update(5_000_000, 0), None);
        assert!(!g.silent());
        // pongs every 100 ms: fine
        assert_eq!(g.update(5_000_000, 4_950_000), None);
        // the iPad's radio often pauses for a second or so with nothing wrong (90 % of the holds on
        // 2026-12-20 were over within 2 s, at a normal RTT): only 2 s without a word holds video, said once
        assert_eq!(g.update(5_960_001, 4_950_000), None);
        assert_eq!(g.update(6_950_000, 4_950_000), None);
        assert_eq!(g.update(6_960_001, 4_950_000), Some(Silence::Began));
        assert!(g.silent());
        assert_eq!(g.update(9_000_000, 4_950_000), None);
        // the first pong: resume (with a keyframe), said once
        assert_eq!(g.update(9_010_000, 9_005_000), Some(Silence::Ended));
        assert!(!g.silent());
        assert_eq!(g.update(9_020_000, 9_005_000), None);
    }

    #[test]
    fn the_ipad_cannot_lift_the_computers_input_lock() {
        let l = InputLock::new();
        assert!(!l.locked());
        l.set_client(true);
        assert_eq!(l.flags(), 1);
        l.set_client(false);
        assert!(!l.locked());
        l.set_host(true);
        l.set_client(false); // the iPad's "unlock" leaves the computer's lock in place
        assert_eq!(l.flags(), 2);
        l.set_client(true);
        assert_eq!(l.flags(), 3);
        l.set_host(false); // the computer lifts both
        assert!(!l.locked());
        let mut seen = u64::MAX;
        assert!(l.changed(&mut seen));
        assert!(!l.changed(&mut seen));
        l.set_client(true);
        assert!(l.changed(&mut seen));
    }

    #[test]
    fn a_session_that_ends_late_leaves_the_next_ones_lock() {
        let l = InputLock::new();
        let wifi = l.begin_session();
        l.set_client(true);
        l.end_session(wifi);
        assert!(!l.locked(), "the iPad's lock goes with its session (the menu shows no stale dash)");
        let old = l.begin_session();
        l.set_client(true);
        let usb = l.begin_session(); // the cable takes over before the Wi-Fi session has ended
        assert!(!l.locked(), "a new session starts open: the iPad says again");
        l.set_client(true);
        l.end_session(old);
        assert_eq!(l.flags(), 1, "the old session's end leaves the new one's lock");
        l.set_host(true);
        l.end_session(usb);
        assert_eq!(l.flags(), 2, "the computer's lock outlives sessions");
    }

    #[test]
    fn the_display_mode_and_its_screen_outlive_the_host() {
        let dir = std::env::temp_dir().join(format!("ipd-display-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("display");
        let restarted = || {
            let s = DisplaySwitch::new();
            s.remember(file.clone());
            (s.get(), s.screen(), s)
        };
        let (mirror, screen, s) = restarted();
        assert_eq!((mirror, screen.as_str()), (false, "")); // nothing kept yet
        s.set_screen("ABC-1");
        let (mirror, screen, s) = restarted();
        assert_eq!((mirror, screen.as_str()), (true, "ABC-1"));
        s.set(false); // the second display again: the chosen screen stays for the next mirroring
        let (mirror, screen, _) = restarted();
        assert_eq!((mirror, screen.as_str()), (false, "ABC-1"));
        std::fs::write(&file, "\u{fffd}garbage").unwrap();
        assert!(!restarted().0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn display_switch_reports_each_change_once() {
        let s = DisplaySwitch::new();
        let mut seen = u64::MAX; // a session applies the mode once at its start
        assert!(s.changed(&mut seen));
        assert!(!s.get());
        assert!(!s.changed(&mut seen));
        s.set(true); // from the menu
        assert!(s.get());
        assert!(s.changed(&mut seen));
        assert!(!s.changed(&mut seen));
        s.set(true); // the iPad asks for what is already set: it still wants an answer
        assert!(s.changed(&mut seen));
    }

    #[test]
    fn audio_switch_reports_each_change_once() {
        let s = AudioSwitch::new(AudioMode::Computer);
        let mut seen = s.generation();
        assert!(!s.changed(&mut seen));
        s.set(AudioMode::Ipad); // from the menu
        assert_eq!(s.get(), AudioMode::Ipad);
        assert!(s.changed(&mut seen));
        assert!(!s.changed(&mut seen));
        s.set(AudioMode::Ipad); // the iPad asks for what is already set: it still wants an answer
        assert!(s.changed(&mut seen));
    }

    #[test]
    fn shown_long_term_references_are_acknowledged_once() {
        let stats = Mutex::new(Stats::default());
        {
            let mut s = stats.lock().unwrap();
            s.inflight.insert(7, 1);
            s.inflight.insert(8, 2);
            s.ltr.insert(7, 53); // frame 7 carried LTR token 53
        }
        frame_shown(&stats, 8, None);
        assert!(stats.lock().unwrap().ltr_acks.is_empty());
        frame_shown(&stats, 7, None);
        frame_shown(&stats, 7, None); // a repeated acknowledgement
        assert_eq!(stats.lock().unwrap().ltr_acks, vec![53]);
    }

    #[test]
    fn silence_counts_as_congestion() {
        let mut rc = RateControl::for_wifi(12000);
        // frames go out but none are confirmed and the latency sample is empty: back off, never grow
        let silent = Window { frames: 24, p95_ms: 0.0, dropped: 0, acked: 0, pong_age_ms: 2500.0, ..Default::default() };
        assert_eq!(rc.update(silent), Some(9600));
        assert_eq!(rc.update(silent), Some(7680));
    }
}
