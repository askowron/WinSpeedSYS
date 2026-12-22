//! CRT monitor emulation applied to the finished frame: phosphor glow,
//! scanlines, vignette and the power-on sweep. Works on 0x00RRGGBB pixels.

use std::arch::x86_64::*; // SSE2 only, which every x86-64 CPU has

const CELL: usize = 4; // glow is computed at 1/4 resolution
const GLOW: i32 = 150; // strength of the added glow, /256
const SCAN_LIT: i16 = 268; // brightness of alternating scanlines, /256
const SCAN_DARK: i16 = 176;

/// Reusable working memory of the effects.
#[derive(Default)]
pub struct Effect {
    glow: Vec<[i32; 3]>,
    tmp: Vec<[i32; 3]>,
    row: Vec<[i16; 4]>,
    columns: Vec<u32>, // upscale: source column << 7 | fraction
    copy: Vec<u32>,
}

/// Box blur of `count` pixels spaced `step` apart, for each of `lines` lines.
fn blur(src: &[[i32; 3]], dst: &mut [[i32; 3]], count: usize, step: usize, lines: usize, line_step: usize, radius: usize) {
    let div = (radius * 2 + 1) as i32;
    for line in 0..lines {
        let base = line * line_step;
        let at = |i: usize| src[base + i.min(count - 1) * step];
        #[allow(clippy::needless_range_loop)] // c picks the color channel in several arrays
        for c in 0..3 {
            let mut sum = at(0)[c] * radius as i32 + (0..=radius).map(|i| at(i)[c]).sum::<i32>();
            for i in 0..count {
                dst[base + i * step][c] = sum / div;
                sum += at(i + radius + 1)[c] - at(i.saturating_sub(radius))[c];
            }
        }
    }
}

fn load(v: &[i16; 4]) -> __m128i {
    // SAFETY: reads exactly the 8 bytes of the array.
    unsafe { _mm_loadl_epi64(v.as_ptr().cast()) }
}

/// Sample positions at pixel centers, with 7-bit fractions.
fn map(i: usize, from: usize, to: usize) -> usize {
    let v = ((i as f64 + 0.5) * from as f64 / to as f64 - 0.5).clamp(0.0, from as f64 - 1.0);
    (v * 128.0) as usize
}

/// `p + (q - p) * f / 128` on 16-bit lanes.
#[inline(always)]
fn lerp(p: __m128i, q: __m128i, f: __m128i) -> __m128i {
    // SAFETY: SSE2 is part of x86-64.
    unsafe { _mm_add_epi16(p, _mm_srai_epi16::<7>(_mm_mullo_epi16(_mm_sub_epi16(q, p), f))) }
}

impl Effect {
    /// Bilinear upscale; far cheaper than StretchBlt(HALFTONE) at large sizes.
    pub fn upscale(&mut self, src: &[u32], (sw, sh): (usize, usize), dst: &mut [u32], (w, h): (usize, usize)) {
        self.columns.clear();
        self.columns.extend((0..w).map(|x| map(x, sw, w) as u32));
        self.row.resize(sw + 1, [0; 4]);
        for (y, out) in dst.chunks_exact_mut(w).take(h).enumerate() {
            let sy = map(y, sh, h);
            let y0 = sy >> 7;
            let y1 = (y0 + 1).min(sh - 1);
            let (above, below) = (&src[y0 * sw..][..sw], &src[y1 * sw..][..sw]);
            // SAFETY: SSE2 is part of x86-64; the store writes one [i16; 4].
            unsafe {
                let zero = _mm_setzero_si128();
                let fy = _mm_set1_epi16((sy & 127) as i16);
                for ((&a, &b), r) in above.iter().zip(below).zip(&mut self.row) {
                    let p = _mm_unpacklo_epi8(_mm_cvtsi32_si128(a as i32), zero);
                    let q = _mm_unpacklo_epi8(_mm_cvtsi32_si128(b as i32), zero);
                    _mm_storel_epi64(r.as_mut_ptr().cast(), lerp(p, q, fy));
                }
                self.row[sw] = self.row[sw - 1];
                for (&col, px) in self.columns.iter().zip(out) {
                    let s = &self.row[(col >> 7) as usize..][..2];
                    let v = lerp(load(&s[0]), load(&s[1]), _mm_set1_epi16((col & 127) as i16));
                    *px = _mm_cvtsi128_si32(_mm_packus_epi16(v, zero)) as u32;
                }
            }
        }
    }

    /// `scale` = output pixels per canvas pixel; keeps scanlines in proportion.
    pub fn apply(&mut self, px: &mut [u32], w: usize, h: usize, scale: f64) {
        if w < CELL * 4 || h < CELL * 4 {
            return;
        }
        // Glow source: average each 4x4 cell, then blur twice.
        let (gw, gh) = (w.div_ceil(CELL), h.div_ceil(CELL));
        self.glow.clear();
        self.glow.resize(gw * gh, [0; 3]);
        self.tmp.resize(gw * gh, [0; 3]);
        for (y, line) in px.chunks_exact(w).enumerate() {
            let cells = &mut self.glow[y / CELL * gw..][..gw];
            for (cell, pixels) in cells.iter_mut().zip(line.chunks(CELL)) {
                for &v in pixels.iter().filter(|&&v| v != 0) {
                    // most of the screen is black
                    cell[0] += (v & 0xFF) as i32;
                    cell[1] += (v >> 8 & 0xFF) as i32;
                    cell[2] += (v >> 16 & 0xFF) as i32;
                }
            }
        }
        self.glow.iter_mut().flatten().for_each(|v| *v /= (CELL * CELL) as i32);
        let radius = ((1.5 * scale).round() as usize).max(1);
        for _ in 0..2 {
            blur(&self.glow, &mut self.tmp, gw, 1, gh, gw, radius);
            blur(&self.tmp, &mut self.glow, gh, gw, gw, 1, radius);
        }

        let vignette = |i: usize, n: usize| {
            let d = (i as f64 + 0.5) / n as f64 * 2.0 - 1.0;
            (256.0 * (1.0 - 0.16 * d.powi(4))) as i32
        };
        self.columns.clear();
        self.columns.extend((0..w).step_by(CELL).map(|x| vignette(x, w) as u32));
        let period = ((2.0 * scale).round() as usize).max(2);
        self.row.resize(gw + 1, [0; 4]);

        for (y, line) in px.chunks_exact_mut(w).enumerate() {
            // Interpolate the glow vertically once per row, horizontally per pixel.
            let (gy, fy) = (y / CELL, (y % CELL) as i32);
            let a = &self.glow[gy * gw..][..gw];
            let b = &self.glow[(gy + 1).min(gh - 1) * gw..][..gw];
            for (r, (a, b)) in self.row.iter_mut().zip(a.iter().zip(b)) {
                for c in 0..3 {
                    r[c] = ((a[c] * (CELL as i32 - fy) + b[c] * fy) * GLOW / (CELL as i32 * 256)) as i16;
                }
                r[3] = 0;
            }
            self.row[gw] = self.row[gw - 1];

            // out = (src * scan / 256 + glow) * vignette / 256 on 16-bit lanes;
            // mulhi divides by 65536, hence the compensating shifts.
            let vy = vignette(y, h);
            let scan = if y % period >= period.div_ceil(2) { SCAN_DARK } else { SCAN_LIT };
            // SAFETY: SSE2 is part of x86-64; no memory is accessed here.
            unsafe {
                let zero = _mm_setzero_si128();
                let scan = _mm_set1_epi16(scan);
                for ((pixels, glow), &vx) in line.chunks_mut(CELL).zip(self.row.windows(2)).zip(&self.columns) {
                    let start = load(&glow[0]);
                    let step = _mm_sub_epi16(load(&glow[1]), start);
                    let mut g4 = _mm_slli_epi16::<2>(start); // glow * CELL
                    let vig = _mm_set1_epi16((((vx as i32 * vy) >> 8) << 2) as i16);
                    for p in pixels {
                        let v = _mm_unpacklo_epi8(zero, _mm_cvtsi32_si128(*p as i32)); // channel << 8
                        let v = _mm_add_epi16(_mm_mulhi_epu16(v, scan), _mm_srai_epi16::<2>(g4));
                        let v = _mm_mulhi_epu16(_mm_slli_epi16::<6>(v), vig);
                        *p = _mm_cvtsi128_si32(_mm_packus_epi16(v, zero)) as u32;
                        g4 = _mm_add_epi16(g4, step);
                    }
                }
            }
        }
    }

    /// Tube warm-up: a bright line that widens, then opens vertically. `t` runs
    /// from 0 (dark) to 1 (full picture).
    pub fn power_on(&mut self, px: &mut [u32], w: usize, h: usize, t: f64) {
        if t >= 1.0 {
            return;
        }
        self.copy.clear();
        self.copy.extend_from_slice(px);
        px.fill(0);
        let open = ((t - 0.3) / 0.7).clamp(0.0, 1.0);
        let wide = (t / 0.3).clamp(0.02, 1.0);
        let hh = ((h as f64 * open * open * (3.0 - 2.0 * open)) as usize).clamp(3.min(h), h);
        let ww = ((w as f64 * wide) as usize).clamp(1, w);
        let (top, left) = ((h - hh) / 2, (w - ww) / 2);
        let flash = (230.0 * (1.0 - open)) as u32; // white-hot, cooling as it opens
        for y in 0..hh {
            let src = &self.copy[y * h / hh * w + left..][..ww];
            let dst = &mut px[(top + y) * w + left..][..ww];
            for (d, &s) in dst.iter_mut().zip(src) {
                *d = [0, 8, 16].into_iter().fold(0, |out, shift| {
                    let v = s >> shift & 0xFF;
                    out | (v + (255 - v) * flash / 255) << shift
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upscaling_keeps_flat_colors() {
        let mut out = vec![0; 37 * 23];
        Effect::default().upscale(&[0x123456; 20 * 10], (20, 10), &mut out, (37, 23));
        assert!(out.iter().all(|&v| v & 0xFFFFFF == 0x123456));
    }

    #[test]
    fn black_stays_black_and_light_glows() {
        let (w, h) = (70, 50); // not a multiple of the glow cell
        let mut fx = Effect::default();
        let mut px = vec![0u32; w * h];
        fx.apply(&mut px, w, h, 1.0);
        assert!(px.iter().all(|&v| v == 0));
        for y in 20..30 {
            px[y * w + 30..y * w + 40].fill(0xFFFFFF);
        }
        fx.apply(&mut px, w, h, 1.0);
        assert!(px[25 * w + 42] != 0, "glow outside the square");
        assert!(px[0] == 0, "but not everywhere");
        assert!((px[24 * w + 35] & 0xFF) > (px[25 * w + 35] & 0xFF), "scanlines alternate");
    }

    #[test]
    fn power_on_grows_from_the_middle() {
        let (w, h) = (40, 30);
        let lit = |t| {
            let mut px = vec![0xFFFFFFu32; w * h];
            Effect::default().power_on(&mut px, w, h, t);
            px.iter().filter(|&&v| v != 0).count()
        };
        assert!(lit(0.0) < lit(0.3) && lit(0.3) < lit(0.8));
        assert_eq!(lit(1.0), w * h);
    }
}
