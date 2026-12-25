//! Questions to the user on Windows: the pairing code, forgetting and disconnecting a device, updates. Each is a dialog
//! above the other windows.
use super::questions::{self, Question};
use super::windows_tray::russian;
use anyhow::{Context, Result};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use ::windows::core::{s, w, BOOL, HRESULT, HSTRING, PCWSTR};
use ::windows::Win32::Foundation::{HWND, LPARAM, S_OK, WPARAM};
use ::windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use ::windows::Win32::UI::Controls::*;
use ::windows::Win32::UI::WindowsAndMessaging::{SendMessageW, SetForegroundWindow, SetWindowPos, HWND_TOPMOST, IDCANCEL, SWP_NOMOVE, SWP_NOSIZE};

/// No answer by then is a no: the handshake gives up after 120 s (secure.rs HANDSHAKE_TIMEOUT).
const ANSWER_WITHIN: Duration = Duration::from_secs(110);
/// The button that agrees.
const YES: i32 = 100;

type Indirect = unsafe extern "system" fn(*const TASKDIALOGCONFIG, *mut i32, *mut i32, *mut BOOL) -> HRESULT;

/// Looked up rather than linked: only the comctl32 our manifest asks for has it, and a program built without the
/// manifest would not start at all.
fn indirect() -> Option<Indirect> {
    static FOUND: OnceLock<Option<Indirect>> = OnceLock::new();
    *FOUND.get_or_init(|| unsafe {
        let f = GetProcAddress(LoadLibraryW(w!("comctl32.dll")).ok()?, s!("TaskDialogIndirect"))?;
        Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Indirect>(f))
    })
}

/// Whether there can be dialogs; without them the questions stay in the terminal (secure.rs).
pub fn available() -> bool {
    indirect().is_some()
}

struct Wait<'a> {
    over: &'a AtomicBool,
    until: Instant,
}

/// Windows calls this when the dialog opens and then five times a second.
unsafe extern "system" fn told(dialog: HWND, what: u32, _: WPARAM, _: LPARAM, wait: isize) -> HRESULT {
    match TASKDIALOG_NOTIFICATIONS(what as i32) {
        TDN_CREATED => unsafe {
            // another program is in front: it would open behind that one's windows
            let _ = SetWindowPos(dialog, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
            let _ = SetForegroundWindow(dialog);
        },
        TDN_TIMER => {
            let w = unsafe { &*(wait as *const Wait) };
            if w.over.load(Ordering::SeqCst) || Instant::now() >= w.until {
                unsafe { SendMessageW(dialog, TDM_CLICK_BUTTON.0 as u32, Some(WPARAM(IDCANCEL.0 as usize)), None) };
            }
        }
        _ => {}
    }
    S_OK
}

/// Blocks until the user answers; no answer within the time, or `over` set meanwhile, is a no. `tick`: a box to tick and
/// whether it is ticked; how it was left is the second answer.
fn open(q: &Question, within: Duration, over: &AtomicBool, tick: Option<(&str, bool)>) -> Result<(bool, bool)> {
    let f = indirect().context("this Windows has no such dialogs")?;
    let (title, body, no) = (HSTRING::from(&q.title), HSTRING::from(&q.body), HSTRING::from(&q.no));
    let yes = q.yes.as_ref().map(HSTRING::from);
    let mut buttons = Vec::new();
    if let Some(y) = &yes {
        buttons.push(TASKDIALOG_BUTTON { nButtonID: YES, pszButtonText: PCWSTR(y.as_ptr()) });
    }
    buttons.push(TASKDIALOG_BUTTON { nButtonID: IDCANCEL.0, pszButtonText: PCWSTR(no.as_ptr()) });
    let wait = Wait { over, until: Instant::now() + within };
    let (label, ticked) = tick.unwrap_or_default();
    let box_text = HSTRING::from(label);
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: TDF_ALLOW_DIALOG_CANCELLATION | TDF_CALLBACK_TIMER | TDF_SIZE_TO_CONTENT | if ticked { TDF_VERIFICATION_FLAG_CHECKED } else { Default::default() },
        pszVerificationText: if tick.is_some() { PCWSTR(box_text.as_ptr()) } else { PCWSTR::null() },
        pszWindowTitle: w!("ShowMyScreen"),
        pszMainInstruction: PCWSTR(title.as_ptr()),
        pszContent: PCWSTR(body.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: IDCANCEL.0, // it may open while the user types: Return must not agree
        pfCallback: Some(told),
        lpCallbackData: &raw const wait as isize,
        ..Default::default()
    };
    // on a thread of its own: a dialog needs one without anything of COM's or another window's on it
    let config = &raw const config as usize;
    let (r, pressed, left) = std::thread::scope(|sc| {
        sc.spawn(move || {
            let (mut pressed, mut left) = (0, BOOL::from(ticked));
            let r = unsafe { f(config as *const TASKDIALOGCONFIG, &mut pressed, std::ptr::null_mut(), &mut left) };
            (r, pressed, left.as_bool())
        })
        .join()
        .unwrap_or((::windows::Win32::Foundation::E_FAIL, 0, ticked))
    });
    r.ok()?;
    Ok((pressed == YES, left))
}

/// Asks, or only tells (a question without a yes); blocks. A dialog that does not open is a no.
pub fn ask(q: &Question, over: &AtomicBool) -> bool {
    open(q, ANSWER_WITHIN, over, None).map(|a| a.0).unwrap_or_else(|e| {
        eprintln!("no dialog ({e:#}): {}", q.title); // nowhere else to see it
        false
    })
}

/// Asks about something picked in the menu; blocks until answered. Without dialogs: yes, as the menu said.
pub fn ask_menu(q: &Question) -> bool {
    !available() || ask(q, &AtomicBool::new(false))
}

/// Tells about updates, with the choice of asking once a day; blocks until answered: whether to open the release's page,
/// and the choice.
pub fn tell_update(q: &Question, daily: bool) -> (bool, bool) {
    let label = if russian() { "Проверять раз в день" } else { "Check once a day" };
    // nothing waits for this answer: the dialog may stay open for long
    open(q, Duration::from_secs(24 * 3600), &AtomicBool::new(false), Some((label, daily))).unwrap_or_else(|e| {
        eprintln!("no dialog ({e:#}): {}", q.title);
        (false, daily)
    })
}

/// show_pairing_code and ask_pairing show the code: it stays out of the log.
pub const CODE_ON_SCREEN: bool = true;

/// Asks whether to let a new iPad in, with the code to type in there; blocks until answered.
/// `over` set meanwhile (the iPad said no, or left) takes the question away.
pub fn ask_pairing(peer: &str, code: &str, over: &AtomicBool) -> bool {
    ask(&questions::pairing(peer, code, true, russian()), over)
}

static CODES: Mutex<Vec<(u32, Arc<AtomicBool>)>> = Mutex::new(Vec::new());

/// The code for an iPad that waits for it, on the screen until hide_pairing_code gets the number returned; does not
/// block. Several iPads may wait at once, each with a code of its own.
pub fn show_pairing_code(peer: &str, code: &str) -> u32 {
    static LAST: AtomicU32 = AtomicU32::new(0);
    let window = LAST.fetch_add(1, Ordering::Relaxed) + 1;
    let over = Arc::new(AtomicBool::new(false));
    super::menu::lock(&CODES).push((window, over.clone()));
    let q = questions::pairing(peer, code, false, russian());
    std::thread::spawn(move || ask(&q, &over));
    window
}

pub fn hide_pairing_code(window: u32) {
    super::menu::lock(&CODES).retain(|(w, over)| {
        if *w == window {
            over.store(true, Ordering::SeqCst);
        }
        *w != window
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opens dialogs for a moment, nothing to press: `cargo test a_question_goes_away -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn a_question_goes_away_when_the_ipad_gives_up() {
        assert!(available(), "the program has no manifest");
        let over = AtomicBool::new(false);
        let start = Instant::now();
        let yes = std::thread::scope(|sc| {
            sc.spawn(|| {
                std::thread::sleep(Duration::from_secs(2));
                over.store(true, Ordering::SeqCst);
            });
            open(&questions::pairing("iPad", "012 345", true, russian()), ANSWER_WITHIN, &over, None).unwrap().0
        });
        assert!(!yes && start.elapsed() < Duration::from_secs(4), "closed after {:?}", start.elapsed());
        let second = |q: &Question, tick| open(q, Duration::from_secs(1), &AtomicBool::new(false), tick).unwrap();
        assert!(!second(&questions::forgetting("iPad", russian()), None).0, "nobody answers");
        for on in [true, false] {
            assert_eq!(second(&questions::update(Some("9.9.9"), true, russian()), Some(("Check once a day", on))), (false, on), "the box stays as it was");
        }
    }
}
