//! The host's menu on the systems where it is drawn from a description: what it says, in both languages, and what its
//! items do. Linux (linux_menu.rs) and Windows (windows_tray.rs) show it; macOS has the same items in macos_app.m.
use super::questions::{self, Question};
use super::{Found, Status};
use crate::devices::{Shown, DEVICES};
use crate::hub::Link;
use crate::protocol::AudioMode;
use crate::session::{AUDIO_SWITCH, DISPLAY_SWITCH, INPUT_LOCK};
use crate::updates::{self, UPDATES};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// connect to the device of this name
    Knock(String),
    /// dial the device of this id again, which is left alone on the cable
    Wake(String),
    /// end the session with this device (its id and name), or with all of them; asks first
    Disconnect(Option<(String, String)>),
    Sound(AudioMode),
    SecondDisplay,
    InstallDisplay,
    Mirror,
    MirrorScreen(String),
    BlockInput,
    /// forget the paired iPad of this id, called so; asks first
    Forget(String, String),
    OpenLog,
    Login,
    /// ask for a newer release and tell the answer
    Update,
    Quit,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    None,
    /// one of a group
    Radio(bool),
    Check(bool),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// the same item in every layout (the id on D-Bus follows from it)
    pub key: String,
    /// empty: a separator
    pub label: String,
    pub enabled: bool,
    pub mark: Mark,
    pub act: Option<Act>,
    pub children: Vec<Item>,
}

impl Item {
    pub fn new(key: &str, label: impl Into<String>) -> Item {
        Item { key: key.into(), label: label.into(), enabled: true, mark: Mark::None, act: None, children: Vec::new() }
    }
    pub fn act(mut self, a: Act) -> Item {
        self.act = Some(a);
        self
    }
    pub fn mark(mut self, m: Mark) -> Item {
        self.mark = m;
        self
    }
    pub fn enabled(mut self, on: bool) -> Item {
        self.enabled = on;
        self
    }
}

/// An iPad on the network, from its announcement.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ipad {
    pub name: String,
    /// an older app does not tell: None
    pub known: Option<IpadState>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct IpadState {
    pub id: String,
    pub here: bool,
    /// the name of the computer it is connected to, this one or another
    pub at: Option<String>,
    pub paired: bool,
}

/// A screen that can be mirrored; shown: the one mirroring shows or would show.
#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub key: String,
    pub name: String,
    pub shown: bool,
}

/// Everything the menu depends on.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub status: State,
    /// the devices shown on now
    pub shown: Vec<Shown>,
    /// those left alone on the cable: id and name
    pub resting: Vec<(String, String)>,
    /// those on the network
    pub ipads: Vec<Ipad>,
    pub audio: AudioMode,
    pub mirror: bool,
    /// a second display can be made; else a driver for it has to be installed first (Windows)
    pub second: bool,
    pub screens: Vec<Screen>,
    /// InputLock::flags
    pub lock: u8,
    /// the paired ones: id and name
    pub devices: Vec<(String, String)>,
    /// the log goes to a file
    pub log: bool,
    /// started at login
    pub login: bool,
    pub update: Update,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Update {
    None,
    Asking,
    /// a newer release: its version
    Out(String),
}

/// What is the same in every host; the rest is a computer with one screen, a second display and no log file.
pub fn view(found: &[Found]) -> View {
    View {
        status: lock(&STATUS).clone(),
        shown: DEVICES.shown(),
        resting: DEVICES.resting().into_iter().map(|r| (r.id, r.name)).collect(),
        ipads: ipads(found, &crate::knock::my_id(), crate::knock::is_paired),
        audio: AUDIO_SWITCH.get(),
        mirror: DISPLAY_SWITCH.get(),
        second: true,
        screens: Vec::new(),
        lock: INPUT_LOCK.flags(),
        devices: crate::knock::devices(),
        log: false,
        login: false,
        update: match UPDATES.newer() {
            _ if ASKING.load(Ordering::SeqCst) => Update::Asking,
            Some(v) => Update::Out(v.to_string()),
            None => Update::None,
        },
    }
}

/// What the first line says in place of the number of devices, until the next session starts or ends.
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Quiet,
    Error(String),
    Knocking(String),
    Declined(String),
    Unreachable(String),
}

pub fn status_text(s: &State, shown: usize, ru: bool) -> String {
    let t = |en: String, r: String| if ru { r } else { en };
    match s {
        State::Quiet => t(format!("Devices connected: {shown}"), format!("Подключено устройств: {shown}")),
        State::Error(e) => t(format!("Error: {e}"), format!("Ошибка: {e}")),
        State::Knocking(d) => t(format!("Knocking on “{d}”…"), format!("Стучусь в «{d}»…")),
        State::Declined(d) => t(format!("“{d}” stayed with another computer"), format!("«{d}»: осталось на другом компьютере")),
        State::Unreachable(d) => t(format!("“{d}” did not answer"), format!("«{d}» не отвечает")),
    }
}

/// The devices shown on now come first, checked: a click disconnects one. Then the others: those left alone on the cable
/// and those found on the network. A session at a time so far (hub.rs): the others are grey meanwhile.
/// The lines are short: GNOME makes the whole menu as wide as its longest one when the list opens.
fn show_on(v: &View, ru: bool) -> Vec<Item> {
    let t = |en: &str, r: &str| if ru { r.to_string() } else { en.to_string() };
    let free = v.shown.is_empty();
    let mut listed: Vec<&str> = Vec::new();
    let mut items = Vec::new();
    for s in &v.shown {
        let link = if s.link == Link::Net { "Wi-Fi".into() } else { t("cable", "кабель") };
        let act = Act::Disconnect(Some((s.id.clone(), s.name.clone())));
        items.push(Item::new(&format!("shown {}", s.id), format!("{} · {link}", s.name)).act(act).mark(Mark::Check(true)));
        listed.push(&s.id);
    }
    for (id, name) in &v.resting {
        if !listed.contains(&id.as_str()) {
            items.push(Item::new(&format!("cable {id}"), format!("{name} · {}", t("on the cable", "на кабеле"))).act(Act::Wake(id.clone())).enabled(free));
            listed.push(id);
        }
    }
    for p in &v.ipads {
        let mut label = p.name.clone();
        if let Some(k) = &p.known {
            if listed.contains(&k.id.as_str()) {
                continue;
            }
            label += " · ";
            label += &k.at.clone().unwrap_or_else(|| t("free", "свободно"));
            if !k.paired {
                label += &t(" · new", " · новое");
            }
        }
        let here = p.known.as_ref().is_some_and(|k| k.here); // about to start, or just over
        items.push(Item::new(&format!("ipad {}", p.name), label).act(Act::Knock(p.name.clone())).enabled(free && !here));
    }
    if items.is_empty() {
        items.push(Item::new("no ipads", t("No devices on the network", "Нет устройств в сети")).enabled(false));
    }
    items.push(Item::new("line all", ""));
    items.push(Item::new("disconnect all", t("Disconnect All…", "Отключить все…")).act(Act::Disconnect(None)).enabled(!free));
    items
}

/// The sound plays on this computer or on devices, never on both: a device picked silences the computer, taken off it
/// gives the sound back.
fn sound(v: &View, ru: bool) -> Vec<Item> {
    let t = |en: &str, r: &str| if ru { r.to_string() } else { en.to_string() };
    let away = v.audio == AudioMode::Ipad;
    let device = |key: &str, name: String| {
        let other = if away { AudioMode::Computer } else { AudioMode::Ipad };
        Item::new(&format!("sound {key}"), name).act(Act::Sound(other)).mark(Mark::Check(away))
    };
    let mut items = vec![
        Item::new("sound here", t("This Computer", "Этот компьютер")).act(Act::Sound(AudioMode::Computer)).mark(Mark::Check(!away)),
        Item::new("line sound", ""),
    ];
    items.extend(v.shown.iter().map(|s| device(&s.id, s.name.clone())));
    if v.shown.is_empty() {
        items.push(device("device", t("Device", "Устройство")));
    }
    items
}

/// What the devices show: a display of their own, or a screen of this computer; with several there is an item for each.
fn mode(v: &View, ru: bool) -> Vec<Item> {
    let t = |en: &str, r: &str| if ru { r.to_string() } else { en.to_string() };
    let mut items = vec![if v.second {
        Item::new("second", t("Second Display", "Второй монитор")).act(Act::SecondDisplay).mark(Mark::Radio(!v.mirror))
    } else {
        Item::new("second", t("Install the Second Display…", "Установить второй монитор…")).act(Act::InstallDisplay)
    }];
    let mirror = v.mirror || !v.second;
    if v.screens.len() < 2 {
        items.push(Item::new("mirror", t("Mirror This Computer's Screen", "Повтор экрана компьютера")).act(Act::Mirror).mark(Mark::Radio(mirror)));
        return items;
    }
    items.push(Item::new("line mirror", ""));
    items.push(Item::new("mirror", t("Mirror a Screen", "Повтор экрана")).enabled(false));
    let one = |s: &Screen| Item::new(&format!("screen {}", s.key), s.name.clone()).act(Act::MirrorScreen(s.key.clone())).mark(Mark::Radio(mirror && s.shown));
    items.extend(v.screens.iter().map(one));
    items
}

pub fn build(v: &View, ru: bool) -> Vec<Item> {
    let t = |en: &str, r: &str| if ru { r.to_string() } else { en.to_string() };
    let line = |n: u32| Item::new(&format!("line {n}"), "");
    let list = |key: &str, label: String, children: Vec<Item>| Item { children, ..Item::new(key, label) };
    let mut block = t("Block Input from Devices", "Блокировать ввод с устройств");
    if v.lock == 1 {
        block += &t(" (locked on the device)", " (заблокирован на устройстве)");
    }
    let mut items = vec![
        Item::new("status", status_text(&v.status, v.shown.len(), ru)).enabled(false),
        line(1),
        list("show on", t("Show On…", "Трансляция на…"), show_on(v, ru)),
        list("sound", t("Sound…", "Звук…"), sound(v, ru)),
        list("mode", t("Display Mode…", "Режим трансляции…"), mode(v, ru)),
        Item::new("block", block).act(Act::BlockInput).mark(Mark::Check(v.lock != 0)),
        line(2),
    ];
    if !v.devices.is_empty() {
        let mut trusted = Item::new("trusted", t("Trusted Devices", "Доверенные устройства"));
        let one = |(id, name): &(String, String)| {
            let twins = v.devices.iter().filter(|d| d.1 == *name).count() > 1; // two of one name: the id tells
            let name = if twins { format!("{name} ({})", id.get(..4).unwrap_or(id)) } else { name.clone() };
            Item::new(&format!("forget {id}"), t(&format!("Forget “{name}”…"), &format!("Забыть «{name}»…"))).act(Act::Forget(id.clone(), name))
        };
        trusted.children = v.devices.iter().map(one).collect();
        items.push(trusted);
    }
    if v.log {
        items.push(Item::new("log", t("Open Log", "Открыть журнал")).act(Act::OpenLog));
    }
    items.push(Item::new("login", t("Open at Login", "Открывать при входе")).act(Act::Login).mark(Mark::Check(v.login)));
    let update = match &v.update {
        Update::None => t("Check for Updates…", "Проверить обновления…"),
        Update::Asking => t("Checking for Updates…", "Проверяю обновления…"),
        Update::Out(v) => t(&format!("Version {v} Is Out…"), &format!("Вышла версия {v}…")),
    };
    items.push(Item::new("update", update).act(Act::Update).enabled(v.update != Update::Asking));
    items.push(line(3));
    items.push(Item::new("quit", t("Quit ShowMyScreen", "Завершить ShowMyScreen")).act(Act::Quit));
    items
}

/// iPads from their announcements, by name. `paired`: whether the device of this id is.
pub fn ipads(found: &[Found], my_id: &str, paired: impl Fn(&str) -> bool) -> Vec<Ipad> {
    let mut v: Vec<Ipad> = found
        .iter()
        .map(|f| {
            let get = |k: &str| f.txt.get(k).filter(|s| !s.is_empty());
            let known = get("id").map(|id| IpadState {
                id: id.clone(),
                here: get("at").is_some_and(|at| at == my_id),
                at: get("at").map(|_| get("atn").cloned().unwrap_or_else(|| "?".into())),
                paired: paired(id),
            });
            Ipad { name: f.name.clone(), known }
        })
        .collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

pub static STATUS: Mutex<State> = Mutex::new(State::Quiet);

pub fn set_status(s: Status) {
    *lock(&STATUS) = match s {
        Status::Waiting | Status::Connected(..) => State::Quiet,
        Status::Error(m) => State::Error(m.into()),
        Status::Knocking(d) => State::Knocking(d.into()),
        Status::Declined(d) => State::Declined(d.into()),
        Status::Unreachable(d) => State::Unreachable(d.into()),
    };
}

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What a host asks and shows with, each in its own way. All of them block until the user has answered.
pub struct Desk {
    pub ru: bool,
    pub ask: fn(&Question) -> bool,
    /// tells about updates, with the choice of asking once a day: whether to open the release's page, and the choice
    pub tell: fn(&Question, bool) -> (bool, bool),
    /// opens a page in the browser
    pub open: fn(&str),
}

/// Does what an item says, as far as it is the same everywhere; the rest comes back.
pub fn perform(act: Act, found: &[Found], desk: &Desk) -> Option<Act> {
    match act {
        Act::Knock(name) => {
            if let Some(f) = found.iter().find(|f| f.name == name) {
                crate::knock::request(crate::knock::Knock { addr: f.addr.clone(), port: f.port, name });
            }
        }
        Act::Wake(id) => {
            DEVICES.wake(Some(&id));
        }
        Act::Disconnect(who) => {
            let q = questions::disconnecting(who.as_ref().map(|(_, name)| name.as_str()), desk.ru);
            let id = who.map(|(id, _)| id);
            once(format!("end {id:?}"), desk.ask, q, move || DEVICES.end(id.as_deref()));
        }
        Act::Forget(id, name) => once(format!("forget {id}"), desk.ask, questions::forgetting(&name, desk.ru), move || crate::knock::forget_device(&id)),
        Act::Update => update(desk),
        Act::Sound(m) => AUDIO_SWITCH.set(m),
        Act::SecondDisplay => DISPLAY_SWITCH.set(false),
        Act::Mirror => DISPLAY_SWITCH.set(true),
        Act::MirrorScreen(key) => DISPLAY_SWITCH.set_screen(&key),
        Act::BlockInput => INPUT_LOCK.set_host(!INPUT_LOCK.locked()),
        other => return Some(other),
    }
    None
}

/// Does `what` once the user says yes; the same question is not asked twice at a time.
fn once(about: String, ask: fn(&Question) -> bool, q: Question, what: impl FnOnce() + Send + 'static) {
    static OPEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
    {
        let mut open = lock(&OPEN);
        if open.contains(&about) {
            return;
        }
        open.push(about.clone());
    }
    std::thread::spawn(move || {
        if ask(&q) {
            what();
        }
        lock(&OPEN).retain(|a| *a != about);
    });
}

/// The menu asks GitHub now.
static ASKING: AtomicBool = AtomicBool::new(false);

/// Tells of the release that is out, or asks for one first; the user may open its page.
fn update(desk: &Desk) {
    static OPEN: AtomicBool = AtomicBool::new(false);
    if OPEN.swap(true, Ordering::SeqCst) {
        return;
    }
    let Desk { ru, tell, open, .. } = *desk;
    std::thread::spawn(move || {
        let mut answered = true;
        if UPDATES.newer().is_none() {
            ASKING.store(true, Ordering::SeqCst);
            answered = updates::check();
            ASKING.store(false, Ordering::SeqCst);
        }
        let new = UPDATES.newer();
        let (page, daily) = tell(&questions::update(new.map(|v| v.to_string()).as_deref(), answered, ru), UPDATES.on());
        if daily != UPDATES.on() {
            UPDATES.set(daily);
        }
        if let (true, Some(v)) = (page, new) {
            open(&v.page());
        }
        OPEN.store(false, Ordering::SeqCst);
    });
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn view() -> View {
        View {
            status: State::Quiet,
            shown: vec![],
            resting: vec![],
            ipads: vec![],
            audio: AudioMode::Ipad,
            mirror: false,
            second: true,
            screens: vec![],
            lock: 0,
            devices: vec![],
            log: false,
            login: false,
            update: Update::None,
        }
    }
    pub fn shown(id: &str, name: &str, link: Link) -> Shown {
        Shown { id: id.into(), name: name.into(), link }
    }
    fn screen(key: &str, shown: bool) -> Screen {
        Screen { key: key.into(), name: format!("{key} name"), shown }
    }
    fn item<'a>(items: &'a [Item], key: &str) -> &'a Item {
        items.iter().find(|i| i.key == key).or_else(|| items.iter().flat_map(|i| &i.children).find(|i| i.key == key)).unwrap()
    }
    /// The labels of a list, with a mark before those checked; in brackets: grey.
    fn list(items: &[Item], key: &str) -> Vec<String> {
        let one = |i: &Item| {
            let on = matches!(i.mark, Mark::Check(true) | Mark::Radio(true));
            let s = format!("{}{}", if on { "✓ " } else { "" }, if i.label.is_empty() { "—" } else { &i.label });
            if i.enabled { s } else { format!("({s})") }
        };
        item(items, key).children.iter().map(one).collect()
    }

    #[test]
    fn the_first_line_counts_the_devices_or_tells_what_happened() {
        let v = View { shown: vec![shown("1", "iPad", Link::Usb)], ..view() };
        let items = build(&v, true);
        assert_eq!((items[0].label.as_str(), items[0].enabled), ("Подключено устройств: 1", false));
        assert_eq!(build(&view(), false)[0].label, "Devices connected: 0");
        let v = View { status: State::Unreachable("iPad".into()), ..view() };
        assert_eq!((build(&v, false)[0].label.as_str(), build(&v, true)[0].label.as_str()), ("“iPad” did not answer", "«iPad» не отвечает"));
    }

    #[test]
    fn the_menu_is_the_macs() {
        let labels = |ru| build(&view(), ru).iter().map(|i| i.label.clone()).collect::<Vec<_>>();
        assert_eq!(
            labels(false),
            ["Devices connected: 0", "", "Show On…", "Sound…", "Display Mode…", "Block Input from Devices", "", "Open at Login", "Check for Updates…", "", "Quit ShowMyScreen"]
        );
        assert_eq!(
            labels(true),
            ["Подключено устройств: 0", "", "Трансляция на…", "Звук…", "Режим трансляции…", "Блокировать ввод с устройств", "", "Открывать при входе", "Проверить обновления…", "", "Завершить ShowMyScreen"]
        );
    }

    #[test]
    fn every_item_has_a_key_of_its_own() {
        let state = |id: &str| Some(IpadState { id: id.into(), ..Default::default() });
        let v = View {
            shown: vec![shown("1", "a", Link::Net), shown("2", "b", Link::Usb)],
            resting: vec![("3".into(), "c".into())],
            ipads: vec![Ipad { name: "a".into(), known: state("1") }, Ipad { name: "d".into(), known: state("4") }],
            screens: vec![screen("x", true), screen("y", false)],
            devices: vec![("1".into(), "a".into()), ("4".into(), "d".into())],
            log: true,
            ..view()
        };
        let items = build(&v, false);
        let mut keys: Vec<_> = items.iter().chain(items.iter().flat_map(|i| &i.children)).map(|i| &i.key).collect();
        let n = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), n);
    }

    #[test]
    fn a_device_shown_on_is_disconnected_and_the_others_wait() {
        let known = |id: &str| Some(IpadState { id: id.into(), here: false, at: None, paired: true });
        let v = View {
            resting: vec![("2".into(), "mini".into())],
            ipads: vec![Ipad { name: "Air".into(), known: known("3") }, Ipad { name: "iPad".into(), known: known("1") }],
            ..view()
        };
        let items = build(&v, false);
        assert_eq!(list(&items, "show on"), ["mini · on the cable", "Air · free", "iPad · free", "—", "(Disconnect All…)"]);
        assert_eq!(item(&items, "cable 2").act, Some(Act::Wake("2".into())));

        let v = View { shown: vec![shown("1", "iPad", Link::Net)], ..v };
        let items = build(&v, true);
        assert_eq!(list(&items, "show on"), ["✓ iPad · Wi-Fi", "(mini · на кабеле)", "(Air · свободно)", "—", "Отключить все…"]);
        assert_eq!(item(&items, "shown 1").act, Some(Act::Disconnect(Some(("1".into(), "iPad".into())))));
        assert_eq!(item(&items, "disconnect all").act, Some(Act::Disconnect(None)));
        // it left the network, and one on the cable that rests and is shown on over Wi-Fi is there once
        let v = View { shown: vec![shown("2", "mini", Link::Usb)], ipads: vec![], ..v };
        assert_eq!(list(&build(&v, false), "show on"), ["✓ mini · cable", "—", "Disconnect All…"]);
    }

    #[test]
    fn the_sound_is_here_or_there() {
        let away = build(&view(), false);
        assert_eq!(list(&away, "sound"), ["This Computer", "—", "✓ Device"]);
        assert_eq!(item(&away, "sound device").act, Some(Act::Sound(AudioMode::Computer)), "taken off it, the sound comes back");
        let here = build(&View { audio: AudioMode::Computer, shown: vec![shown("1", "iPad", Link::Net)], ..view() }, true);
        assert_eq!(list(&here, "sound"), ["✓ Этот компьютер", "—", "iPad"]);
        assert_eq!(item(&here, "sound 1").act, Some(Act::Sound(AudioMode::Ipad)));
        assert_eq!(item(&here, "sound here").act, Some(Act::Sound(AudioMode::Computer)), "no switch: picked twice it stays");
    }

    #[test]
    fn one_screen_is_an_item_and_several_a_list() {
        let one = build(&View { screens: vec![screen("a", true)], mirror: true, ..view() }, false);
        assert_eq!(list(&one, "mode"), ["Second Display", "✓ Mirror This Computer's Screen"]);
        assert_eq!(item(&one, "mirror").act, Some(Act::Mirror));

        let screens = vec![screen("a", false), screen("b", true)];
        let two = build(&View { screens: screens.clone(), mirror: true, ..view() }, false);
        assert_eq!(list(&two, "mode"), ["Second Display", "—", "(Mirror a Screen)", "a name", "✓ b name"]);
        assert_eq!(item(&two, "screen b").act, Some(Act::MirrorScreen("b".into())));
        // as a second display none of them is marked
        assert_eq!(list(&build(&View { screens, ..view() }, true), "mode"), ["✓ Второй монитор", "—", "(Повтор экрана)", "a name", "b name"]);
    }

    #[test]
    fn the_update_item_says_what_it_knows() {
        let is = |update| item(&build(&View { update, ..view() }, true), "update").clone();
        assert_eq!((is(Update::Asking).label.as_str(), is(Update::Asking).enabled), ("Проверяю обновления…", false));
        let out = is(Update::Out("0.4.0".into()));
        assert_eq!((out.label.as_str(), out.enabled, out.act), ("Вышла версия 0.4.0…", true, Some(Act::Update)));
    }

    #[test]
    fn a_question_is_asked_once_at_a_time() {
        use std::sync::mpsc;
        static ASKED: Mutex<u32> = Mutex::new(0);
        static ANSWER: Mutex<Option<bool>> = Mutex::new(None);
        fn ask(_: &Question) -> bool {
            *lock(&ASKED) += 1;
            loop {
                if let Some(a) = lock(&ANSWER).take() {
                    return a;
                }
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
        let (done, told) = mpsc::channel();
        let go = |n: u32| {
            let done = done.clone();
            once("end 1".into(), ask, questions::disconnecting(None, false), move || done.send(n).unwrap());
        };
        let within = std::time::Duration::from_secs(5);
        go(1);
        go(2);
        *lock(&ANSWER) = Some(true);
        assert_eq!(told.recv_timeout(within), Ok(1));
        std::thread::sleep(std::time::Duration::from_millis(50));
        go(3); // a no
        *lock(&ANSWER) = Some(false);
        while lock(&ANSWER).is_some() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        go(4);
        *lock(&ANSWER) = Some(true);
        assert_eq!((told.recv_timeout(within), *lock(&ASKED)), (Ok(4), 3));
    }

    #[test]
    fn a_lock_set_on_the_ipad_shows_as_such() {
        let label = |lock| item(&build(&View { lock, ..view() }, false), "block").clone();
        assert_eq!((label(0).mark, label(2).mark, label(1).mark), (Mark::Check(false), Mark::Check(true), Mark::Check(true)));
        assert!(label(1).label.contains("on the device") && !label(3).label.contains("on the device"));
    }

    #[test]
    fn paired_ipads_can_be_forgotten() {
        assert!(!build(&view(), false).iter().any(|i| i.key == "trusted")); // none: nothing to forget
        let d = |id: &str, name: &str| (id.repeat(8), name.to_string());
        let items = build(&View { devices: vec![d("0a", "iPad"), d("0b", "mini"), d("0c", "iPad")], ..view() }, true);
        let f = item(&items, "trusted");
        assert_eq!((f.label.as_str(), f.act.clone()), ("Доверенные устройства", None));
        let labels: Vec<_> = f.children.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["Забыть «iPad (0a0a)»…", "Забыть «mini»…", "Забыть «iPad (0c0c)»…"]);
        assert_eq!(f.children[1].act, Some(Act::Forget("0b".repeat(8), "mini".into())));
    }

    #[test]
    fn the_log_opens_only_when_it_is_a_file() {
        let off = build(&view(), false);
        assert!(!off.iter().any(|i| i.key == "log"));
        assert_eq!(item(&off, "login").mark, Mark::Check(false));
        let on = build(&View { log: true, login: true, ..view() }, true);
        assert_eq!((item(&on, "log").act.clone(), item(&on, "log").label.as_str()), (Some(Act::OpenLog), "Открыть журнал"));
        assert_eq!((item(&on, "login").act.clone(), &item(&on, "login").mark), (Some(Act::Login), &Mark::Check(true)));
    }

    #[test]
    fn ipads_tell_where_they_are() {
        let f = |name: &str, txt: &[(&str, &str)]| Found {
            name: name.into(),
            addr: String::new(),
            port: 1,
            txt: txt.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        };
        let all = [
            f("d old app", &[]),
            f("c elsewhere", &[("id", "3"), ("at", "zz"), ("atn", "Mac")]),
            f("b free", &[("id", "2"), ("at", "")]),
            f("a here", &[("id", "1"), ("at", "me"), ("atn", "legion")]),
        ];
        let v = View { ipads: ipads(&all, "me", |id| id != "2"), ..view() };
        assert_eq!(
            list(&build(&v, false), "show on"),
            ["(a here · legion)", "b free · free · new", "c elsewhere · Mac", "d old app", "—", "(Disconnect All…)"]
        );
        assert_eq!(list(&build(&view(), false), "show on")[0], "(No devices on the network)");
    }

    #[test]
    fn without_a_driver_the_second_display_is_offered_for_installing() {
        let items = build(&View { second: false, ..view() }, true);
        assert_eq!(item(&items, "second").act, Some(Act::InstallDisplay));
        assert_eq!((&item(&items, "second").mark, &item(&items, "mirror").mark), (&Mark::None, &Mark::Radio(true)), "it mirrors, whatever is chosen");
    }
}
