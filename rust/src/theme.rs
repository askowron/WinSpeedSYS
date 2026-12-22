//! Palette and widgets: bitmap fonts and thin text-mode frames on black, with
//! the muted colors and green-yellow-red gradients of terminal monitors such as
//! btop. There is no bold weight, so emphasis comes from color only.
//!
//! All sizes are plain canvas pixels; see `app::paint`.

use crate::gdi::{Dc, Font, load_fixedsys, rect, rgb};
use crate::i18n::Lang;
use std::sync::Once;
use windows_sys::Win32::Foundation::{COLORREF, RECT};
use windows_sys::Win32::Globalization::{GetACP, GetOEMCP};
use windows_sys::Win32::Graphics::Gdi::{ANSI_CHARSET, EASTEUROPE_CHARSET, OEM_CHARSET, RUSSIAN_CHARSET};

pub const BG: COLORREF = rgb(0, 0, 0);
pub const BORDER: COLORREF = rgb(70, 78, 76); // inner frames and axes
pub const HEADING: COLORREF = rgb(130, 175, 170);
pub const CYAN: COLORREF = rgb(110, 205, 205);
pub const YELLOW: COLORREF = rgb(230, 210, 115);
pub const RED: COLORREF = rgb(230, 80, 85);
pub const GREEN: COLORREF = rgb(125, 215, 155);
pub const WHITE: COLORREF = rgb(238, 238, 238);
pub const TEXT: COLORREF = rgb(175, 175, 175);
pub const GRAY: COLORREF = rgb(115, 115, 115);
pub const MAGENTA: COLORREF = rgb(195, 135, 220);
pub const ORANGE: COLORREF = rgb(230, 150, 85);
pub const BLUE: COLORREF = rgb(115, 110, 225);
pub const DARK_RED: COLORREF = rgb(115, 28, 36);
pub const ACTIVE: COLORREF = rgb(40, 44, 62); // background of the current row
pub const UNLIT: COLORREF = rgb(38, 38, 42); // switched-off LED segments
pub const DOTS: COLORREF = rgb(58, 60, 62); // dotted background of small graphs

// Every kind of panel has its own frame color.
pub const FRAME_INFO: COLORREF = rgb(85, 120, 135);
pub const FRAME_CPU: COLORREF = rgb(85, 125, 100);
pub const FRAME_MEM: COLORREF = rgb(125, 120, 75);
pub const FRAME_DISK: COLORREF = rgb(95, 85, 150);
pub const FRAME_MATH: COLORREF = rgb(140, 75, 80);

/// Color ramp through three evenly spaced stops.
pub struct Gradient(COLORREF, COLORREF, COLORREF);

pub static LOAD: Gradient = Gradient(rgb(119, 202, 155), rgb(215, 195, 105), rgb(225, 75, 75));
pub static FREE: Gradient = Gradient(rgb(62, 90, 40), rgb(130, 180, 100), rgb(190, 235, 130));
pub static USED: Gradient = Gradient(rgb(95, 42, 46), rgb(200, 85, 98), rgb(255, 75, 108));
pub static COMMIT: Gradient = Gradient(rgb(110, 85, 35), rgb(215, 170, 75), rgb(255, 210, 95));
pub static COLD: Gradient = Gradient(rgb(48, 42, 140), rgb(95, 85, 200), rgb(185, 178, 235));
pub static VIOLET: Gradient = Gradient(rgb(105, 25, 110), rgb(150, 85, 155), rgb(225, 180, 228));

impl Gradient {
    pub fn at(&self, t: f64) -> COLORREF {
        let t = t.clamp(0.0, 1.0) * 2.0;
        if t < 1.0 { mix(self.0, self.1, t) } else { mix(self.1, self.2, t - 1.0) }
    }
}

pub fn mix(a: COLORREF, b: COLORREF, t: f64) -> COLORREF {
    let ch = |shift: u32| {
        let (x, y) = ((a >> shift & 0xFF) as f64, (b >> shift & 0xFF) as f64);
        ((x + (y - x) * t) as u32) << shift
    };
    ch(0) | ch(8) | ch(16)
}

pub struct Fonts {
    pub text: Font, // 8x15 "Fixedsys", the body font
    pub tiny: Font, // 8x12 "Terminal" (the DOS box font), dense charts and axes
}

impl Fonts {
    pub fn load(lang: Lang) -> Fonts {
        // SAFETY: no preconditions.
        let (ansi, oem) = unsafe { (GetACP(), GetOEMCP()) };
        let code_page = match lang {
            Lang::Pl => 1250,
            Lang::Ru => 1251,
            Lang::En if matches!(ansi, 1250 | 1251) => ansi, // better for local names
            _ => 1252,
        };
        let (name, height, charset) = match code_page {
            1250 => ("WsFix250", 15, EASTEUROPE_CHARSET),
            1251 => ("WsFix251", 16, RUSSIAN_CHARSET),
            _ => ("WsFix252", 15, ANSI_CHARSET),
        };
        static LOADED: Once = Once::new();
        LOADED.call_once(|| {
            load_fixedsys("vgafixe.fon", b"WsFix250");
            load_fixedsys("vgafixr.fon", b"WsFix251");
            load_fixedsys("vgafix.fon", b"WsFix252");
        });
        Fonts {
            text: Font::bitmap(name, 8, height, charset as u32, code_page, 13),
            tiny: Font::bitmap("Terminal", 8, 12, OEM_CHARSET as u32, oem, 11),
        }
    }
}

/// Text set into a horizontal frame line, with the line ends turned down.
fn tab(dc: Dc, x: i32, y: i32, color: COLORREF, parts: &[(&str, COLORREF)], font: &Font) {
    let width: i32 = parts.iter().map(|p| dc.text_size(p.0, font).cx).sum();
    dc.fill(rect(x - 6, y, x + width + 6, y + 1), BG);
    dc.fill(rect(x - 7, y, x - 6, y + 7), color);
    dc.fill(rect(x + width + 6, y, x + width + 7, y + 7), color);
    let mut x = x;
    for &(text, c) in parts {
        dc.text(x, y - 7, text, font, c);
        x += dc.text_size(text, font).cx;
    }
}

/// Thin frame with the title in its top edge, after the key that starts the
/// panel's test (if any).
pub fn panel(dc: Dc, r: RECT, color: COLORREF, key: &str, title: &str, font: &Font) {
    dc.frame(rect(r.left, r.top + 2, r.right, r.bottom), color);
    let key = if key.is_empty() { String::new() } else { format!("{key} ") };
    tab(dc, r.left + 20, r.top + 2, color, &[(&key, RED), (title, WHITE)], font);
}

/// Extra text at the right end of a panel's top edge.
pub fn tab_right(dc: Dc, r: RECT, color: COLORREF, text: &str, font: &Font) {
    tab(dc, r.right - 20 - dc.text_size(text, font).cx, r.top + 2, color, &[(text, WHITE)], font);
}

/// LED bar of `total` segments, lit up to `t` (0..1).
pub fn meter(dc: Dc, x: i32, y: i32, h: i32, total: i32, t: f64, gradient: &Gradient) {
    let lit = (total as f64 * t.clamp(0.0, 1.0)).round() as i32;
    for k in 0..total {
        let c = if k < lit { gradient.at(k as f64 / total as f64) } else { UNLIT };
        dc.fill(rect(x + k * 8, y, x + k * 8 + 6, y + h), c);
    }
}

/// Columns and 5x7 bit rows of a big character: 0-9, '.' or '-'.
fn glyph(ch: char) -> (i32, [u8; 7]) {
    const DIGITS: [[u8; 7]; 10] = [
        [14, 17, 19, 21, 25, 17, 14],
        [4, 12, 4, 4, 4, 4, 14],
        [14, 17, 1, 2, 4, 8, 31],
        [31, 2, 4, 2, 1, 17, 14],
        [2, 6, 10, 18, 31, 2, 2],
        [31, 16, 30, 1, 1, 17, 14],
        [6, 8, 16, 30, 17, 17, 14],
        [31, 1, 2, 4, 8, 8, 8],
        [14, 17, 17, 14, 17, 17, 14],
        [14, 17, 17, 15, 1, 2, 12],
    ];
    match ch.to_digit(10) {
        Some(d) => (5, DIGITS[d as usize]),
        None if ch == '.' => (1, [0, 0, 0, 0, 0, 0, 1]),
        None => (5, [0, 0, 0, 14, 0, 0, 0]),
    }
}

pub fn big_digits_width(s: &str, cell: i32) -> i32 {
    s.chars().map(|c| (glyph(c).0 + 1) * cell).sum::<i32>() - cell
}

/// Score display of square "pixels", white-hot at the top and cooling to
/// orange, right-aligned at `right`.
pub fn big_digits(dc: Dc, right: i32, y: i32, s: &str, cell: i32, lit: bool) {
    let mut x = right - big_digits_width(s, cell);
    for ch in s.chars() {
        let (cols, rows) = glyph(ch);
        for (r, bits) in (0i32..).zip(rows) {
            let color = match r {
                _ if !lit => rgb(70, 70, 70),
                0..3 => mix(WHITE, YELLOW, r as f64 / 2.0),
                _ => mix(YELLOW, ORANGE, (r - 3) as f64 / 3.0),
            };
            for k in (0..cols).filter(|k| bits >> (cols - 1 - k) & 1 != 0) {
                dc.fill(rect(x + k * cell, y + r * cell, x + (k + 1) * cell - 1, y + (r + 1) * cell - 1), color);
            }
        }
        x += (cols + 1) * cell;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixing_and_widths() {
        assert_eq!(mix(BG, WHITE, 0.0), BG);
        assert_eq!(mix(BG, WHITE, 1.0), WHITE);
        assert_eq!((LOAD.at(0.0), LOAD.at(0.5), LOAD.at(9.0)), (LOAD.0, LOAD.1, LOAD.2));
        assert_eq!(big_digits_width("12.3", 5), 5 * (6 + 6 + 2 + 6) - 5);
    }
}
