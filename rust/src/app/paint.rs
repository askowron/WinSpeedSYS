//! Layout, the frame pipeline and the quick test screen. All coordinates are
//! canvas pixels; `render_frame` stretches the canvas to the client area and
//! applies the CRT look.

use super::{App, BUTTONS, Button, local_time, now};
use crate::gdi::{Dc, inset, rect};
use crate::graph::{Bar, BarChart, LineGraph, Series};
use crate::i18n::{Texts, block_size, fill};
use crate::theme;
use crate::worker::{Mode, Shared};
use crate::{cpu, disk, mem};
use std::time::Instant;
use windows_sys::Win32::Foundation::{COLORREF, RECT};

const CANVAS_W: i32 = 1600;
const CANVAS_H: i32 = 1000;
const BOOT_POWER_MS: u64 = 650; // tube warm-up
const BOOT_ROW_MS: u64 = 45; // system info appears row by row
const BOOT_TOTAL_MS: u64 = 2000;
const SCORE_MS: u64 = 900;

pub(super) fn blink(period_ms: u64) -> bool {
    (now() / period_ms).is_multiple_of(2)
}

fn ease_out(t: f64) -> f64 {
    1.0 - (1.0 - t).powi(3)
}

/// Panel rectangles for a client size.
#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub scale: f64, // client pixels per canvas pixel
    pub canvas_w: i32,
    pub canvas_h: i32,
    pub header: RECT,
    pub footer: RECT,
    pub load: RECT,
    pub sys_info: RECT,
    pub mem_use: RECT,
    pub volumes: RECT,
    pub cpu: RECT,
    pub disk_list: RECT,
    pub disk_graph: RECT,
    pub mem: RECT,
    pub buttons: [RECT; BUTTONS.len()],
}

impl Layout {
    pub const MARGIN: i32 = 12;
    pub const GAP: i32 = 16; // leaves room for the titles on the top edges

    pub fn new(w: i32, h: i32, t: &Texts) -> Layout {
        let scale = (w as f64 / CANVAS_W as f64).min(h as f64 / CANVAS_H as f64);
        let canvas_w = CANVAS_W.max((w as f64 / scale) as i32);
        let canvas_h = CANVAS_H.max((h as f64 / scale) as i32);
        let (m, gap) = (Self::MARGIN, Self::GAP);
        let header = rect(0, 0, canvas_w, 26);
        let footer = rect(0, canvas_h - 52, canvas_w, canvas_h);

        let (top, bottom) = (header.bottom + gap, footer.top - 8);
        let load = rect(m, top, canvas_w - m, top + 186);
        let (top, width) = (load.bottom + gap, (canvas_w - 4 * m) as f64);
        let info_r = m + (width * 0.345) as i32;
        let mem_r = m + (info_r - m) * 2 / 5;
        let sys_info = rect(m, top, info_r, top + ((bottom - top) as f64 * 0.63) as i32);
        let bench_r = info_r + m + (width * 0.275) as i32;
        let cpu = rect(info_r + m, top, bench_r, top + ((bottom - top) as f64 * 0.74) as i32);
        let disk_graph = rect(bench_r + m, top, canvas_w - m, top + (bottom - top - gap) / 2);

        let mut x = m;
        let buttons = BUTTONS.map(|(button, key)| {
            let w = (key.len() + button.label(t).chars().count() + 4) as i32 * 8;
            x += w + 10;
            rect(x - w - 10, footer.top + 14, x - 10, footer.top + 40)
        });
        Layout {
            scale,
            canvas_w,
            canvas_h,
            header,
            footer,
            load,
            sys_info,
            mem_use: rect(m, sys_info.bottom + gap, mem_r, bottom),
            volumes: rect(mem_r + m, sys_info.bottom + gap, info_r, bottom),
            cpu,
            disk_list: rect(cpu.left, cpu.bottom + gap, cpu.right, bottom),
            disk_graph,
            mem: rect(disk_graph.left, disk_graph.bottom + gap, disk_graph.right, bottom),
            buttons,
        }
    }
}

impl App {
    /// Progress 0..1 of an animation that began at `since`; 1 if not started.
    pub(super) fn anim(&self, since: Option<u64>, duration_ms: u64) -> f64 {
        match since {
            Some(t) if self.animate => ((now() - t) as f64 / duration_ms as f64).min(1.0),
            _ => 1.0,
        }
    }

    pub(super) fn score_anim(&self, since: Option<u64>) -> f64 {
        ease_out(self.anim(since, SCORE_MS))
    }

    pub(super) fn boot_anim(&self) -> f64 {
        ease_out(self.anim(self.boot_at.get(), BOOT_TOTAL_MS))
    }

    pub(super) fn booting(&self) -> bool {
        self.anim(self.boot_at.get(), BOOT_POWER_MS + 50) < 1.0
    }

    pub(super) fn animating(&self) -> bool {
        let scores = [self.cpu_done_at.get(), self.disk_done_at.get(), self.ext_done_at.get()];
        self.anim(self.boot_at.get(), BOOT_TOTAL_MS) < 1.0 || scores.into_iter().any(|t| self.anim(t, SCORE_MS) < 1.0)
    }

    /// scene -> canvas -> frame, then the CRT effects.
    pub(super) fn render_frame(&self) {
        if self.boot_at.get().is_none() {
            self.boot_at.set(Some(now())); // first visible frame
        }
        let looks = self.button_looks(); // sends messages, so before any borrow
        if looks != self.drawn_buttons.replace(looks) {
            self.invalidate_buttons();
        }

        let start = Instant::now();
        let (mut canvas, mut frame) = (self.canvas.borrow_mut(), self.frame.borrow_mut());
        let (canvas, frame) = (&mut *canvas, &mut *frame);
        let mut effect = self.effect.borrow_mut();
        self.paint_scene(canvas.dc());

        let (from, to) = ((canvas.w, canvas.h), (frame.w, frame.h));
        if from == to {
            frame.dc().blit(to.0 as i32, to.1 as i32, canvas.dc(), 0, 0);
        } else if to.0 >= from.0 {
            effect.upscale(canvas.pixels(), from, frame.pixels(), to);
        } else {
            frame.dc().shrink(to.0 as i32, to.1 as i32, canvas.dc(), from.0 as i32, from.1 as i32);
        }
        if self.crt_on.get() {
            effect.apply(frame.pixels(), to.0, to.1, self.layout.get().scale);
            effect.power_on(frame.pixels(), to.0, to.1, self.anim(self.boot_at.get(), BOOT_POWER_MS));
        }
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        let average = self.frame_ms.get();
        self.frame_ms.set(if average > 0.0 { average * 0.8 + ms * 0.2 } else { ms });
    }

    fn paint_scene(&self, dc: Dc) {
        let l = self.layout.get();
        // Draw from a copy, so the worker never waits for the screen.
        let r = self.worker.borrow().shared().clone();
        dc.fill(rect(0, 0, l.canvas_w, l.canvas_h), theme::BG);
        self.paint_header(dc, l.header);
        if self.ext_view.get() {
            self.paint_extended(dc, &r.ext);
        } else {
            self.paint_load(dc, l.load);
            self.paint_sys_info(dc, l.sys_info);
            self.paint_mem_use(dc, l.mem_use);
            self.paint_volumes(dc, l.volumes);
            self.paint_cpu(dc, l.cpu, &r);
            self.paint_disk_list(dc, l.disk_list, &r);
            self.paint_disk_graph(dc, l.disk_graph, &r);
            self.paint_mem(dc, l.mem, &r);
        }
        self.paint_footer(dc, &l, &r);
        if let Some(menu) = self.menu.get() {
            self.paint_menu(dc, menu);
        }
    }

    fn paint_header(&self, dc: Dc, rc: RECT) {
        // One frame line through the whole width, with the texts set into it.
        dc.fill(rect(rc.left, 13, rc.right, 14), theme::BORDER);
        let gap = |left: i32, right: i32| dc.fill(rect(left - 8, 13, right + 8, 14), theme::BG);

        // Rainbow stripes, 8-bit style.
        gap(14, 68 + 19 * 8);
        let stripes = [theme::RED, theme::ORANGE, theme::YELLOW, theme::GREEN, theme::BLUE];
        for (i, color) in (0..).zip(stripes) {
            for y in 0..rc.bottom - 9 {
                let x = 14 + i * 7 + (rc.bottom - 9 - y) / 2;
                dc.fill(rect(x, 4 + y, x + 5, 5 + y), color);
            }
        }
        let (y, font) = (5, &self.fonts().text);
        dc.text(68, y, "WinSpeedSYS", font, theme::WHITE);
        dc.text(68 + 12 * 8, y, concat!("Ver ", env!("CARGO_PKG_VERSION_MAJOR"), ".", env!("CARGO_PKG_VERSION_MINOR")), font, theme::CYAN);
        let title = "S Y S T E M   S P E E D   T E S T";
        let width = dc.text_size(title, font).cx;
        let x = (rc.right - width) / 2;
        gap(x, x + width);
        dc.text(x, y, title, font, theme::WHITE);

        let t = local_time();
        let colon = if blink(500) { ':' } else { ' ' };
        let clock = format!("{:04}-{:02}-{:02}  {:02}{colon}{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute);
        let x = rc.right - 14 - clock.len() as i32 * 8;
        gap(x, rc.right);
        dc.text_right(rc.right - 14, y, &clock, font, theme::WHITE);

        if self.ext_view.get() {
            // The quick screen has a whole panel for this.
            let (x, load) = (x - 230, self.monitor.borrow().load());
            gap(x, x + 200);
            dc.text(x, y, "CPU", font, theme::TEXT);
            theme::meter(dc, x + 32, 9, 8, 15, load, &theme::LOAD);
            dc.text_right(x + 192, y, &format!("{:.0}%", load * 100.0), font, theme::LOAD.at(load));
        }
    }

    fn paint_sys_info(&self, dc: Dc, rc: RECT) {
        let (i, font, t) = (&self.info, &self.fonts().text, self.texts());
        theme::panel(dc, rc, theme::FRAME_INFO, "", t.system_info, font);
        let area = inset(rc, 14, 13);
        let _clip = dc.clip(area);

        let or_na = |v: u32, text: String| if v > 0 { text } else { "n/a".into() };
        let l2 = or_na(i.l2_kb, format!("{} KB", i.l2_kb));
        let l3 = or_na(i.l3_kb, format!("{} MB", i.l3_kb / 1024));
        type Row = Option<(String, String, COLORREF)>; // None = half-height gap
        let row = |label: &str, value: String, color| -> Row { Some((label.into(), value, color)) };
        let mut rows = vec![
            row(t.processor, t.or_unknown(&i.cpu).into(), theme::CYAN),
            row("", fill(t.cores_threads, &[&format!("{:.0}", i.mhz), &i.cores, &i.threads]), theme::YELLOW),
            row("CPUID (TFMS)", i.cpuid.clone(), theme::WHITE),
            row(t.cache, format!("L2: {l2}   L3: {l3}"), theme::WHITE),
            None,
            row(
                t.memory_size,
                fill(t.memory_total_free, &[&format!("{:.0}", i.ram_total_mb), &format!("{:.0}", i.ram_free_mb)]),
                theme::CYAN,
            ),
            row(t.memory_bandwidth, fill(t.probe, &[&format!("{:.1}", i.ram_bandwidth)]), theme::YELLOW),
            row(t.page_file, format!("{:.0} MB", i.page_file_mb), theme::WHITE),
            None,
            row(t.gpu, t.or_unknown(&i.gpu).into(), theme::CYAN),
            row(t.gpu_memory, format!("{:.0} MB", i.gpu_memory_mb), theme::YELLOW),
            row(t.display_mode, i.display_mode.clone(), theme::WHITE),
            None,
        ];
        rows.extend(i.disks.iter().enumerate().map(|(n, d)| {
            let mark = if n == self.disk.get() { " <<" } else { "" };
            row(&(fill(t.hard_disk, &[&d.index]) + mark), t.disk_details(d), theme::GREEN)
        }));
        rows.extend([
            row("CD-ROM", t.cdrom(i), theme::GREEN),
            None,
            row("BIOS", i.bios.clone(), theme::MAGENTA),
            row(t.system, i.system.clone(), theme::MAGENTA),
            None,
            row(t.os, i.os.clone(), theme::WHITE),
            row(t.machine, format!("{}, {}", i.machine, t.uptime(now())), theme::WHITE),
        ]);

        // Tighter spacing if a machine has more disks than fit normally.
        let units: f64 = rows.iter().map(|r| if r.is_some() { 1.0 } else { 0.5 }).sum();
        let pitch = (((area.bottom - area.top) as f64 / units) as i32).min(18);

        // Boot-time reveal: rows appear one after another behind a block cursor.
        let visible = match self.boot_at.get() {
            Some(at) if self.animate => (now() - at).checked_sub(BOOT_POWER_MS).map_or(-1, |ms| (ms / BOOT_ROW_MS) as i32),
            _ => i32::MAX,
        };
        let (mut y, mut n) = (area.top, 0);
        for row in rows {
            let Some((label, value, color)) = row else {
                y += pitch / 2;
                continue;
            };
            if n < visible {
                dc.text(area.left, y, &label, font, theme::TEXT);
                dc.text(area.left + 18 * 8, y, &value, font, color);
            } else if n == visible {
                dc.fill(rect(area.left, y + 2, area.left + 8, y + 14), theme::WHITE);
            }
            n += 1;
            y += pitch;
        }
    }

    fn paint_cpu(&self, dc: Dc, rc: RECT, r: &Shared) {
        let t = self.texts();
        theme::panel(dc, rc, theme::FRAME_CPU, "F2", t.processor_benchmark, &self.fonts().text);
        let area = inset(rc, 14, 11);
        let _clip = dc.clip(inset(rc, 5, 5));
        let score = r.cpu;
        let testing = score.is_none() && self.mode.get() == Mode::Quick && self.is_running();
        let (boot, grow) = (self.boot_anim(), self.score_anim(self.cpu_done_at.get()));

        let mut bars = reference_bars(&cpu::REFERENCES, boot);
        bars.push(Bar { label: t.this_pc, value: score.map(|s| s.index), highlight: true, grow });
        let mut chart = BarChart::new(&self.fonts().tiny);
        chart.log_min = Some(0.7); // keeps the slowest entry (1.0) visible
        chart.draw(dc, rect(area.left, area.top + 82, area.right, area.bottom), &bars);

        for (i, (label, value)) in
            (0..).zip([("INT", score.map(|s| format!("{:.1} M/s", s.int))), ("FPU", score.map(|s| format!("{:.2} GF", s.fp)))])
        {
            let y = area.top + 10 + i * 20;
            dc.text(area.left, y, label, &self.fonts().text, theme::TEXT);
            dc.text(
                area.left + 32,
                y,
                value.as_deref().unwrap_or("--"),
                &self.fonts().text,
                if value.is_some() { theme::CYAN } else { theme::GRAY },
            );
        }
        const CELL: i32 = 7;
        let big = score.map_or("----.--".into(), |s| format!("{:.2}", s.index * grow));
        if !testing || blink(300) {
            theme::big_digits(dc, area.right, area.top + 6, &big, CELL, score.is_some());
        }
        let (unit, color) = match score {
            Some(_) => ("x 386DX-40".to_string(), theme::CYAN),
            None if testing => (t.testing.to_string(), theme::GRAY),
            None => (fill(t.press, &[&"F2"]), theme::GRAY),
        };
        dc.text_right(area.right, area.top + 6 + 7 * CELL + 6, &unit, &self.fonts().tiny, color);
    }

    fn paint_disk_list(&self, dc: Dc, rc: RECT, r: &Shared) {
        let t = self.texts();
        theme::panel(dc, rc, theme::FRAME_DISK, "F4", t.drive_speed, &self.fonts().text);
        let _clip = dc.clip(inset(rc, 5, 5));
        let label: String = match self.info.disks.get(self.disk.get()) {
            Some(d) => t.disk_model(d).chars().take(28).collect(),
            None => t.this_disk.into(),
        };
        let value = r.disk.as_ref().and_then(|d| d.as_ref().ok()).map(|d| d.linear_read);
        let mut bars = reference_bars(&disk::REFERENCES, self.boot_anim());
        bars.push(Bar { label: &label, value, highlight: true, grow: self.score_anim(self.disk_done_at.get()) });
        let mut chart = BarChart::new(&self.fonts().tiny);
        chart.log_min = Some(10.0);
        chart.colors = &theme::VIOLET;
        chart.highlight = &theme::FREE;
        chart.draw(dc, inset(rc, 14, 11), &bars);
    }

    /// "Label   value" in one of the two columns above the graphs.
    fn pair(&self, dc: Dc, area: RECT, cell: i32, label: &str, value: Option<String>, color: COLORREF) {
        let x = area.left + cell % 2 * (area.right - area.left) / 2;
        let y = area.top + cell / 2 * 18;
        dc.text(x, y, label, &self.fonts().text, theme::TEXT);
        let color = if value.is_some() { color } else { theme::GRAY };
        dc.text(x + 17 * 8, y, value.as_deref().unwrap_or("--"), &self.fonts().text, color);
    }

    fn paint_disk_graph(&self, dc: Dc, rc: RECT, r: &Shared) {
        let t = self.texts();
        theme::panel(dc, rc, theme::FRAME_DISK, "F2", t.disk_sweep, &self.fonts().text);
        let area = inset(rc, 14, 14);
        let _clip = dc.clip(inset(rc, 5, 5));
        if !self.info.raw_disk_access {
            return self.error_box(dc, rc, t.drive_not_ready, t.no_access);
        }
        let stats = match &r.disk {
            Some(Err(e)) => return self.error_box(dc, rc, t.drive_not_ready, t.problem(*e)),
            Some(Ok(stats)) => Some(stats),
            None => None,
        };

        type Get = fn(&disk::Stats) -> String;
        let items: [(&str, Get, COLORREF); 7] = [
            (t.average_seek, |s| format!("{:.3} ms", s.seek_ms), theme::YELLOW),
            (t.linear_read, |s| format!("{:.1} MB/s", s.linear_read), theme::CYAN),
            (t.track_to_track, |s| format!("{:.3} ms", s.track_to_track_ms), theme::MAGENTA),
            (t.linear_verify, |s| format!("{:.1} MB/s", s.linear_verify), theme::CYAN),
            (t.random_access, |s| format!("{:.3} ms", s.seek_ms), theme::RED), // the same reads as the seek test
            (t.buffered_read, |s| format!("{:.1} MB/s", s.buffered), theme::GREEN),
            (t.random_read, |s| format!("{:.0} IOPS", s.iops), theme::GREEN),
        ];
        for (cell, (label, get, color)) in (0..).zip(items) {
            self.pair(dc, area, cell, label, stats.map(get), color);
        }
        let info_y = area.top + 3 * 18;
        let mid = area.left + (area.right - area.left) / 2;
        if stats.is_some() {
            dc.text(mid, info_y, t.sweep_complete, &self.fonts().text, theme::GREEN);
        } else if let Some(s) = r.sweep.last() {
            dc.text(mid, info_y, &fill(t.testing_track, &[&s.track, &s.tracks]), &self.fonts().text, theme::WHITE);
        }

        let last = (disk::SWEEP_SAMPLES - 1) as f64; // fixed, so a live sweep grows left to right
        let mut graph = LineGraph::new(&self.fonts().tiny, (0.0, last));
        graph.x_ticks = percent_ticks(last);
        graph.fill = Some(&theme::COLD);
        graph.scan_head = stats.is_none();
        let points = r.sweep.iter().enumerate().map(|(i, s)| (i as f64, s.mbps)).collect();
        let series = Series { name: "", color: theme::BLUE, points, dots: false };
        graph.draw(dc, rect(area.left, info_y + 26, area.right, area.bottom), &[series]);
    }

    /// DOS-style red message box, centered in `rc`.
    pub(super) fn error_box(&self, dc: Dc, rc: RECT, head: &str, body: &str) {
        let font = &self.fonts().text;
        let (w, h) = (dc.text_size(body, font).cx + 48, 84);
        let (x, y) = ((rc.left + rc.right - w) / 2, (rc.top + rc.bottom - h) / 2);
        dc.fill(rect(x + 10, y + 8, x + w + 10, y + h + 8), theme::UNLIT);
        dc.fill(rect(x, y, x + w, y + h), theme::DARK_RED);
        dc.frame(rect(x + 5, y + 5, x + w - 5, y + h - 5), theme::WHITE);
        dc.text((rc.left + rc.right - dc.text_size(head, font).cx) / 2, y + 20, head, font, theme::YELLOW);
        dc.text(x + 24, y + 46, body, font, theme::WHITE);
    }

    fn paint_mem(&self, dc: Dc, rc: RECT, r: &Shared) {
        let t = self.texts();
        theme::panel(dc, rc, theme::FRAME_MEM, "F2", t.memory_test, &self.fonts().text);
        let mut area = inset(rc, 14, 14);
        let _clip = dc.clip(inset(rc, 5, 5));
        let (font, points) = (&self.fonts().text, &r.mem_points);

        dc.text(area.left, area.top, t.testing_memory, font, theme::TEXT);
        let state = match (r.mem_passed, points.last()) {
            (Some(true), _) => Some((t.passed.to_string(), theme::GREEN)),
            (Some(false), _) => Some((t.failed.to_string(), theme::RED)),
            (None, Some(p)) => Some((block_size(p.block_kb), theme::WHITE)),
            _ => None,
        };
        if let Some((text, color)) = state {
            dc.text(area.left + 27 * 8, area.top, &text, font, color);
        }
        area.top += 18;

        let speed = |v: f64| format!("{v:.0} MB/s");
        let at = |kb: f64| points.iter().find(|p| p.block_kb == kb).map(|p| speed(p.read));
        let peak = |get: fn(&mem::Point) -> f64| points.iter().map(get).reduce(f64::max).map(speed);
        self.pair(dc, area, 0, &fill(t.read_at, &[&"16 KB"]), at(16.0), theme::CYAN);
        self.pair(dc, area, 1, t.peak_read, peak(|p| p.read), theme::GREEN);
        self.pair(dc, area, 2, &fill(t.read_at, &[&"256 KB"]), at(256.0), theme::CYAN);
        self.pair(dc, area, 3, t.peak_write, peak(|p| p.write), theme::RED);
        self.pair(dc, area, 5, t.peak_copy, peak(|p| p.copy), theme::YELLOW);

        let line = |name, color, get: fn(&mem::Point) -> f64| Series {
            name,
            color,
            points: points.iter().map(|p| (p.block_kb, get(p))).collect(),
            dots: false,
        };
        let series =
            [line(t.read, theme::GREEN, |p| p.read), line(t.write, theme::RED, |p| p.write), line(t.copy, theme::YELLOW, |p| p.copy)];
        let blocks = mem::BLOCKS_KB;
        let graph = self.block_size_graph(blocks[0] as f64, blocks[blocks.len() - 1] as f64, 4.0, blocks[0] as f64);
        graph.draw(dc, rect(area.left, area.top + 2 * 18 + 26, area.right, area.bottom), &series);
    }

    /// Logarithmic block-size axis with the cache sizes marked.
    pub(super) fn block_size_graph(&self, min_kb: f64, max_kb: f64, tick_step: f64, first_tick: f64) -> LineGraph<'_> {
        let mut graph = LineGraph::new(&self.fonts().tiny, (min_kb, max_kb));
        graph.log_x = true;
        graph.markers = true;
        graph.x_ticks = std::iter::successors(Some(first_tick), |kb| Some(kb * tick_step))
            .take_while(|&kb| kb <= max_kb)
            .map(|kb| (kb, if kb < 1024.0 { format!("{kb:.0}K") } else { format!("{:.0}M", kb / 1024.0) }))
            .collect();
        graph.x_markers = [(self.info.l2_kb, "L2"), (self.info.l3_kb, "L3")]
            .into_iter()
            .filter(|&(kb, _)| kb > 0 && (kb as f64) < max_kb)
            .map(|(kb, name)| (kb as f64, name.to_string()))
            .collect();
        graph
    }

    fn paint_footer(&self, dc: Dc, l: &Layout, r: &Shared) {
        let t = self.texts();
        let (rc, font) = (l.footer, &self.fonts().text);
        dc.fill(rect(rc.left, rc.top, rc.right, rc.top + 1), theme::BORDER);

        // Function-key bar.
        for (((button, key), area), look) in BUTTONS.into_iter().zip(l.buttons).zip(self.drawn_buttons.get()) {
            let key_w = (key.len() as i32 + 1) * 8;
            let shift = if look.pushed { 2 } else { 0 };
            // Two pixels smaller than the control: room for the "pressed" offset.
            let b = rect(area.left + shift, area.top + shift, area.right - 2 + shift, area.bottom - 2 + shift);
            let (face, frame, key_text, text) = match look {
                _ if !look.enabled => (theme::BG, theme::UNLIT, theme::GRAY, theme::GRAY),
                _ if look.hover => (theme::ACTIVE, theme::HEADING, theme::RED, theme::WHITE),
                _ => (theme::BG, theme::BORDER, theme::RED, theme::WHITE),
            };
            dc.fill(b, face);
            dc.frame(b, if look.focus { theme::YELLOW } else { frame });
            let ty = (b.top + b.bottom - 15) / 2;
            dc.text(b.left + 9, ty, key, font, key_text);
            dc.text(b.left + key_w + 9, ty, button.label(t), font, text);
            if button == Button::Crt && self.crt_on.get() {
                dc.fill(rect(b.right - 9, b.top + 4, b.right - 4, b.top + 9), theme::GREEN);
            }
        }

        // Status line and overall progress.
        let running = self.is_running();
        let mut status = self.status_text();
        let (progress, complete) = if self.mode.get() == Mode::Extended {
            if running && !self.stopping.get() {
                status = t.phase(r.ext.phase);
            }
            (r.ext.progress, r.ext.done)
        } else {
            let sweep = if r.disk.is_some() { 1.0 } else { r.sweep.len() as f64 / disk::SWEEP_SAMPLES as f64 };
            let points = r.mem_points.len() as f64 / mem::BLOCKS_KB.len() as f64;
            let p = if r.cpu.is_some() { 0.2 } else { 0.0 } + 0.3 * points + 0.5 * sweep;
            (p, r.cpu.is_some() && r.mem_passed.is_some() && r.disk.is_some())
        };
        if running {
            let spinner = ['|', '/', '-', '\\'][(now() / 120 % 4) as usize];
            status = format!("{spinner} {status}");
        }
        const CELL: i32 = 10;
        let (left, right) = (l.buttons[BUTTONS.len() - 1].right + 24, rc.right - 14);
        let color = if running { theme::YELLOW } else { theme::WHITE };
        dc.text_fit(rect(left, rc.top + 9, right, rc.top + 27), &status, font, color);
        let total = (right - left) / CELL;
        let lit = if running || complete { (progress * total as f64).round() as i32 } else { 0 };
        for i in 0..total {
            let c = match i {
                _ if i < lit && complete => theme::GREEN,
                _ if i < lit => theme::COLD.at(i as f64 / total as f64),
                _ if i == lit && running && blink(240) => theme::WHITE,
                _ => theme::UNLIT,
            };
            dc.fill(rect(left + i * CELL, rc.top + 31, left + i * CELL + CELL - 2, rc.top + 40), c);
        }
    }
}

/// 0%, 25% .. 100% along an axis that ends at `max`.
pub(super) fn percent_ticks(max: f64) -> Vec<(f64, String)> {
    (0..=4).map(|q| (max * q as f64 / 4.0, format!("{}%", q * 25))).collect()
}

fn reference_bars<'a>(table: &[(&'a str, f64)], grow: f64) -> Vec<Bar<'a>> {
    table.iter().map(|&(label, v)| Bar { label, value: Some(v), highlight: false, grow }).collect()
}
