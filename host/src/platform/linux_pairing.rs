//! Questions on the desktop: the pairing code, forgetting and disconnecting a device, updates. Each is a notification
//! (org.freedesktop.Notifications), which GNOME, KDE, Xfce and others show with nothing of ours installed. It stays until
//! it is answered or no longer needed.
//! Without a notification service that has buttons the code goes to the log and the question to the terminal (secure.rs).
use super::questions::{self, Question};
use anyhow::Result;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};
use zbus::blocking::{Connection, MessageIterator};
use zbus::zvariant::Value;

const SERVICE: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// The key of the button that agrees; any other one, or closing the notification, is a no.
const YES: &str = "yes";
/// The key of the button that turns asking for updates once a day on or off.
const DAILY: &str = "daily";
/// No answer by then is a no: the handshake gives up after 120 s (secure.rs HANDSHAKE_TIMEOUT), and a question left
/// open would refuse every later one (one at a time).
const ANSWER_WITHIN: Duration = Duration::from_secs(110);

// ---------- what it says ----------

#[derive(Debug, PartialEq)]
struct Text {
    title: String,
    body: String,
    /// key and label, one after the other, as the service takes them
    buttons: Vec<String>,
}

/// A question as the service takes it. Its body may have markup: none from the iPad's name. A code alone has no buttons.
fn note(q: Question) -> Text {
    let body = q.body.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let buttons = q.yes.map(|yes| vec![YES.into(), yes, "cancel".into(), q.no]).unwrap_or_default();
    Text { title: q.title, body, buttons }
}

/// What asking for updates brought, with a button for the choice of asking once a day.
fn update_note(q: Question, daily: bool, ru: bool) -> Text {
    let choice = match (daily, ru) {
        (true, false) => "Don't Check Daily",
        (false, false) => "Check Daily",
        (true, true) => "Не проверять каждый день",
        (false, true) => "Проверять каждый день",
    };
    let mut buttons = Vec::new();
    if let Some(open) = q.yes.clone() {
        buttons.extend([YES.into(), open]);
    }
    buttons.extend([DAILY.into(), choice.into(), "cancel".into(), q.no.clone()]);
    Text { buttons, ..note(q) }
}

/// What a signal of the service says about notification `id`: the key of the button pressed, an empty one if it was closed;
/// None — not about it.
fn answer(id: u32, signal: &Signal) -> Option<&str> {
    match signal {
        Signal::Pressed(i, key) if *i == id => Some(key),
        Signal::Closed(i) if *i == id => Some(""),
        _ => None,
    }
}

// ---------- the service ----------

#[derive(Debug)]
enum Signal {
    Pressed(u32, String),
    Closed(u32),
}

fn signal(m: &zbus::Message) -> Option<Signal> {
    match m.header().member()?.as_str() {
        "ActionInvoked" => m.body().deserialize::<(u32, String)>().ok().map(|(id, key)| Signal::Pressed(id, key)),
        "NotificationClosed" => m.body().deserialize::<(u32, u32)>().ok().map(|(id, _)| Signal::Closed(id)),
        _ => None,
    }
}

/// A notification on the screen; dropped, it goes away. On a connection of its own: the service takes a program's
/// notifications down when it leaves the bus, so none outlives the host.
struct Note {
    conn: Connection,
    id: u32,
    signals: Receiver<Signal>,
}

impl Note {
    fn show(t: &Text) -> Result<Note> {
        let conn = Connection::session()?;
        let rule = zbus::MatchRule::builder().msg_type(zbus::message::Type::Signal).sender(SERVICE)?.interface(SERVICE)?.build();
        let heard = MessageIterator::for_match_rule(rule, &conn, Some(16))?; // before the question: no answer is missed
        let (tell, signals) = channel();
        std::thread::Builder::new().name("ipd-pairing".into()).spawn(move || {
            for s in heard.flatten().filter_map(|m| signal(&m)) {
                if tell.send(s).is_err() {
                    return;
                }
            }
        })?;
        let buttons: Vec<&str> = t.buttons.iter().map(String::as_str).collect();
        // critical: stays on the screen until answered, also with "Do Not Disturb" on
        let hints: HashMap<&str, Value> = HashMap::from([("urgency", Value::U8(2)), ("category", Value::from("device"))]);
        let args = ("ShowMyScreen", 0u32, "video-display", t.title.as_str(), t.body.as_str(), buttons, hints, 0i32);
        let id = conn.call_method(Some(SERVICE), PATH, Some(SERVICE), "Notify", &args)?.body().deserialize::<u32>()?;
        Ok(Note { conn, id, signals })
    }

    /// Waits for the user's answer; none in time, or the service gone, is a no.
    fn wait(&self, within: Duration) -> bool {
        self.wait_unless(within, &AtomicBool::new(false))
    }

    /// The same; `over` set meanwhile is a no as well.
    fn wait_unless(&self, within: Duration, over: &AtomicBool) -> bool {
        self.pressed(within, over) == YES
    }

    /// The key of the button pressed; empty: none.
    fn pressed(&self, within: Duration, over: &AtomicBool) -> String {
        let until = Instant::now() + within;
        while Instant::now() < until && !over.load(Ordering::SeqCst) {
            let left = until.saturating_duration_since(Instant::now());
            match self.signals.recv_timeout(left.min(Duration::from_millis(200))) {
                Ok(s) => {
                    if let Some(key) = answer(self.id, &s) {
                        return key.to_string();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        String::new()
    }
}

impl Drop for Note {
    fn drop(&mut self) {
        let _ = self.conn.call_method(Some(SERVICE), PATH, Some(SERVICE), "CloseNotification", &(self.id,));
        let _ = self.conn.clone().close(); // ends the thread that listens
    }
}

/// Whether the desktop can ask: a notification service that has buttons.
pub fn available() -> bool {
    let caps = || -> Result<Vec<String>> {
        Ok(Connection::session()?.call_method(Some(SERVICE), PATH, Some(SERVICE), "GetCapabilities", &())?.body().deserialize()?)
    };
    caps().is_ok_and(|c| c.iter().any(|c| c == "actions"))
}

/// The code and its question become notifications as soon as there is a service for them: at login the host may
/// start before it.
pub fn start() {
    if available() {
        return super::set_gui();
    }
    std::thread::spawn(|| {
        for _ in 0..60 {
            std::thread::sleep(Duration::from_secs(2));
            if available() {
                return super::set_gui();
            }
        }
    });
}

fn show(peer: &str, code: &str, ask: bool) -> Option<Note> {
    Note::show(&note(questions::pairing(peer, code, ask, super::linux_menu::russian())))
        .map_err(|e| eprintln!("pairing: no notification ({e:#}); the code for '{peer}' is {code}")) // nowhere else to see it
        .ok()
}

/// show_pairing_code and ask_pairing show the code: it stays out of the log.
pub const CODE_ON_SCREEN: bool = true;

/// Asks whether to let a new iPad in, with the code to type in there; blocks until answered.
/// `over` set meanwhile (the iPad said no, or left) takes the question away.
pub fn ask_pairing(peer: &str, code: &str, over: &AtomicBool) -> bool {
    show(peer, code, true).is_some_and(|n| n.wait_unless(ANSWER_WITHIN, over))
}

/// Asks about something picked in the menu; blocks until answered. A desktop that cannot ask: yes, as the menu said.
pub fn ask(q: &Question) -> bool {
    if !available() {
        return true;
    }
    match Note::show(&note(q.clone())) {
        Ok(n) => n.wait(ANSWER_WITHIN),
        Err(e) => {
            eprintln!("cannot ask “{}”: {e:#}", q.title);
            false
        }
    }
}

/// Tells about updates, with the choice of asking once a day; blocks until answered: whether to open the release's page,
/// and the choice. A desktop without buttons: the log says it.
pub fn tell_update(q: &Question, daily: bool) -> (bool, bool) {
    if !available() {
        return (false, daily);
    }
    match Note::show(&update_note(q.clone(), daily, super::linux_menu::russian())) {
        Ok(n) => match n.pressed(ANSWER_WITHIN, &AtomicBool::new(false)).as_str() {
            YES => (true, daily),
            DAILY => (false, !daily),
            _ => (false, daily),
        },
        Err(e) => {
            eprintln!("updates: no notification ({e:#})");
            (false, daily)
        }
    }
}

static CODES: Mutex<Vec<(u32, Note)>> = Mutex::new(Vec::new());

fn codes() -> MutexGuard<'static, Vec<(u32, Note)>> {
    CODES.lock().unwrap_or_else(|e| e.into_inner())
}

/// The code for an iPad that waits for it, on the screen until hide_pairing_code gets the number returned; does not
/// block. Several iPads may wait at once, each with a code of its own.
pub fn show_pairing_code(peer: &str, code: &str) -> u32 {
    static LAST: AtomicU32 = AtomicU32::new(0);
    let window = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    if let Some(n) = show(peer, code, false) {
        codes().push((window, n));
    }
    window
}

pub fn hide_pairing_code(window: u32) {
    let gone: Vec<_> = {
        let mut c = codes();
        let (gone, kept) = std::mem::take(&mut *c).into_iter().partition(|(w, _)| *w == window);
        *c = kept;
        gone
    };
    drop(gone); // a D-Bus call: not under the lock
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_has_two_buttons_and_no_markup() {
        let q = note(questions::pairing("<b>Tom & Co</b>", "012 345", true, false));
        assert_eq!(q.buttons, ["yes", "Pair", "cancel", "Cancel"]);
        assert!(q.body.contains("“&lt;b&gt;Tom &amp; Co&lt;/b&gt;”"));
        assert_eq!(note(questions::forgetting("Tom & Co", false)).title, "Forget “Tom & Co”?"); // a title has no markup: nothing to escape
        assert!(note(questions::pairing("iPad", "012 345", false, false)).buttons.is_empty());
    }

    #[test]
    fn the_word_about_updates_has_the_choice_of_asking_daily() {
        let n = |new, daily, ru| update_note(questions::update(new, true, ru), daily, ru).buttons;
        assert_eq!(n(Some("9.9.9"), true, false), ["yes", "Open Page", "daily", "Don't Check Daily", "cancel", "Later"]);
        assert_eq!(n(None, false, true), ["daily", "Проверять каждый день", "cancel", "OK"]);
    }

    #[test]
    fn only_a_button_of_this_question_is_its_answer() {
        let pressed = |id, k: &str| Signal::Pressed(id, k.into());
        assert_eq!(answer(7, &pressed(7, "yes")), Some(YES));
        assert_eq!(answer(7, &pressed(7, "cancel")), Some("cancel"));
        assert_eq!(answer(7, &Signal::Closed(7)), Some(""));
        assert_eq!(answer(7, &pressed(8, "yes")), None);
        assert_eq!(answer(7, &Signal::Closed(8)), None);
    }

    type Shown = std::sync::Arc<Mutex<Vec<(String, Vec<String>)>>>;
    struct Service {
        shown: Shown,
        closed: std::sync::Arc<Mutex<Vec<u32>>>,
    }
    #[zbus::interface(name = "org.freedesktop.Notifications")]
    impl Service {
        #[allow(clippy::too_many_arguments)]
        fn notify(&self, _app: String, _old: u32, _icon: String, title: String, _body: String, buttons: Vec<String>, _hints: HashMap<String, Value<'_>>, _ms: i32) -> u32 {
            let mut s = self.shown.lock().unwrap();
            s.push((title, buttons));
            s.len() as u32
        }
        fn close_notification(&self, id: u32) {
            self.closed.lock().unwrap().push(id);
        }
        fn get_capabilities(&self) -> Vec<String> {
            vec!["body".into(), "actions".into()]
        }
    }

    /// On a bus of its own, where this test is the notification service:
    /// `dbus-run-session -- cargo test --bin ipd-host -- --ignored --exact platform::linux_pairing::tests::on_a_private_bus`
    #[test]
    #[ignore]
    fn on_a_private_bus() {
        assert!(!available(), "there is a service already: not a private bus");
        let forget = questions::forgetting("iPad", false);
        assert!(ask(&forget), "nobody to ask: the menu's word counts");
        let (shown, closed) = (Shown::default(), std::sync::Arc::new(Mutex::new(Vec::new())));
        let bus = Connection::session().unwrap();
        bus.object_server().at(PATH, Service { shown: shown.clone(), closed: closed.clone() }).unwrap();
        bus.request_name(SERVICE).unwrap();
        assert!(available());

        let press = |n: usize, what: &'static str| {
            let (bus, shown) = (bus.clone(), shown.clone());
            std::thread::spawn(move || {
                while shown.lock().unwrap().len() < n {
                    std::thread::sleep(Duration::from_millis(5));
                }
                let id = n as u32;
                let emit = |name: &str, body: &(u32, &str)| bus.emit_signal(None::<&str>, PATH, SERVICE, name, body).unwrap();
                emit("ActionInvoked", &(id + 1, "yes")); // another program's
                match what {
                    "closed" => bus.emit_signal(None::<&str>, PATH, SERVICE, "NotificationClosed", &(id, 2u32)).unwrap(),
                    key => emit("ActionInvoked", &(id, key)),
                }
            })
        };
        for (n, what, yes) in [(1, "yes", true), (2, "cancel", false), (3, "closed", false)] {
            let t = press(n, what);
            assert_eq!(ask_pairing("iPad", "012 345", &AtomicBool::new(false)), yes, "{what}");
            t.join().unwrap();
        }
        assert!(!Note::show(&note(questions::pairing("iPad", "1", true, false))).unwrap().wait(Duration::from_millis(100)), "nobody answers");
        assert_eq!(*closed.lock().unwrap(), [1, 2, 3, 4], "each goes away after its answer");

        let (a, b) = (show_pairing_code("a", "111 111"), show_pairing_code("b", "222 222"));
        assert_eq!(shown.lock().unwrap()[4..], [("Pairing code: 111 111".to_string(), vec![]), ("Pairing code: 222 222".to_string(), vec![])]);
        hide_pairing_code(b);
        assert_eq!(closed.lock().unwrap()[4..], [6]);
        hide_pairing_code(a);
        hide_pairing_code(a);
        assert_eq!(closed.lock().unwrap()[4..], [6, 5]);
        for (n, what, yes) in [(7, "cancel", false), (8, "closed", false), (9, "yes", true)] {
            let t = press(n, what);
            assert_eq!(ask(&forget), yes, "{what}");
            t.join().unwrap();
        }
        assert_eq!(shown.lock().unwrap()[8].0, "Forget “iPad”?");
        assert!(!ask_pairing("iPad", "012 345", &AtomicBool::new(true)), "the iPad gave up");
        assert_eq!(closed.lock().unwrap().last(), Some(&10));
        std::thread::sleep(Duration::from_millis(300));
        let left = std::fs::read_dir("/proc/self/task").unwrap().flatten().filter(|t| std::fs::read_to_string(t.path().join("comm")).is_ok_and(|n| n.trim() == "ipd-pairing")).count();
        assert_eq!(left, 0, "no thread keeps listening");
    }
}
