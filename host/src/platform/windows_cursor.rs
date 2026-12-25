//! The mouse pointer drawn into the captured picture: Desktop Duplication gives them apart.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 1 bit per pixel: the AND mask, then the XOR mask below it
    Mono,
    /// BGRA with alpha
    Color,
    /// BGRA whose alpha says how: 0 replaces the pixel, anything else inverts by it (XOR)
    Masked,
}

pub struct Shape {
    pub kind: Kind,
    pub width: usize,
    /// of the pointer itself (a Mono shape's data has twice as many rows)
    pub height: usize,
    pub pitch: usize,
    pub data: Vec<u8>,
}

/// The part of a pointer at (x, y) that is on a screen of w × h: left, top, right, bottom on the screen.
pub fn on_screen(s: &Shape, x: i32, y: i32, w: u32, h: u32) -> Option<(u32, u32, u32, u32)> {
    let l = x.max(0);
    let t = y.max(0);
    let r = (x + s.width as i32).min(w as i32);
    let b = (y + s.height as i32).min(h as i32);
    (l < r && t < b).then_some((l as u32, t as u32, r as u32, b as u32))
}

/// How a screen is turned: its picture is captured as the panel shows it, the desktop is that turned clockwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    No,
    Right,
    Half,
    Left,
}

impl Turn {
    /// The size of the captured picture for a desktop of w × h, and the other way round.
    pub fn size(self, (w, h): (u32, u32)) -> (u32, u32) {
        if matches!(self, Turn::Right | Turn::Left) { (h, w) } else { (w, h) }
    }

    /// The desktop's part l, t, r, b in the captured picture; the desktop is w × h.
    pub fn captured(self, (l, t, r, b): (u32, u32, u32, u32), (w, h): (u32, u32)) -> (u32, u32, u32, u32) {
        match self {
            Turn::No => (l, t, r, b),
            Turn::Right => (t, w - r, b, w - l),
            Turn::Half => (w - r, h - b, w - l, h - t),
            Turn::Left => (h - b, l, h - t, r),
        }
    }

    /// The pixel (col, row) of a captured part, in the desktop's part of w × h.
    fn desktop(self, col: usize, row: usize, w: usize, h: usize) -> (usize, usize) {
        match self {
            Turn::No => (col, row),
            Turn::Right => (w - 1 - row, col),
            Turn::Half => (w - 1 - col, h - 1 - row),
            Turn::Left => (row, h - 1 - col),
        }
    }
}

/// Draws the pointer on `px`, BGRA rows of `w` pixels without gaps, a captured part of a screen turned so; the
/// upper left corner of that part on the desktop is the pointer's (ox, oy).
pub fn draw(s: &Shape, px: &mut [u8], w: usize, ox: usize, oy: usize, turn: Turn) {
    let h = px.len() / (w * 4).max(1);
    let (dw, dh) = turn.size((w as u32, h as u32));
    for (row, line) in px.chunks_exact_mut(w * 4).enumerate() {
        for (col, p) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let (x, y) = turn.desktop(col, row, dw as usize, dh as usize);
            let (x, y) = (ox + x, oy + y);
            if x < s.width && y < s.height {
                blend(s, x, y, p);
            }
        }
    }
}

fn blend(s: &Shape, x: usize, y: usize, p: &mut [u8; 4]) {
    if s.kind == Kind::Mono {
        let bit = |row: usize| s.data.get(row * s.pitch + x / 8).is_some_and(|b| b >> (7 - x % 8) & 1 == 1);
        let and = if bit(y) { 0xff } else { 0 };
        let xor = if bit(y + s.height) { 0xff } else { 0 };
        for c in &mut p[..3] {
            *c = (*c & and) ^ xor;
        }
        return;
    }
    let at = y * s.pitch + x * 4;
    let Some(&[b, g, r, a]) = s.data.get(at..at + 4) else { return };
    for (c, v) in p.iter_mut().zip([b, g, r]) {
        *c = match s.kind {
            Kind::Masked if a == 0 => v,
            Kind::Masked => *c ^ v,
            _ => ((v as u32 * a as u32 + *c as u32 * (255 - a as u32) + 127) / 255) as u8,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shape(kind: Kind, width: usize, height: usize, pitch: usize, data: &[u8]) -> Shape {
        Shape { kind, width, height, pitch, data: data.to_vec() }
    }

    #[test]
    fn a_colour_pointer_blends_by_its_alpha() {
        let s = shape(Kind::Color, 3, 1, 12, &[10, 20, 30, 255, 200, 200, 200, 0, 255, 255, 255, 128]);
        let mut px = [100u8; 12];
        draw(&s, &mut px, 3, 0, 0, Turn::No);
        assert_eq!(px[..3], [10, 20, 30]);
        assert_eq!(px[4..7], [100, 100, 100]);
        assert_eq!(px[8..11], [178, 178, 178]);
        assert_eq!(px[3], 100, "the picture's own fourth byte stays");
    }

    #[test]
    fn a_text_beam_inverts_what_is_under_it() {
        // AND 1 1 0 0, XOR 0 1 0 1: keep, invert, black, white
        let s = shape(Kind::Mono, 4, 1, 1, &[0b1100_0000, 0b0101_0000]);
        let mut px = [40u8; 16];
        draw(&s, &mut px, 4, 0, 0, Turn::No);
        assert_eq!([px[0], px[4], px[8], px[12]], [40, 215, 0, 255]);
    }

    #[test]
    fn a_masked_pointer_replaces_or_inverts() {
        let s = shape(Kind::Masked, 2, 1, 8, &[1, 2, 3, 0, 255, 255, 255, 255]);
        let mut px = [40u8; 8];
        draw(&s, &mut px, 2, 0, 0, Turn::No);
        assert_eq!((&px[..3], &px[4..7]), (&[1u8, 2, 3][..], &[215u8, 215, 215][..]));
    }

    #[test]
    fn half_off_the_screen_only_the_rest_is_drawn() {
        let s = shape(Kind::Color, 2, 2, 8, &[1, 1, 1, 255, 2, 2, 2, 255, 3, 3, 3, 255, 4, 4, 4, 255]);
        assert_eq!(on_screen(&s, -1, -1, 100, 50), Some((0, 0, 1, 1)));
        let mut px = [0u8; 4];
        draw(&s, &mut px, 1, 1, 1, Turn::No);
        assert_eq!(px[0], 4, "the lower right pixel is the one that shows");
        assert_eq!(on_screen(&s, 99, 49, 100, 50), Some((99, 49, 100, 50)));
        assert_eq!(on_screen(&s, 100, 0, 100, 50), None);
        assert_eq!(on_screen(&s, 0, -2, 100, 50), None);
    }

    #[test]
    fn on_a_turned_screen_the_pointer_stands_upright() {
        // each desktop pixel of a 3 × 2 pointer has its own number
        let data: Vec<u8> = (1..=6u8).flat_map(|n| [n, n, n, 255]).collect();
        let s = shape(Kind::Color, 3, 2, 12, &data);
        for (turn, want) in [
            (Turn::No, vec![1, 2, 3, 4, 5, 6]),
            (Turn::Right, vec![3, 6, 2, 5, 1, 4]),
            (Turn::Half, vec![6, 5, 4, 3, 2, 1]),
            (Turn::Left, vec![4, 1, 5, 2, 6, 3]),
        ] {
            let (w, _) = turn.size((3, 2));
            let mut px = [0u8; 24];
            draw(&s, &mut px, w as usize, 0, 0, turn);
            assert_eq!(px.iter().step_by(4).copied().collect::<Vec<_>>(), want, "{turn:?}");
        }
    }

    #[test]
    fn a_part_of_the_desktop_is_found_in_the_captured_picture() {
        // a desktop of 100 × 200; the part 10..30 × 40..45
        let part = |t: Turn| t.captured((10, 40, 30, 45), (100, 200));
        assert_eq!(part(Turn::No), (10, 40, 30, 45));
        assert_eq!(part(Turn::Right), (40, 70, 45, 90));
        assert_eq!(part(Turn::Half), (70, 155, 90, 160));
        assert_eq!(part(Turn::Left), (155, 10, 160, 30));
    }

    #[test]
    fn a_shape_with_too_little_data_draws_what_it_has() {
        let mut px = [9u8; 16];
        draw(&shape(Kind::Color, 2, 2, 8, &[1, 1, 1, 255]), &mut px, 2, 0, 0, Turn::No);
        assert_eq!((px[0], px[4], px[8]), (1, 9, 9));
    }
}
