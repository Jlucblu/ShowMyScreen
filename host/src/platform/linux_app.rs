//! What makes the host an app on the desktop rather than a program in a terminal: its log in files and starting at
//! login, as the macOS app has them.
use crate::logfiles::{day_file, local_today, to_prune};
use anyhow::{bail, Context, Result};
use std::os::fd::AsRawFd;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

/// The option the host is started with at login.
const LOG_OPTION: &str = "--log-to-file";

/// A folder of the XDG base directories; a relative path in the variable is to be ignored.
fn xdg(var: Option<PathBuf>, home: &Path, default: &str) -> PathBuf {
    var.filter(|p| p.is_absolute()).unwrap_or_else(|| home.join(default))
}

fn dir(var: &str, default: &str) -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    xdg(std::env::var_os(var).map(PathBuf::from), &home, default)
}

// ---------- the log ----------

static LOG_DIR: OnceLock<PathBuf> = OnceLock::new();

extern "C" {
    fn dup2(old: i32, new: i32) -> i32;
}

/// From here on the log goes to ~/.local/state/showmyscreen/host-YYYY-MM-DD.log (one a day, host.log points at
/// today's, a month kept).
pub fn log_to_file() -> Result<()> {
    let dir = dir("XDG_STATE_HOME", ".local/state").join("showmyscreen");
    // names of devices and addresses are in it: for this user only
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    open_day_log(&dir)?;
    let _ = LOG_DIR.set(dir.clone());
    // checked once a minute rather than slept until midnight: the sleep's clock stops while the computer sleeps
    std::thread::Builder::new().name("ipd-log".into()).spawn(move || {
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

/// Adds to today's file, points host.log at it and removes the files older than a month.
fn prepare_day(dir: &Path) -> Result<std::fs::File> {
    let today = local_today();
    let name = day_file(today);
    let path = dir.join(&name);
    let f = std::fs::OpenOptions::new().create(true).append(true).open(&path).with_context(|| format!("cannot open {}", path.display()))?;
    // replaced in one step: a temporary link renamed over it
    let tmp = dir.join(".host.log.new");
    let _ = std::fs::remove_file(&tmp);
    if std::os::unix::fs::symlink(&name, &tmp).is_ok() {
        let _ = std::fs::rename(&tmp, dir.join("host.log"));
    }
    let names: Vec<String> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default();
    for old in to_prune(&names, today, 30) {
        let _ = std::fs::remove_file(dir.join(old));
    }
    Ok(f)
}

fn open_day_log(dir: &Path) -> Result<()> {
    let f = prepare_day(dir)?;
    // stdout and stderr themselves: what the libraries and a panic print gets there too
    if unsafe { dup2(f.as_raw_fd(), 2) < 0 || dup2(f.as_raw_fd(), 1) < 0 } {
        bail!("cannot write to the log: {}", std::io::Error::last_os_error());
    }
    Ok(())
}

/// Whether the log goes to a file, which the menu can open.
pub fn has_log() -> bool {
    LOG_DIR.get().is_some()
}

/// Shows today's log in the desktop's text viewer.
pub fn open_log() {
    if let Some(path) = LOG_DIR.get().map(|d| d.join(day_file(local_today()))) {
        open(path.as_os_str());
    }
}

/// Opens a page in the browser.
pub fn open_page(url: &str) {
    open(url.as_ref());
}

fn open(what: &std::ffi::OsStr) {
    match std::process::Command::new("xdg-open").arg(what).stdin(std::process::Stdio::null()).spawn() {
        Ok(mut c) => {
            std::thread::spawn(move || c.wait()); // no zombie is left
        }
        Err(e) => eprintln!("xdg-open: {e}"),
    }
}

// ---------- at login ----------

/// Named as the project was before 0.3.3: under another name a computer that opens the host at login would start two.
fn login_file() -> PathBuf {
    dir("XDG_CONFIG_HOME", ".config").join("autostart/showmyscreen.desktop")
}

/// One argument of a desktop entry's Exec line: always in quotes, escaped once for the quotes and once more as
/// every string of the file; % starts a field code there.
fn quoted(arg: &str) -> String {
    let mut s = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' => s += &format!("\\\\{c}"),
            '\\' => s += "\\\\\\\\",
            '%' => s += "%%",
            c => s.push(c),
        }
    }
    s + "\""
}

/// The autostart entry: this program with the options it runs with now. Not --pair: that would let in every iPad
/// from then on, at each login.
fn entry(exe: &str, args: &[String]) -> String {
    let kept = args.iter().map(String::as_str).filter(|a| !["--pair", LOG_OPTION].contains(a));
    let exec: Vec<String> = std::iter::once(exe).chain(kept).chain([LOG_OPTION]).map(quoted).collect();
    format!("[Desktop Entry]\nType=Application\nName=altdisplay\nComment=This computer's screen on an iPad\nIcon=video-display\nExec={}\nTerminal=false\n", exec.join(" "))
}

/// Whether an autostart entry is on: desktops turn one off by a line in it rather than by removing it.
fn is_on(entry: &str) -> bool {
    !entry.lines().filter_map(|l| l.split_once('=')).any(|(k, v)| matches!((k.trim(), v.trim()), ("Hidden", "true") | ("X-GNOME-Autostart-enabled", "false")))
}

/// This program's file. A build replaces the file under a running host, which Linux then calls "… (deleted)".
fn program(exe: &str) -> &str {
    exe.strip_suffix(" (deleted)").unwrap_or(exe)
}

pub fn opens_at_login() -> bool {
    std::fs::read_to_string(login_file()).is_ok_and(|e| is_on(&e))
}

fn set_login(file: &Path, on: bool) -> Result<()> {
    if !on {
        return std::fs::remove_file(file).with_context(|| format!("cannot remove {}", file.display()));
    }
    let exe = std::env::current_exe()?;
    let exe = program(exe.to_str().context("the program's path is not UTF-8")?);
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    std::fs::create_dir_all(file.parent().context("no folder")?)?;
    // whole or not at all
    let tmp = file.with_extension("new");
    std::fs::write(&tmp, entry(exe, &args))?;
    std::fs::rename(&tmp, file).with_context(|| format!("cannot write {}", file.display()))
}

pub fn toggle_login() {
    let on = !opens_at_login();
    match set_login(&login_file(), on) {
        Ok(()) => eprintln!("open at login: {}", if on { "on" } else { "off" }),
        Err(e) => eprintln!("open at login: {e:#}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }
    fn exec(e: &str) -> &str {
        e.lines().find_map(|l| l.strip_prefix("Exec=")).unwrap()
    }

    #[test]
    fn at_login_it_starts_with_the_same_options_but_asks_about_new_ipads() {
        let e = entry("/opt/ipd-host", &args(&["--pair", "--name", "my computer", "--log-to-file"]));
        assert_eq!(exec(&e), r#""/opt/ipd-host" "--name" "my computer" "--log-to-file""#);
        assert!(e.starts_with("[Desktop Entry]\nType=Application\n") && is_on(&e));
    }

    #[test]
    fn special_characters_survive_the_exec_line() {
        assert_eq!(quoted("50%"), r#""50%%""#);
        assert_eq!(quoted(r#"a"b$c"#), r#""a\\"b\\$c""#);
        assert_eq!(quoted(r"a\b"), r#""a\\\\b""#);
    }

    #[test]
    fn an_entry_turned_off_by_the_desktop_is_off() {
        let e = entry("/x", &[]);
        assert!(!is_on(&(e.clone() + "Hidden=true\n")));
        assert!(!is_on(&(e.clone() + "X-GNOME-Autostart-enabled=false\n")));
        assert!(is_on(&(e + "X-GNOME-Autostart-enabled=true\n")));
    }

    #[test]
    fn a_rebuilt_program_is_found_by_its_name() {
        assert_eq!(program("/a/ipd-host (deleted)"), "/a/ipd-host");
        assert_eq!(program("/a/ipd-host"), "/a/ipd-host");
    }

    #[test]
    fn a_relative_xdg_folder_is_ignored() {
        let h = Path::new("/home/u");
        assert_eq!(xdg(Some("/s".into()), h, ".local/state"), Path::new("/s"));
        assert_eq!(xdg(Some("s".into()), h, ".local/state"), Path::new("/home/u/.local/state"));
        assert_eq!(xdg(None, h, ".config"), Path::new("/home/u/.config"));
    }

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ipd-app-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn a_day_log_is_added_to_and_old_ones_go() {
        use std::io::Write;
        let d = folder("log");
        std::fs::write(d.join("host-2020-01-01.log"), "old").unwrap();
        std::fs::write(d.join("notes.txt"), "mine").unwrap();
        prepare_day(&d).unwrap().write_all(b"one\n").unwrap();
        prepare_day(&d).unwrap().write_all(b"two\n").unwrap(); // the host was started again
        assert_eq!(std::fs::read_to_string(d.join("host.log")).unwrap(), "one\ntwo\n");
        assert_eq!(std::fs::read_link(d.join("host.log")).unwrap(), Path::new(&day_file(local_today())));
        assert!(!d.join("host-2020-01-01.log").exists() && d.join("notes.txt").exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn login_is_turned_on_and_off() {
        let d = folder("login");
        let f = d.join("autostart/showmyscreen.desktop"); // the folder is not there at first
        set_login(&f, true).unwrap();
        assert!(is_on(&std::fs::read_to_string(&f).unwrap()));
        set_login(&f, false).unwrap();
        assert!(!f.exists() && set_login(&f, false).is_err());
        std::fs::remove_dir_all(d).unwrap();
    }
}
