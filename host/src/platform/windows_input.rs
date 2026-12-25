//! Touches, the wheel, shortcuts and text from the iPad as Windows takes them (SendInput). What does not need the
//! system is worked out in functions the Mac tests too; `system` posts the result.
use super::{MouseButton, ScrollPhase};

/// Scan codes with E0 before them.
const E0: u32 = 0xE000;

/// USB HID usage (page 7) → scan code, the key's place on the keyboard: a shortcut then works in any layout.
pub fn scan_code(hid: u16) -> Option<u32> {
    const LETTERS: [u32; 26] = [30, 48, 46, 32, 18, 33, 34, 35, 23, 36, 37, 38, 50, 49, 24, 25, 16, 19, 31, 20, 22, 47, 17, 45, 21, 44];
    const F_KEYS: [u32; 12] = [59, 60, 61, 62, 63, 64, 65, 66, 67, 68, 87, 88];
    Some(match hid {
        0x04..=0x1D => LETTERS[(hid - 0x04) as usize],
        0x1E..=0x27 => (hid - 0x1E) as u32 + 2, // 1…9, 0
        0x28 => ENTER,
        0x29 => 0x01, // Esc
        0x2A => BACKSPACE,
        0x2B => TAB,
        0x2C => 0x39, // Space
        0x2D => 0x0C, // -
        0x2E => 0x0D, // =
        0x2F => 0x1A, // [
        0x30 => 0x1B, // ]
        0x31 => 0x2B, // \
        0x33 => 0x27, // ;
        0x34 => 0x28, // '
        0x35 => 0x29, // `
        0x36 => 0x33, // ,
        0x37 => 0x34, // .
        0x38 => 0x35, // /
        0x3A..=0x45 => F_KEYS[(hid - 0x3A) as usize],
        0x4A => E0 | 0x47, // Home
        0x4B => E0 | 0x49, // Page Up
        0x4C => DELETE,
        0x4D => E0 | 0x4F, // End
        0x4E => E0 | 0x51, // Page Down
        0x4F => E0 | 0x4D, // Right
        0x50 => E0 | 0x4B, // Left
        0x51 => E0 | 0x50, // Down
        0x52 => E0 | 0x48, // Up
        _ => return None,
    })
}

const ENTER: u32 = 0x1C;
const BACKSPACE: u32 = 0x0E;
const TAB: u32 = 0x0F;
const DELETE: u32 = E0 | 0x53;

pub fn modifier_scan_code(bit: u8) -> u32 {
    match bit {
        1 => 0x1D,      // left Ctrl
        2 => 0x2A,      // left Shift
        4 => 0x38,      // left Alt
        _ => E0 | 0x5B, // left Win
    }
}

/// The iPad's three-finger swipes arrive as macOS shortcuts (Ctrl+arrows: desktops, Mission Control, App
/// Exposé); these are Windows' own for the same. (Ctrl+arrow typed on the iPad's keyboard bar maps too.)
pub fn shortcut(hid: u16, mods: u8) -> (Option<u16>, u8) {
    match (hid, mods) {
        (0x50 | 0x4F, 1) => (Some(hid), 1 | 8), // Ctrl+← / → → Win+Ctrl+← / →: the desktop beside
        (0x52, 1) => (Some(0x2B), 8),           // Ctrl+↑ → Win+Tab: Task View
        (0x51, 1) => (Some(0x07), 8),           // Ctrl+↓ → Win+D: the desktop, as three fingers down on a touchpad
        other => (Some(other.0), other.1),
    }
}

#[derive(Debug, PartialEq)]
pub enum Typed {
    /// a UTF-16 unit, typed as it is whatever the layout
    Unit(u16),
    /// a key by its scan code: programs wait for the key, not for the character
    Key(u32),
}

pub fn typed(text: &str) -> Vec<Typed> {
    let mut out = Vec::new();
    for c in text.chars() {
        match c {
            '\n' | '\r' => out.push(Typed::Key(ENTER)),
            '\t' => out.push(Typed::Key(TAB)),
            '\u{8}' => out.push(Typed::Key(BACKSPACE)),
            '\u{7f}' => out.push(Typed::Key(DELETE)),
            _ if (c as u32) < 0x20 => {}
            _ => out.extend(c.encode_utf16(&mut [0; 2]).iter().map(|&u| Typed::Unit(u))),
        }
    }
    out
}

/// A pixel of the desktop as SendInput counts it: 0..=65535 over all the screens together (`start`, `len`), the
/// middle of the pixel, so rounding never lands on the one beside.
pub fn absolute(px: i32, start: i32, len: i32) -> i32 {
    let len = len.max(1) as i64;
    let at = (px as i64 - start as i64).clamp(0, len - 1);
    (((2 * at + 1) << 15) / len) as i32
}

/// The wheel's way from the way of the content, with what is too little for a step kept for later.
#[derive(Default)]
pub struct Wheel {
    left: (f64, f64),
}

/// One notch of a wheel is 120 and moves a page by about this many points.
const NOTCH_POINTS: f64 = 100.0;

impl Wheel {
    /// Content moved by dx, dy points (dy > 0: down). Returns the horizontal and the vertical wheel.
    pub fn turn(&mut self, dx: f64, dy: f64, phase: ScrollPhase) -> (i32, i32) {
        if phase == ScrollPhase::Began {
            self.left = (0.0, 0.0);
        }
        // the horizontal wheel counts to the right, which moves the content to the left
        let (x, y) = (self.left.0 - dx * 120.0 / NOTCH_POINTS, self.left.1 + dy * 120.0 / NOTCH_POINTS);
        self.left = (x.fract(), y.fract());
        (x.trunc() as i32, y.trunc() as i32)
    }
}

/// Double taps: Windows takes two presses for a double click only within 4 pixels, and a finger does not hit so
/// well. A second press close by lands on the first one's place and stays there until the finger really moves.
#[derive(Default)]
pub struct Taps {
    last: Option<(MouseButton, u64, (i32, i32))>,
    pinned: Option<(i32, i32)>,
}

impl Taps {
    /// Where a press at `at` goes; `within_us`: Windows' double-click time; `reach`: how far a finger may miss.
    pub fn down(&mut self, b: MouseButton, at: (i32, i32), now_us: u64, within_us: u64, reach: i32) -> (i32, i32) {
        self.pinned = match self.last {
            Some((lb, t, p)) if lb == b && now_us.saturating_sub(t) < within_us && near(p, at, reach) => Some(p),
            _ => None,
        };
        let p = self.pinned.unwrap_or(at);
        self.last = Some((b, now_us, p));
        p
    }

    /// Where a move goes while a button may be held.
    pub fn moved(&mut self, at: (i32, i32), reach: i32) -> (i32, i32) {
        self.pinned = self.pinned.filter(|&p| near(p, at, reach));
        self.pinned.unwrap_or(at)
    }

    pub fn up(&mut self, at: (i32, i32), reach: i32) -> (i32, i32) {
        let p = self.moved(at, reach);
        self.pinned = None;
        p
    }
}

fn near(a: (i32, i32), b: (i32, i32), reach: i32) -> bool {
    (a.0 - b.0).abs() <= reach && (a.1 - b.1).abs() <= reach
}

#[cfg(windows)]
pub use system::Input;

#[cfg(windows)]
mod system {
    use super::*;
    use crate::platform::{letterbox, move_across, now_us, PointerAction, ScreenRect};
    use ::windows::core::BOOL;
    use ::windows::Win32::Foundation::{LPARAM, POINT, RECT};
    use ::windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, MonitorFromPoint, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST};
    use ::windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    use ::windows::Win32::UI::Input::KeyboardAndMouse::*;
    use ::windows::Win32::UI::WindowsAndMessaging::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    /// Posts the input of one stream.
    #[derive(Default)]
    pub struct Input {
        taps: Mutex<Taps>,
        wheel: Mutex<Wheel>,
        /// where trackpad moves have brought the cursor, not rounded (small moves add up)
        cursor: Mutex<Option<(f64, f64)>>,
        refused: AtomicBool,
    }

    fn mouse(dx: i32, dy: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
        INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: data as u32, dwFlags: flags, ..Default::default() } } }
    }

    fn key(scan: u16, flags: KEYBD_EVENT_FLAGS, down: bool) -> INPUT {
        let flags = if down { flags } else { flags | KEYEVENTF_KEYUP };
        INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wScan: scan, dwFlags: flags, ..Default::default() } } }
    }

    fn scan(code: u32, down: bool) -> INPUT {
        let extended = if code & E0 == E0 { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
        key((code & 0xff) as u16, KEYEVENTF_SCANCODE | extended, down)
    }

    fn move_to((x, y): (i32, i32)) -> INPUT {
        let m = |i| unsafe { GetSystemMetrics(i) };
        let x = absolute(x, m(SM_XVIRTUALSCREEN), m(SM_CXVIRTUALSCREEN));
        let y = absolute(y, m(SM_YVIRTUALSCREEN), m(SM_CYVIRTUALSCREEN));
        mouse(x, y, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK)
    }

    fn press(b: MouseButton, down: bool) -> INPUT {
        // for the left-handed Windows swaps the buttons after this point: a touch stays the main one
        let b = match b {
            MouseButton::Left if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 => MouseButton::Right,
            MouseButton::Right if unsafe { GetSystemMetrics(SM_SWAPBUTTON) } != 0 => MouseButton::Left,
            b => b,
        };
        mouse(0, 0, 0, match (b, down) {
            (MouseButton::Left, true) => MOUSEEVENTF_LEFTDOWN,
            (MouseButton::Left, false) => MOUSEEVENTF_LEFTUP,
            (MouseButton::Right, true) => MOUSEEVENTF_RIGHTDOWN,
            (MouseButton::Right, false) => MOUSEEVENTF_RIGHTUP,
            (MouseButton::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
            (MouseButton::Middle, false) => MOUSEEVENTF_MIDDLEUP,
        })
    }

    /// Pixels in a point on a screen (1.5 at a scale of 150 %).
    fn scale(screen: ScreenRect) -> f64 {
        let middle = POINT { x: (screen.0 + screen.2 / 2.0) as i32, y: (screen.1 + screen.3 / 2.0) as i32 };
        let (mut x, mut y) = (0, 0);
        let _ = unsafe { GetDpiForMonitor(MonitorFromPoint(middle, MONITOR_DEFAULTTONEAREST), MDT_EFFECTIVE_DPI, &mut x, &mut y) };
        x.max(96) as f64 / 96.0
    }

    pub fn cursor() -> Option<(i32, i32)> {
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p) }.ok().map(|_| (p.x, p.y))
    }

    fn screens() -> Vec<ScreenRect> {
        unsafe extern "system" fn add(_: HMONITOR, _: HDC, r: *mut RECT, out: LPARAM) -> BOOL {
            let r = unsafe { *r };
            let out = unsafe { &mut *(out.0 as *mut Vec<ScreenRect>) };
            out.push((r.left as f64, r.top as f64, (r.right - r.left) as f64, (r.bottom - r.top) as f64));
            true.into()
        }
        let mut out: Vec<ScreenRect> = Vec::new();
        let _ = unsafe { EnumDisplayMonitors(None, None, Some(add), LPARAM(&mut out as *mut _ as isize)) };
        out
    }

    impl Input {
        fn send(&self, events: &[INPUT]) {
            if events.is_empty() {
                return;
            }
            let ok = unsafe { SendInput(events, size_of::<INPUT>() as i32) } as usize == events.len();
            if !ok && !self.refused.swap(true, Ordering::Relaxed) {
                eprintln!("input: Windows refused it (the lock screen or an administrator prompt?)");
            } else if ok {
                self.refused.store(false, Ordering::Relaxed);
            }
        }

        /// x, y: fractions of the iPad's screen (`view`), which shows `screen` whole.
        pub fn pointer(&self, action: PointerAction, button: MouseButton, x: f64, y: f64, view: (u32, u32), screen: ScreenRect) {
            let (l, t, w, h) = screen;
            if w < 1.0 || h < 1.0 {
                return; // nothing shown yet
            }
            let (x, y) = letterbox(x, y, view.0, view.1, w, h);
            let at = ((l + x * w).min(l + w - 1.0) as i32, (t + y * h).min(t + h - 1.0) as i32);
            let reach = (12.0 * scale(screen)) as i32; // as on a Mac; more would join taps on small keys side by side
            let mut taps = self.taps.lock().unwrap_or_else(|e| e.into_inner());
            match action {
                PointerAction::Move => self.send(&[move_to(taps.moved(at, reach))]),
                PointerAction::Down => {
                    let within = unsafe { GetDoubleClickTime() } as u64 * 1000;
                    self.send(&[move_to(taps.down(button, at, now_us(), within, reach)), press(button, true)]);
                }
                PointerAction::Up => self.send(&[move_to(taps.up(at, reach)), press(button, false)]),
            }
        }

        /// Trackpad: dx, dy are fractions of `screen`; the cursor goes over all the screens, without Windows'
        /// own acceleration on top of the iPad's.
        pub fn pointer_rel(&self, action: PointerAction, button: MouseButton, dx: f64, dy: f64, screen: ScreenRect) {
            let mut events = Vec::new();
            if dx != 0.0 || dy != 0.0 {
                let Some((cx, cy)) = cursor() else { return };
                let mut all = vec![screen];
                all.extend(screens().into_iter().filter(|s| *s != screen));
                let mut kept = self.cursor.lock().unwrap_or_else(|e| e.into_inner());
                // our own place, unless something else moved the cursor
                let p = match *kept {
                    Some(q) if (q.0 - cx as f64).abs() < 2.0 && (q.1 - cy as f64).abs() < 2.0 => q,
                    _ => (cx as f64, cy as f64),
                };
                let q = move_across(&all, p, (dx * screen.2, dy * screen.3));
                *kept = Some(q);
                events.push(move_to((q.0.floor() as i32, q.1.floor() as i32)));
            }
            match action {
                PointerAction::Move => {}
                PointerAction::Down => events.push(press(button, true)),
                PointerAction::Up => events.push(press(button, false)),
            }
            self.send(&events);
        }

        pub fn scroll(&self, dx: f64, dy: f64, phase: ScrollPhase, screen: ScreenRect) {
            let k = scale(screen);
            let (h, v) = self.wheel.lock().unwrap_or_else(|e| e.into_inner()).turn(dx * screen.2 / k, dy * screen.3 / k, phase);
            let mut events = Vec::new();
            if v != 0 {
                events.push(mouse(0, 0, v, MOUSEEVENTF_WHEEL));
            }
            if h != 0 {
                events.push(mouse(0, 0, h, MOUSEEVENTF_HWHEEL));
            }
            self.send(&events);
        }

        pub fn key(&self, code: u32, down: bool) {
            self.send(&[scan(code, down)]);
        }

        pub fn text(&self, text: &str) {
            let events: Vec<INPUT> = typed(text)
                .into_iter()
                .flat_map(|t| match t {
                    Typed::Unit(u) => [key(u, KEYEVENTF_UNICODE, true), key(u, KEYEVENTF_UNICODE, false)],
                    Typed::Key(c) => [scan(c, true), scan(c, false)],
                })
                .collect();
            self.send(&events); // in one piece: nothing gets between the letters
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// On the Windows machine: cargo test the_cursor_goes_where_it_is_told -- --ignored --nocapture
        /// Moves the mouse pointer for a moment and puts it back; presses nothing.
        #[test]
        #[ignore = "moves the real mouse pointer"]
        fn the_cursor_goes_where_it_is_told() {
            let (w, h) = crate::platform::mirror_shape().expect("a screen"); // real pixels from here on
            let screen = (0.0, 0.0, w, h);
            let all = screens();
            println!("screens: {all:?}, scale {}", scale(screen));
            assert!(all.contains(&screen), "the main screen is among them");
            let before = cursor().unwrap();
            let input = Input::default();
            let view = (w as u32, h as u32);
            for (x, y) in [(0.0, 0.0), (0.25, 0.75), (0.5, 0.5), (1.0, 1.0)] {
                input.pointer(PointerAction::Move, MouseButton::Left, x, y, view, screen);
                std::thread::sleep(std::time::Duration::from_millis(100));
                let want = ((x * w).min(w - 1.0) as i32, (y * h).min(h - 1.0) as i32);
                assert_eq!(cursor(), Some(want));
            }
            input.pointer(PointerAction::Move, MouseButton::Left, 0.5, 0.5, view, screen);
            for _ in 0..10 {
                input.pointer_rel(PointerAction::Move, MouseButton::Left, 10.5 / w, 0.0, screen);
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            let moved = cursor().unwrap().0 - (w * 0.5) as i32;
            input.send(&[move_to(before)]);
            assert!((104..=106).contains(&moved), "ten moves of 10.5 pixels went {moved}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::{press, Keys};
    use std::cell::RefCell;
    use MouseButton::*;

    #[test]
    fn every_pixel_is_hit_exactly() {
        // Windows gets the pixel back as value * len / 65536
        for (start, len) in [(0, 1920), (0, 2560), (-2560, 6400), (-1080, 3000), (0, 7680), (0, 1)] {
            for px in start..start + len {
                let v = absolute(px, start, len);
                assert!((0..=65535).contains(&v));
                assert_eq!(start as i64 + (v as i64 * len as i64) / 65536, px as i64);
            }
        }
        assert_eq!(absolute(-5, 0, 100), absolute(0, 0, 100));
        assert_eq!(absolute(500, 0, 100), absolute(99, 0, 100));
    }

    #[derive(Default)]
    struct Rec(RefCell<Vec<(u32, bool)>>);
    impl Keys for Rec {
        fn key_code(&self, hid: u16) -> Option<u32> {
            scan_code(hid)
        }
        fn modifier_code(&self, bit: u8) -> u32 {
            modifier_scan_code(bit)
        }
        fn key_event(&self, code: u32, down: bool, _held: u8) {
            self.0.borrow_mut().push((code, down));
        }
        fn shortcut(&self, hid: u16, mods: u8) -> (Option<u16>, u8) {
            shortcut(hid, mods)
        }
    }

    fn pressed(hid: u16, mods: u8) -> Vec<(u32, bool)> {
        let r = Rec::default();
        press(&r, hid, mods);
        r.0.into_inner()
    }

    #[test]
    fn shortcuts_go_by_the_keys_place() {
        assert_eq!(pressed(0x06, 1), [(0x1D, true), (0x2E, true), (0x2E, false), (0x1D, false)]); // Ctrl+C
        assert_eq!(pressed(0x2B, 4), [(0x38, true), (0x0F, true), (0x0F, false), (0x38, false)]); // Alt+Tab
        assert_eq!(pressed(0x4C, 0), [(0xE053, true), (0xE053, false)]); // Delete, not the number pad's
        assert_eq!(scan_code(0x27), Some(0x0B)); // 0
        assert_eq!(scan_code(0x45), Some(0x58)); // F12
        assert_eq!(scan_code(0x53), None);
    }

    #[test]
    fn three_finger_swipes_do_what_windows_has() {
        let (ctrl, win) = (0x1D, 0xE05B);
        assert_eq!(pressed(0x50, 1), [(ctrl, true), (win, true), (0xE04B, true), (0xE04B, false), (win, false), (ctrl, false)]);
        assert_eq!(pressed(0x52, 1), [(win, true), (0x0F, true), (0x0F, false), (win, false)]); // Task View
        assert_eq!(pressed(0x51, 1), [(win, true), (0x20, true), (0x20, false), (win, false)]); // the desktop
        assert_eq!(shortcut(0x50, 3), (Some(0x50), 3), "Ctrl+Shift+← still selects a word");
    }

    #[test]
    fn text_is_typed_as_characters_but_enter_is_a_key() {
        assert_eq!(typed("aЖ\n"), [Typed::Unit(0x61), Typed::Unit(0x416), Typed::Key(ENTER)]);
        assert_eq!(typed("😀"), [Typed::Unit(0xD83D), Typed::Unit(0xDE00)]);
        assert_eq!(typed("\t\u{8}\u{1}"), [Typed::Key(TAB), Typed::Key(BACKSPACE)]);
    }

    #[test]
    fn slow_scrolling_adds_up_and_goes_the_right_way() {
        let mut w = Wheel::default();
        assert_eq!(w.turn(0.0, 100.0, ScrollPhase::Changed), (0, 120), "content down: the wheel away from you");
        assert_eq!(w.turn(100.0, 0.0, ScrollPhase::Changed), (-120, 0), "content right: the wheel to the left");
        let sum: i32 = (0..100).map(|_| w.turn(0.0, -0.25, ScrollPhase::Changed).1).sum();
        assert!((-30..=-29).contains(&sum), "{sum}");
        w.turn(0.0, 0.8, ScrollPhase::Changed);
        assert_eq!(w.turn(0.0, 0.5, ScrollPhase::Began), (0, 0), "a new gesture starts from nothing");
    }

    #[test]
    fn a_double_tap_lands_on_one_place() {
        let mut t = Taps::default();
        assert_eq!(t.down(Left, (100, 100), 0, 500_000, 20), (100, 100));
        assert_eq!(t.up((101, 100), 20), (101, 100));
        assert_eq!(t.down(Left, (112, 91), 200_000, 500_000, 20), (100, 100), "close and quick: the first one's place");
        assert_eq!(t.moved((113, 92), 20), (100, 100), "a finger's tremble is no drag");
        assert_eq!(t.up((113, 92), 20), (100, 100));
        assert_eq!(t.moved((113, 92), 20), (113, 92), "then the cursor is free");
    }

    #[test]
    fn other_presses_stay_where_they_are() {
        let mut t = Taps::default();
        t.down(Left, (100, 100), 0, 500_000, 20);
        assert_eq!(t.down(Left, (105, 100), 600_000, 500_000, 20), (105, 100), "too late");
        assert_eq!(t.down(Left, (150, 100), 700_000, 500_000, 20), (150, 100), "too far");
        assert_eq!(t.down(Right, (151, 100), 800_000, 500_000, 20), (151, 100), "another button");
        t.down(Left, (10, 10), 900_000, 500_000, 20);
        t.down(Left, (12, 10), 1_000_000, 500_000, 20);
        assert_eq!(t.moved((60, 10), 20), (60, 10), "a drag after the second tap follows the finger");
        assert_eq!(t.moved((12, 10), 20), (12, 10), "also back to where it began");
    }
}
