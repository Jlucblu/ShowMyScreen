//! Bonjour for hosts without a system responder API: a pure-Rust mDNS responder.
use anyhow::Result;

/// Announces a service with a pure-Rust responder. It needs a host name of its own: announcing the
/// machine's real name next to the system responder can make the OS rename the computer.
pub fn advertise(name: &str, service_type: &str, port: u16, txt: &[(&str, &str)]) -> Result<()> {
    let daemon = daemon()?;
    exit_handler(daemon);
    let id = txt.iter().find(|(k, _)| *k == "id").map(|(_, v)| *v).unwrap_or("host");
    let info = mdns_sd::ServiceInfo::new(&format!("{service_type}.local."), name, &format!("ipd-{id}.local."), "", port, txt)?
        .enable_addr_auto();
    REGISTERED.lock().unwrap_or_else(|e| e.into_inner()).push(info.get_fullname().to_string());
    daemon.register(info)?;
    Ok(())
}

static REGISTERED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
static EXIT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

extern "C" {
    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
    fn _exit(code: i32) -> !;
}

extern "C" fn on_signal(sig: i32) {
    EXIT.store(sig, std::sync::atomic::Ordering::SeqCst);
}

/// Exits as on SIGTERM (the menu's Quit). Without announcements nobody waits for the signal.
#[allow(dead_code)] // the Linux menu
pub fn quit() {
    EXIT.store(15, std::sync::atomic::Ordering::SeqCst);
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(3));
        super::before_exit();
        unsafe { _exit(128 + 15) };
    });
}

/// On Ctrl+C / SIGTERM / SIGHUP, withdraws the announcements before exiting: without the "goodbye"
/// packets iPads keep listing this computer for up to 75 minutes (the PTR record's TTL).
fn exit_handler(daemon: &'static mdns_sd::ServiceDaemon) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // Windows has no SIGHUP; a closed console comes to its own handler there (windows.rs)
        let signals: &[i32] = if cfg!(windows) { &[2, 15] } else { &[1, 2, 15] };
        for &sig in signals {
            unsafe { signal(sig, on_signal) };
        }
        std::thread::spawn(move || loop {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let sig = EXIT.load(std::sync::atomic::Ordering::SeqCst);
            if sig == 0 {
                continue;
            }
            let names = std::mem::take(&mut *REGISTERED.lock().unwrap_or_else(|e| e.into_inner()));
            for n in names {
                if let Ok(rx) = daemon.unregister(&n) {
                    let _ = rx.recv_timeout(std::time::Duration::from_secs(1));
                }
            }
            super::before_exit();
            eprintln!("withdrawn from Bonjour, exiting");
            // no atexit handlers: with a session running, the NVIDIA driver's (CUDA, OpenGL) crashed
            // tearing down under the threads still using it
            unsafe { _exit(128 + sig) };
        });
    });
}

fn daemon() -> Result<&'static mdns_sd::ServiceDaemon> {
    use std::sync::OnceLock;
    static DAEMON: OnceLock<mdns_sd::ServiceDaemon> = OnceLock::new();
    Ok(match DAEMON.get() {
        Some(d) => d,
        None => {
            let d = mdns_sd::ServiceDaemon::new()?;
            DAEMON.get_or_init(|| d)
        }
    })
}

/// The address to reach a device at: one on the network before the cable's (169.254…, dead once the cable is out: an iPad that
/// was on the cable announces both), IPv4 before IPv6, whose link-local addresses need a scope id.
fn best(addrs: impl Iterator<Item = std::net::IpAddr>) -> Option<std::net::IpAddr> {
    use std::net::IpAddr::{V4, V6};
    addrs.min_by_key(|a| match a {
        V4(a) => a.is_link_local() as u8,
        V6(a) => 2 + a.is_unicast_link_local() as u8,
    })
}

/// Services of a type announced on the local network, gathered for `wait`.
#[allow(dead_code)] // used on Linux; Windows does not browse yet
pub fn browse(service_type: &str, wait: std::time::Duration) -> Result<Vec<super::Found>> {
    use std::time::Instant;
    let ty = format!("{service_type}.local.");
    // a daemon of its own: the shared one keeps a cache, and a cached TXT record can say where the
    // iPad was minutes ago (seen: "shows another computer" right after the user disconnected it here)
    let daemon = mdns_sd::ServiceDaemon::new()?;
    let rx = daemon.browse(&ty)?;
    let end = Instant::now() + wait;
    let mut found: Vec<super::Found> = Vec::new();
    while let Some(left) = end.checked_duration_since(Instant::now()) {
        let Ok(ev) = rx.recv_timeout(left) else { break };
        if let mdns_sd::ServiceEvent::ServiceResolved(info) = ev {
            let name = info.get_fullname().strip_suffix(&format!(".{ty}")).unwrap_or(info.get_fullname()).to_string();
            let Some(addr) = best(info.get_addresses().iter().copied()) else { continue };
            let txt = info.get_properties().iter().map(|p| (p.key().to_string(), p.val_str().to_string())).collect();
            found.retain(|f| f.name != name);
            found.push(super::Found { name, addr: addr.to_string(), port: info.get_port(), txt });
        }
    }
    let _ = daemon.stop_browse(&ty);
    let _ = daemon.shutdown();
    Ok(found)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_networks_address_comes_before_the_cables() {
        let best = |a: &[&str]| super::best(a.iter().map(|a| a.parse().unwrap())).map(|a| a.to_string());
        for a in [["169.254.7.8", "10.1.2.3"], ["10.1.2.3", "169.254.7.8"], ["fe80::1", "10.1.2.3"]] {
            assert_eq!(best(&a).as_deref(), Some("10.1.2.3"), "{a:?}");
        }
        assert_eq!(best(&["fe80::1", "169.254.7.8"]).as_deref(), Some("169.254.7.8"), "only the cable: better than none");
        assert_eq!(best(&["fe80::1", "2001:db8::1"]).as_deref(), Some("2001:db8::1"), "fe80:: needs a scope id");
        assert_eq!(best(&[]), None);
    }

    /// Lists iPads on the network: `cargo test -- --ignored --nocapture list_ipads`.
    #[test]
    #[ignore]
    fn list_ipads() {
        for ty in ["_ipad-display._tcp", "_ipd-host._tcp"] {
            for f in super::browse(ty, std::time::Duration::from_secs(3)).unwrap() {
                println!("{ty}: {} {}:{} {:?}", f.name, f.addr, f.port, f.txt);
            }
        }
    }
}
