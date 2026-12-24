//! The devices this computer shows its screen on now, for its menu: which they are, and ending a session from here.
//! A list, although one session runs at a time so far (hub.rs): several are planned, and the menu is made for them.
use crate::conn::Conn;
use crate::hub::Link;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// How long a session may take to end by itself (it tells the device first). A dead link holds its writer up: then the
/// connection is closed.
const GRACE: Duration = Duration::from_secs(6);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// as the device announces itself over Bonjour (the start of its key, hex); "#n" for one that did not say
    pub id: String,
    pub name: String,
    pub link: Link,
}

struct Live {
    n: u64,
    shown: Shown,
    ended: Arc<AtomicBool>,
    cancel: Box<dyn Conn>,
}

/// A device on the cable that is left alone until it is plugged in again: ended from this computer's menu, "Charge
/// only", or gone to another computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resting {
    /// usbmuxd's number of this plug
    usb: u64,
    pub id: String,
    pub name: String,
}

pub struct Devices {
    live: Mutex<Vec<Live>>,
    resting: Mutex<Vec<Resting>>,
    /// the last device that introduced itself over the cable
    cable: Mutex<(String, String)>,
    next: AtomicU64,
}

pub static DEVICES: Devices = Devices::new();

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A running session, in the list until dropped.
pub struct Session<'a> {
    all: &'a Devices,
    n: u64,
    ended: Arc<AtomicBool>,
}

impl Session<'_> {
    /// The computer's user ended it.
    pub fn ended(&self) -> bool {
        self.ended.load(Ordering::SeqCst)
    }
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        lock(&self.all.live).retain(|l| l.n != self.n);
    }
}

impl Devices {
    pub const fn new() -> Self {
        Devices {
            live: Mutex::new(Vec::new()),
            resting: Mutex::new(Vec::new()),
            cable: Mutex::new((String::new(), String::new())),
            next: AtomicU64::new(1),
        }
    }

    pub fn begin(&self, id: Option<String>, name: &str, link: Link, cancel: Box<dyn Conn>) -> Session<'_> {
        let n = self.next.fetch_add(1, Ordering::SeqCst);
        let ended = Arc::new(AtomicBool::new(false));
        let shown = Shown { id: id.unwrap_or_else(|| format!("#{n}")), name: name.to_string(), link };
        lock(&self.live).push(Live { n, shown, ended: ended.clone(), cancel });
        Session { all: self, n, ended }
    }

    #[allow(dead_code)] // the menu's
    pub fn shown(&self) -> Vec<Shown> {
        lock(&self.live).iter().map(|l| l.shown.clone()).collect()
    }

    /// Ends the session with this device, or with all of them (None).
    #[allow(dead_code)]
    pub fn end(&'static self, id: Option<&str>) {
        let mut ending = Vec::new();
        for l in lock(&self.live).iter().filter(|l| id.is_none_or(|id| l.shown.id == id)) {
            eprintln!("{} '{}' disconnected from this computer's menu", crate::session::wall_clock(), l.shown.name);
            l.ended.store(true, Ordering::SeqCst);
            ending.push(l.n);
        }
        if !ending.is_empty() {
            std::thread::spawn(move || {
                std::thread::sleep(GRACE);
                self.cut(&ending);
            });
        }
    }

    /// Closes the connections of those sessions that still run.
    fn cut(&self, ending: &[u64]) {
        for l in lock(&self.live).iter().filter(|l| ending.contains(&l.n)) {
            eprintln!("'{}' did not take the end: closing the connection", l.shown.name);
            l.cancel.shutdown_conn();
        }
    }

    /// A device on the cable said who it is.
    pub fn met(&self, id: Option<String>, name: &str) {
        *lock(&self.cable) = (id.unwrap_or_default(), name.to_string());
    }

    /// The device met last, plugged in as `usb`, is left alone from now on.
    pub fn rest(&self, usb: u64) {
        let (id, name) = lock(&self.cable).clone();
        let mut r = lock(&self.resting);
        r.retain(|r| r.usb != usb);
        r.push(Resting { usb, id, name });
    }

    #[allow(dead_code)]
    pub fn resting(&self) -> Vec<Resting> {
        lock(&self.resting).clone()
    }

    pub fn rests(&self, usb: u64) -> bool {
        lock(&self.resting).iter().any(|r| r.usb == usb)
    }

    /// The menu picked a device on the cable: it is dialed again. All of them (None): was there any?
    pub fn wake(&self, id: Option<&str>) -> bool {
        let mut r = lock(&self.resting);
        let before = r.len();
        r.retain(|r| id.is_some_and(|id| r.id != id));
        r.len() != before
    }

    /// Only these are plugged in: one that was unplugged starts over.
    pub fn plugged(&self, usb: &[u64]) {
        lock(&self.resting).retain(|r| usb.contains(&r.usb));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{self, Read, Write};

    struct Line(Arc<AtomicBool>);
    impl Read for Line {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Ok(0)
        }
    }
    impl Write for Line {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl Conn for Line {
        fn try_clone_conn(&self) -> io::Result<Box<dyn Conn>> {
            Ok(Box::new(Line(self.0.clone())))
        }
        fn shutdown_conn(&self) {
            self.0.store(true, Ordering::SeqCst);
        }
        fn set_read_timeout_conn(&self, _: Option<Duration>) -> io::Result<()> {
            Ok(())
        }
    }

    fn line() -> (Arc<AtomicBool>, Box<dyn Conn>) {
        let cut = Arc::new(AtomicBool::new(false));
        (cut.clone(), Box::new(Line(cut)))
    }

    #[test]
    fn a_session_is_listed_while_it_runs_and_ended_alone_or_with_all() {
        let d: &'static Devices = Box::leak(Box::new(Devices::new()));
        let a = d.begin(Some("aa".into()), "one", Link::Net, line().1);
        let b = d.begin(Some("bb".into()), "two", Link::Usb, line().1);
        let c = d.begin(None, "three", Link::Usb, line().1);
        assert_eq!(d.shown().iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["one", "two", "three"]);
        d.end(Some("bb"));
        assert_eq!([a.ended(), b.ended(), c.ended()], [false, true, false]);
        d.end(Some("nobody"));
        let unnamed = d.shown()[2].id.clone();
        d.end(Some(&unnamed)); // one that did not say who it is can be ended too
        assert_eq!([a.ended(), c.ended()], [false, true]);
        drop(b);
        assert_eq!(d.shown().len(), 2);
        d.end(None);
        assert!(a.ended());
        drop((a, c));
        assert!(d.shown().is_empty());
        let again = d.begin(Some("bb".into()), "two", Link::Usb, line().1);
        assert!(!again.ended(), "the next session is not ended by the last one's");
    }

    #[test]
    fn only_a_session_that_did_not_end_by_itself_is_cut() {
        let d = Devices::new();
        let ((went, one), (stuck, two), (other, three)) = (line(), line(), line());
        let a = d.begin(Some("aa".into()), "one", Link::Net, one);
        let b = d.begin(Some("bb".into()), "two", Link::Net, two);
        let ending = [a.n, b.n];
        drop(a);
        let _c = d.begin(Some("aa".into()), "one", Link::Net, three); // it is back already
        d.cut(&ending);
        assert_eq!([&went, &stuck, &other].map(|c| c.load(Ordering::SeqCst)), [false, true, false]);
    }

    #[test]
    fn a_device_on_the_cable_rests_until_it_is_picked_or_plugged_in_again() {
        let d = Devices::new();
        d.met(Some("aa".into()), "one");
        d.rest(7);
        d.rest(7);
        d.met(Some("bb".into()), "two");
        d.rest(8);
        assert_eq!(d.resting().iter().map(|r| (r.usb, r.name.as_str())).collect::<Vec<_>>(), [(7, "one"), (8, "two")]);
        assert!(d.wake(Some("aa")) && !d.rests(7) && d.rests(8));
        assert!(!d.wake(Some("aa")), "it does not rest any more");
        d.plugged(&[9]);
        assert!(!d.rests(8) && !d.wake(None));
        d.rest(9);
        assert!(d.wake(None) && d.resting().is_empty());
    }
}
