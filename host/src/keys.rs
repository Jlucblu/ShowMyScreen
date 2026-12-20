//! Keys from the iPad as one sequence for every platform: the modifiers go down one by one, then the
//! key goes down and up, then the modifiers come up in reverse. A platform only knows its own codes,
//! posts one key event at a time and may give a shortcut its own meaning (`Keys`).

/// Modifier bits as in KEY: Ctrl, Shift, Alt/Option, Cmd/Win/Super.
const MODIFIERS: [u8; 4] = [1, 2, 4, 8];

/// What a platform does with keys.
pub trait Keys {
    /// This system's code for a key (USB HID usage, page 7); None: the key does not exist here.
    fn key_code(&self, hid: u16) -> Option<u32>;
    /// This system's code for a modifier (one bit of `MODIFIERS`).
    fn modifier_code(&self, bit: u8) -> u32;
    /// Posts one key event; `held` are the modifiers down at that moment (a Mac sets them as the
    /// event's flags).
    fn key_event(&self, code: u32, down: bool, held: u8);
    /// What a shortcut from the iPad means here: a key (None: the modifiers alone) and its modifiers.
    fn shortcut(&self, hid: u16, mods: u8) -> (Option<u16>, u8) {
        (Some(hid), mods)
    }
}

/// Presses a key from the iPad: USB HID usage with modifier bits (after positional_mods).
pub fn press<K: Keys + ?Sized>(k: &K, hid: u16, mods: u8) {
    let (key, mods) = k.shortcut(hid, mods);
    let code = match key {
        Some(h) => match k.key_code(h) {
            Some(c) => Some(c),
            None => return, // no such key here: not even the modifiers
        },
        None => None,
    };
    let mut held = 0;
    for b in MODIFIERS.into_iter().filter(|b| mods & b != 0) {
        held |= b;
        k.key_event(k.modifier_code(b), true, held);
    }
    if let Some(c) = code {
        k.key_event(c, true, held);
        k.key_event(c, false, held);
    }
    for b in MODIFIERS.into_iter().rev().filter(|b| mods & b != 0) {
        held &= !b;
        k.key_event(k.modifier_code(b), false, held);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// Records events; knows keys below 0x100 as code = hid + 1000, modifiers as 100 + bit.
    #[derive(Default)]
    struct Rec {
        ev: RefCell<Vec<(u32, bool, u8)>>,
        swap: bool,
    }

    impl Keys for Rec {
        fn key_code(&self, hid: u16) -> Option<u32> {
            (hid < 0x100).then_some(hid as u32 + 1000)
        }
        fn modifier_code(&self, bit: u8) -> u32 {
            100 + bit as u32
        }
        fn key_event(&self, code: u32, down: bool, held: u8) {
            self.ev.borrow_mut().push((code, down, held));
        }
        fn shortcut(&self, hid: u16, mods: u8) -> (Option<u16>, u8) {
            if self.swap && (hid, mods) == (0x52, 1) { (None, 8) } else { (Some(hid), mods) }
        }
    }

    #[test]
    fn modifiers_wrap_the_key_and_come_up_in_reverse() {
        let r = Rec::default();
        press(&r, 0x04, 1 | 8); // Ctrl+Cmd+A
        assert_eq!(
            *r.ev.borrow(),
            vec![(101, true, 1), (108, true, 9), (1004, true, 9), (1004, false, 9), (108, false, 1), (101, false, 0)]
        );
    }

    #[test]
    fn a_plain_key_is_down_and_up() {
        let r = Rec::default();
        press(&r, 0x28, 0);
        assert_eq!(*r.ev.borrow(), vec![(1040, true, 0), (1040, false, 0)]);
    }

    #[test]
    fn an_unknown_key_posts_nothing() {
        let r = Rec::default();
        press(&r, 0x1234, 2);
        assert!(r.ev.borrow().is_empty());
    }

    #[test]
    fn a_shortcut_may_mean_the_modifiers_alone() {
        let r = Rec { swap: true, ..Default::default() };
        press(&r, 0x52, 1); // Ctrl+↑ → Super alone (GNOME: the overview)
        assert_eq!(*r.ev.borrow(), vec![(108, true, 8), (108, false, 0)]);
    }
}
