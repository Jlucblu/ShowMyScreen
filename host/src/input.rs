//! Input from the client over UDP (network sessions), merged with what still comes over TCP.
//! See "UDP input" in PROTOCOL.md.
//!
//! Pointer moves ride UDP because one lost TCP segment holds every move behind it for a retransmission
//! (100–500 ms on the iPad's Wi-Fi): the cursor stalls, then jumps. A lost move does not matter, the next
//! one carries the newer position. Button presses must not get lost or doubled, so each has a number:
//! the client repeats its last presses in every datagram and also sends them over TCP; whichever copy
//! comes first is applied, the others are ignored.
use crate::platform::{MouseButton, PointerAction};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Mutex;

/// Datagram bodies from the client.
pub const KIND_INPUT: u8 = 0x21;
pub const KIND_SHOWN: u8 = 0x22;
pub const KIND_NACK: u8 = 0x23;
/// u32 frame id · u32 client ms: the frame went to the display then (for clients told so by INPUT_UDP)
pub const KIND_SHOWN_AT: u8 = 0x24;
/// empty: the client's UDP reaches the host (sent as UDP starts, until INPUT_UDP comes; any datagram does)
#[allow(dead_code)] // only its arrival matters
pub const KIND_PROBE: u8 = 0x25;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cmd {
    Pointer(PointerAction, MouseButton, f64, f64),
    /// trackpad (POINTER_REL): a move by dx, dy (fractions of the screen shown) or a press where the cursor is
    Rel(PointerAction, MouseButton, f64, f64),
}

#[derive(Default)]
pub struct InputMerge {
    /// newest datagram seq whose position was applied
    last_seq: Option<u64>,
    /// number of the last press / release applied
    applied: Option<u16>,
}

fn coord(b: &[u8]) -> f64 {
    u16::from_be_bytes([b[0], b[1]]) as f64 / 65535.0
}

fn button(b: u8) -> MouseButton {
    match b {
        1 => MouseButton::Right,
        2 => MouseButton::Middle,
        _ => MouseButton::Left,
    }
}

impl InputMerge {
    fn newer(&self, n: u16) -> bool {
        self.applied.is_none_or(|a| (n.wrapping_sub(a) as i16) > 0)
    }

    /// An INPUT body (after the kind byte): u16 x · u16 y · u32 client ms · u8 n ·
    /// n × (u16 number · u8 action (1 down, 2 up) · u8 button · u16 x · u16 y), oldest first.
    /// Returns the client's send time for the touch-path meter when the position was new.
    pub fn datagram(&mut self, seq: u64, p: &[u8], out: &mut Vec<Cmd>) -> Option<u32> {
        if p.len() < 9 {
            return None;
        }
        let n = p[8] as usize;
        let presses = p.get(9..9 + 8 * n)?;
        // presses first: they carry their own position, and a late datagram may still bring one
        for t in presses.chunks_exact(8) {
            let num = u16::from_be_bytes([t[0], t[1]]);
            let action = match t[2] {
                1 => PointerAction::Down,
                2 => PointerAction::Up,
                _ => continue,
            };
            if self.newer(num) {
                self.applied = Some(num);
                out.push(Cmd::Pointer(action, button(t[3]), coord(&t[4..6]), coord(&t[6..8])));
            }
        }
        if self.last_seq.is_some_and(|s| seq <= s) {
            return None; // reordered or repeated: an older position
        }
        self.last_seq = Some(seq);
        out.push(Cmd::Pointer(PointerAction::Move, MouseButton::Left, coord(&p[0..2]), coord(&p[2..4])));
        Some(u32::from_be_bytes([p[4], p[5], p[6], p[7]]))
    }

    /// A POINTER over TCP; `number` is the press number newer clients append. False: already applied.
    pub fn tcp(&mut self, action: PointerAction, number: Option<u16>) -> bool {
        match (action, number) {
            (PointerAction::Move, _) | (_, None) => true,
            (_, Some(n)) => {
                if !self.newer(n) {
                    return false;
                }
                self.applied = Some(n);
                true
            }
        }
    }
}

/// Pointer input from both paths (the TCP reader, the UDP input thread) on its way to the system, in one
/// order. The merge decides what is new and queues it under one lock: a release that won on one path can
/// no longer overtake the press that won on the other and leave the button held down. One thread posts
/// the queue (`post`), so neither reader waits for the system's event calls.
pub struct PointerPath {
    inner: Mutex<(InputMerge, Sender<Cmd>, Vec<Cmd>)>,
}

impl PointerPath {
    pub fn new() -> (Self, Receiver<Cmd>) {
        let (tx, rx) = channel();
        (PointerPath { inner: Mutex::new((InputMerge::default(), tx, Vec::new())) }, rx)
    }

    /// An INPUT datagram: queues what is new. Returns the client's send time of a new position (as
    /// `InputMerge::datagram`) and whether a release was queued.
    pub fn datagram(&self, seq: u64, p: &[u8]) -> (Option<u32>, bool) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let (merge, tx, out) = &mut *g;
        out.clear();
        let sent = merge.datagram(seq, p, out);
        let released = out.iter().any(|c| matches!(c, Cmd::Pointer(PointerAction::Up, ..)));
        for c in out.drain(..) {
            let _ = tx.send(c);
        }
        (sent, released)
    }

    /// A POINTER over TCP: queued unless its UDP copy came first. False: already applied.
    /// A POINTER_REL (trackpad, TCP only): queued in order with everything else.
    pub fn rel(&self, action: PointerAction, button: MouseButton, dx: f64, dy: f64) {
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let _ = g.1.send(Cmd::Rel(action, button, dx, dy));
    }

    pub fn tcp(&self, action: PointerAction, button: MouseButton, x: f64, y: f64, number: Option<u16>) -> bool {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let (merge, tx, _) = &mut *g;
        if !merge.tcp(action, number) {
            return false;
        }
        let _ = tx.send(Cmd::Pointer(action, button, x, y));
        true
    }
}

/// The buttons a session holds down and where the pointer is, for every platform: what is pressed must
/// be released, also when the session ends mid-drag (the platform's pipeline may live on after it).
#[derive(Default)]
pub struct Held {
    /// 1 << button: Left 0, Right 1, Middle 2
    buttons: u8,
    at: (f64, f64),
    /// the platform moves its cursor by itself (Stream::relative_pointer); otherwise trackpad moves are
    /// turned into positions from `at`
    relative: bool,
    /// the last command was a trackpad one: release where the cursor is, without moving it
    last_rel: bool,
    /// view only (session::INPUT_LOCK): moves and presses are dropped
    locked: bool,
}

const BUTTONS: [MouseButton; 3] = [MouseButton::Left, MouseButton::Right, MouseButton::Middle];

fn bit(b: MouseButton) -> u8 {
    1 << BUTTONS.iter().position(|&x| x == b).unwrap_or(0)
}

impl Held {
    pub fn relative() -> Self {
        Held { relative: true, ..Default::default() }
    }

    /// Passes a command on to `post`; a release of a button that is not held is dropped.
    pub fn pass(&mut self, c: Cmd, mut post: impl FnMut(Cmd)) {
        let (action, button, c) = match c {
            Cmd::Pointer(a, b, x, y) => {
                self.at = (x, y);
                self.last_rel = false;
                (a, b, c)
            }
            Cmd::Rel(a, b, ..) if self.relative => {
                self.last_rel = true;
                (a, b, c)
            }
            Cmd::Rel(a, b, dx, dy) => {
                self.at = ((self.at.0 + dx).clamp(0.0, 1.0), (self.at.1 + dy).clamp(0.0, 1.0));
                self.last_rel = false;
                (a, b, Cmd::Pointer(a, b, self.at.0, self.at.1))
            }
        };
        if self.locked && action != PointerAction::Up {
            return;
        }
        match action {
            PointerAction::Down => self.buttons |= bit(button),
            PointerAction::Up if self.buttons & bit(button) == 0 => return,
            PointerAction::Up => self.buttons &= !bit(button),
            PointerAction::Move => {}
        }
        post(c);
    }

    /// View only on or off; turning it on releases what is held (a drag must not stay pressed).
    pub fn set_locked(&mut self, on: bool, post: impl FnMut(Cmd)) {
        if on && !self.locked {
            self.release_all(post);
        }
        self.locked = on;
    }

    /// Releases every button still held, where the pointer is.
    pub fn release_all(&mut self, mut post: impl FnMut(Cmd)) {
        for b in BUTTONS {
            if self.buttons & bit(b) != 0 {
                post(if self.last_rel {
                    Cmd::Rel(PointerAction::Up, b, 0.0, 0.0)
                } else {
                    Cmd::Pointer(PointerAction::Up, b, self.at.0, self.at.1)
                });
            }
        }
        self.buttons = 0;
    }
}

/// Posts the queued pointer input to the system until the session ends (`alive` false), then releases
/// the buttons it left held down.
pub fn post(rx: Receiver<Cmd>, stream: &dyn crate::platform::Stream, alive: &std::sync::atomic::AtomicBool) {
    use std::sync::mpsc::RecvTimeoutError;
    let mut held = if stream.relative_pointer() { Held::relative() } else { Held::default() };
    let to_system = |c: Cmd| match c {
        Cmd::Pointer(a, b, x, y) => stream.pointer(a, b, x, y),
        Cmd::Rel(a, b, dx, dy) => stream.pointer_rel(a, b, dx, dy),
    };
    while alive.load(std::sync::atomic::Ordering::SeqCst) {
        let got = rx.recv_timeout(std::time::Duration::from_millis(100));
        held.set_locked(crate::session::INPUT_LOCK.locked(), to_system);
        match got {
            Ok(c) => held.pass(c, to_system),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    held.release_all(to_system);
}

#[cfg(test)]
mod tests {
    use super::*;
    use MouseButton::*;
    use PointerAction::*;

    /// x, y in 0..=65535; presses as (number, action 1/2, button, x, y)
    fn body(x: u16, y: u16, ms: u32, presses: &[(u16, u8, u8, u16, u16)]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&x.to_be_bytes());
        b.extend_from_slice(&y.to_be_bytes());
        b.extend_from_slice(&ms.to_be_bytes());
        b.push(presses.len() as u8);
        for &(n, a, btn, px, py) in presses {
            b.extend_from_slice(&n.to_be_bytes());
            b.push(a);
            b.push(btn);
            b.extend_from_slice(&px.to_be_bytes());
            b.extend_from_slice(&py.to_be_bytes());
        }
        b
    }

    fn run(m: &mut InputMerge, seq: u64, b: &[u8]) -> Vec<Cmd> {
        let mut out = Vec::new();
        m.datagram(seq, b, &mut out);
        out
    }

    /// the bytes client/tests/test_input.c checks the iPad writes
    #[test]
    fn client_layout() {
        let b = [0xFF, 0xFF, 0x80, 0x00, 0x01, 0x02, 0x03, 0x04, 1, 0x00, 0x07, 1, 1, 0x01, 0x02, 0x03, 0x04];
        let mut m = InputMerge::default();
        let mut out = Vec::new();
        assert_eq!(m.datagram(1, &b, &mut out), Some(0x01020304));
        assert_eq!(
            out,
            vec![
                Cmd::Pointer(Down, Right, 0x0102 as f64 / 65535.0, 0x0304 as f64 / 65535.0),
                Cmd::Pointer(Move, Left, 1.0, 0x8000 as f64 / 65535.0),
            ]
        );
        assert!(!m.tcp(Down, Some(7)));
    }

    /// Both paths at once, as the TCP reader and the UDP thread: every press reaches the system once and
    /// in its number's order (a release that overtook its press left the button held down).
    #[test]
    fn presses_from_both_paths_reach_the_system_in_order() {
        let (path, rx) = PointerPath::new();
        const N: u16 = 3000;
        std::thread::scope(|sc| {
            sc.spawn(|| {
                for n in 1..=N {
                    let a = if n % 2 == 1 { 1 } else { 2 };
                    path.datagram(n as u64, &body(0, 0, 0, &[(n, a, 0, n, 0)]));
                }
            });
            sc.spawn(|| {
                for n in 1..=N {
                    let a = if n % 2 == 1 { Down } else { Up };
                    path.tcp(a, Left, n as f64 / 65535.0, 0.0, Some(n));
                }
            });
        });
        let presses: Vec<u16> = rx
            .try_iter()
            .filter_map(|c| match c {
                Cmd::Pointer(Down | Up, _, x, _) => Some((x * 65535.0).round() as u16),
                _ => None,
            })
            .collect();
        assert_eq!(presses, (1..=N).collect::<Vec<_>>());
    }

    fn feed(h: &mut Held, cmds: &[Cmd]) -> Vec<Cmd> {
        let mut out = Vec::new();
        for &c in cmds {
            h.pass(c, |c| out.push(c));
        }
        out
    }

    #[test]
    fn buttons_held_at_the_end_are_released_where_the_pointer_is() {
        let mut h = Held::default();
        let out = feed(&mut h, &[Cmd::Pointer(Down, Left, 0.1, 0.1), Cmd::Pointer(Down, Right, 0.1, 0.1), Cmd::Pointer(Move, Left, 0.5, 0.6)]);
        assert_eq!(out.len(), 3);
        let mut end = Vec::new();
        h.release_all(|c| end.push(c));
        assert_eq!(end, vec![Cmd::Pointer(Up, Left, 0.5, 0.6), Cmd::Pointer(Up, Right, 0.5, 0.6)]);
        let mut again = Vec::new();
        h.release_all(|c| again.push(c));
        assert!(again.is_empty());
    }

    #[test]
    fn without_a_relative_pointer_the_trackpad_moves_from_the_last_place() {
        let mut h = Held::default(); // the platform takes only absolute positions
        let out = feed(
            &mut h,
            &[Cmd::Pointer(Move, Left, 0.5, 0.5), Cmd::Rel(Move, Left, 0.1, -0.2), Cmd::Rel(Down, Left, 0.0, 0.0), Cmd::Rel(Move, Left, 0.6, 0.0)],
        );
        let near = |c: Cmd, a: PointerAction, x: f64, y: f64| match c {
            Cmd::Pointer(ca, Left, cx, cy) => ca == a && (cx - x).abs() < 1e-9 && (cy - y).abs() < 1e-9,
            _ => false,
        };
        assert!(near(out[1], Move, 0.6, 0.3));
        assert!(near(out[2], Down, 0.6, 0.3), "a tap clicks where the cursor is");
        assert!(near(out[3], Move, 1.0, 0.3), "the cursor stays on the screen");
        let mut end = Vec::new();
        h.release_all(|c| end.push(c));
        assert!(near(end[0], Up, 1.0, 0.3));
    }

    #[test]
    fn a_relative_pointer_gets_the_moves_and_the_last_release() {
        let mut h = Held::relative();
        let out = feed(&mut h, &[Cmd::Rel(Down, Left, 0.0, 0.0), Cmd::Rel(Move, Left, 0.1, 0.1)]);
        assert_eq!(out, vec![Cmd::Rel(Down, Left, 0.0, 0.0), Cmd::Rel(Move, Left, 0.1, 0.1)]);
        let mut end = Vec::new();
        h.release_all(|c| end.push(c));
        assert_eq!(end, vec![Cmd::Rel(Up, Left, 0.0, 0.0)], "released where the cursor is, not moved");
        assert!(feed(&mut h, &[Cmd::Rel(Up, Left, 0.0, 0.0)]).is_empty());
    }

    #[test]
    fn view_only_releases_what_is_held_and_drops_the_rest() {
        let mut h = Held::default();
        assert_eq!(feed(&mut h, &[Cmd::Pointer(Down, Left, 0.2, 0.2)]).len(), 1);
        let mut end = Vec::new();
        h.set_locked(true, |c| end.push(c));
        assert_eq!(end, vec![Cmd::Pointer(Up, Left, 0.2, 0.2)], "a drag does not stay held under the lock");
        let none = feed(&mut h, &[Cmd::Pointer(Move, Left, 0.5, 0.5), Cmd::Pointer(Down, Right, 0.5, 0.5), Cmd::Rel(Move, Left, 0.1, 0.0)]);
        assert!(none.is_empty());
        h.set_locked(true, |c| end.push(c)); // still locked: nothing more to release
        assert_eq!(end.len(), 1);
        h.set_locked(false, |c| end.push(c));
        assert_eq!(feed(&mut h, &[Cmd::Pointer(Move, Left, 0.6, 0.6)]).len(), 1);
    }

    #[test]
    fn a_release_without_its_press_is_dropped() {
        let mut h = Held::default();
        assert!(feed(&mut h, &[Cmd::Pointer(Up, Left, 0.2, 0.2)]).is_empty());
        let out = feed(&mut h, &[Cmd::Pointer(Down, Middle, 0.2, 0.2), Cmd::Pointer(Up, Middle, 0.3, 0.3)]);
        assert_eq!(out.len(), 2);
        let mut end = Vec::new();
        h.release_all(|c| end.push(c));
        assert!(end.is_empty()); // nothing left held
    }

    #[test]
    fn moves_in_order() {
        let mut m = InputMerge::default();
        let mut out = Vec::new();
        assert_eq!(m.datagram(1, &body(0, 65535, 77, &[]), &mut out), Some(77));
        assert_eq!(out, vec![Cmd::Pointer(Move, Left, 0.0, 1.0)]);
    }

    #[test]
    fn late_and_repeated_moves_are_dropped() {
        let mut m = InputMerge::default();
        assert_eq!(run(&mut m, 5, &body(100, 100, 0, &[])).len(), 1);
        assert!(run(&mut m, 4, &body(50, 50, 0, &[])).is_empty()); // overtaken
        assert!(run(&mut m, 5, &body(100, 100, 0, &[])).is_empty()); // replayed
        assert_eq!(run(&mut m, 6, &body(200, 200, 0, &[])).len(), 1);
    }

    #[test]
    fn a_press_repeated_in_later_datagrams_is_applied_once() {
        let mut m = InputMerge::default();
        let down = (1, 1, 0, 10, 20);
        let first = run(&mut m, 1, &body(10, 20, 0, &[down]));
        assert_eq!(first[0], Cmd::Pointer(Down, Left, 10.0 / 65535.0, 20.0 / 65535.0));
        assert_eq!(first.len(), 2); // the press, then the position
        let again = run(&mut m, 2, &body(30, 40, 0, &[down]));
        assert_eq!(again.len(), 1); // only the move
        assert!(matches!(again[0], Cmd::Pointer(Move, ..)));
    }

    #[test]
    fn a_lost_datagram_does_not_lose_the_click() {
        let mut m = InputMerge::default();
        // the datagrams with the press (1) and release (2) were lost; a later one still lists both
        let out = run(&mut m, 9, &body(5, 5, 0, &[(1, 1, 1, 5, 5), (2, 2, 1, 5, 5)]));
        assert_eq!(
            out[..2],
            [Cmd::Pointer(Down, Right, 5.0 / 65535.0, 5.0 / 65535.0), Cmd::Pointer(Up, Right, 5.0 / 65535.0, 5.0 / 65535.0)]
        );
    }

    #[test]
    fn a_late_datagram_still_brings_a_press_but_not_its_position() {
        let mut m = InputMerge::default();
        run(&mut m, 10, &body(500, 500, 0, &[]));
        let out = run(&mut m, 8, &body(100, 100, 0, &[(1, 1, 0, 100, 100)]));
        assert_eq!(out, vec![Cmd::Pointer(Down, Left, 100.0 / 65535.0, 100.0 / 65535.0)]);
    }

    #[test]
    fn tcp_copy_after_udp_is_ignored_and_the_other_way_round() {
        let mut m = InputMerge::default();
        run(&mut m, 1, &body(0, 0, 0, &[(7, 1, 0, 0, 0)]));
        assert!(!m.tcp(Down, Some(7))); // UDP was first
        assert!(m.tcp(Up, Some(8))); // TCP first this time
        assert_eq!(run(&mut m, 2, &body(0, 0, 0, &[(7, 1, 0, 0, 0), (8, 2, 0, 0, 0)])).len(), 1); // just the move
    }

    #[test]
    fn older_clients_over_tcp_are_never_filtered() {
        let mut m = InputMerge::default();
        assert!(m.tcp(Down, None));
        assert!(m.tcp(Down, None));
        assert!(m.tcp(Move, Some(3)));
    }

    #[test]
    fn press_numbers_wrap() {
        let mut m = InputMerge::default();
        assert!(m.tcp(Down, Some(65535)));
        assert!(m.tcp(Up, Some(0)));
        assert!(!m.tcp(Up, Some(65535)));
    }

    #[test]
    fn malformed_bodies_do_nothing() {
        let mut m = InputMerge::default();
        for b in [vec![], vec![0; 8], body(1, 1, 0, &[(1, 1, 0, 0, 0)])[..12].to_vec()] {
            let mut out = Vec::new();
            assert_eq!(m.datagram(1, &b, &mut out), None);
            assert!(out.is_empty());
        }
        // unknown action: skipped, the move still applies
        assert_eq!(run(&mut m, 2, &body(1, 1, 0, &[(1, 9, 0, 0, 0)])).len(), 1);
    }
}
