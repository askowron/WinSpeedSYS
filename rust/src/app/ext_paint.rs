//! The extended test screen (F6 / F7). Same rules as `paint`: canvas pixels only.

use super::App;
use super::paint::{Layout, blink, percent_ticks};
use crate::ext_bench::{self, CPU_ROWS, Cell, DiskState, FRACTAL_H, FRACTAL_W, MEM_CELLS, MemCheck, State, WORKLOADS};
use crate::ext_disk;
use crate::gdi::{Dc, inset, rect, rgb};
use crate::graph::{Bar, BarChart, LineGraph, Series};
use crate::i18n::{block_size, fill};
use crate::theme;
use windows_sys::Win32::Foundation::{COLORREF, RECT};

fn rate(v: f64) -> String {
    if v < 100.0 { format!("{v:.1}") } else { format!("{v:.0}") }
}

impl App {
    pub(super) fn paint_extended(&self, dc: Dc, r: &State) {
        let l = self.layout.get();
        let (m, gap) = (Layout::MARGIN, Layout::GAP);
        let (top, bottom, right) = (l.header.bottom + gap, l.footer.top - 8, l.canvas_w - m);
        let left_r = m + ((l.canvas_w - 3 * m) as f64 * 0.47) as i32;

        let cpu_b = top + 24 + CPU_ROWS as i32 * 44 + 10;
        let score_l = left_r - FRACTAL_W as i32 - 34;
        self.paint_ext_cpu(dc, rect(m, top, left_r, cpu_b), r);
        self.paint_ext_pi(dc, rect(m, cpu_b + gap, score_l - m, bottom), r);
        self.paint_ext_score(dc, rect(score_l, cpu_b + gap, left_r, bottom), r);

        let mem_b = top + ((bottom - top) as f64 * 0.38) as i32;
        let check_l = right - 300;
        self.paint_ext_latency(dc, rect(left_r + m, top, check_l - m, mem_b), &r.latency);
        self.paint_ext_mem_check(dc, rect(check_l, top, right, mem_b), &r.mem);
        self.paint_ext_disk(dc, rect(left_r + m, mem_b + gap, right, bottom), &r.disk);
    }

    fn paint_ext_cpu(&self, dc: Dc, rc: RECT, r: &State) {
        let (font, t) = (&self.fonts().text, self.texts());
        theme::panel(dc, rc, theme::FRAME_CPU, "F6", t.extended_cpu, font);
        let area = inset(rc, 14, 12);
        let _clip = dc.clip(inset(rc, 5, 5));

        // name | check | single | all | unit | scale
        let (c_single, c_multi, c_scale) = (area.left + 300, area.left + 420, area.right);
        let all = if r.threads > 0 { fill(t.threads, &[&r.threads]) } else { t.all_cores.into() };
        for (x, text) in [(c_single, t.one_core), (c_multi, &all), (c_scale, t.scaling)] {
            dc.text_right(x, area.top, text, font, theme::HEADING);
        }

        let threads = r.threads.max(1) as i32;
        let segments = (area.right - area.left) / 8;
        let mut y = area.top + 20;
        for (i, (w, row)) in WORKLOADS.iter().zip(&r.cpu).enumerate() {
            let active = r.active.filter(|a| a.0 == i);
            if active.is_some() {
                dc.fill(rect(area.left - 6, y - 2, area.right + 6, y + 18), theme::ACTIVE);
            }
            dc.text(area.left, y, t.workload(i), font, if active.is_some() { theme::WHITE } else { theme::TEXT });
            if row.single.is_some() {
                let (text, color) = if row.ok { ("OK", theme::GREEN) } else { (t.error_short, theme::RED) };
                dc.text(area.left + 19 * 8, y, text, font, color);
            }
            let number = |x: i32, value: Option<f64>, busy: bool, color: COLORREF| match value {
                Some(v) => dc.text_right(x, y, &rate(v), font, color),
                None if busy => dc.text_right(x, y, if blink(240) { "..." } else { "" }, font, theme::GRAY),
                None => dc.text_right(x, y, "--", font, theme::GRAY),
            };
            number(c_single, row.single, active.is_some(), theme::CYAN);
            number(c_multi, row.multi, active.is_some_and(|a| a.1), theme::YELLOW);
            dc.text(c_multi + 10, y, w.unit, font, theme::GRAY);

            // Full bar = perfect scaling over all threads; the thin one is a single core.
            let scale = match (row.single, row.multi) {
                (Some(single), Some(multi)) if single > 0.0 => Some(multi / single),
                _ => None,
            };
            if let Some(s) = scale {
                dc.text_right(c_scale, y, &format!("x{s:.2}"), font, theme::GREEN);
            }
            theme::meter(dc, area.left, y + 19, 8, segments, scale.unwrap_or(0.0) / threads as f64, &theme::LOAD);
            let one = if row.single.is_some() { (1.0 / threads as f64).max(1.0 / segments as f64) } else { 0.0 };
            theme::meter(dc, area.left, y + 29, 4, segments, one, &theme::COLD);
            y += 44;
        }
    }

    fn paint_ext_pi(&self, dc: Dc, rc: RECT, r: &State) {
        let (font, t) = (&self.fonts().text, self.texts());
        theme::panel(dc, rc, theme::FRAME_MATH, "", "pi", font);
        let area = inset(rc, 14, 14);
        let _clip = dc.clip(inset(rc, 5, 5));
        if r.pi.is_empty() {
            let text = if r.active.is_some_and(|a| a.0 == 0) { t.computing.into() } else { fill(t.press_key, &[&"F6"]) };
            return dc.text(area.left, area.top, &text, font, theme::GRAY);
        }
        // The verified digits scroll in as if they were being typed.
        let since = self.pi_at.get().unwrap_or_else(super::now);
        self.pi_at.set(Some(since));
        let digits = format!("3.{}", &r.pi[1..]);
        let shown = if self.animate { ((super::now() - since) / 4) as usize } else { usize::MAX };
        let shown = shown.min(digits.len());
        let cols = ((area.right - area.left) / 8).max(1) as usize;
        let lines = ((area.bottom - area.top) / 15).max(1) as usize;
        for (l, start) in (0..shown).step_by(cols).take(lines).enumerate() {
            let text = &digits[start..(start + cols).min(shown)];
            let y = area.top + l as i32 * 15;
            let color = theme::mix(theme::GREEN, rgb(0, 110, 60), l as f64 / lines as f64);
            dc.text(area.left, y, text, font, color);
            if start + text.len() == shown && shown < digits.len() {
                let x = area.left + text.len() as i32 * 8;
                dc.fill(rect(x, y + 1, x + 8, y + 14), theme::WHITE);
            }
        }
    }

    fn paint_ext_score(&self, dc: Dc, rc: RECT, r: &State) {
        let (font, t) = (&self.fonts().text, self.texts());
        theme::panel(dc, rc, theme::FRAME_MATH, "", t.score, font);
        let area = inset(rc, 14, 14);
        let _clip = dc.clip(inset(rc, 5, 5));

        let (fw, fh) = (FRACTAL_W as i32, FRACTAL_H as i32);
        let (fx, fy) = ((rc.left + rc.right - fw) / 2, area.bottom - fh);
        if r.fractal.is_empty() {
            dc.fill(rect(fx, fy, fx + fw, fy + fh), theme::UNLIT);
        } else {
            // Color cycling while a test runs.
            let shift = if self.animate && self.is_running() { super::now() / 60 } else { 0 };
            dc.indexed_image(fx, fy, FRACTAL_W, FRACTAL_H, &r.fractal, &ext_bench::fractal_palette(shift));
        }
        dc.frame(rect(fx - 1, fy - 1, fx + fw + 1, fy + fh + 1), theme::BORDER);

        const CELL: i32 = 5;
        let y = area.top + 18;
        let grow = self.score_anim(self.ext_done_at.get());
        let scores = [((rc.left + rc.right) / 2 - 16, t.single, r.scores.map(|s| s.0)), (area.right, t.multi, r.scores.map(|s| s.1))];
        for (right, label, value) in scores {
            dc.text_right(right, area.top - 2, label, font, theme::TEXT);
            let text = value.map_or("----".into(), |v| format!("{:.0}", v * grow));
            theme::big_digits(dc, right, y, &text, CELL, value.is_some());
        }

        let scaling = r.scores.map(|(single, multi)| multi / single);
        let measured = r.cpu.iter().filter(|c| c.single.is_some()).count();
        let correct = r.cpu.iter().filter(|c| c.single.is_some() && c.ok).count();
        let lines = [
            (t.all_vs_one, scaling.map(|s| format!("x{s:.2}")), theme::GREEN),
            (t.efficiency, scaling.map(|s| format!("{:.0}%", 100.0 * s / r.threads.max(1) as f64)), theme::CYAN),
            (
                t.verified,
                (measured > 0).then(|| fill(t.of, &[&correct, &measured])),
                if correct == measured { theme::GREEN } else { theme::RED },
            ),
        ];
        for (i, (label, value, color)) in (0..).zip(lines) {
            self.number_line(dc, area.left, area.right, y + 7 * CELL + 18 + i * 20, label, value, color);
        }
    }

    /// Label on the left, value (or "--") right-aligned.
    #[allow(clippy::too_many_arguments)]
    fn number_line(&self, dc: Dc, left: i32, right: i32, y: i32, label: &str, value: Option<String>, color: COLORREF) {
        dc.text(left, y, label, &self.fonts().text, theme::TEXT);
        let color = if value.is_some() { color } else { theme::GRAY };
        dc.text_right(right, y, value.as_deref().unwrap_or("--"), &self.fonts().text, color);
    }

    fn paint_ext_latency(&self, dc: Dc, rc: RECT, latency: &[(f64, f64)]) {
        let (font, t) = (&self.fonts().text, self.texts());
        theme::panel(dc, rc, theme::FRAME_MEM, "", t.latency, font);
        let area = inset(rc, 14, 14);
        let _clip = dc.clip(inset(rc, 5, 5));
        match latency {
            [] => dc.text(area.left, area.top, t.latency_hint, font, theme::GRAY),
            [first, rest @ ..] => {
                let mut text = format!("Cache {:.1} ns", first.1);
                if let Some(last) = rest.last().filter(|_| latency.len() == ext_bench::LATENCY_POINTS) {
                    text += &format!("   RAM {:.1} ns", last.1);
                }
                dc.text(area.left, area.top, &text, font, theme::WHITE);
            }
        }
        let series = Series { name: "", color: theme::MAGENTA, points: latency.to_vec(), dots: false };
        let max_kb = (4u32 << (ext_bench::LATENCY_POINTS - 1)) as f64;
        self.block_size_graph(4.0, max_kb, 4.0, 8.0).draw(dc, rect(area.left, area.top + 22, area.right, area.bottom), &[series]);
    }

    fn paint_ext_mem_check(&self, dc: Dc, rc: RECT, m: &MemCheck) {
        let (font, t) = (&self.fonts().text, self.texts());
        theme::panel(dc, rc, theme::FRAME_MEM, "", t.pattern_test, font);
        let area = inset(rc, 14, 14);
        let _clip = dc.clip(inset(rc, 5, 5));
        if m.cells.is_empty() {
            dc.text(area.left, area.top, t.pattern_hint, font, theme::GRAY);
        } else {
            dc.text(area.left, area.top, &format!("{:.0} MB  {}", m.size_mb, t.pattern(m.pattern)), font, theme::WHITE);
            let errors = fill(t.errors, &[&m.errors]);
            let (text, color) = match m.errors {
                0 if m.done => (format!("{}, {errors}", t.passed), theme::GREEN),
                0 => (errors, theme::GREEN),
                _ => (errors, theme::RED),
            };
            dc.text(area.left, area.top + 18, &text, font, color);
        }

        // Block map in the spirit of the DOS defragmenter.
        const COLS: i32 = 16;
        let y = area.top + 40;
        let (w, h) = ((area.right - area.left) / COLS, ((area.bottom - y) / (MEM_CELLS as i32 / COLS)).max(4));
        for i in 0..MEM_CELLS {
            let color = match m.cells.get(i) {
                None | Some(Cell::Untouched) => theme::UNLIT,
                Some(Cell::Written) => theme::BLUE,
                Some(Cell::Verified) => theme::GREEN,
                Some(Cell::Bad) => theme::RED,
            };
            let (x, y) = (area.left + i as i32 % COLS * w, y + i as i32 / COLS * h);
            dc.fill(rect(x, y, x + w - 3, y + h - 3), color);
        }
    }

    fn paint_ext_disk(&self, dc: Dc, rc: RECT, d: &DiskState) {
        let (font, t) = (&self.fonts().text, self.texts());
        let model = self.info.disks.get(self.disk.get()).map_or("--", |d| t.disk_model(d));
        let title = fill(t.disk, &[&model]);
        theme::panel(dc, rc, theme::FRAME_DISK, "F4", &title, font);
        let area = inset(rc, 14, 14);
        let _clip = dc.clip(inset(rc, 5, 5));
        if d.error.is_some() || !self.info.raw_disk_access {
            return self.error_box(dc, rc, t.drive_not_ready, d.error.map_or(t.no_access, |e| t.problem(e)));
        }

        // Sequential speed by block size.
        dc.text(area.left, area.top, t.sequential, font, theme::HEADING);
        let labels = ext_disk::BLOCKS_KB.map(|kb| block_size(kb as f64));
        let bars: Vec<Bar> = labels
            .iter()
            .enumerate()
            .map(|(i, label)| Bar { label, value: d.blocks.get(i).map(|b| b.1), highlight: false, grow: 1.0 })
            .collect();
        let half = area.left + (area.right - area.left) * 58 / 100;
        let bars_b = area.top + 20 + bars.len() as i32 * 18;
        let mut chart = BarChart::new(&self.fonts().tiny);
        chart.colors = &theme::FREE;
        chart.draw(dc, rect(area.left, area.top + 20, half - 20, bars_b), &bars);

        // Numbers.
        let us = |v: Option<f64>| v.map(|v| format!("{v:.0} us"));
        let iops = |v: Option<f64>| v.map(|v| format!("{v:.0} IOPS"));
        let numbers = [
            (&*fill(t.random_4k, &[&"QD1"]), iops(d.stats.map(|s| s.iops)), theme::GREEN),
            (&*fill(t.random_4k, &[&"QD32"]), iops(d.iops_q32), theme::YELLOW),
            (t.access_min, us(d.stats.map(|s| s.min)), theme::CYAN),
            (t.access_median, us(d.stats.map(|s| s.median)), theme::CYAN),
            (t.access_average, us(d.stats.map(|s| s.avg)), theme::CYAN),
            (t.access_p99, us(d.stats.map(|s| s.p99)), theme::MAGENTA),
            (t.access_max, us(d.stats.map(|s| s.max)), theme::RED),
        ];
        for (i, (label, value, color)) in (0..).zip(numbers) {
            self.number_line(dc, half, area.right, area.top + i * 18, label, value, color);
        }

        // Access time across the drive.
        let y = bars_b + 14;
        dc.text(area.left, y, t.access_by_position, font, theme::HEADING);
        let mut graph = LineGraph::new(&self.fonts().tiny, (0.0, 1.0));
        graph.x_ticks = percent_ticks(1.0);
        // Keep the scale useful when a few reads take very long.
        let mut times: Vec<f64> = d.access.iter().map(|a| a.1).collect();
        if !times.is_empty() {
            let i = (times.len() - 1) * 98 / 100;
            graph.y_cap = Some(*times.select_nth_unstable_by(i, f64::total_cmp).1 * 1.3);
        }
        let series = Series { name: "", color: theme::YELLOW, points: d.access.clone(), dots: true };
        graph.draw(dc, rect(area.left, y + 20, area.right, area.bottom), &[series]);
    }
}
