//! The host's menu in the desktop's top bar: a StatusNotifierItem with a com.canonical.dbusmenu menu, which
//! Ubuntu, KDE, Xfce and others show without anything of ours installed (plain GNOME needs the AppIndicator
//! extension; without a tray the host just runs without the menu). The same items as in the macOS menu.
use super::{linux_app, Found, Status};
use crate::protocol::AudioMode;
use crate::session::{AUDIO_SWITCH, DISPLAY_SWITCH, INPUT_LOCK};
use anyhow::Result;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use zbus::blocking::Connection;
use zbus::zvariant::{ObjectPath, Value};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";

// ---------- what the menu says ----------

#[derive(Clone, Debug, PartialEq)]
enum Act {
    /// connect to the iPad of this name
    Knock(String),
    Sound(AudioMode),
    SecondDisplay,
    Mirror,
    MirrorScreen(String),
    BlockInput,
    /// forget the paired iPad of this id, called so; asks first
    Forget(String, String),
    OpenLog,
    Login,
    Quit,
}

#[derive(Clone, Debug, PartialEq)]
enum Mark {
    None,
    /// one of a group
    Radio(bool),
    Check(bool),
}

#[derive(Clone, Debug, PartialEq)]
struct Item {
    /// the same item in every layout (the id on D-Bus follows from it)
    key: String,
    /// empty: a separator
    label: String,
    enabled: bool,
    mark: Mark,
    act: Option<Act>,
    children: Vec<Item>,
}

impl Item {
    fn new(key: &str, label: impl Into<String>) -> Item {
        Item { key: key.into(), label: label.into(), enabled: true, mark: Mark::None, act: None, children: Vec::new() }
    }
    fn act(mut self, a: Act) -> Item {
        self.act = Some(a);
        self
    }
    fn mark(mut self, m: Mark) -> Item {
        self.mark = m;
        self
    }
    fn enabled(mut self, on: bool) -> Item {
        self.enabled = on;
        self
    }
}

/// An iPad on the network, from its announcement.
#[derive(Clone, Debug, Default, PartialEq)]
struct Ipad {
    name: String,
    /// an older app does not tell: None
    known: Option<IpadState>,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct IpadState {
    here: bool,
    /// the name of the computer it is connected to, this one or another
    at: Option<String>,
    paired: bool,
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
struct View {
    status: State,
    ipads: Vec<Ipad>,
    audio: AudioMode,
    mirror: bool,
    screens: Vec<Screen>,
    /// InputLock::flags
    lock: u8,
    /// the paired ones: id and name
    devices: Vec<(String, String)>,
    /// the log goes to a file
    log: bool,
    /// started at login
    login: bool,
}

/// Status, kept.
#[derive(Clone, Debug, PartialEq)]
enum State {
    Waiting,
    Connected(String, String),
    Error(String),
    Knocking(String),
    Declined(String),
    Unreachable(String),
}

fn status_text(s: &State, ru: bool) -> String {
    let t = |en: String, r: String| if ru { r } else { en };
    match s {
        State::Waiting => t("Waiting for iPad".into(), "Ожидание iPad".into()),
        State::Connected(d, l) => t(format!("Connected: {d} · {l}"), format!("Подключён: {d} · {l}")),
        State::Error(e) => t(format!("Error: {e}"), format!("Ошибка: {e}")),
        State::Knocking(d) => t(format!("Knocking on {d}…"), format!("Стучусь в {d}…")),
        State::Declined(d) => t(format!("{d} stayed with another computer"), format!("{d} остался на другом компьютере")),
        State::Unreachable(d) => t(format!("{d} did not answer"), format!("{d} не отвечает")),
    }
}

fn ipad_item(p: &Ipad, ru: bool) -> Item {
    let t = |en: &str, r: &str| if ru { r.to_string() } else { en.to_string() };
    // short: GNOME makes the whole menu as wide as its longest line when the list opens
    let mut label = p.name.clone();
    if let Some(k) = &p.known {
        label += " · ";
        label += &k.at.clone().unwrap_or_else(|| t("free", "свободен"));
        if !k.paired {
            label += &t(" · new", " · новый");
        }
    }
    let here = p.known.as_ref().is_some_and(|k| k.here);
    Item::new(&format!("ipad {}", p.name), label).act(Act::Knock(p.name.clone())).enabled(!here).mark(if here { Mark::Check(true) } else { Mark::None })
}

fn build(v: &View, ru: bool) -> Vec<Item> {
    let t = |en: &str, r: &str| if ru { r.to_string() } else { en.to_string() };
    let line = |n: u32| Item::new(&format!("line {n}"), "");
    let mut show_on = Item::new("show on", t("Show on iPad", "Показать на iPad"));
    show_on.children = v.ipads.iter().map(|p| ipad_item(p, ru)).collect();
    if show_on.children.is_empty() {
        show_on.children.push(Item::new("no ipads", t("No iPads on the network", "Нет iPad в сети")).enabled(false));
    }
    // with one screen the item switches; with several it opens their list
    let several = v.screens.len() > 1;
    let mut mirror = Item::new("mirror", if several { t("Mirror Screen", "Дублировать экран") } else { t("Mirror This Screen", "Дублировать этот экран") })
        .mark(Mark::Radio(v.mirror));
    if several {
        let one = |s: &Screen| Item::new(&format!("screen {}", s.key), s.name.clone()).act(Act::MirrorScreen(s.key.clone())).mark(Mark::Radio(v.mirror && s.shown));
        mirror.children = v.screens.iter().map(one).collect();
    } else {
        mirror = mirror.act(Act::Mirror);
    }
    let mut block = t("Block Input from iPad", "Блокировать ввод с iPad");
    if v.lock == 1 {
        block += &t(" (locked on the iPad)", " (заблокирован на iPad)");
    }
    let mut items = vec![
        Item::new("status", status_text(&v.status, ru)).enabled(false),
        line(1),
        show_on,
        line(2),
        Item::new("sound ipad", t("Sound on iPad", "Звук на iPad")).act(Act::Sound(AudioMode::Ipad)).mark(Mark::Radio(v.audio == AudioMode::Ipad)),
        Item::new("sound here", t("Sound on This Computer", "Звук на компьютере"))
            .act(Act::Sound(AudioMode::Computer))
            .mark(Mark::Radio(v.audio == AudioMode::Computer)),
        line(3),
        Item::new("second", t("iPad as Second Display", "iPad как второй монитор")).act(Act::SecondDisplay).mark(Mark::Radio(!v.mirror)),
        mirror,
        line(4),
        Item::new("block", block).act(Act::BlockInput).mark(Mark::Check(v.lock != 0)),
        line(5),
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
    items.push(line(6));
    items.push(Item::new("quit", t("Quit ShowMyScreen", "Завершить ShowMyScreen")).act(Act::Quit));
    items
}

/// iPads from their announcements, by name. `paired`: whether the device of this id is.
fn ipads(found: &[Found], my_id: &str, paired: impl Fn(&str) -> bool) -> Vec<Ipad> {
    let mut v: Vec<Ipad> = found
        .iter()
        .map(|f| {
            let get = |k: &str| f.txt.get(k).filter(|s| !s.is_empty());
            let known = get("id").map(|id| IpadState {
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

/// The desktop's language, from the first of these that is set.
fn is_russian(vars: [Option<String>; 3]) -> bool {
    vars.into_iter().flatten().find(|s| !s.is_empty()).is_some_and(|s| s.starts_with("ru"))
}

pub fn russian() -> bool {
    let var = |n: &str| std::env::var(n).ok();
    is_russian([var("LC_ALL"), var("LC_MESSAGES"), var("LANG")])
}

// ---------- state ----------

static STATUS: Mutex<State> = Mutex::new(State::Waiting);

pub fn set_status(s: Status) {
    *lock(&STATUS) = match s {
        Status::Waiting => State::Waiting,
        Status::Connected(d, l) => State::Connected(d.into(), l.into()),
        Status::Error(m) => State::Error(m.into()),
        Status::Knocking(d) => State::Knocking(d.into()),
        Status::Declined(d) => State::Declined(d.into()),
        Status::Unreachable(d) => State::Unreachable(d.into()),
    };
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// A changed layout. GNOME's tray asks for the properties of new items only, so those of the others are sent.
#[derive(Debug, Default)]
struct Change {
    /// items came, went or moved
    shape: bool,
    props: Vec<(i32, Props)>,
    /// properties an item no longer has
    gone: Vec<(i32, Vec<String>)>,
}

/// The layout as last told, with lasting ids: an item keeps its id while the list around it changes.
#[derive(Default)]
struct Layout {
    items: Vec<Item>,
    revision: u32,
    ids: Vec<String>,
}

impl Layout {
    /// What to tell the desktop: None if nothing changed.
    fn update(&mut self, items: Vec<Item>) -> Option<Change> {
        if self.items == items {
            return None;
        }
        fn flat<'a>(items: &'a [Item], out: &mut Vec<&'a Item>) {
            for i in items {
                out.push(i);
                flat(&i.children, out);
            }
        }
        let (mut old, mut new) = (Vec::new(), Vec::new());
        flat(&self.items, &mut old);
        flat(&items, &mut new);
        let shape = |v: &[&Item]| v.iter().map(|i| (i.key.clone(), i.children.len())).collect::<Vec<_>>();
        let mut change = Change { shape: shape(&old) != shape(&new), ..Change::default() };
        for n in &new {
            let Some(o) = old.iter().find(|o| o.key == n.key) else { continue };
            let (was, now) = (props(o), props(n));
            let gone: Vec<String> = was.keys().filter(|k| !now.contains_key(*k)).cloned().collect();
            let differ: Props = now.into_iter().filter(|(k, v)| was.get(k) != Some(v)).collect();
            if !differ.is_empty() {
                change.props.push((self.id(&n.key), differ));
            }
            if !gone.is_empty() {
                change.gone.push((self.id(&n.key), gone));
            }
        }
        fn keys(items: &[Item], ids: &mut Vec<String>) {
            for i in items {
                if !ids.contains(&i.key) {
                    ids.push(i.key.clone());
                }
                keys(&i.children, ids);
            }
        }
        keys(&items, &mut self.ids);
        self.items = items;
        self.revision += 1;
        Some(change)
    }
    /// From 1; 0 is the menu itself.
    fn id(&self, key: &str) -> i32 {
        self.ids.iter().position(|k| k == key).map_or(-1, |i| i as i32 + 1)
    }
    fn find(&self, id: i32) -> Option<&Item> {
        fn within<'a>(items: &'a [Item], key: &str) -> Option<&'a Item> {
            items.iter().find_map(|i| if i.key == key { Some(i) } else { within(&i.children, key) })
        }
        within(&self.items, self.ids.get(usize::try_from(id).ok()?.checked_sub(1)?)?)
    }
    fn node(&self, id: i32) -> Option<Node> {
        let children = if id == 0 { &self.items } else { &self.find(id)?.children };
        let props = if id == 0 { HashMap::from([("children-display".to_string(), Value::from("submenu"))]) } else { props(self.find(id)?) };
        Some((id, props, children.iter().filter_map(|c| self.node(self.id(&c.key))).map(Value::from).collect()))
    }
}

type Props = HashMap<String, Value<'static>>;
type Node = (i32, Props, Vec<Value<'static>>);

fn props(i: &Item) -> Props {
    let mut p = Props::new();
    let mut set = |k: &str, v: Value<'static>| p.insert(k.to_string(), v);
    if i.label.is_empty() {
        set("type", "separator".into());
        return p;
    }
    // an underscore marks the access key: a real one is doubled
    set("label", i.label.replace('_', "__").into());
    set("enabled", i.enabled.into());
    let (kind, on) = match i.mark {
        Mark::None => ("", false),
        Mark::Radio(on) => ("radio", on),
        Mark::Check(on) => ("checkmark", on),
    };
    if !kind.is_empty() {
        set("toggle-type", kind.into());
        set("toggle-state", (on as i32).into());
    }
    if !i.children.is_empty() {
        set("children-display", "submenu".into());
    }
    p
}

/// What the tray told. The D-Bus handlers only pass it on: they run on the connection's own thread, and a
/// D-Bus call from there would wait for its answer forever.
enum Told {
    Opened,
    Clicked(i32),
}

struct Menu {
    conn: Connection,
    ru: bool,
    layout: Mutex<Layout>,
    found: Mutex<Vec<Found>>,
    connected: AtomicBool,
}

impl Menu {
    fn view(&self) -> View {
        View {
            status: lock(&STATUS).clone(),
            ipads: ipads(&lock(&self.found), &crate::knock::my_id(), crate::knock::is_paired),
            audio: AUDIO_SWITCH.get(),
            mirror: DISPLAY_SWITCH.get(),
            screens: super::linux::menu_screens(&self.conn),
            lock: INPUT_LOCK.flags(),
            devices: crate::knock::devices(),
            log: linux_app::has_log(),
            login: linux_app::opens_at_login(),
        }
    }
    /// Brings the layout up to date and tells the desktop what changed.
    fn refresh(&self) {
        let v = self.view();
        let on = matches!(v.status, State::Connected(..));
        let (changed, revision) = {
            let mut l = lock(&self.layout);
            (l.update(build(&v, self.ru)), l.revision)
        };
        const MENU: &str = "com.canonical.dbusmenu";
        if let Some(c) = changed {
            if !c.props.is_empty() || !c.gone.is_empty() {
                let _ = self.conn.emit_signal(None::<&str>, MENU_PATH, MENU, "ItemsPropertiesUpdated", &(c.props, c.gone));
            }
            if c.shape {
                let _ = self.conn.emit_signal(None::<&str>, MENU_PATH, MENU, "LayoutUpdated", &(revision, 0i32));
            }
        }
        if self.connected.swap(on, Ordering::SeqCst) != on {
            let _ = self.conn.emit_signal(None::<&str>, ITEM_PATH, "org.kde.StatusNotifierItem", "NewIcon", &());
        }
    }
    fn clicked(&self, id: i32) {
        let Some(act) = lock(&self.layout).find(id).filter(|i| i.enabled).and_then(|i| i.act.clone()) else { return };
        match act {
            Act::Knock(name) => {
                if let Some(f) = lock(&self.found).iter().find(|f| f.name == name) {
                    crate::knock::ask_again();
                    crate::knock::request(crate::knock::Knock { addr: f.addr.clone(), port: f.port, name });
                }
            }
            Act::Sound(m) => AUDIO_SWITCH.set(m),
            Act::SecondDisplay => DISPLAY_SWITCH.set(false),
            Act::Mirror => DISPLAY_SWITCH.set(true),
            Act::MirrorScreen(key) => DISPLAY_SWITCH.set_screen(&key),
            Act::BlockInput => INPUT_LOCK.set_host(!INPUT_LOCK.locked()),
            Act::Forget(id, name) => {
                static ASKING: Mutex<Vec<String>> = Mutex::new(Vec::new()); // one question about a device at a time
                if lock(&ASKING).contains(&id) {
                    return;
                }
                lock(&ASKING).push(id.clone());
                std::thread::spawn(move || {
                    if super::linux_pairing::ask_forget(&name) {
                        crate::knock::forget_device(&id);
                    }
                    lock(&ASKING).retain(|a| *a != id);
                });
            }
            Act::OpenLog => linux_app::open_log(),
            Act::Login => linux_app::toggle_login(),
            Act::Quit => {
                eprintln!("quit from the menu");
                super::mdns::quit();
            }
        }
    }
}

// ---------- D-Bus ----------

struct MenuBus {
    menu: Arc<Menu>,
    tell: SyncSender<Told>,
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl MenuBus {
    fn get_layout(&self, parent: i32, _depth: i32, _names: Vec<String>) -> zbus::fdo::Result<(u32, Node)> {
        let l = lock(&self.menu.layout);
        l.node(parent).map(|n| (l.revision, n)).ok_or_else(|| zbus::fdo::Error::InvalidArgs(format!("no item {parent}")))
    }
    fn get_group_properties(&self, ids: Vec<i32>, _names: Vec<String>) -> Vec<(i32, Props)> {
        let l = lock(&self.menu.layout);
        ids.into_iter().filter_map(|id| Some((id, props(l.find(id)?)))).collect()
    }
    fn get_property(&self, id: i32, name: String) -> zbus::fdo::Result<Value<'static>> {
        lock(&self.menu.layout).find(id).and_then(|i| props(i).remove(&name)).ok_or_else(|| zbus::fdo::Error::InvalidArgs(name))
    }
    fn event(&self, id: i32, kind: String, _data: Value<'_>, _time: u32) {
        if kind == "clicked" {
            let _ = self.tell.try_send(Told::Clicked(id));
        }
    }
    fn event_group(&self, events: Vec<(i32, String, Value<'_>, u32)>) -> Vec<i32> {
        for (id, kind, _, _) in events {
            if kind == "clicked" {
                let _ = self.tell.try_send(Told::Clicked(id));
            }
        }
        Vec::new()
    }
    fn about_to_show(&self, id: i32) -> bool {
        if id == 0 {
            let _ = self.tell.try_send(Told::Opened);
        }
        false // what is new comes as signals
    }
    fn about_to_show_group(&self, ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        for id in ids {
            self.about_to_show(id);
        }
        (Vec::new(), Vec::new())
    }
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }
    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }
    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }
}

struct ItemBus {
    menu: Arc<Menu>,
    icons: String,
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl ItemBus {
    #[zbus(property)]
    fn category(&self) -> &str {
        "Hardware"
    }
    #[zbus(property)]
    fn id(&self) -> &str {
        "showmyscreen"
    }
    #[zbus(property)]
    fn title(&self) -> &str {
        "ShowMyScreen"
    }
    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }
    #[zbus(property)]
    fn icon_theme_path(&self) -> &str {
        &self.icons
    }
    #[zbus(property)]
    fn icon_name(&self) -> &str {
        if self.menu.connected.load(Ordering::SeqCst) {
            ICONS[0].0
        } else {
            ICONS[1].0
        }
    }
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'static> {
        ObjectPath::from_static_str_unchecked(MENU_PATH)
    }
    fn activate(&self, _x: i32, _y: i32) {}
    fn secondary_activate(&self, _x: i32, _y: i32) {}
    fn context_menu(&self, _x: i32, _y: i32) {}
    fn scroll(&self, _delta: i32, _orientation: String) {}
}

/// (name, opacity): connected, and dimmed while there is no iPad.
const ICONS: [(&str, &str); 2] = [("showmyscreen-symbolic", "1"), ("showmyscreen-idle-symbolic", "0.5")];

/// The icons as files, which the desktop recolours to its bar.
fn write_icons() -> Result<String> {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join("showmyscreen-icons");
    let dir = base.join("hicolor/scalable/apps");
    std::fs::create_dir_all(&dir)?;
    for (name, opacity) in ICONS {
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><path fill="#2e3436" fill-opacity="{opacity}" fill-rule="evenodd" d="M2.5 2.5h11a1.5 1.5 0 0 1 1.5 1.5v8a1.5 1.5 0 0 1-1.5 1.5h-11A1.5 1.5 0 0 1 1 12V4a1.5 1.5 0 0 1 1.5-1.5zM2.5 4v8h9V4zM13.25 7.25a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5z"/></svg>"##
        );
        // some trays look for themed files, others for the bare name in the folder
        std::fs::write(dir.join(format!("{name}.svg")), &svg)?;
        std::fs::write(base.join(format!("{name}.svg")), &svg)?;
    }
    Ok(base.to_string_lossy().into_owned())
}

fn run() -> Result<()> {
    let conn = Connection::session()?;
    let (look, looks) = sync_channel(1);
    let (tell, told) = sync_channel(16);
    let menu = Arc::new(Menu {
        conn: conn.clone(),
        ru: russian(),
        layout: Mutex::default(),
        found: Mutex::default(),
        connected: AtomicBool::new(false),
    });
    menu.refresh();
    conn.object_server().at(MENU_PATH, MenuBus { menu: menu.clone(), tell })?;
    conn.object_server().at(ITEM_PATH, ItemBus { menu: menu.clone(), icons: write_icons()? })?;
    let name = format!("org.kde.StatusNotifierItem-{}-1", std::process::id());
    conn.request_name(name.as_str())?;

    // the tray comes and goes (the shell restarts, an extension is turned on): show up in each new one
    let c = conn.clone();
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender("org.freedesktop.DBus")?
        .interface("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?
        .arg(0, WATCHER)?
        .build();
    let trays = zbus::blocking::MessageIterator::for_match_rule(rule, &conn, Some(8))?;
    let register = move || c.call_method(Some(WATCHER), "/StatusNotifierWatcher", Some(WATCHER), "RegisterStatusNotifierItem", &(name.as_str(),));
    match register() {
        Ok(_) => eprintln!("menu: in the top bar"),
        // at login the host may be there before the bar
        Err(_) => eprintln!("menu: no tray yet (GNOME: the AppIndicator extension); the menu comes with it"),
    }
    std::thread::Builder::new().name("ipd-tray".into()).spawn(move || {
        for m in trays.flatten() {
            if m.body().deserialize::<(String, String, String)>().is_ok_and(|(_, _, new)| !new.is_empty()) {
                match register() {
                    Ok(_) => eprintln!("menu: in the top bar"),
                    Err(e) => eprintln!("menu: the tray did not take it: {e}"),
                }
            }
        }
    })?;

    // iPads are looked for when the menu opens: the list may fill in a moment later
    let m = menu.clone();
    std::thread::Builder::new().name("ipd-ipads".into()).spawn(move || {
        let mut last: Option<Instant> = None;
        for () in looks {
            if last.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
                continue;
            }
            let found = super::find_ipads();
            *lock(&m.found) = found;
            last = Some(Instant::now());
            m.refresh();
        }
    })?;
    let _ = look.try_send(());

    // once a second too: the iPad switches the same things, and sessions come and go
    std::thread::Builder::new().name("ipd-menu".into()).spawn(move || loop {
        match told.recv_timeout(Duration::from_secs(1)) {
            Ok(Told::Clicked(id)) => menu.clicked(id),
            Ok(Told::Opened) => {
                let _ = look.try_send(());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        menu.refresh();
    })?;
    Ok(())
}

/// Puts the menu into the top bar; without one (no desktop, no tray) the host runs on as before.
pub fn start() {
    super::linux_pairing::start();
    if let Err(e) = run() {
        eprintln!("menu: {e:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        View { status: State::Waiting, ipads: vec![], audio: AudioMode::Ipad, mirror: false, screens: vec![], lock: 0, devices: vec![], log: false, login: false }
    }
    fn screen(key: &str, shown: bool) -> Screen {
        Screen { key: key.into(), name: format!("{key} name"), shown }
    }
    fn item<'a>(items: &'a [Item], key: &str) -> &'a Item {
        items.iter().find(|i| i.key == key).unwrap()
    }

    #[test]
    fn the_first_line_tells_the_state_in_both_languages() {
        let s = State::Connected("iPad".into(), "USB".into());
        let items = build(&View { status: s, ..view() }, true);
        assert_eq!((items[0].label.as_str(), items[0].enabled), ("Подключён: iPad · USB", false));
        assert_eq!(build(&view(), false)[0].label, "Waiting for iPad");
    }

    #[test]
    fn one_screen_is_a_switch_and_several_a_list() {
        let one = build(&View { screens: vec![screen("a", true)], mirror: true, ..view() }, false);
        assert_eq!((item(&one, "mirror").act.clone(), item(&one, "mirror").children.len()), (Some(Act::Mirror), 0));
        assert_eq!((&item(&one, "mirror").mark, &item(&one, "second").mark), (&Mark::Radio(true), &Mark::Radio(false)));

        let two = build(&View { screens: vec![screen("a", false), screen("b", true)], mirror: true, ..view() }, false);
        let m = item(&two, "mirror");
        assert_eq!((m.act.clone(), m.label.as_str()), (None, "Mirror Screen"));
        assert_eq!(m.children[1].act, Some(Act::MirrorScreen("b".into())));
        assert_eq!((&m.children[0].mark, &m.children[1].mark), (&Mark::Radio(false), &Mark::Radio(true)));
        // as a second display none of them is marked
        let off = build(&View { screens: vec![screen("a", false), screen("b", true)], ..view() }, false);
        assert_eq!(item(&off, "mirror").children[1].mark, Mark::Radio(false));
    }

    #[test]
    fn a_lock_set_on_the_ipad_shows_as_such() {
        let label = |lock| item(&build(&View { lock, ..view() }, false), "block").clone();
        assert_eq!((label(0).mark, label(2).mark, label(1).mark), (Mark::Check(false), Mark::Check(true), Mark::Check(true)));
        assert!(label(1).label.contains("on the iPad") && !label(3).label.contains("on the iPad"));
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
        let items = build(&v, false);
        let list = &item(&items, "show on").children;
        let labels: Vec<_> = list.iter().map(|i| (i.label.as_str(), i.enabled)).collect();
        assert_eq!(
            labels,
            [
                ("a here · legion", false),
                ("b free · free · new", true),
                ("c elsewhere · Mac", true),
                ("d old app", true)
            ]
        );
        assert!(!item(&build(&view(), false), "show on").children[0].enabled); // "No iPads on the network"
    }

    #[test]
    fn an_item_keeps_its_id_while_the_list_changes() {
        let ipad = |n: &str| Ipad { name: n.into(), known: None };
        let mut l = Layout::default();
        assert!(l.update(build(&View { ipads: vec![ipad("b")], ..view() }, false)).is_some());
        assert!(l.update(build(&View { ipads: vec![ipad("b")], ..view() }, false)).is_none()); // nothing to tell
        let id = l.id("ipad b");
        assert!(l.update(build(&View { ipads: vec![ipad("a"), ipad("b")], ..view() }, false)).unwrap().shape);
        assert_eq!((l.id("ipad b"), l.revision), (id, 2));
        assert_eq!(l.find(id).unwrap().act, Some(Act::Knock("b".into())));
        assert!(l.update(build(&view(), false)).unwrap().shape);
        assert!(l.find(id).is_none() && l.find(0).is_none() && l.find(-1).is_none()); // gone: a late click does nothing
        assert_eq!(l.node(0).unwrap().2.len(), l.items.len());
    }

    #[test]
    fn a_moved_mark_is_told_item_by_item() {
        let mut l = Layout::default();
        l.update(build(&view(), false));
        let c = l.update(build(&View { mirror: true, ..view() }, false)).unwrap();
        let state = |on: i32| Props::from([("toggle-state".to_string(), Value::from(on))]);
        assert_eq!(c.props, [(l.id("second"), state(0)), (l.id("mirror"), state(1))]);
        assert!(!c.shape && c.gone.is_empty()); // an open menu stays as it is

        let here = |here| Ipad { name: "a".into(), known: Some(IpadState { here, at: None, paired: true }) };
        l.update(build(&View { ipads: vec![here(true)], ..view() }, false));
        let c = l.update(build(&View { ipads: vec![here(false)], ..view() }, false)).unwrap();
        assert_eq!((c.gone.len(), c.gone[0].0, c.gone[0].1.len()), (1, l.id("ipad a"), 2)); // the check mark goes
    }

    #[test]
    fn the_language_is_the_first_one_set() {
        let s = |v: &str| Some(v.to_string());
        assert!(is_russian([None, s(""), s("ru_RU.UTF-8")]));
        assert!(!is_russian([s("C"), None, s("ru_RU.UTF-8")]));
        assert!(!is_russian([None, None, None]));
    }
}
