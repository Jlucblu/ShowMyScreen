//! The host's menu in the desktop's top bar: a StatusNotifierItem with a com.canonical.dbusmenu menu, which
//! Ubuntu, KDE, Xfce and others show without anything of ours installed (plain GNOME needs the AppIndicator
//! extension; without a tray the host just runs without the menu). The same items as in the macOS menu.
use super::menu::*;
use super::{linux_app, linux_pairing, Found};
use anyhow::Result;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zbus::blocking::Connection;
use zbus::zvariant::{ObjectPath, Value};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";

/// The desktop's language, from the first of these that is set.
fn is_russian(vars: [Option<String>; 3]) -> bool {
    vars.into_iter().flatten().find(|s| !s.is_empty()).is_some_and(|s| s.starts_with("ru"))
}

pub fn russian() -> bool {
    let var = |n: &str| std::env::var(n).ok();
    is_russian([var("LC_ALL"), var("LC_MESSAGES"), var("LANG")])
}

// ---------- state ----------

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
            screens: super::linux::menu_screens(&self.conn),
            log: linux_app::has_log(),
            login: linux_app::opens_at_login(),
            ..view(&lock(&self.found))
        }
    }
    /// Brings the layout up to date and tells the desktop what changed.
    fn refresh(&self) {
        let v = self.view();
        let on = !v.shown.is_empty();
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
        let desk = Desk { ru: self.ru, ask: linux_pairing::ask, tell: linux_pairing::tell_update, open: linux_app::open_page };
        let Some(act) = perform(act, &lock(&self.found), &desk) else { return };
        match act {
            Act::OpenLog => linux_app::open_log(),
            Act::Login => linux_app::toggle_login(),
            Act::Quit => {
                eprintln!("quit from the menu");
                super::mdns::quit();
            }
            _ => {}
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
const ICONS: [(&str, &str); 2] = [("showmyscreen-symbolic", "1"), ("showmyscreen-idle-symbolic", "0.65")];

/// The icons as files, which the desktop recolours to its bar.
fn write_icons() -> Result<String> {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir).join("showmyscreen-icons");
    let dir = base.join("hicolor/scalable/apps");
    std::fs::create_dir_all(&dir)?;
    for (name, opacity) in ICONS {
        let svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><path fill="#2e3436" fill-opacity="{opacity}" fill-rule="evenodd" d="M2 1.5h12a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H2a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2zM2 3.5v9h10v-9zM14 7a1 1 0 1 0 0 2 1 1 0 0 0 0-2z"/></svg>"##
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
    linux_pairing::start();
    if let Err(e) = run() {
        eprintln!("menu: {e:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::super::menu::tests::view;
    use super::*;
    use crate::hub::Link;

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

        // a session starts: the list and the first line say so
        let shown = super::super::menu::tests::shown("1", "iPad", Link::Net);
        let c = l.update(build(&View { shown: vec![shown], ..view() }, false)).unwrap();
        assert!(c.shape && c.props.iter().any(|(id, p)| *id == l.id("status") && p.contains_key("label")));

        let check = |i: Item| vec![i.mark(Mark::Check(true))];
        l.update(check(Item::new("a", "a")));
        let c = l.update(vec![Item::new("a", "a")]).unwrap();
        assert_eq!((c.gone.len(), c.gone[0].0, c.gone[0].1.len()), (1, l.id("a"), 2)); // the check mark goes
    }

    #[test]
    fn the_language_is_the_first_one_set() {
        let s = |v: &str| Some(v.to_string());
        assert!(is_russian([None, s(""), s("ru_RU.UTF-8")]));
        assert!(!is_russian([s("C"), None, s("ru_RU.UTF-8")]));
        assert!(!is_russian([None, None, None]));
    }
}
