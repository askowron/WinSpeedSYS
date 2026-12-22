//! Chart primitives: a multi-series line/scatter graph and a horizontal
//! LED-segment bar chart with one highlighted ("this machine") entry.

use crate::gdi::{Dc, Font, rect};
use crate::theme::{self, Gradient};
use windows_sys::Win32::Foundation::{COLORREF, POINT, RECT};

#[derive(Default)]
pub struct Series {
    pub name: &'static str, // empty = not in the legend
    pub color: COLORREF,
    pub points: Vec<(f64, f64)>,
    pub dots: bool, // scatter plot instead of a line
}

pub struct LineGraph<'a> {
    pub font: &'a Font,
    pub x_range: (f64, f64),
    pub log_x: bool,
    pub y_cap: Option<f64>,              // auto scale ignores outliers above this; they stick to the top
    pub x_ticks: Vec<(f64, String)>,     // labels below the plot
    pub x_markers: Vec<(f64, String)>,   // labelled vertical lines in the plot
    pub fill: Option<&'static Gradient>, // blocks under the values instead of a line
    pub markers: bool,                   // square marker on every sample
    pub scan_head: bool,                 // bright vertical line at the newest sample
}

impl<'a> LineGraph<'a> {
    pub fn new(font: &'a Font, x_range: (f64, f64)) -> Self {
        Self {
            font,
            x_range,
            log_x: false,
            y_cap: None,
            x_ticks: Vec::new(),
            x_markers: Vec::new(),
            fill: None,
            markers: false,
            scan_head: false,
        }
    }

    fn map_x(&self, x: f64, r: &RECT) -> i32 {
        let f = |v: f64| if self.log_x { v.max(1e-9).log10() } else { v };
        let (lo, hi) = (f(self.x_range.0), f(self.x_range.1));
        let t = if hi > lo { ((f(x) - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 };
        r.left + (t * (r.right - r.left) as f64) as i32
    }

    pub fn draw(&self, dc: Dc, r: RECT, series: &[Series]) {
        const GRID: i32 = 4;
        let y_max = scale(series.iter().flat_map(|s| &s.points).map(|p| p.1), self.y_cap);
        let y_text = |i: i32| format!("{:.0}", y_max * (1.0 - i as f64 / GRID as f64));
        let label = dc.text_size(&y_text(0), self.font);
        let plot = rect(r.left + label.cx + 8, r.top + label.cy / 2, r.right - 4, r.bottom - label.cy - 6);
        if plot.right - plot.left < 8 || plot.bottom - plot.top < 8 {
            return;
        }
        let height = plot.bottom - plot.top;
        let to_points = |s: &Series| -> Vec<POINT> {
            let y = |v: f64| plot.bottom - ((v / y_max).clamp(0.0, 1.0) * height as f64) as i32;
            s.points.iter().map(|&(px, py)| POINT { x: self.map_x(px, &plot), y: y(py) }).collect()
        };

        // Area first, so the grid stays visible on top of it.
        if let Some(gradient) = self.fill {
            const COLUMN: i32 = 4;
            for s in series.iter().filter(|s| !s.points.is_empty()) {
                let pts = to_points(s);
                let columns = (plot.left..=pts[pts.len() - 1].x).step_by(COLUMN as usize);
                let heights: Vec<f64> = columns.map(|x| (plot.bottom - y_at(&pts, x)) as f64 / height as f64).collect();
                block_area(dc, plot, &heights, COLUMN, gradient, true);
            }
        }

        for i in 0..=GRID {
            let y = plot.top + height * i / GRID;
            (plot.left..plot.right).step_by(4).for_each(|x| dc.pixel(x, y, theme::DOTS));
            dc.text_right(plot.left - 6, y - label.cy / 2, &y_text(i), self.font, theme::TEXT);
        }
        for (pos, text) in &self.x_ticks {
            let x = self.map_x(*pos, &plot);
            (plot.top..plot.bottom).step_by(4).for_each(|y| dc.pixel(x, y, theme::DOTS));
            let w = dc.text_size(text, self.font).cx;
            let tx = (x - w / 2).min(plot.right - w).max(plot.left); // keep end labels inside
            dc.text(tx, plot.bottom + 5, text, self.font, theme::TEXT);
        }
        dc.fill(rect(plot.left - 1, plot.top, plot.left, plot.bottom + 1), theme::BORDER);
        dc.fill(rect(plot.left - 1, plot.bottom, plot.right, plot.bottom + 1), theme::BORDER);
        for (pos, text) in &self.x_markers {
            let x = self.map_x(*pos, &plot);
            (plot.top..plot.bottom).step_by(6).for_each(|y| dc.fill(rect(x, y, x + 1, y + 3), theme::BLUE));
            // Below the legend if that is in the way.
            let named = series.iter().filter(|s| !s.name.is_empty()).count() as i32;
            let y = if x + 24 > plot.right - 90 { named * (label.cy + 3) } else { 0 };
            dc.text(x + 4, plot.top + 4 + y, text, self.font, theme::BLUE);
        }

        for s in series {
            let pts = to_points(s);
            let Some(&last) = pts.last() else { continue };
            if s.dots {
                pts.iter().for_each(|p| dc.fill(rect(p.x - 1, p.y - 1, p.x + 1, p.y + 1), s.color));
                continue;
            }
            if self.fill.is_none() {
                dc.polyline(&pts, 2, s.color);
            }
            for p in pts.iter().filter(|_| self.markers) {
                dc.fill(rect(p.x - 3, p.y - 3, p.x + 4, p.y + 4), s.color);
                dc.fill(rect(p.x - 1, p.y - 1, p.x + 2, p.y + 2), theme::BG);
            }
            if self.scan_head {
                dc.fill(rect(last.x, plot.top, last.x + 2, plot.bottom), theme::GREEN);
                dc.fill(rect(last.x - 2, last.y - 2, last.x + 4, last.y + 4), theme::WHITE);
            }
        }

        let mut y = plot.top + 4;
        for s in series.iter().filter(|s| !s.name.is_empty()) {
            let size = dc.text_size(s.name, self.font);
            let x = plot.right - 6 - size.cx;
            dc.fill(rect(x - 18, y - 1, plot.right - 2, y + size.cy + 1), theme::BG);
            dc.fill(rect(x - 14, y + 2, x - 6, y + size.cy - 2), s.color);
            dc.text(x, y, s.name, self.font, s.color);
            y += size.cy + 3;
        }
    }
}

/// Height of the line through `pts` (sorted by x) at `x`.
fn y_at(pts: &[POINT], x: i32) -> i32 {
    let i = pts.partition_point(|p| p.x < x);
    match (i.checked_sub(1).map(|i| pts[i]), pts.get(i)) {
        (Some(a), Some(b)) => a.y + (b.y - a.y) * (x - a.x) / (b.x - a.x).max(1),
        (Some(a), None) => a.y,
        (None, Some(b)) => b.y,
        (None, None) => 0,
    }
}

/// Columns of text-mode blocks with heights 0..1, colored by height. They grow
/// up from the bottom of `r`, or down from its top. Partly filled blocks are
/// drawn as shades.
pub fn block_area(dc: Dc, r: RECT, heights: &[f64], column: i32, gradient: &Gradient, up: bool) {
    const BLOCK: i32 = 7;
    let n = ((r.bottom - r.top) / BLOCK).max(1);
    let shade = |v: f64, k: i32| match v * n as f64 - k as f64 {
        0.9.. => 3,
        0.5.. => 2,
        0.1.. => 1,
        _ => 0,
    };
    for k in 0..n {
        let color = gradient.at(k as f64 / n as f64);
        let (y0, y1) = if up { (r.bottom - (k + 1) * BLOCK, r.bottom - k * BLOCK) } else { (r.top + k * BLOCK, r.top + (k + 1) * BLOCK) };
        let mut shades = [const { Vec::new() }; 4]; // runs of equal columns
        let mut x = r.left;
        for run in heights.chunk_by(|&a, &b| shade(a, k) == shade(b, k)) {
            let end = x + run.len() as i32 * column;
            shades[shade(run[0], k)].push(rect(x, y0, end.min(r.right), y1));
            x = end;
        }
        shades[3].iter().for_each(|&s| dc.fill(s, color));
        dc.dither(&shades[2], color);
        dc.dither(&shades[1], theme::mix(theme::BG, color, 0.5));
    }
}

/// Top of the y axis: 100 without data, otherwise a round number a bit above
/// the maximum that divides nicely into four grid steps.
pub(crate) fn scale(values: impl Iterator<Item = f64>, cap: Option<f64>) -> f64 {
    let Some(mut max) = values.reduce(f64::max) else { return 100.0 };
    if let Some(cap) = cap {
        max = max.min(cap);
    }
    let v = max.max(1.0) * 1.05;
    let p = 10f64.powf(v.log10().floor());
    [1.0, 1.6, 2.0, 2.4, 3.2, 4.0, 6.0, 8.0].into_iter().map(|m| m * p).find(|&m| v <= m).unwrap_or(10.0 * p)
}

pub struct Bar<'a> {
    pub label: &'a str,
    pub value: Option<f64>, // None = not measured yet: "--"
    pub highlight: bool,    // "this machine"
    pub grow: f64,          // 0..1 animation of the bar length and value
}

pub struct BarChart<'a> {
    pub font: &'a Font,
    pub log_min: Option<f64>, // logarithmic scale starting here
    pub colors: &'static Gradient,
    pub highlight: &'static Gradient,
}

impl<'a> BarChart<'a> {
    pub fn new(font: &'a Font) -> Self {
        Self { font, log_min: None, colors: &theme::COLD, highlight: &theme::LOAD }
    }

    pub fn draw(&self, dc: Dc, r: RECT, bars: &[Bar]) {
        const PITCH: i32 = 8; // LED segment of 6 pixels + gap
        let f = |v: f64| if self.log_min.is_some() { v.max(1e-6).log10() } else { v };
        let lo = self.log_min.map_or(0.0, f);
        let hi = f(bars.iter().filter_map(|b| b.value).fold(self.log_min.unwrap_or(1e-6), f64::max) * 1.05);

        let label_w = bars.iter().map(|b| dc.text_size(b.label, self.font).cx).max().unwrap_or(0).min((r.right - r.left) / 2);
        let value = dc.text_size("00000.00", self.font);
        let left = r.left + label_w + 10;
        let segments = ((r.right - left - value.cx - 8) / PITCH).max(1);
        let n = bars.len() as i32;

        for (i, bar) in (0..).zip(bars) {
            let (y0, y1) = (r.top + (r.bottom - r.top) * i / n, r.top + (r.bottom - r.top) * (i + 1) / n);
            let ty = (y0 + y1 - value.cy) / 2;
            let text = if bar.highlight { theme::WHITE } else { theme::TEXT };
            if bar.highlight {
                dc.fill(rect(r.left - 4, y0, left - 4, y1), theme::DARK_RED);
            }
            {
                let _clip = dc.clip(rect(r.left, y0, r.left + label_w, y1));
                dc.text(r.left, ty, bar.label, self.font, text);
            }
            let lit = bar.value.map_or(0, |v| {
                let t = if hi > lo { ((f(v) - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.0 };
                ((segments as f64 * t * bar.grow).round() as i32).max(1)
            });
            let shown = if bar.highlight { segments } else { lit }; // only "this machine" shows its unlit segments
            for k in 0..shown {
                let t = k as f64 / segments as f64;
                let c = match bar.highlight {
                    _ if k >= lit => theme::UNLIT,
                    true => self.highlight.at(t),
                    false => self.colors.at(1.3 * t),
                };
                let x = left + k * PITCH;
                dc.fill(rect(x, y0 + 2, x + PITCH - 2, (y1 - 1).max(y0 + 4)), c);
            }
            let number = bar.value.map_or("--".to_string(), |v| format!("{:.2}", v * bar.grow));
            dc.text(left + shown * PITCH + 4, ty, &number, self.font, text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn area_follows_the_line() {
        let pts = [POINT { x: 10, y: 100 }, POINT { x: 20, y: 50 }];
        assert_eq!([0, 10, 15, 20, 30].map(|x| y_at(&pts, x)), [100, 100, 75, 50, 50]);
    }

    #[test]
    fn axis_scale_is_round() {
        assert_eq!(scale([].into_iter(), None), 100.0);
        assert_eq!(scale([1432.0, 700.0].into_iter(), None), 1600.0);
        assert_eq!(scale([99_000.0, 150.0].into_iter(), Some(200.0)), 240.0);
        assert_eq!(scale([0.0].into_iter(), None), 1.6);
    }
}
