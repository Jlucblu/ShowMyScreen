//! What makes the host an app on Windows rather than a program in a terminal: its log in files, starting at login,
//! and the computer's screens going to sleep.

/// The option the host is started with at login.
const LOG_OPTION: &str = "--log-to-file";

/// One argument of a command line, as Windows programs take it apart again: in quotes, with quotes in it escaped, and
/// backslashes too where a quote follows them.
fn quoted(arg: &str) -> String {
    let (mut s, mut slashes) = (String::from("\""), 0);
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                s += &"\\".repeat(slashes + 1); // the ones before it once more, and one for the quote
                slashes = 0;
            }
            _ => slashes = 0,
        }
        s.push(c);
    }
    s + &"\\".repeat(slashes) + "\""
}

/// What is run at login: this program with the options it runs with now. Not --pair: that would let in every iPad
/// from then on, at each login.
fn command(exe: &str, args: &[String]) -> String {
    let kept = args.iter().map(String::as_str).filter(|a| !["--pair", LOG_OPTION].contains(a));
    std::iter::once(exe).chain(kept).chain([LOG_OPTION]).map(quoted).collect::<Vec<_>>().join(" ")
}

/// Whether Windows runs an entry: the Task Manager turns one off by a note of its own (its first byte is odd then).
fn is_on(command: Option<&str>, note: Option<&[u8]>) -> bool {
    command.is_some_and(|c| !c.is_empty()) && note.and_then(|n| n.first()).is_none_or(|b| b % 2 == 0)
}

#[cfg(windows)]
pub use system::*;

#[cfg(windows)]
mod system {
    use super::*;
    use crate::logfiles::{day_file, local_today, to_prune};
    use crate::platform::windows_capture::wide;
    use ::windows::core::{w, GUID, HSTRING, PCWSTR};
    use ::windows::Win32::Foundation::{ERROR_SUCCESS, HANDLE, WIN32_ERROR};
    use ::windows::Win32::Storage::FileSystem::{GetFileType, FILE_TYPE_DISK, FILE_TYPE_PIPE, FILE_TYPE_UNKNOWN};
    use ::windows::Win32::System::Console::{FreeConsole, GetConsoleProcessList, GetStdHandle, SetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};
    use ::windows::Win32::System::Power::{PowerRegisterSuspendResumeNotification, PowerSettingRegisterNotification, DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, POWERBROADCAST_SETTING};
    use ::windows::Win32::System::Registry::*;
    use ::windows::Win32::System::SystemServices::{GUID_CONSOLE_DISPLAY_STATE, GUID_LIDSWITCH_STATE_CHANGE};
    use ::windows::Win32::UI::Input::KeyboardAndMouse::{SendInput, INPUT, INPUT_MOUSE, MOUSEEVENTF_MOVE};
    use ::windows::Win32::UI::Shell::ShellExecuteW;
    use ::windows::Win32::UI::WindowsAndMessaging::{DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, PBT_POWERSETTINGCHANGE, SW_SHOWNORMAL};
    use anyhow::{Context, Result};
    use std::ffi::c_void;
    use std::os::windows::io::IntoRawHandle;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Once, OnceLock};
    use std::time::Duration;

    // ---------- the log ----------

    static LOG_DIR: OnceLock<PathBuf> = OnceLock::new();

    /// From here on the log goes to %LOCALAPPDATA%\ipad-display\logs\host-YYYY-MM-DD.log (one a day, a month kept).
    pub fn log_to_file() -> Result<()> {
        let dir = crate::secure::config_dir().join("logs");
        std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
        open_day_log(&dir)?;
        let _ = LOG_DIR.set(dir.clone());
        // checked once a minute rather than slept until midnight: the computer may sleep meanwhile
        std::thread::Builder::new().name("log".into()).spawn(move || {
            let mut day = local_today();
            loop {
                std::thread::sleep(Duration::from_secs(60));
                let now = local_today();
                if now != day {
                    day = now;
                    if let Err(e) = open_day_log(&dir) {
                        eprintln!("log: {e:#}");
                    }
                }
            }
        })?;
        Ok(())
    }

    /// Adds to today's file and removes the files older than a month.
    fn open_day_log(dir: &Path) -> Result<()> {
        let today = local_today();
        let path = dir.join(day_file(today));
        let f = std::fs::OpenOptions::new().create(true).append(true).open(&path).with_context(|| format!("cannot open {}", path.display()))?;
        // eprintln and a panic's words ask for the handle each time. Yesterday's stays open: another thread may be writing to it
        let h = HANDLE(f.into_raw_handle());
        unsafe {
            SetStdHandle(STD_ERROR_HANDLE, h)?;
            SetStdHandle(STD_OUTPUT_HANDLE, h)?;
        }
        let names: Vec<String> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
        for old in to_prune(&names, today, 30) {
            let _ = std::fs::remove_file(dir.join(old));
        }
        Ok(())
    }

    /// Whether the log goes to a file, which the menu can open.
    pub fn has_log() -> bool {
        LOG_DIR.get().is_some()
    }

    /// Shows today's log in the program for text files.
    pub fn open_log() {
        if let Some(path) = LOG_DIR.get().map(|d| d.join(day_file(local_today()))) {
            open(&HSTRING::from(path.as_path()));
        }
    }

    /// Opens a page in the browser.
    pub fn open_page(url: &str) {
        open(&HSTRING::from(url));
    }

    fn open(what: &HSTRING) {
        let r = unsafe { ShellExecuteW(None, w!("open"), what, None, None, SW_SHOWNORMAL) };
        if r.0 as usize <= 32 {
            eprintln!("open {}: Windows refused ({})", what.to_string_lossy(), r.0 as usize);
        }
    }

    /// Whether nobody reads what we print: started from Explorer or at login. A console window that Windows opened for
    /// us alone (before 11 24H2, which reads that from the manifest) goes away.
    pub fn without_terminal() -> bool {
        unsafe {
            let readers = GetConsoleProcessList(&mut [0; 2]);
            let kind = GetStdHandle(STD_ERROR_HANDLE).map_or(FILE_TYPE_UNKNOWN, |h| GetFileType(h));
            if readers > 1 || kind == FILE_TYPE_DISK || kind == FILE_TYPE_PIPE {
                return false; // a terminal's, or it goes to a file or another program
            }
            if readers == 1 {
                let _ = FreeConsole();
            }
            true
        }
    }

    // ---------- at login ----------

    const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    const NOTES: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");
    /// The project's name before 0.3.3, kept: under another one a computer that opens the host at login would start two.
    const ENTRY: PCWSTR = w!("ShowMyScreen");

    fn read(key: PCWSTR, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
        let mut n = 0;
        unsafe {
            RegGetValueW(HKEY_CURRENT_USER, key, ENTRY, kind, None, None, Some(&mut n)).ok().ok()?;
            let mut buf = vec![0u8; n as usize];
            RegGetValueW(HKEY_CURRENT_USER, key, ENTRY, kind, None, Some(buf.as_mut_ptr().cast()), Some(&mut n)).ok().ok()?;
            buf.truncate(n as usize);
            Some(buf)
        }
    }

    pub fn opens_at_login() -> bool {
        let command = read(RUN, RRF_RT_REG_SZ).map(|b| wide(&b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>()));
        is_on(command.as_deref(), read(NOTES, RRF_RT_REG_BINARY).as_deref())
    }

    fn set_login(on: bool) -> Result<()> {
        if on {
            let exe = std::env::current_exe()?;
            let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
            let text = HSTRING::from(command(exe.to_str().context("the program's path is not Unicode")?, &args));
            anyhow::ensure!(text.len() <= 260, "the program's path and options are {} characters long, Windows starts 260 at most", text.len());
            // with the zero at its end, which HSTRING keeps after its text
            unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN, ENTRY, REG_SZ.0, Some(text.as_ptr().cast()), (text.len() as u32 + 1) * 2) }.ok()?;
        } else {
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, ENTRY) }.ok()?;
        }
        let _: WIN32_ERROR = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, NOTES, ENTRY) }; // turned off there before: no more
        Ok(())
    }

    pub fn toggle_login() {
        let on = !opens_at_login();
        match set_login(on) {
            Ok(()) => eprintln!("open at login: {}", if on { "on" } else { "off" }),
            Err(e) => eprintln!("open at login: {e:#}"),
        }
    }

    // ---------- sleep ----------

    static SCREENS_ASLEEP: AtomicBool = AtomicBool::new(false);
    static SYSTEM_ASLEEP: AtomicBool = AtomicBool::new(false);
    static LID_CLOSED: AtomicBool = AtomicBool::new(false);

    /// Windows calls this at once with the state there is, then at every change.
    unsafe extern "system" fn power(_: *const c_void, what: u32, setting: *const c_void) -> u32 {
        match what {
            PBT_APMSUSPEND => SYSTEM_ASLEEP.store(true, Ordering::SeqCst),
            PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => SYSTEM_ASLEEP.store(false, Ordering::SeqCst),
            PBT_POWERSETTINGCHANGE if !setting.is_null() => {
                let s = unsafe { &*(setting as *const POWERBROADCAST_SETTING) };
                if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                    SCREENS_ASLEEP.store(s.Data[0] == 0, Ordering::SeqCst); // 1 on, 2 dimmed
                } else if s.PowerSetting == GUID_LIDSWITCH_STATE_CHANGE {
                    LID_CLOSED.store(s.Data[0] == 0, Ordering::SeqCst);
                }
            }
            _ => {}
        }
        0
    }

    pub fn watch_power() {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| {
            // for as long as the program runs
            let to: &'static _ = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(power), Context: std::ptr::null_mut() }));
            let to = HANDLE((&raw const *to).cast_mut().cast());
            let mut handle = std::ptr::null_mut();
            let on = |g: &GUID, handle: &mut *mut c_void| unsafe { PowerSettingRegisterNotification(g, DEVICE_NOTIFY_CALLBACK, to, handle) };
            for r in [
                on(&GUID_CONSOLE_DISPLAY_STATE, &mut handle),
                on(&GUID_LIDSWITCH_STATE_CHANGE, &mut handle),
                unsafe { PowerRegisterSuspendResumeNotification(DEVICE_NOTIFY_CALLBACK, to, &mut handle) },
            ] {
                if r != ERROR_SUCCESS {
                    eprintln!("the computer's sleep will not be noticed: {}", r.to_hresult().message());
                }
            }
        });
    }

    pub fn screens_asleep() -> bool {
        SCREENS_ASLEEP.load(Ordering::SeqCst) || SYSTEM_ASLEEP.load(Ordering::SeqCst)
    }

    /// Like a touch of the mouse: it moves there and back.
    pub fn wake_screens() {
        let step = |dx: i32| {
            let mut i = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
            i.Anonymous.mi.dx = dx;
            i.Anonymous.mi.dwFlags = MOUSEEVENTF_MOVE;
            i
        };
        unsafe { SendInput(&[step(1), step(-1)], size_of::<INPUT>() as i32) };
    }

    pub fn lid_closed() -> bool {
        LID_CLOSED.load(Ordering::SeqCst)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn at_login_it_starts_with_the_same_options_but_asks_about_new_ipads() {
        let args = ["--pair", "--name", "my computer", "--log-to-file"].map(String::from);
        assert_eq!(command(r"C:\Program Files\altdisplay\ipd-host.exe", &args), r#""C:\Program Files\altdisplay\ipd-host.exe" "--name" "my computer" "--log-to-file""#);
    }

    #[test]
    fn arguments_come_back_as_they_were() {
        assert_eq!(quoted(r#"a "b""#), r#""a \"b\"""#);
        assert_eq!(quoted(r"C:\dir\"), r#""C:\dir\\""#, "the last backslash must not hold the quote");
        assert_eq!(quoted(r#"a\"b"#), r#""a\\\"b""#);
        assert_eq!(quoted(""), "\"\"");
    }

    #[test]
    fn an_entry_turned_off_in_the_task_manager_is_off() {
        assert!(is_on(Some("x"), None) && is_on(Some("x"), Some(&[2, 0, 0])) && is_on(Some("x"), Some(&[])));
        assert!(!is_on(Some("x"), Some(&[3, 0, 0, 0, 1])));
        assert!(!is_on(None, None) && !is_on(None, Some(&[2])) && !is_on(Some(""), None));
    }
}
