//! The live panels: CPU load over time, cores, memory and volumes.

use super::App;
use crate::gdi::{Dc, inset, rect};
use crate::graph::block_area;
use crate::theme::{self, FREE, LOAD, USED};
use windows_sys::Win32::Foundation::RECT;

fn gib(bytes: f64) -> String {
    let v = bytes / (1u64 << 30) as f64;
    if v < 100.0 { format!("{v:.1} GiB") } else { format!("{v:.0} GiB") }
}

impl App {
    /// Mirrored load history with a box of all cores on the right.
    pub(super) fn paint_load(&self, dc: Dc, rc: RECT) {
        let (font, texts) = (&self.fonts().text, self.texts());
        let m = self.monitor.borrow();
        theme::panel(dc, rc, theme::FRAME_CPU, "", texts.cpu_load, font);
        let area = inset(rc, 10, 14);

        const BOX_W: i32 = 330;
        const COLUMN: i32 = 6;
        let graph = rect(area.left, area.top, area.right - BOX_W - 12, area.bottom);
        let columns = ((graph.right - graph.left) / COLUMN) as usize;
        let shown: Vec<f64> = m.total.iter().skip(m.total.len().saturating_sub(columns)).copied().collect();
        let left = graph.right - shown.len() as i32 * COLUMN; // the newest sample is at the right edge
        let mid = (graph.top + graph.bottom) / 2;
        dc.dither(&[rect(graph.left, mid - 1, graph.right, mid + 1)], theme::DOTS);
        block_area(dc, rect(left, graph.top, graph.right, mid), &shown, COLUMN, &LOAD, true);
        block_area(dc, rect(left, mid, graph.right, graph.bottom), &shown, COLUMN, &LOAD, false);
        dc.text(area.left, area.bottom - 13, &texts.uptime(super::now()), font, theme::GRAY);

        // Cores.
        let frame = rect(area.right - BOX_W, area.top - 2, area.right, area.bottom + 6);
        dc.fill(frame, theme::BG);
        theme::panel(dc, frame, theme::BORDER, "", texts.cores, font);
        theme::tab_right(dc, frame, theme::BORDER, &format!("{:.1} GHz", self.info.mhz / 1000.0), font);
        let inner = rect(frame.left + 10, frame.top + 12, frame.right - 10, frame.bottom - 4);
        let load = m.load();
        dc.text(inner.left, inner.top, "CPU", font, theme::WHITE);
        let segments = (inner.right - inner.left - 32 - 44) / 8;
        theme::meter(dc, inner.left + 32, inner.top + 4, 7, segments, load, &LOAD);
        dc.text_right(inner.right, inner.top, &format!("{:.0}%", load * 100.0), font, LOAD.at(load));

        const ROW: i32 = 15;
        let top = inner.top + ROW + 2;
        let rows = ((inner.bottom - top) / ROW).max(1);
        let n = m.cores.len() as i32;
        if n > rows * 2 {
            // Too many for a line each: one square per core.
            let cols = (inner.right - inner.left) / 14;
            for (i, core) in (0..).zip(&m.cores) {
                let v = core.back().copied().unwrap_or(0.0);
                let (x, y) = (inner.left + i % cols * 14, top + 4 + i / cols * 14);
                dc.fill(rect(x, y, x + 12, y + 12), if v < 0.05 { theme::UNLIT } else { LOAD.at(v) });
            }
            return;
        }
        let cols = if n > rows { 2 } else { 1 };
        let width = (inner.right - inner.left) / cols;
        const CELL: i32 = 5;
        for (i, core) in (0..).zip(&m.cores) {
            let (x, y) = (inner.left + i / rows * width, top + i % rows * ROW);
            let right = x + width - if cols > 1 { 6 } else { 0 };
            let track = rect(x + 32, y + 2, right - 44, y + ROW - 2);
            dc.text(x, y, &format!("C{i}"), font, theme::TEXT);
            dc.dither(&[track], theme::DOTS);
            let cells = (track.right - track.left) / CELL;
            for (k, &v) in (0..cells).zip(core.iter().rev()) {
                let cell = rect(track.right - (k + 1) * CELL, track.top, track.right - k * CELL, track.bottom);
                match v {
                    0.6.. => dc.fill(cell, LOAD.at(v)),
                    0.15.. => dc.dither(&[cell], LOAD.at(v)),
                    _ => {}
                }
            }
            let v = core.back().copied().unwrap_or(0.0);
            dc.text_right(right, y, &format!("{:.0}%", v * 100.0), font, LOAD.at(v));
        }
    }

    pub(super) fn paint_mem_use(&self, dc: Dc, rc: RECT) {
        let (font, texts) = (&self.fonts().text, self.texts());
        theme::panel(dc, rc, theme::FRAME_MEM, "", texts.mem, font);
        let area = inset(rc, 12, 14);
        let m = self.monitor.borrow();
        let m = &m.memory;
        let (total, available) = (m.total as f64, m.available as f64);
        theme::tab_right(dc, rc, theme::FRAME_MEM, &gib(total), font);
        let _clip = dc.clip(inset(rc, 1, 4));
        let rows = [
            (texts.used, total - available, total, &USED),
            (texts.available, available, total, &FREE),
            (texts.commit, m.committed as f64, m.commit_limit as f64, &theme::COMMIT),
        ];
        let segments = (area.right - area.left) / 8;
        let step = ((area.bottom - area.top) / rows.len() as i32).min(66);
        for (i, (label, value, max, gradient)) in (0..).zip(rows) {
            let y = area.top + 2 + i * step;
            let t = value / max.max(1.0);
            dc.text(area.left, y, label, font, theme::TEXT);
            dc.text_right(area.right, y, &gib(value), font, theme::WHITE);
            theme::meter(dc, area.left, y + 20, 14, segments, t * self.boot_anim(), gradient);
            dc.text(area.left, y + 37, &format!("{:.0}%", t * 100.0), font, gradient.at(t));
        }
    }

    pub(super) fn paint_volumes(&self, dc: Dc, rc: RECT) {
        let (font, texts) = (&self.fonts().text, self.texts());
        theme::panel(dc, rc, theme::FRAME_DISK, "", texts.disks, font);
        let area = inset(rc, 12, 14);
        let _clip = dc.clip(inset(rc, 1, 4));
        const STEP: i32 = 58;
        let segments = (area.right - area.left - 13 * 8 - 9 * 8) / 8;
        for (i, v) in (0..).zip(&self.info.volumes) {
            let y = area.top + 2 + i * STEP;
            if y + 50 > rc.bottom {
                break;
            }
            let (total, free) = (v.total as f64, v.free as f64);
            dc.text(area.left, y, &v.name, font, theme::WHITE);
            dc.text_right(area.right, y, &gib(total), font, theme::WHITE);
            for (k, (label, value, gradient)) in (1..).zip([(texts.free, free, &FREE), (texts.used, total - free, &USED)]) {
                let (y, t) = (y + k * 17, value / total.max(1.0));
                dc.text(area.left, y, &format!("{label} {:3.0}%", t * 100.0), font, theme::TEXT);
                theme::meter(dc, area.left + 13 * 8, y + 4, 7, segments, t * self.boot_anim(), gradient);
                dc.text_right(area.right, y, &gib(value), font, theme::TEXT);
            }
        }
    }
}
