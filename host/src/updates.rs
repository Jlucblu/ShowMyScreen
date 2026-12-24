//! Is there a newer release on GitHub? Asked when the app starts, once a day (this can be turned off) and from the
//! menu, which shows the answer. Nothing is downloaded or installed.
//!
//! The request says the program's name and nothing about the user or the computer. The page the menu opens is
//! made here from the version's numbers, not taken from the answer.
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

/// The latest release that is neither a draft nor a pre-release.
const LATEST: &str = "https://api.github.com/repos/Jlucblu/ShowMyScreen/releases/latest";
const PAGE: &str = "https://github.com/Jlucblu/ShowMyScreen/releases/tag/v";

const DAY: Duration = Duration::from_secs(24 * 3600);
/// After no answer (a computer that has just started may not be on the network yet).
const RETRY: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    /// "0.3.1" or a tag "v0.3.1"; anything else (a pre-release, a word) is no version.
    fn parse(s: &str) -> Option<Version> {
        let mut n = s.strip_prefix('v').unwrap_or(s).split('.').map(|p| {
            let digits = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()); // parse() alone takes "+1"
            digits.then(|| p.parse::<u32>().ok()).flatten()
        });
        let v = Version(n.next()??, n.next()??, n.next()??);
        n.next().is_none().then_some(v)
    }
    fn ours() -> Version {
        Version::parse(env!("CARGO_PKG_VERSION")).expect("the version in Cargo.toml is x.y.z")
    }
    /// The release's page.
    pub fn page(self) -> String {
        format!("{PAGE}{self}")
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// The release's tag in GitHub's JSON. In a string of the answer (the release's text) the quotes are escaped,
/// so the bare key is found only as a key.
fn tag(json: &str) -> Option<&str> {
    let after = json.split_once("\"tag_name\"")?.1.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    after.split_once('"').map(|t| t.0)
}

/// What the answer says: the latest release, or none yet.
fn read(status: u16, body: &str) -> Result<Option<Version>, String> {
    match status {
        200 => {
            let t = tag(body).ok_or("no tag in the answer")?;
            Version::parse(t).map(Some).ok_or_else(|| format!("the tag is not a version: {:.40}", t.escape_debug().to_string()))
        }
        404 => Ok(None),
        s => Err(format!("HTTP {s}")),
    }
}

/// Time to ask again? `last`: when it was asked, and whether an answer came. The wall clock, because the other
/// one stands still while the computer sleeps; set back, it asks.
fn due(last: Option<(SystemTime, bool)>, now: SystemTime) -> bool {
    let Some((at, answered)) = last else { return true };
    now.duration_since(at).map_or(true, |d| d >= if answered { DAY } else { RETRY })
}

pub struct Updates {
    off: AtomicBool,
    /// where the choice is kept (None: it is not)
    file: Mutex<Option<PathBuf>>,
    latest: Mutex<Option<Version>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Updates {
    pub const fn new() -> Self {
        Updates { off: AtomicBool::new(false), file: Mutex::new(None), latest: Mutex::new(None) }
    }
    pub fn on(&self) -> bool {
        !self.off.load(Ordering::SeqCst)
    }
    pub fn set(&self, on: bool) {
        self.off.store(!on, Ordering::SeqCst);
        if let Some(path) = lock(&self.file).as_ref() {
            if let Err(e) = std::fs::write(path, if on { "on\n" } else { "off\n" }) {
                eprintln!("cannot keep the choice in {}: {e}", path.display());
            }
        }    }
    /// Takes the choice kept in this file, if any, and keeps every later one there.
    fn remember(&self, file: PathBuf) {
        let off = std::fs::read_to_string(&file).is_ok_and(|t| t.trim() == "off");
        self.off.store(off, Ordering::SeqCst);
        *lock(&self.file) = Some(file);
    }
    /// The release to tell the user about.
    pub fn newer(&self) -> Option<Version> {
        lock(&self.latest).filter(|v| *v > Version::ours())
    }}

pub static UPDATES: Updates = Updates::new();

/// Asks GitHub. IPD_TEST_LATEST=v9.9.9 stands for its answer, to try the menu without a release.
fn ask() -> Result<Option<Version>, String> {
    if let Ok(t) = std::env::var("IPD_TEST_LATEST") {
        return read(200, &format!("{{\"tag_name\":\"{t}\"}}"));
    }
    let (status, body) = crate::platform::fetch(LATEST).map_err(|e| format!("{e:#}"))?;
    read(status, &body)
}

/// Asks now and waits for the answer (up to 20 s); true: there was one, and `newer` tells it.
pub fn check() -> bool {
    static SAID: Mutex<String> = Mutex::new(String::new());
    let answer = ask();
    let line = match &answer {
        Ok(Some(v)) if *v > Version::ours() => format!("version {v} is out: {}", v.page()),
        Ok(Some(_)) => "this is the latest version".into(),
        Ok(None) => "no releases yet".into(),
        Err(e) => format!("no answer: {e}"),
    };
    let mut said = lock(&SAID);
    if line != *said {
        eprintln!("updates: {line}");
        *said = line;
    }
    match answer {
        Ok(v) => *lock(&UPDATES.latest) = v,
        Err(_) => return false,
    }
    true
}

/// Asks from now on, in a thread of its own; whether to is kept in `file`.
pub fn start(file: PathBuf) {
    UPDATES.remember(file);
    std::thread::spawn(|| {
        let mut last = None;
        loop {
            if UPDATES.on() && due(last, SystemTime::now()) {
                last = Some((SystemTime::now(), check()));
            }
            std::thread::sleep(Duration::from_secs(60));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_by_their_numbers() {
        let v = |s| Version::parse(s).unwrap();
        assert!(v("v0.10.0") > v("0.9.9"));
        assert!(v("1.0.0") > v("0.99.99"));
        assert!(v("0.3.1") > v("0.3.0"));
        assert_eq!(v("v0.3.0"), v("0.3.0"));
        assert_eq!(v("0.3.1").page(), "https://github.com/Jlucblu/ShowMyScreen/releases/tag/v0.3.1");
    }

    #[test]
    fn what_is_not_a_version_is_refused() {
        for s in ["", "v", "0.3", "0.3.1.2", "0.3.1-beta", "0.3.x", "latest", "+1.2.3", "1..2", "99999999999.0.0", "0.3.1/../../x"] {
            assert_eq!(Version::parse(s), None, "{s:?}");
        }
    }

    #[test]
    fn the_tag_is_read_from_the_answer() {
        let json = r#"{"url":"https://api.github.com/x","html_url":"https://evil.example/", "tag_name" : "v0.4.0","body":"Fixes"}"#;
        assert_eq!(read(200, json), Ok(Some(Version(0, 4, 0))));
        // the release's own text comes after or before: its quotes are escaped
        let json = r#"{"body":"see \"tag_name\":\"v9.9.9\"","tag_name":"v0.4.0"}"#;
        assert_eq!(read(200, json), Ok(Some(Version(0, 4, 0))));
    }

    #[test]
    fn no_release_is_an_answer_and_an_error_is_not() {
        assert_eq!(read(404, r#"{"message":"Not Found"}"#), Ok(None));
        for (status, body) in [(403, "rate limit"), (500, ""), (200, ""), (200, "{\"tag_name\":"), (200, r#"{"tag_name":"nightly"}"#)] {
            assert!(read(status, body).is_err(), "{status} {body}");
        }
    }

    #[test]
    fn asked_at_start_once_a_day_and_sooner_without_an_answer() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
        assert!(due(None, t));
        assert!(!due(Some((t, true)), t + DAY - Duration::from_secs(1)));
        assert!(due(Some((t, true)), t + DAY));
        assert!(!due(Some((t, false)), t + RETRY - Duration::from_secs(1)));
        assert!(due(Some((t, false)), t + RETRY));
        assert!(due(Some((t, true)), t - Duration::from_secs(5)), "the clock was set back");
    }

    #[test]
    fn only_a_newer_release_is_told() {
        let u = Updates::new();
        assert_eq!(u.newer(), None);
        *lock(&u.latest) = Some(Version::ours());
        assert_eq!(u.newer(), None);
        let next = Version(Version::ours().0 + 1, 0, 0);
        *lock(&u.latest) = Some(next);
        assert_eq!(u.newer(), Some(next));
        u.set(false); // no more questions by itself; what is known stays
        assert_eq!(u.newer(), Some(next));
    }

    #[test]
    fn the_choice_is_kept() {
        let f = std::env::temp_dir().join(format!("ipd-updates-{}", std::process::id()));
        let _ = std::fs::remove_file(&f);
        let u = Updates::new();
        u.remember(f.clone());
        assert!(u.on(), "on until turned off");
        u.set(false);
        let again = Updates::new();
        again.remember(f.clone());
        assert!(!again.on());
        again.set(true);
        let third = Updates::new();
        third.remember(f.clone());
        assert!(third.on());
        let _ = std::fs::remove_file(&f);
    }

    /// Goes to the network: a project with releases answers with one, ours with one or with none yet.
    #[test]
    #[ignore]
    #[cfg(target_os = "macos")]
    fn github_answers() {
        let (status, body) = crate::platform::fetch("https://api.github.com/repos/BurntSushi/ripgrep/releases/latest").unwrap();
        let tag = tag(&body).map(str::to_string);
        println!("ripgrep: {status} {tag:?}, {} bytes", body.len());
        assert_eq!(status, 200);
        assert!(Version::parse(&tag.unwrap()).is_some());
        println!("ours: {:?}", ask());
        assert!(ask().is_ok());
        assert!(crate::platform::fetch("https://no-such-host.invalid/").is_err());
    }
}
