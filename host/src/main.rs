#[cfg_attr(not(windows), allow(dead_code))] // Media Foundation's encoders; VideoToolbox and GStreamer give AVCC
mod annexb;
mod audio_codec;
mod autorate;
mod conn;
mod devices;
mod fit;
mod hub;
mod input;
mod input_meter;
mod keys;
mod knock;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // the app's log: macOS and Linux
mod logfiles;
#[cfg_attr(not(windows), allow(dead_code))] // Media Foundation's encoders; VideoToolbox keeps its own
mod ltr;
mod platform;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))] // capture pacing: macOS for now
mod pace;
mod protocol;
mod retry;
mod secure;
mod session;
mod test_loss;
mod udp;
mod unshown;
mod updates;
mod usbmux;

use anyhow::{bail, Context, Result};
use clap::Parser;
use conn::Conn;
use devices::DEVICES;
use std::time::Duration;

#[derive(Parser, Debug, Clone)]
#[command(about = "ShowMyScreen host: a virtual monitor streamed to an iPad")]
struct Args {
    /// auto (USB when the cable is in, plus Wi-Fi connections from the iPad) | usb | tcp:HOST:PORT
    #[arg(long, default_value = "auto")]
    target: String,
    /// Port this computer listens on for iPads connecting over Wi-Fi (auto mode)
    #[arg(long, default_value_t = 47801)]
    listen: u16,
    /// Device UDID (if several are connected)
    #[arg(long)]
    udid: Option<String>,
    /// Client port on the device
    #[arg(long, default_value_t = protocol::DEFAULT_PORT)]
    port: u16,
    /// Virtual display size in points (default: the client's own; 1024x768 if it does not say)
    #[arg(long, value_parser = parse_size)]
    display: Option<(u32, u32)>,
    /// Disable HiDPI (by default the display renders at 2x)
    #[arg(long)]
    no_hidpi: bool,
    /// Encoded video size in pixels. Default: the largest size with the display's aspect ratio that the
    /// client's decoder handles (iPad 4, H.264 level 4.2: 1664x1248 at 60 fps).
    #[arg(long, value_parser = parse_size)]
    encode: Option<(u32, u32)>,
    /// Frames per second
    #[arg(long, default_value_t = 60)]
    fps: u32,
    /// Bitrate, kbit/s
    #[arg(long, default_value_t = 20000)]
    bitrate: u32,
    /// Bitrate cap over Wi-Fi until the user picks one on the iPad, kbit/s (more fills the iPad's radio and latency climbs; 12000 was the cap
    /// until 2026-12-15, 8000 leaves the 802.11n single-antenna radio air time for repairs and input)
    #[arg(long, default_value_t = 8000)]
    wifi_bitrate: u32,
    /// Where system audio plays: the iPad (computer muted) or the computer; a three-finger tap on the iPad toggles it
    #[arg(long, value_enum, default_value = "ipad")]
    audio: protocol::AudioMode,
    /// Accept pairing requests from new devices without asking in the terminal
    #[arg(long)]
    pair: bool,
    /// Name shown on the iPad (default: the computer's host name)
    #[arg(long)]
    name: Option<String>,
    /// Do not announce this computer on the network: iPads do not list it and connect by its address
    #[arg(long)]
    no_bonjour: bool,
    /// The log goes to ~/.local/state/showmyscreen/host.log (Windows: %LOCALAPPDATA%\ipad-display\logs; one file a day, a month
    /// kept), not to the terminal
    #[cfg(any(target_os = "linux", windows))]
    #[arg(long)]
    log_to_file: bool,
    /// For tests (tests/bench.rs): a made-up picture instead of a display; answers only on 127.0.0.1:LISTEN
    /// and touches nothing of this computer (no display, sound, input, USB or Bonjour)
    #[arg(long, hide = true)]
    test_picture: bool,
    /// List usbmuxd devices and exit
    #[arg(long)]
    list: bool,
    /// Once, as administrator: download and install the Virtual Display Driver (VirtualDrivers, MIT), which gives
    /// the iPad a display of its own; without it the iPad shows this computer's screen
    #[cfg(windows)]
    #[arg(long)]
    install_display_driver: bool,
    /// As administrator: remove that driver's display
    #[cfg(windows)]
    #[arg(long, conflicts_with = "install_display_driver")]
    remove_display_driver: bool,
}

fn parse_size(s: &str) -> Result<(u32, u32), String> {
    let (a, b) = s.split_once('x').ok_or("expected WxH")?;
    Ok((a.parse().map_err(|_| "invalid width")?, b.parse().map_err(|_| "invalid height")?))
}

fn main() -> Result<()> {
    // Started from "ShowMyScreen Host.app": a menu-bar app with default settings, logging to a file.
    let app = platform::is_app_bundle();
    // the app takes options too (`open -a "ShowMyScreen Host" --args --encode 2048x1536`, for tests); ones it
    // cannot read give the defaults rather than an app that quits without a word
    let args = if app {
        let argv = std::env::args().filter(|a| !a.starts_with("-psn_")); // older macOS adds a process serial number
        Args::try_parse_from(argv).unwrap_or_else(|_| Args::parse_from(["ipd-host"]))
    } else {
        Args::parse()
    };
    if args.list {
        for d in usbmux::list_devices()? {
            println!("{}  id={}  {}", d.serial, d.id, d.connection_type);
        }
        return Ok(());
    }
    #[cfg(any(target_os = "linux", windows))]
    let log_to_file = args.log_to_file;
    #[cfg(windows)]
    let log_to_file = platform::without_terminal() || log_to_file; // asked in any case: it also lets go of a console window
    #[cfg(any(target_os = "linux", windows))]
    if log_to_file {
        platform::log_to_file()?;
    }
    #[cfg(windows)]
    if args.install_display_driver {
        return platform::install_display_driver();
    } else if args.remove_display_driver {
        return platform::remove_display_driver();
    }
    #[cfg(any(target_os = "linux", windows))]
    if log_to_file {
        eprintln!("--- ShowMyScreen Host {} started at {}", env!("CARGO_PKG_VERSION"), session::wall_clock());
    }
    if app {
        platform::start_app_mode()?;
        eprintln!("--- ShowMyScreen Host {} started at {}", env!("CARGO_PKG_VERSION"), session::wall_clock());
    }
    // The main thread runs the platform run loop (macOS needs it for CGVirtualDisplay; the app's menu
    // lives there too); all work happens on a separate thread.
    std::thread::spawn(move || {
        if let Err(e) = run(args) {
            eprintln!("error: {e:#}");
            if app {
                // keep the menu so the user can read the error and open the log
                platform::set_status(platform::Status::Error(&format!("{e:#}")));
                return;
            }
            std::process::exit(1);
        }
        std::process::exit(0);
    });
    if app {
        platform::run_app()
    }
    platform::run_main_loop()
}

/// Holds an exclusive lock on a file in the runtime directory for as long as the host runs.
fn single_instance() -> Result<std::fs::File> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let path = dir.join("ipd-host.lock");
    let f = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(&path).with_context(|| format!("cannot open {}", path.display()))?;
    if f.try_lock().is_err() {
        bail!("another ipd-host is already running in this session ({} is locked)", path.display());
    }
    Ok(f)
}

fn run(args: Args) -> Result<()> {
    // One host per user session: two hosts mean two virtual displays at once, and on Linux a second
    // one appearing while the first goes away crashed GNOME Shell (out of video memory on NVIDIA).
    let _single = if args.test_picture {
        platform::set_testing(); // beside a running host
        None
    } else {
        platform::watch_power();
        Some(single_instance()?)
    };
    // The virtual display exists only while a client is connected and accepted.
    let make_display = |o: &platform::DisplayOptions| match args.test_picture {
        true => Ok(Box::new(platform::test_picture::TestDisplay) as Box<dyn platform::Display>),
        false => platform::create_display(o),
    };
    let options = fit::Options { display: args.display, no_hidpi: args.no_hidpi, encode: args.encode, fps: args.fps, bitrate_kbps: args.bitrate };

    session::AUDIO_SWITCH.set(args.audio);
    session::DISPLAY_SWITCH.remember(secure::config_dir().join("display"));
    // lives as long as the process; the menu asks it whether a device is paired
    let sec: &'static secure::Security = Box::leak(Box::new(secure::Security::load(args.name.clone(), args.pair)?));
    knock::set_security(sec);
    if !args.test_picture {
        platform::start_menu();
    }
    // where there is a menu to tell it: on the Mac only the app has one
    if (platform::is_app_bundle() || cfg!(any(target_os = "linux", windows))) && !args.test_picture {
        updates::start(secure::config_dir().join("update-check"));
    }
    let hub = hub::Hub::new();
    let run_session = |c: Box<dyn Conn>, link: hub::Link| {
        let secure = link == hub::Link::Net;
        session::run(c, &make_display, &options, sec, secure, link, &hub, args.wifi_bitrate)
    };

    if args.test_picture {
        let listener = std::net::TcpListener::bind(("127.0.0.1", args.listen)).with_context(|| format!("cannot listen on port {}", args.listen))?;
        // what connects here is a session over the cable (a real one starts from this side, over usbmuxd)
        let cable = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        eprintln!("test picture: listening on {}, cable {}", listener.local_addr()?, cable.local_addr()?);
        std::thread::scope(|sc| {
            // the bench has no menu: 4 s after a session began (3 of them pass before the first picture, DISPLAY_COOLDOWN), "Disconnect" for whatever runs
            if std::env::var_os("IPD_TEST_END").is_some() {
                sc.spawn(|| loop {
                    std::thread::sleep(Duration::from_millis(100));
                    if !DEVICES.shown().is_empty() {
                        std::thread::sleep(Duration::from_secs(4));
                        DEVICES.end(None);
                        return;
                    }
                });
            }
            let run_session = &run_session;
            for (l, link) in [(listener, hub::Link::Net), (cable, hub::Link::Usb)] {
                sc.spawn(move || {
                    for c in l.incoming().flatten() {
                        sc.spawn(move || {
                            if let Err(e) = run_session(Box::new(c), link) {
                                eprintln!("{} session ended: {e:#}", link.label());
                            }
                        });
                    }
                });
            }
            loop {
                hub.expire_display();
                std::thread::sleep(Duration::from_secs(1));
            }
        })
    }

    if let Some(addr) = args.target.strip_prefix("tcp:") {
        // dial a known iPad over the network
        let mut last_err = String::new();
        loop {
            match std::net::TcpStream::connect(addr) {
                Ok(c) => {
                    last_err.clear();
                    eprintln!("client connected");
                    match run_session(Box::new(c), hub::Link::Net) {
                        Err(e) if e.downcast_ref::<session::Declined>().is_some() => {
                            // the iPad stays with its current computer (answered, or nobody did): a refusal
                            // is final, knocking on would only ask the user again and again
                            eprintln!("the iPad declined: it stays with its current computer — not knocking again");
                            return Ok(());
                        }
                        Err(e) => eprintln!("session ended: {e:#}"),
                        Ok(()) => {}
                    }
                }
                Err(e) => log_once(&mut last_err, format!("waiting for client: {e:#}")),
            }
            hub.expire_display();
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    if args.target != "auto" && args.target != "usb" {
        bail!("unknown --target: {}", args.target);
    }
    std::thread::scope(|sc| {
        if args.target == "auto" {
            let listener = std::net::TcpListener::bind(("0.0.0.0", args.listen))
                .with_context(|| format!("cannot listen on port {}", args.listen))?;
            if args.no_bonjour {
                eprintln!("not announced on the network (--no-bonjour): iPads connect by this computer's address");
            } else {
                advertise(sec, args.listen);
            }
            eprintln!("listening for iPads over Wi-Fi on port {} as '{}'", args.listen, sec.name);
            let run_session = &run_session;
            let knocks = knock::channel();
            let hub_ref = &hub;
            sc.spawn(move || knock::serve(knocks, hub_ref, run_session));
            sc.spawn(move || knock::safety_net(hub_ref));
            sc.spawn(move || loop {
                std::thread::sleep(Duration::from_millis(500));
                hub_ref.end_forgotten(|k| sec.is_trusted(k));
            });
            sc.spawn(move || {
                for c in listener.incoming().flatten() {
                    let peer = c.peer_addr().map(|a| a.to_string()).unwrap_or_default(); // with the port: the iPad logs it too
                    sc.spawn(move || {
                        eprintln!("iPad connecting over Wi-Fi from {peer}");
                        if let Err(e) = run_session(Box::new(c), hub::Link::Net) {
                            eprintln!("Wi-Fi session ended: {e:#}");
                        }
                    });
                }
            });
            usb_watch(&args, &hub, &run_session)
        } else {
            usb_watch(&args, &hub, &run_session)
        }
    })
}

/// Prints a status line only when it changes (the loops retry every second).
fn log_once(last: &mut String, msg: String) {
    if *last != msg {
        eprintln!("{msg}");
        *last = msg;
    }
}

/// Connects to the iPad whenever it is on the cable. A device that answered "charge only" is left
/// alone until it is unplugged (usbmuxd gives a re-plugged device a new id).
fn usb_watch(args: &Args, hub: &hub::Hub, run_session: &dyn Fn(Box<dyn Conn>, hub::Link) -> Result<()>) -> ! {
    let mut last = String::new();
    let mut backoff = retry::Backoff::default();
    let mut no_permission = false; // the last session found no Screen Recording permission
    loop {
        if no_permission {
            if platform::capture_allowed() {
                eprintln!("Screen Recording is allowed now: connecting to the iPad again");
                no_permission = false;
                backoff.reset();
            } else {
                log_once(&mut last, "USB: waiting for the Screen Recording permission before connecting to the iPad".into());
                hub.expire_display();
                std::thread::sleep(Duration::from_secs(1));
                continue;
            }
        }
        match usbmux::list_devices() {
            Ok(devs) => {
                let usb: Vec<_> = devs
                    .into_iter()
                    .filter(|d| d.connection_type == "USB")
                    .filter(|d| args.udid.as_deref().map_or(true, |u| d.serial.eq_ignore_ascii_case(u)))
                    .collect();
                DEVICES.plugged(&usb.iter().map(|d| d.id).collect::<Vec<_>>());
                if hub.cable_recheck.swap(false, std::sync::atomic::Ordering::SeqCst) && DEVICES.wake(None) {
                    eprintln!("an iPad picked this computer over Wi-Fi: trying the cable again");
                }
                if usb.is_empty() {
                    backoff.reset(); // a new plug starts over
                }
                let now = std::time::Instant::now();
                if let Some(d) = usb.iter().find(|d| !DEVICES.rests(d.id)).filter(|_| backoff.ready(now)) {
                    match usbmux::connect_id(d.id, args.port) {
                        Ok(c) => {
                            last.clear();
                            eprintln!("iPad connected over USB");
                            let started = std::time::Instant::now();
                            let result = run_session(c, hub::Link::Usb);
                            let lasted = started.elapsed();
                            match result {
                                Err(e) if e.downcast_ref::<session::Declined>().is_some() => {
                                    eprintln!("the iPad chose charge only — leaving it alone until the cable is plugged in again");
                                    DEVICES.rest(d.id);
                                }
                                Err(e) if e.downcast_ref::<session::EndedHere>().is_some() => {
                                    eprintln!("USB session ended: {e:#} — leaving it alone until the cable is plugged in again or it is picked there");
                                    DEVICES.rest(d.id);
                                }
                                Err(e) if e.downcast_ref::<session::Left>().is_some() => {
                                    eprintln!("the iPad switched to another computer — leaving it alone until the cable is plugged in again");
                                    DEVICES.rest(d.id);
                                }
                                Err(e) if e.downcast_ref::<session::NotAllowed>().is_some() => {
                                    eprintln!("USB session refused: {e:#}");
                                    no_permission = true;
                                }
                                result => {
                                    let silent = matches!(&result, Err(e) if e.downcast_ref::<session::Silent>().is_some());
                                    if let Err(e) = result {
                                        eprintln!("USB session ended: {e:#}");
                                    }
                                    let now = std::time::Instant::now();
                                    let pause = if silent { backoff.silent(now, lasted) } else { backoff.ended(now, lasted) };
                                    if !pause.is_zero() {
                                        eprintln!(
                                            "USB: the session lasted {:.1} s — next attempt in {} s",
                                            lasted.as_secs_f64(),
                                            pause.as_secs()
                                        );
                                    }
                                }
                            }
                        }
                        Err(e) => log_once(&mut last, format!("USB: {e:#}")),
                    }
                } else if usb.is_empty() && backoff.ready(now) {
                    log_once(&mut last, "USB: no iPad on the cable".into());
                }
            }
            Err(e) => log_once(&mut last, format!("USB: {e:#}")),
        }
        hub.expire_display();
        std::thread::sleep(Duration::from_millis(300)); // a local query: cheap, and the cable shows up faster
    }
}

/// Announces this computer on the local network (_ipd-host._tcp) so iPads can list it.
fn advertise(sec: &secure::Security, port: u16) {
    let id = sec.id();
    if let Err(e) = platform::advertise(&sec.name, "_ipd-host._tcp", port, &[("id", &id), ("v", "2")]) {
        eprintln!("Bonjour unavailable: {e:#}");
    }
}
