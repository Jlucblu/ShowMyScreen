//! The host's icon beside Windows' clock and its menu, the same as on Linux (menu.rs).

/// The icon, a tablet lying on its side, as a size x size picture: 0xAARRGGBB, from the top row down.
fn tablet(size: u32, rgb: u32, opacity: f64) -> Vec<u32> {
    const FINE: u32 = 8; // points across a pixel
    let inside = |x: f64, y: f64| {
        // in sixteenths of the side, as in the other hosts' icons: the case with round corners, the screen, the button
        let (dx, dy) = ((x - 8.0).abs() - 5.5, (y - 8.0).abs() - 4.0);
        let case = dx.max(0.0).hypot(dy.max(0.0)) <= 1.5;
        let screen = (2.5..11.5).contains(&x) && (4.0..12.0).contains(&y);
        let button = (x - 13.25).hypot(y - 8.0) <= 0.75;
        case && !screen && !button
    };
    let at = |i: u32| (i as f64 + 0.5) * 16.0 / (size * FINE) as f64;
    let pixel = |px: u32, py: u32| {
        let n = (0..FINE * FINE).filter(|i| inside(at(px * FINE + i % FINE), at(py * FINE + i / FINE))).count();
        ((n as f64 / (FINE * FINE) as f64 * opacity * 255.0).round() as u32) << 24 | rgb
    };
    (0..size * size).map(|i| pixel(i % size, i / size)).collect()
}

/// The picture as Windows keeps an icon in a file: a header, the rows from the bottom up, then a mask of one bit a
/// pixel, which counts for nothing beside the opacity.
fn icon_bits(size: u32, px: &[u32]) -> Vec<u8> {
    let mask = size.div_ceil(32) * 4 * size;
    let mut v = Vec::new();
    for n in [40, size, size * 2, 32 << 16 | 1, 0, size * size * 4 + mask, 0, 0, 0, 0] {
        v.extend(n.to_le_bytes());
    }
    for row in px.chunks(size as usize).rev() {
        v.extend(row.iter().flat_map(|p| p.to_le_bytes()));
    }
    v.resize(v.len() + mask as usize, 0);
    v
}

/// A menu's text: `&` would underline the next letter, and a tab moves the rest to the right edge.
fn label(s: &str) -> String {
    s.replace('&', "&&").chars().map(|c| if c.is_control() { ' ' } else { c }).collect()
}

/// The text under the pointer; there is room for 127 UTF-16 units.
fn tip(status: &str) -> Vec<u16> {
    let mut v: Vec<u16> = Vec::new();
    for c in format!("ShowMyScreen\n{status}").chars() {
        if v.len() + c.len_utf16() > 127 {
            break;
        }
        v.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
    v
}

#[cfg(windows)]
pub use system::*;

#[cfg(windows)]
mod system {
    use super::*;
    use crate::devices::DEVICES;
    use crate::platform::menu::{self, lock, perform, Act, Desk, Item, Mark, View, STATUS};
    use crate::platform::questions::Question;
    use crate::platform::{windows_app, windows_dialog, Found};
    use ::windows::core::{w, HSTRING, PCWSTR, PWSTR};
    use ::windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use ::windows::Win32::Globalization::GetUserDefaultUILanguage;
    use ::windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use ::windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
    use ::windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
    use ::windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use ::windows::Win32::UI::Shell::*;
    use ::windows::Win32::UI::WindowsAndMessaging::*;
    use anyhow::{Context, Result};
    use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    /// What the icon tells our window.
    const ICON: u32 = WM_APP + 1;
    const KEY_SELECT: u32 = NIN_SELECT | NINF_KEY;

    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    /// "TaskbarCreated": the taskbar started anew and knows no icons.
    static TASKBAR: AtomicU32 = AtomicU32::new(0);
    static FOUND: Mutex<Vec<Found>> = Mutex::new(Vec::new());
    /// The icon as it is shown: connected, in white, its size and the text; None: not in the tray.
    static SHOWN: Mutex<Option<(bool, bool, u32, Vec<u16>)>> = Mutex::new(None);
    /// What the open menu's items do, by their number from 1.
    static ACTS: Mutex<Vec<Act>> = Mutex::new(Vec::new());
    /// The open menu's list of devices.
    static IPADS: AtomicIsize = AtomicIsize::new(0);

    pub fn russian() -> bool {
        let language = unsafe { GetUserDefaultUILanguage() };
        language & 0x3ff == 0x19 // without the country
    }

    // ---------- the menu ----------

    fn view() -> View {
        View {
            second: crate::platform::has_second_display(),
            log: windows_app::has_log(),
            login: windows_app::opens_at_login(),
            screens: screens(),
            ..menu::view(&lock(&FOUND))
        }
    }

    /// The computer's own screens; the one mirroring shows (or would show) is marked.
    fn screens() -> Vec<menu::Screen> {
        let own = crate::platform::windows_display::own_screens();
        let shown = crate::platform::windows::mirror_target();
        own.into_iter()
            .map(|s| {
                let number = s.device.trim_start_matches(|c: char| !c.is_ascii_digit());
                let name = if !s.label.is_empty() { s.label } else if russian() { format!("Экран {number}") } else { format!("Screen {number}") };
                menu::Screen { shown: shown.as_ref() == Some(&s.device), key: s.key, name }
            })
            .collect()
    }

    /// Looks for iPads, at most every five seconds; the open menu's list takes them when the pointer comes to it.
    fn look() {
        static BUSY: AtomicBool = AtomicBool::new(false);
        static LAST: Mutex<Option<Instant>> = Mutex::new(None);
        if lock(&LAST).is_some_and(|t| t.elapsed() < Duration::from_secs(5)) || BUSY.swap(true, Ordering::SeqCst) {
            return;
        }
        std::thread::spawn(|| {
            let found = crate::platform::find_ipads();
            *lock(&FOUND) = found;
            *lock(&LAST) = Some(Instant::now());
            BUSY.store(false, Ordering::SeqCst);
        });
    }

    fn fill(m: HMENU, items: &[Item]) -> Result<()> {
        for i in items {
            let mut text: Vec<u16> = label(&i.label).encode_utf16().chain([0]).collect();
            let mut info = MENUITEMINFOW { cbSize: size_of::<MENUITEMINFOW>() as u32, fMask: MIIM_FTYPE, fType: MFT_SEPARATOR, ..Default::default() };
            if !i.label.is_empty() {
                info.fMask = MIIM_FTYPE | MIIM_STATE | MIIM_STRING | MIIM_ID;
                info.fType = if matches!(i.mark, Mark::Radio(_)) { MFT_RADIOCHECK } else { MFT_STRING };
                info.dwTypeData = PWSTR(text.as_mut_ptr());
                if matches!(i.mark, Mark::Radio(true) | Mark::Check(true)) {
                    info.fState |= MFS_CHECKED;
                }
                if !i.enabled {
                    info.fState |= MFS_DISABLED;
                }
                if let Some(act) = &i.act {
                    let mut acts = lock(&ACTS);
                    acts.push(act.clone());
                    info.wID = acts.len() as u32;
                }
                if !i.children.is_empty() {
                    let sub = unsafe { CreatePopupMenu()? };
                    fill(sub, &i.children)?;
                    info.fMask |= MIIM_SUBMENU;
                    info.hSubMenu = sub; // goes with the menu
                    if i.key == "show on" {
                        IPADS.store(sub.0 as isize, Ordering::SeqCst);
                    }
                }
            }
            unsafe { InsertMenuItemW(m, u32::MAX, true, &info)? };
        }
        Ok(())
    }

    /// The list opens: with the iPads found since the menu did.
    fn refill_ipads(m: HMENU) -> Result<()> {
        while unsafe { DeleteMenu(m, 0, MF_BYPOSITION) }.is_ok() {}
        match menu::build(&view(), russian()).iter().find(|i| i.key == "show on") {
            Some(i) => fill(m, &i.children),
            None => Ok(()),
        }
    }

    /// Blocks until the menu closes; Windows goes on calling `window` meanwhile.
    fn open_menu(w: HWND, at: POINT) -> Result<()> {
        static OPEN: AtomicBool = AtomicBool::new(false);
        if OPEN.swap(true, Ordering::SeqCst) {
            return Ok(()); // Return on the icon comes twice
        }
        look();
        lock(&ACTS).clear();
        let r = (|| unsafe {
            let m = CreatePopupMenu()?;
            let filled = fill(m, &menu::build(&view(), russian()));
            // ours in front, or a click elsewhere would not close the menu
            let _ = SetForegroundWindow(w);
            let chosen = TrackPopupMenuEx(m, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, at.x, at.y, w, None).0;
            let _ = PostMessageW(Some(w), WM_NULL, WPARAM(0), LPARAM(0)); // else the next one closes at once
            IPADS.store(0, Ordering::SeqCst);
            let _ = DestroyMenu(m);
            filled.map(|_| chosen)
        })();
        OPEN.store(false, Ordering::SeqCst);
        let act = usize::try_from(r?).ok().and_then(|n| lock(&ACTS).get(n.checked_sub(1)?).cloned());
        let desk = Desk { ru: russian(), ask: windows_dialog::ask_menu, tell: windows_dialog::tell_update, open: windows_app::open_page };
        let Some(act) = act.and_then(|a| perform(a, &lock(&FOUND), &desk)) else { return Ok(()) };
        match act {
            Act::InstallDisplay => {
                std::thread::spawn(install_display);
            }
            Act::OpenLog => windows_app::open_log(),
            Act::Login => windows_app::toggle_login(),
            Act::Quit => {
                eprintln!("quit from the menu");
                crate::platform::mdns::quit();
            }
            _ => {}
        }
        Ok(())
    }

    /// This program once more, as administrator: only that one installs the driver.
    fn installer() -> Result<u32> {
        let exe = HSTRING::from(std::env::current_exe()?.as_path());
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: w!("runas"),
            lpFile: PCWSTR(exe.as_ptr()),
            lpParameters: w!("--install-display-driver --log-to-file"),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        unsafe {
            ShellExecuteExW(&mut info)?;
            WaitForSingleObject(info.hProcess, INFINITE);
            let mut code = 0;
            let r = GetExitCodeProcess(info.hProcess, &mut code);
            let _ = CloseHandle(info.hProcess);
            r.context("how it ended is not known")?;
            Ok(code)
        }
    }

    fn install_display() {
        static BUSY: AtomicBool = AtomicBool::new(false);
        if BUSY.swap(true, Ordering::SeqCst) {
            return;
        }
        let ru = russian();
        let t = |en: &str, r: &str| if ru { r.to_string() } else { en.to_string() };
        let over = AtomicBool::new(false);
        let question = Question {
            title: t("Install the second display?", "Установить второй монитор?"),
            body: t(
                "The free Virtual Display Driver will be downloaded from GitHub and installed; Windows will ask for permission. Without it the devices show this computer's screen.",
                "С GitHub будет загружен и установлен бесплатный драйвер Virtual Display Driver, Windows запросит разрешение. Без него устройства показывают экран этого компьютера.",
            ),
            yes: Some(t("Install", "Установить")),
            no: t("Cancel", "Отмена"),
        };
        if windows_dialog::ask(&question, &over) {
            let done = installer();
            eprintln!("installing the second display: {done:?}");
            let (title, body) = match done {
                Ok(0) => (t("The second display is installed", "Второй монитор установлен"), t("Choose Second Display in the menu, under Display Mode.", "Выберите в меню «Режим трансляции» → «Второй монитор».")),
                Ok(_) => (t("The second display is not installed", "Второй монитор не установлен"), t("The log says why.", "Причина записана в журнале.")),
                Err(e) => (t("The second display is not installed", "Второй монитор не установлен"), format!("{e:#}")),
            };
            windows_dialog::ask(&Question { title, body, yes: None, no: t("Close", "Закрыть") }, &over);
        }
        BUSY.store(false, Ordering::SeqCst);
    }

    // ---------- the icon ----------

    /// Whether the taskbar is light: the icon is black then.
    fn light() -> bool {
        let (mut v, mut n) = (0u32, 4u32);
        let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
        let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, w!("SystemUsesLightTheme"), RRF_RT_REG_DWORD, None, Some((&raw mut v).cast()), Some(&mut n)) };
        r.is_ok() && v != 0
    }

    fn data(w: HWND) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: w, uID: 1, ..Default::default() }
    }

    /// Brings the icon up to date, and into the tray if it is not there: at login the host may be before the taskbar.
    fn refresh(w: HWND) {
        let status = lock(&STATUS).clone();
        let size = unsafe {
            let dpi = FindWindowW(w!("Shell_TrayWnd"), None).map_or(96, |t| GetDpiForWindow(t)).max(96);
            GetSystemMetricsForDpi(SM_CXSMICON, dpi).clamp(16, 256) as u32
        };
        let shown = DEVICES.shown().len();
        let now = (shown > 0, !light(), size, tip(&menu::status_text(&status, shown, russian())));
        // not kept locked: Windows may call `window` while the taskbar is asked
        let shown = lock(&SHOWN).clone();
        if shown.as_ref() == Some(&now) || WINDOW.load(Ordering::SeqCst) == 0 {
            return;
        }
        let bits = icon_bits(size, &tablet(size, if now.1 { 0xffffff } else { 0 }, if now.0 { 1.0 } else { 0.5 }));
        let Ok(icon) = (unsafe { CreateIconFromResourceEx(&bits, true, 0x0003_0000, size as i32, size as i32, LR_DEFAULTCOLOR) }) else { return };
        let mut d = data(w);
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP;
        d.uCallbackMessage = ICON;
        d.hIcon = icon;
        d.szTip[..now.3.len()].copy_from_slice(&now.3);
        unsafe {
            let new = shown.is_none();
            // an icon Windows took although it said no in time is there already
            let mut ok = (new && Shell_NotifyIconW(NIM_ADD, &d).as_bool()) || Shell_NotifyIconW(NIM_MODIFY, &d).as_bool();
            if ok && new {
                d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                ok = Shell_NotifyIconW(NIM_SETVERSION, &d).as_bool(); // else once more in a second
                if ok {
                    eprintln!("menu: beside the clock");
                }
            }
            *lock(&SHOWN) = ok.then_some(now);
            let _ = DestroyIcon(icon); // Windows has its own copy
        }
    }

    /// The icon goes with the program; left behind, it would stay until the pointer comes over it.
    pub fn remove() {
        let w = WINDOW.swap(0, Ordering::SeqCst);
        if w != 0 {
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data(HWND(w as _))) };
        }
    }

    unsafe extern "system" fn window(w: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            ICON => match lp.0 as u32 & 0xffff {
                WM_CONTEXTMENU | NIN_SELECT | KEY_SELECT => {
                    let at = POINT { x: wp.0 as u16 as i16 as i32, y: (wp.0 >> 16) as u16 as i16 as i32 };
                    if let Err(e) = open_menu(w, at) {
                        eprintln!("menu: {e:#}");
                    }
                }
                WM_MOUSEMOVE => look(), // the pointer is on its way to the menu
                _ => {}
            },
            WM_INITMENUPOPUP if wp.0 != 0 && wp.0 as isize == IPADS.load(Ordering::SeqCst) => {
                if let Err(e) = refill_ipads(HMENU(wp.0 as _)) {
                    eprintln!("menu: {e:#}");
                }
            }
            WM_TIMER => refresh(w),
            WM_CLOSE => crate::platform::mdns::quit(),
            // the user logs off or shuts down: Windows ends the program once this returns, and waits some seconds for it
            WM_ENDSESSION if wp.0 != 0 => {
                eprintln!("Windows is closing");
                crate::platform::mdns::quit();
                crate::platform::before_exit();
                std::thread::sleep(Duration::from_secs(1)); // the goodbye to the iPads
            }
            m if m == TASKBAR.load(Ordering::SeqCst) && m != 0 => {
                *lock(&SHOWN) = None;
                refresh(w);
            }
            _ => return unsafe { DefWindowProcW(w, msg, wp, lp) },
        }
        LRESULT(0)
    }

    fn run() -> Result<()> {
        unsafe {
            let program = GetModuleHandleW(None)?;
            let class = WNDCLASSW { lpfnWndProc: Some(window), hInstance: program.into(), lpszClassName: w!("ShowMyScreenHost"), ..Default::default() };
            anyhow::ensure!(RegisterClassW(&class) != 0, "no window class: {}", ::windows::core::Error::from_thread());
            TASKBAR.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::SeqCst);
            // never shown, but not a message-only one: those are not told of a new taskbar or the end of the session
            let w = CreateWindowExW(WINDOW_EX_STYLE(0), w!("ShowMyScreenHost"), w!("ShowMyScreen"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(program.into()), None)?;
            WINDOW.store(w.0 as isize, Ordering::SeqCst);
            refresh(w);
            look();
            // the iPad, the taskbar's colour and its scale change by themselves
            SetTimer(Some(w), 1, 1000, None);
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).0 > 0 {
                DispatchMessageW(&m);
            }
        }
        Ok(())
    }

    /// Puts the icon beside the clock; without one the host runs on as before.
    pub fn start() {
        if windows_dialog::available() {
            crate::platform::set_gui();
        }
        let started = std::thread::Builder::new().name("ipd-tray".into()).spawn(|| {
            if let Err(e) = run() {
                eprintln!("menu: {e:#}");
            }
        });
        if let Err(e) = started {
            eprintln!("menu: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_icon_is_a_tablet_on_its_side() {
        let px = tablet(16, 0xffffff, 1.0);
        let alpha = |x: usize, y: usize| px[y * 16 + x] >> 24;
        assert_eq!((alpha(0, 8), alpha(8, 0), alpha(8, 15)), (0, 0, 0), "nothing around it");
        assert_eq!((alpha(1, 8), alpha(8, 3), alpha(12, 5)), (255, 255, 255), "the case");
        assert_eq!(alpha(6, 8), 0, "the screen");
        assert!(alpha(1, 2) < 128 && alpha(13, 7) < 255, "a round corner and the button");
        assert!(px.iter().all(|p| p & 0xffffff == 0xffffff));
        assert_eq!(tablet(16, 0, 0.5)[8 * 16 + 1] >> 24, 128, "dimmed without an iPad");
    }

    #[test]
    fn the_icon_has_its_rows_from_the_bottom_up() {
        let bits = icon_bits(2, &[1, 2, 3, 4]);
        assert_eq!(bits.len(), 40 + 16 + 8);
        assert_eq!(bits[..16], [40, 0, 0, 0, 2, 0, 0, 0, 4, 0, 0, 0, 1, 0, 32, 0]); // twice the height: the mask below
        assert_eq!(bits[40..48], [3, 0, 0, 0, 4, 0, 0, 0]);
        assert_eq!(icon_bits(40, &[0; 1600]).len(), 40 + 6400 + 8 * 40); // the mask's rows end on 32 bits
    }

    #[test]
    fn a_name_with_an_ampersand_shows_as_it_is() {
        assert_eq!(label("Tom & Co\tiPad"), "Tom && Co iPad");
    }

    #[test]
    fn a_long_text_under_the_pointer_is_cut_between_letters() {
        assert_eq!(String::from_utf16(&tip("iPad")).unwrap(), "ShowMyScreen\niPad");
        let t = tip(&"😀".repeat(100));
        assert_eq!((t.len(), String::from_utf16(&t).is_ok()), (127, true));
        assert_eq!(tip(&format!("a{}", "😀".repeat(100))).len(), 126);
    }
}
