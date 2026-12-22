//! Thin safe layer over the GDI calls the program draws with.

use crate::util::wide;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{COLORREF, POINT, RECT, SIZE};
use windows_sys::Win32::Globalization::{WC_NO_BEST_FIT_CHARS, WideCharToMultiByte};
use windows_sys::Win32::Graphics::Gdi::*;

pub const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    r as u32 | (g as u32) << 8 | (b as u32) << 16
}

pub const fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT { left, top, right, bottom }
}

pub fn inset(r: RECT, dx: i32, dy: i32) -> RECT {
    rect(r.left + dx, r.top + dy, r.right - dx, r.bottom - dy)
}

/// Owned fixed-width font. Bitmap fonts hold the characters of one code page
/// only; texts with others are drawn with a TrueType stand-in.
pub struct Font {
    main: HFONT,
    other: HFONT,
    code_page: Option<u32>, // of `main`; None if that bitmap font is missing
}

/// `s` for GDI. The Windows bitmap fonts have no "œ", so it is written out.
fn drawable(s: &str) -> Vec<u16> {
    if s.contains(['œ', 'Œ']) { wide(&s.replace('œ', "oe").replace('Œ', "OE")) } else { wide(s) }
}

/// Whether a bitmap font for `code_page` has all characters of `s`.
fn encodable(s: &str, code_page: u32) -> bool {
    if s.is_ascii() {
        return true;
    }
    let w = drawable(s);
    let (mut bytes, mut lost) = ([0u8; 512], 0);
    // SAFETY: all buffers are passed with their sizes.
    let n = unsafe {
        let (size, max) = (w.len() as i32 - 1, bytes.len() as i32);
        WideCharToMultiByte(code_page, WC_NO_BEST_FIT_CHARS, w.as_ptr(), size, bytes.as_mut_ptr(), max, null(), &mut lost)
    };
    // The Windows fonts have no glyphs for 0x80..0x9F of code page 1252 (typographic characters).
    n > 0 && lost == 0 && (code_page != 1252 || !bytes[..n as usize].iter().any(|b| (0x80..0xA0).contains(b)))
}

impl Font {
    /// A bitmap font if it exists at exactly this cell size, otherwise an
    /// un-antialiased TrueType face of similar metrics.
    pub fn bitmap(face: &str, w: i32, h: i32, charset: u32, code_page: u32, fallback_px: i32) -> Font {
        // SAFETY: valid NUL-terminated names; the temporary DC and font are freed.
        unsafe {
            let create = |face: &str, w, h, charset| {
                let pitch = (FIXED_PITCH as u32) | FF_MODERN as u32;
                CreateFontW(h, w, 0, 0, 400, 0, 0, 0, charset, 0, 0, NONANTIALIASED_QUALITY as u32, pitch, wide(face).as_ptr())
            };
            let font = create(face, w, h, charset);
            let dc = CreateCompatibleDC(null_mut());
            let old = SelectObject(dc, font);
            let mut tm: TEXTMETRICW = std::mem::zeroed();
            let mut got = [0u16; 32];
            GetTextMetricsW(dc, &mut tm);
            GetTextFaceW(dc, got.len() as i32, got.as_mut_ptr());
            SelectObject(dc, old);
            DeleteDC(dc);
            let other = create("Lucida Console", 0, -fallback_px, DEFAULT_CHARSET as u32);
            let same_size = tm.tmAveCharWidth == w && tm.tmHeight == h;
            let fits = crate::util::from_wide(&got).eq_ignore_ascii_case(face) && same_size && tm.tmCharSet as u32 == charset;
            Font { main: font, other, code_page: fits.then_some(code_page) }
        }
    }

    #[cfg(test)]
    pub fn is_bitmap(&self) -> bool {
        self.code_page.is_some()
    }

    fn handle_for(&self, s: &str) -> HFONT {
        if self.code_page.is_some_and(|cp| encodable(s, cp)) { self.main } else { self.other }
    }
}

/// Loads a "Fixedsys" file from the Windows folder for this process, under
/// another name of the same length. By its own name, Windows would always give
/// us the one for its own code page.
pub fn load_fixedsys(file: &str, name: &[u8; 8]) {
    let folder = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let Ok(mut data) = std::fs::read(format!(r"{folder}\Fonts\{file}")) else { return };
    while let Some(i) = data.windows(9).position(|w| w == b"Fixedsys\0") {
        data[i..i + 8].copy_from_slice(name);
    }
    let count = 0;
    // SAFETY: the buffer is passed with its size; Windows copies it.
    unsafe { AddFontMemResourceEx(data.as_ptr().cast(), data.len() as u32, null(), &count) };
}

impl Drop for Font {
    fn drop(&mut self) {
        // SAFETY: owned handles, never left selected into a DC.
        unsafe {
            DeleteObject(self.main);
            DeleteObject(self.other);
        }
    }
}

/// A device context to draw on. Copyable handle; valid as long as its owner.
#[derive(Clone, Copy)]
pub struct Dc(HDC);

/// Restores the previous clip region when dropped.
pub struct Clip(HDC, i32);

impl Drop for Clip {
    fn drop(&mut self) {
        // SAFETY: restores the state saved by Dc::clip.
        unsafe { RestoreDC(self.0, self.1) };
    }
}

// SAFETY of the methods: GDI validates handles, so a stale DC makes calls fail
// rather than misbehave; all pointers are to live locals or slices.
impl Dc {
    pub fn new(hdc: HDC) -> Dc {
        Dc(hdc)
    }
    pub fn raw(self) -> HDC {
        self.0
    }

    pub fn fill(self, r: RECT, c: COLORREF) {
        unsafe {
            SetDCBrushColor(self.0, c);
            FillRect(self.0, &r, GetStockObject(DC_BRUSH));
        }
    }

    pub fn frame(self, r: RECT, c: COLORREF) {
        unsafe {
            SetDCBrushColor(self.0, c);
            FrameRect(self.0, &r, GetStockObject(DC_BRUSH));
        }
    }

    pub fn pixel(self, x: i32, y: i32, c: COLORREF) {
        unsafe { SetPixelV(self.0, x, y, c) };
    }

    fn with_font<T>(self, font: &Font, s: &str, f: impl FnOnce() -> T) -> T {
        unsafe {
            let old = SelectObject(self.0, font.handle_for(s));
            let result = f();
            SelectObject(self.0, old);
            result
        }
    }

    pub fn text_size(self, s: &str, font: &Font) -> SIZE {
        let (w, mut size) = (drawable(s), SIZE { cx: 0, cy: 0 });
        self.with_font(font, s, || unsafe { GetTextExtentPoint32W(self.0, w.as_ptr(), w.len() as i32 - 1, &mut size) });
        size
    }

    pub fn text(self, x: i32, y: i32, s: &str, font: &Font, c: COLORREF) {
        let w = drawable(s);
        self.with_font(font, s, || unsafe {
            SetBkMode(self.0, TRANSPARENT as i32);
            SetTextColor(self.0, c);
            TextOutW(self.0, x, y, w.as_ptr(), w.len() as i32 - 1);
        });
    }

    pub fn text_right(self, right: i32, y: i32, s: &str, font: &Font, c: COLORREF) {
        self.text(right - self.text_size(s, font).cx, y, s, font, c);
    }

    /// One vertically centered line; long paths are shortened in the middle.
    pub fn text_fit(self, mut r: RECT, s: &str, font: &Font, c: COLORREF) {
        let w = drawable(s);
        self.with_font(font, s, || unsafe {
            SetBkMode(self.0, TRANSPARENT as i32);
            SetTextColor(self.0, c);
            DrawTextW(self.0, w.as_ptr(), -1, &mut r, DT_LEFT | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_PATH_ELLIPSIS);
        });
    }

    pub fn polyline(self, pts: &[POINT], width: i32, c: COLORREF) {
        unsafe {
            let pen = CreatePen(PS_SOLID, width, c);
            let old = SelectObject(self.0, pen);
            Polyline(self.0, pts.as_ptr(), pts.len() as i32);
            SelectObject(self.0, old);
            DeleteObject(pen);
        }
    }

    /// Checkerboard fill, the way 16-color programs faked half-tones.
    pub fn dither(self, rects: &[RECT], c: COLORREF) {
        const CHECKER: [u16; 8] = [0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA, 0x55, 0xAA];
        if rects.is_empty() {
            return;
        }
        unsafe {
            let bmp = CreateBitmap(8, 8, 1, 1, CHECKER.as_ptr().cast());
            let brush = CreatePatternBrush(bmp);
            SetTextColor(self.0, c); // mono pattern: 0 = text color, 1 = background
            SetBkColor(self.0, 0);
            for r in rects {
                FillRect(self.0, r, brush);
            }
            DeleteObject(brush);
            DeleteObject(bmp);
        }
    }

    /// Draws a top-down 8-bit image with a palette of 0x00RRGGBB colors.
    pub fn indexed_image(self, x: i32, y: i32, w: usize, h: usize, pixels: &[u8], palette: &[u32; 256]) {
        #[repr(C)]
        struct Info {
            header: BITMAPINFOHEADER,
            palette: [u32; 256],
        }
        assert!(pixels.len() >= w.next_multiple_of(4) * h);
        unsafe {
            let mut info = Info { header: std::mem::zeroed(), palette: *palette };
            info.header.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.header.biWidth = w as i32;
            info.header.biHeight = -(h as i32);
            info.header.biPlanes = 1;
            info.header.biBitCount = 8;
            let (w, h) = (w as i32, h as i32);
            StretchDIBits(self.0, x, y, w, h, 0, 0, w, h, pixels.as_ptr().cast(), (&raw const info).cast(), DIB_RGB_COLORS, SRCCOPY);
        }
    }

    pub fn blit(self, w: i32, h: i32, from: Dc, x: i32, y: i32) {
        unsafe { BitBlt(self.0, 0, 0, w, h, from.0, x, y, SRCCOPY) };
    }

    pub fn shrink(self, w: i32, h: i32, from: Dc, from_w: i32, from_h: i32) {
        unsafe {
            SetStretchBltMode(self.0, HALFTONE);
            SetBrushOrgEx(self.0, 0, 0, null_mut());
            StretchBlt(self.0, 0, 0, w, h, from.0, 0, 0, from_w, from_h, SRCCOPY);
        }
    }

    /// Limits drawing to `r` until the guard is dropped.
    #[must_use]
    pub fn clip(self, r: RECT) -> Clip {
        unsafe {
            let saved = SaveDC(self.0);
            IntersectClipRect(self.0, r.left, r.top, r.right, r.bottom);
            Clip(self.0, saved)
        }
    }
}

/// A 32-bit top-down bitmap with its own DC, for drawing and pixel access.
pub struct Surface {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    pub w: usize,
    pub h: usize,
}

impl Surface {
    pub fn new(w: usize, h: usize) -> Surface {
        let (w, h) = (w.max(1), h.max(1));
        // SAFETY: the header describes exactly the bitmap that is created.
        unsafe {
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w as i32;
            info.bmiHeader.biHeight = -(h as i32);
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let dc = CreateCompatibleDC(null_mut());
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            assert!(!bmp.is_null() && !bits.is_null(), "cannot allocate a {w}x{h} bitmap");
            let old = SelectObject(dc, bmp);
            Surface { dc, bmp, old, bits: bits.cast(), w, h }
        }
    }

    pub fn dc(&self) -> Dc {
        Dc(self.dc)
    }

    /// The pixels as 0x00RRGGBB, after all pending GDI drawing.
    pub fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: the section holds w * h pixels, and GdiFlush makes sure GDI
        // is not still drawing into it.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, self.w * self.h)
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: owned handles, released in reverse order.
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bmp);
            DeleteDC(self.dc);
        }
    }
}
