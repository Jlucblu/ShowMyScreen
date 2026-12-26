//! The whole path without a screen or an iPad: the real host with a made-up picture (--test-picture), a link
//! that loses, delays and goes silent, and ipd-probe in the iPad's place, which checks every frame.
//! Everything runs on 127.0.0.1 and keeps its keys in a temporary directory.
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// How the link behaves. The losses follow the seed, so a run repeats as far as timing allows.
#[derive(Clone, Copy, Default)]
struct Weather {
    delay: Duration,
    /// of 1000 datagrams
    lost: u64,
    seed: u64,
}

struct Relay {
    tcp: u16,
    udp: u16,
    /// nothing gets through while set: TCP waits, datagrams are gone
    silent: Arc<AtomicBool>,
    /// only the datagrams are gone (a router that stopped passing UDP)
    no_udp: Arc<AtomicBool>,
    dropped: Arc<AtomicU64>,
}

fn relay(host: u16, probe_udp: u16, w: Weather) -> Relay {
    let silent = Arc::new(AtomicBool::new(false));
    let no_udp = Arc::new(AtomicBool::new(false));
    let dropped = Arc::new(AtomicU64::new(0));
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let tcp = l.local_addr().unwrap().port();
    let quiet = silent.clone();
    std::thread::spawn(move || {
        for c in l.incoming().flatten() {
            let Ok(h) = TcpStream::connect(("127.0.0.1", host)) else { continue };
            for (from, to) in [(c.try_clone().unwrap(), h.try_clone().unwrap()), (h, c)] {
                let _ = to.set_nodelay(true);
                pump(from, to, w.delay, quiet.clone());
            }
        }
    });

    let u = UdpSocket::bind("127.0.0.1:0").unwrap();
    let udp = u.local_addr().unwrap().port();
    let out = u.try_clone().unwrap();
    let (tx, rx) = mpsc::channel::<(Instant, Vec<u8>, SocketAddr)>();
    std::thread::spawn(move || {
        for (due, data, to) in rx {
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            let _ = out.send_to(&data, to);
        }
    });
    let (quiet, no, count) = (silent.clone(), no_udp.clone(), dropped.clone());
    std::thread::spawn(move || {
        let probe = SocketAddr::from(([127, 0, 0, 1], probe_udp));
        let mut host = None;
        let mut x = w.seed | 1;
        let mut buf = [0u8; 2048];
        while let Ok((n, from)) = u.recv_from(&mut buf) {
            let to = if from == probe { host } else { host = Some(from); Some(probe) };
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            if quiet.load(Ordering::SeqCst) || no.load(Ordering::SeqCst) || x % 1000 < w.lost {
                count.fetch_add(1, Ordering::SeqCst);
            } else if let Some(to) = to {
                let _ = tx.send((Instant::now() + w.delay, buf[..n].to_vec(), to));
            }
        }
    });
    Relay { tcp, udp, silent, no_udp, dropped }
}

/// One direction of a TCP connection, each piece `delay` later.
fn pump(mut from: TcpStream, mut to: TcpStream, delay: Duration, silent: Arc<AtomicBool>) {
    let (tx, rx) = mpsc::channel::<(Instant, Vec<u8>)>();
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 64 * 1024];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            if tx.send((Instant::now() + delay, buf[..n].to_vec())).is_err() {
                break;
            }
        }
    });
    std::thread::spawn(move || {
        for (due, data) in rx {
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            while silent.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            if to.write_all(&data).is_err() {
                break;
            }
        }
        let _ = to.shutdown(Shutdown::Both);
    });
}

/// A port for a probe to bind later. Below those the system hands out by itself: one of them could go to a test running
/// at the same time before the probe takes it ("Address already in use").
fn free_udp_port() -> u16 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let first = 20_000 + std::process::id() as u64 % 10_000;
    (0..1000)
        .map(|_| (first + NEXT.fetch_add(1, Ordering::SeqCst)) as u16)
        .find(|p| UdpSocket::bind(("127.0.0.1", *p)).is_ok())
        .expect("no free UDP port")
}

struct Bench {
    host: Child,
    port: u16,
    cable: u16,
    log: Arc<Mutex<Vec<String>>>,
    dir: std::path::PathBuf,
}

impl Bench {
    fn start(name: &str) -> Bench {
        Bench::start_with(name, &["--pair"])
    }

    fn start_with(name: &str, extra: &[&str]) -> Bench {
        Bench::start_env(name, extra, &[])
    }

    fn start_env(name: &str, extra: &[&str], env: &[(&str, &str)]) -> Bench {
        let dir = std::env::temp_dir().join(format!("ipd-bench-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut host = Command::new(env!("CARGO_BIN_EXE_ipd-host"))
            .args(["--test-picture", "--listen", "0", "--name", "bench"])
            .args(extra)
            .stdin(Stdio::null()) // nobody to ask about a pairing
            .env("HOME", &dir)
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("LOCALAPPDATA", &dir)
            .envs(env.iter().copied())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let (tx, rx) = mpsc::channel();
        let (lines, sink) = (BufReader::new(host.stderr.take().unwrap()).lines(), log.clone());
        std::thread::spawn(move || {
            for l in lines.map_while(Result::ok) {
                if let Some(a) = l.strip_prefix("test picture: listening on ") {
                    let port = |a: &str| a.parse::<SocketAddr>().unwrap().port();
                    let (wifi, cable) = a.split_once(", cable ").unwrap();
                    let _ = tx.send((port(wifi), port(cable)));
                }
                sink.lock().unwrap().push(l);
            }
        });
        // kept first: a host that does not start is still stopped
        let mut b = Bench { host, port: 0, cable: 0, log, dir };
        (b.port, b.cable) = rx.recv_timeout(Duration::from_secs(20)).unwrap_or_else(|_| panic!("the host did not start:\n{}", b.log()));
        b
    }

    /// The host stopped (killed, as at a crash) and started again with the same files.
    fn restart(&mut self, name: &str) {
        let _ = self.host.kill();
        let _ = self.host.wait();
        let mut b = Bench::start(name); // the same directory
        for (mine, new) in [(&mut self.port, &mut b.port), (&mut self.cable, &mut b.cable)] {
            *mine = *new;
        }
        std::mem::swap(&mut self.host, &mut b.host);
        std::mem::swap(&mut self.log, &mut b.log);
        b.dir = std::path::PathBuf::new(); // still in use: only the last one removes it
    }

    fn log(&self) -> String {
        self.log.lock().unwrap().join("\n")
    }

    fn wait_for(&self, text: &str) {
        let end = Instant::now() + Duration::from_secs(20);
        while !self.log().contains(text) {
            assert!(Instant::now() < end, "no \"{text}\" in the host's log:\n{}", self.log());
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn probe(&self, port: u16, extra: &[&str]) -> Child {
        Command::new(env!("CARGO_BIN_EXE_ipd-probe"))
            .args(["--connect", &format!("127.0.0.1:{port}"), "--yes", "--check"])
            .args(extra)
            .env("HOME", &self.dir)
            .env("XDG_CONFIG_HOME", self.dir.join("config"))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    /// The probe's way out and everything both sides said.
    fn end(&self, probe: Child) -> (bool, String) {
        let o = probe.wait_with_output().unwrap();
        let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        (o.status.success(), format!("--- probe\n{text}\n--- host\n{}", self.log()))
    }

    /// Waits for the probe and reads its verdict.
    fn verdict(&self, probe: Child) -> Verdict {
        let (ok, all) = self.end(probe);
        assert!(ok, "the probe failed\n{all}");
        let line = all.lines().find_map(|l| l.strip_prefix("CHECK ")).unwrap_or_else(|| panic!("no verdict\n{all}"));
        eprintln!("{line}");
        let n = line.split(' ').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_string(), v.parse().unwrap())).collect();
        Verdict { n, all }
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = self.host.kill();
        let _ = self.host.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Verdict {
    n: HashMap<String, u64>,
    all: String,
}

impl Verdict {
    fn get(&self, k: &str) -> u64 {
        self.n[k]
    }
    /// Every frame handed on could be decoded, and there were at least so many: a quarter of 60 fps or less, as a busy
    /// machine makes fewer (GitHub's Macs 29-44 fps). A picture that stops is for no_gap_over to find.
    fn good(&self, frames: u64) {
        assert_eq!((self.get("broken"), self.get("corrupt")), (0, 0), "{}", self.all);
        assert!(self.get("decoded") >= frames, "too few frames\n{}", self.all);
    }
    fn no_gap_over(&self, ms: u64) {
        assert!(self.get("longest_gap_ms") <= ms, "a gap over {ms} ms\n{}", self.all);
    }
}

#[test]
fn video_over_tcp_arrives_whole() {
    let b = Bench::start("tcp");
    let v = b.verdict(b.probe(b.port, &["--seconds", "8"]));
    v.good(75);
    v.no_gap_over(500);
}

#[test]
fn video_over_udp_arrives_whole() {
    let b = Bench::start("udp");
    let v = b.verdict(b.probe(b.port, &["--seconds", "8", "--udp"]));
    v.good(75);
    v.no_gap_over(500);
    assert!(v.all.contains("UDP_READY"), "{}", v.all);
}

#[test]
fn lost_datagrams_never_break_the_picture() {
    let b = Bench::start("loss");
    let port = free_udp_port();
    let r = relay(b.port, port, Weather { delay: Duration::from_millis(5), lost: 20, seed: 7 });
    let v = b.verdict(b.probe(r.tcp, &["--seconds", "10", "--udp", "--udp-port", &port.to_string(), "--udp-announce", &r.udp.to_string()]));
    assert!(r.dropped.load(Ordering::SeqCst) > 20, "the link lost nothing\n{}", v.all);
    v.good(75);
    v.no_gap_over(1500);
}

/// The test mode for the iPad: the host loses whole frames and a recovery frame brings the picture back.
#[test]
fn frames_lost_on_purpose_are_repaired_by_recovery_frames() {
    let b = Bench::start_env("lose", &["--pair"], &[("IPD_TEST_LOSE", "1")]);
    let v = b.verdict(b.probe(b.port, &["--seconds", "8", "--udp"]));
    v.good(75);
    v.no_gap_over(1500);
    assert!(v.get("recoveries") >= 3 && v.all.contains("the iPad shows the recovery frame"), "{}", v.all);
}

#[test]
fn a_silent_link_ends_neither_the_session_nor_the_picture() {
    let b = Bench::start("silence");
    let port = free_udp_port();
    let r = relay(b.port, port, Weather { delay: Duration::from_millis(3), lost: 0, seed: 1 });
    let p = b.probe(r.tcp, &["--seconds", "15", "--udp", "--udp-port", &port.to_string(), "--udp-announce", &r.udp.to_string()]);
    b.wait_for("first frame sent");
    std::thread::sleep(Duration::from_secs(2));
    r.silent.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_secs(4));
    r.silent.store(false, Ordering::SeqCst);
    let v = b.verdict(p);
    v.good(100);
    v.no_gap_over(5500);
    assert!(v.get("longest_gap_ms") >= 3500, "the link was not silent\n{}", v.all);
    assert!(v.all.contains("iPad answers again"), "{}", v.all);
    assert!(v.get("recoveries") >= 1, "the picture did not resume with a small recovery frame\n{}", v.all);
}

#[test]
fn a_reconnect_reuses_the_picture_and_text_reaches_the_host() {
    let b = Bench::start("again");
    b.verdict(b.probe(b.port, &["--seconds", "6"])).good(30);
    let v = b.verdict(b.probe(b.port, &["--seconds", "5", "--type-text", "hello bench"]));
    v.good(60);
    assert!(v.all.contains("reusing the capture pipeline"), "{}", v.all);
    assert!(v.all.contains("test input: text hello bench"), "{}", v.all);
    assert!(v.all.contains("already paired"), "{}", v.all);
}

#[test]
fn a_cable_session_runs_in_the_clear() {
    let b = Bench::start("cable");
    let v = b.verdict(b.probe(b.cable, &["--usb", "--seconds", "7"]));
    v.good(60);
    v.no_gap_over(500);
    assert!(v.all.contains("link: plain (USB)") && v.all.contains("capture started"), "{}", v.all);
}

/// "Disconnect" in the computer's menu: the client hears it before the connection goes, and may come again.
#[test]
fn a_session_ended_on_the_computer_tells_the_client() {
    for (name, usb) in [("ended", false), ("ended-cable", true)] {
        let b = Bench::start_env(name, &["--pair"], &[("IPD_TEST_END", "1")]);
        let (port, how): (u16, &[&str]) = if usb { (b.cable, &["--usb", "--seconds", "30"]) } else { (b.port, &["--udp", "--seconds", "30"]) };
        let t = Instant::now();
        let v = b.verdict(b.probe(port, how));
        assert!(v.all.contains("ENDED on the computer"), "{}", v.all);
        assert!(t.elapsed() < Duration::from_secs(12), "not ended: {:?}", t.elapsed());
        b.wait_for("session ended: disconnected from this computer's menu");
        assert!(!b.log().contains("safety net: will bring"), "it would be called back\n{}", b.log());
        b.verdict(b.probe(port, if usb { &["--usb", "--seconds", "3"] } else { &["--seconds", "3"] })).good(15);
    }
}

/// iOS sometimes loses a connection right after the cable goes in: nothing comes, and the next one works.
#[test]
fn a_silent_cable_connection_is_given_up_within_a_second() {
    let b = Bench::start("silent");
    let mut lost = TcpStream::connect(("127.0.0.1", b.cable)).unwrap();
    lost.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
    let t = Instant::now();
    assert_eq!(lost.read(&mut [0u8; 1]).unwrap(), 0, "the host closes it");
    assert!((Duration::from_millis(800)..Duration::from_secs(3)).contains(&t.elapsed()), "after {:?}", t.elapsed());
    b.wait_for("said nothing on the new connection");
    b.verdict(b.probe(b.cable, &["--usb", "--seconds", "3"])).good(15);
}

#[test]
fn the_cable_takes_over_from_wifi_and_wifi_does_not_from_the_cable() {
    let b = Bench::start("takeover");
    let wifi = b.probe(b.port, &["--seconds", "30", "--udp"]);
    b.wait_for("first frame sent");
    std::thread::sleep(Duration::from_secs(1));
    let t = Instant::now();
    let cable = b.probe(b.cable, &["--usb", "--seconds", "6"]);
    b.verdict(wifi).good(15); // ended by the host, long before its 30 s
    assert!(t.elapsed() < Duration::from_secs(5), "the Wi-Fi session did not end for the cable");
    b.wait_for("link: plain (USB)");
    b.wait_for("reusing the capture pipeline");
    // another iPad over Wi-Fi while the cable's session runs
    let mut other = Command::new(env!("CARGO_BIN_EXE_ipd-probe"));
    let home = b.dir.join("other");
    let o = other
        .args(["--connect", &format!("127.0.0.1:{}", b.port), "--yes", "--seconds", "3"])
        .env("HOME", &home)
        .env("XDG_CONFIG_HOME", &home)
        .output()
        .unwrap();
    assert!(!o.status.success() && String::from_utf8_lossy(&o.stdout).contains("host busy"), "{}\n{}", String::from_utf8_lossy(&o.stdout), b.log());
    b.verdict(cable).good(100);
}

#[test]
fn a_dead_udp_path_moves_the_video_to_tcp() {
    let b = Bench::start("noudp");
    let port = free_udp_port();
    let r = relay(b.port, port, Weather { delay: Duration::from_millis(3), lost: 0, seed: 3 });
    let p = b.probe(r.tcp, &["--seconds", "14", "--udp", "--udp-port", &port.to_string(), "--udp-announce", &r.udp.to_string()]);
    b.wait_for("first frame sent");
    std::thread::sleep(Duration::from_secs(2));
    r.no_udp.store(true, Ordering::SeqCst);
    let v = b.verdict(p);
    v.good(150);
    v.no_gap_over(4500);
    assert!(v.all.contains("media back over TCP"), "{}", v.all);
}

#[test]
fn a_pairing_nobody_confirms_shows_nothing() {
    let b = Bench::start_with("nopair", &[]);
    let (ok, all) = b.end(b.probe(b.port, &["--seconds", "4"]));
    assert!(!ok && all.contains("the host declined pairing"), "{all}");
    assert!(!all.contains("capture started"), "{all}");
}

/// An iPad this computer does not know, but which knows it, confirms at once: nobody typed a code there, so nobody is asked
/// here, the first time or later. One whose user types the code in (its answer takes a while) does ask.
#[test]
fn only_an_ipad_that_asks_for_the_code_brings_up_the_question() {
    let b = Bench::start_with("picked", &[]);
    let asked = || b.log().matches("pairing request from").count();
    for _ in 0..2 {
        let (ok, all) = b.end(b.probe(b.port, &["--seconds", "3"]));
        assert!(!ok && all.contains("the host declined pairing"), "{all}");
        b.wait_for("confirmed without the code");
        assert_eq!(asked(), 0, "{all}");
    }
    let (ok, all) = b.end(b.probe(b.port, &["--seconds", "3", "--slow-confirm", "2"]));
    assert!(!ok, "{all}");
    assert_eq!(asked(), 1, "{all}");
}

/// An iPad that forgot this computer asks for its code: the host, which still knows the iPad, has to show one.
#[test]
fn a_known_ipad_that_asks_for_the_code_gets_it() {
    let b = Bench::start("code");
    b.verdict(b.probe(b.port, &["--seconds", "6"])); // a host just started lets the displays settle for up to 3 s
    let v = b.verdict(b.probe(b.port, &["--seconds", "3"]));
    assert!(!v.all.contains("waits for the code"), "both know each other: {}", v.all);
    let v = b.verdict(b.probe(b.port, &["--seconds", "3", "--slow-confirm", "3"]));
    let code = v.all.rsplit(", code ").next().unwrap()[..7].to_string(); // as the probe worked it out
    assert!(v.all.contains(&format!("waits for the code: {code}")), "{}", v.all);
}

#[test]
fn mirroring_is_kept_across_a_restart_of_the_host() {
    let mut b = Bench::start("mirror");
    let v = b.verdict(b.probe(b.port, &["--seconds", "5", "--display-mode", "1"]));
    v.good(30);
    assert!(v.all.contains("DISPLAY_MODE mirroring"), "{}", v.all);
    assert!(v.all.contains("stream: 1664x1040, the shape of the screen shown"), "changed in the session: {}", v.all);
    b.restart("mirror");
    let v = b.verdict(b.probe(b.port, &["--seconds", "5"]));
    v.good(30);
    assert!(v.all.contains("DISPLAY_MODE mirroring") && !v.all.contains("DISPLAY_MODE second"), "{}", v.all);
    assert!(v.all.contains("stream: 1664x1040 @"), "the shape of the screen from the start: {}", v.all);
    b.verdict(b.probe(b.port, &["--seconds", "3", "--display-mode", "0"]));
    b.restart("mirror");
    let v = b.verdict(b.probe(b.port, &["--seconds", "5"]));
    assert!(v.all.contains("DISPLAY_MODE second display") && !v.all.contains("DISPLAY_MODE mirroring"), "{}", v.all);
}

#[test]
fn each_ipad_gets_a_display_and_a_stream_of_its_own() {
    let b = Bench::start("shapes");
    let ipad3 = ["--seconds", "5", "--scale", "2", "--level", "41"];
    let v = b.verdict(b.probe(b.port, &ipad3));
    v.good(30);
    assert!(v.all.contains("display: 1024x768 HiDPI, stream: 1152x864"), "{}", v.all);
    // an iPad 2 right after it: its display is not a retina one
    let v = b.verdict(b.probe(b.port, &["--seconds", "6", "--screen", "1024x768", "--scale", "1", "--level", "41"]));
    v.good(30);
    assert!(v.all.contains("display: 1024x768, stream: 1024x768"), "{}", v.all);
    assert!(v.all.contains("this iPad needs another") && !v.all.contains("reusing"), "{}", v.all);
}
