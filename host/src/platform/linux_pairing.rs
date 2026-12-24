//! Pairing on the desktop: the code and the question as a notification (org.freedesktop.Notifications), which GNOME,
//! KDE, Xfce and others show with nothing of ours installed. It stays until it is answered or no longer needed.
//! Without a notification service that has buttons the code goes to the log and the question to the terminal (secure.rs).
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

/// The name comes from the network, before the iPad is trusted: no lines of its own, not endless.
fn one_line(name: &str) -> String {
    name.chars().map(|c| if c.is_control() { ' ' } else { c }).take(40).collect()
}

/// The same for the body, which may have markup: none from the name.
fn plain(name: &str) -> String {
    one_line(name).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// ask: a new iPad, which this computer's user has to let in; otherwise only the code. The code is in the title,
/// which is never cut or folded away.
fn text(peer: &str, code: &str, ask: bool, ru: bool) -> Text {
    let t = |en: &str, r: &str| if ru { r.to_string() } else { en.to_string() };
    let peer = plain(peer);
    let body = match (ask, ru) {
        (true, false) => format!("Type it in on “{peer}”, then press Pair. If the iPad did not ask for the code, press Cancel and forget this computer on it."),
        (true, true) => format!("Введите его на «{peer}», затем нажмите «Сопрячь». Если iPad не спросил код, нажмите «Отмена» и забудьте на нём этот компьютер."),
        (false, false) => format!("Type it in on “{peer}”: it does not know this computer yet."),
        (false, true) => format!("Введите его на «{peer}»: он ещё не знает этот компьютер."),
    };
    let buttons = if ask { vec![YES.into(), t("Pair", "Сопрячь"), "cancel".into(), t("Cancel", "Отмена")] } else { vec![] };
    Text { title: t("Pairing code: ", "Код сопряжения: ") + code, body, buttons }
}

fn forget_text(name: &str, ru: bool) -> Text {
    let (name, t) = (one_line(name), |en: &str, r: &str| if ru { r.to_string() } else { en.to_string() });
    Text {
        title: if ru { format!("Забыть «{name}»?") } else { format!("Forget “{name}”?") },
        body: t(
            "Connecting over Wi-Fi will need pairing again: forget this computer on the iPad too, so that it asks for the code. The cable needs no pairing.",
            "Для подключения по Wi-Fi потребуется повторное сопряжение: забудьте этот компьютер и на iPad, чтобы он спросил код. По кабелю сопряжение не нужно.",
        ),
        buttons: vec![YES.into(), t("Forget", "Забыть"), "cancel".into(), t("Cancel", "Отмена")],
    }
}

/// What a signal of the service says about notification `id`: Some(true) — the button that agrees (YES) pressed, Some(false) — any other
/// button, or it was closed; None — not about it.
fn answer(id: u32, signal: &Signal) -> Option<bool> {
    match signal {
        Signal::Pressed(i, key) if *i == id => Some(key == YES),
        Signal::Closed(i) if *i == id => Some(false),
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
        let until = Instant::now() + within;
        while Instant::now() < until && !over.load(Ordering::SeqCst) {
            let left = until.saturating_duration_since(Instant::now());
            match self.signals.recv_timeout(left.min(Duration::from_millis(200))) {
                Ok(s) => {
                    if let Some(yes) = answer(self.id, &s) {
                        return yes;
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return false,
            }
        }
        false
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
    Note::show(&text(peer, code, ask, super::linux_menu::russian()))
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

/// Asks whether to forget a paired iPad; blocks until answered. A desktop that cannot ask: yes, as the menu said.
pub fn ask_forget(name: &str) -> bool {
    if !available() {
        return true;
    }
    match Note::show(&forget_text(name, super::linux_menu::russian())) {
        Ok(n) => n.wait(ANSWER_WITHIN),
        Err(e) => {
            eprintln!("cannot ask whether to forget the device: {e:#}");
            false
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
    fn a_question_has_the_code_in_its_title_and_two_buttons() {
        let q = text("iPad", "012 345", true, false);
        assert_eq!(q.title, "Pairing code: 012 345");
        assert_eq!(q.buttons, ["yes", "Pair", "cancel", "Cancel"]);
        assert!(q.body.contains("“iPad”"));
        let ru = text("iPad", "012 345", true, true);
        assert_eq!((ru.title.as_str(), ru.buttons[1].as_str()), ("Код сопряжения: 012 345", "Сопрячь"));
    }

    #[test]
    fn forgetting_asks_first_and_names_the_ipad() {
        let q = forget_text("Tom & Co\n", false);
        assert_eq!(q.title, "Forget “Tom & Co ”?"); // a title has no markup: nothing to escape
        assert_eq!(q.buttons, ["yes", "Forget", "cancel", "Cancel"]);
        let ru = forget_text("iPad", true);
        assert_eq!((ru.title.as_str(), ru.buttons[1].as_str()), ("Забыть «iPad»?", "Забыть"));
    }

    #[test]
    fn a_code_alone_asks_nothing() {
        assert!(text("iPad", "012 345", false, false).buttons.is_empty());
        assert!(text("iPad", "012 345", false, true).title.contains("012 345"));
    }

    #[test]
    fn a_name_from_the_network_brings_no_markup_and_no_lines() {
        assert_eq!(plain("<b>Tom & Co</b>\nPair"), "&lt;b&gt;Tom &amp; Co&lt;/b&gt; Pair");
        assert_eq!(plain(&"й".repeat(500)).chars().count(), 40);
    }

    #[test]
    fn only_the_first_button_of_this_question_is_a_yes() {
        let pressed = |id, k: &str| Signal::Pressed(id, k.into());
        assert_eq!(answer(7, &pressed(7, "yes")), Some(true));
        assert_eq!(answer(7, &pressed(7, "cancel")), Some(false));
        assert_eq!(answer(7, &pressed(7, "default")), Some(false));
        assert_eq!(answer(7, &Signal::Closed(7)), Some(false));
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
        assert!(ask_forget("iPad"), "nobody to ask: the menu's word counts");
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
        assert!(!Note::show(&text("iPad", "1", true, false)).unwrap().wait(Duration::from_millis(100)), "nobody answers");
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
            assert_eq!(ask_forget("iPad"), yes, "{what}");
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
