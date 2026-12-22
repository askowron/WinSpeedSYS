//! The graphical report: one self-contained HTML file with inline SVG charts,
//! no external resources.

use crate::ext_bench::{self, FRACTAL_H, FRACTAL_W, WORKLOADS};
use crate::graph::scale;
use crate::i18n::{Texts, block_size, fill};
use crate::report::access_times;
use crate::sysinfo::SysInfo;
use crate::worker::Shared;
use crate::{cpu, disk};
use std::fmt::{self, Write};

// Series colors, checked for contrast and color blindness on the dark background.
const BLUE: &str = "#3987e5";
const GREEN: &str = "#199e70";
const AMBER: &str = "#c98500";

const STYLE: &str = "
:root{color-scheme:dark}*{box-sizing:border-box}
body{margin:0;background:#060807;color:#c4c8c6;font:14px/1.5 Consolas,'Lucida Console',monospace;-webkit-print-color-adjust:exact;print-color-adjust:exact}
main{max-width:1240px;margin:0 auto;padding:24px 20px 40px}
header{display:flex;flex-wrap:wrap;gap:4px 24px;align-items:baseline;justify-content:space-between;margin-bottom:22px}
h1{font-size:22px;margin:0;color:#fff;font-weight:400;letter-spacing:.12em}
.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,480px),1fr));gap:24px 16px}
section{position:relative;border:1px solid #55645c;background:#0b0e0d;padding:22px 16px 14px;min-width:0;break-inside:avoid}
section.disk{border-color:#5f5596}section.mem{border-color:#7d784b}section.math{border-color:#8c4b50}section.wide{grid-column:1/-1}
h2{position:absolute;top:-11px;left:16px;margin:0;padding:0 8px;background:#060807;color:#fff;font-size:14px;font-weight:400}
h3{margin:14px 0 4px;font-size:13px;font-weight:400;color:#82afaa}
table{width:100%;border-collapse:collapse}td,th{padding:2px 8px 2px 0;text-align:left;font-weight:400;vertical-align:top;overflow-wrap:anywhere}
th{color:#8f9693}td.n,th.n{text-align:right;font-variant-numeric:tabular-nums;white-space:nowrap}.scroll{overflow-x:auto}.scroll table{min-width:820px}.scroll td,.scroll th{padding-right:14px}
.tiles{display:flex;flex-wrap:wrap;gap:8px 34px;margin-bottom:10px}.tile b{display:block;font-size:30px;line-height:1.2;color:#ffd98a;font-weight:400}
.tile span,.dim{color:#8f9693}.big b{font-size:48px}
.bar{display:grid;grid-template-columns:minmax(90px,30%) 1fr 84px;gap:10px;align-items:center;height:19px}
.bar i{display:block;height:11px;border-radius:0 3px 3px 0;background:#4b5cc4}.bar.me{color:#fff}.bar.me i{background:#e6b455}
.bar span:first-child{overflow:hidden;white-space:nowrap;text-overflow:ellipsis}.bar span:last-child{text-align:right}
svg{display:block;width:100%;height:auto}svg text{fill:#8f9693;font:11px Consolas,monospace}
.key{display:flex;gap:18px;margin:6px 0}.key i{display:inline-block;width:16px;height:3px;margin-right:7px;vertical-align:middle}
.ok{color:#7dd79b}.bad{color:#ff7b80}.pi{overflow-wrap:anywhere;color:#6fbf8b;font-size:12px;margin:0}
summary{cursor:pointer;margin-top:8px;color:#8f9693}img{image-rendering:pixelated;max-width:100%;border:1px solid #464e4c}
#tip{position:fixed;display:none;pointer-events:none;padding:5px 9px;background:#1b211f;border:1px solid #82afaa;color:#fff;white-space:pre;z-index:9}
";

// Shows the values of the nearest point of a chart. Every `svg` with a
// `data-tips` attribute lists its points as [x, y, text]; y is null where only
// the horizontal position counts.
const SCRIPT: &str = "
const tip=document.getElementById('tip');
for(const svg of document.querySelectorAll('svg[data-tips]')){
 const pts=JSON.parse(svg.dataset.tips),mark=svg.querySelector('.mark');
 svg.addEventListener('pointermove',e=>{
  const p=new DOMPoint(e.clientX,e.clientY).matrixTransform(svg.getScreenCTM().inverse());
  let best=null,d=1e9;
  for(const q of pts){const k=Math.hypot(q[0]-p.x,q[1]===null?0:q[1]-p.y);if(k<d){d=k;best=q}}
  if(!best)return;
  mark.setAttribute('transform','translate('+best[0]+','+(best[1]??0)+')');mark.style.display='';
  tip.textContent=best[2];tip.style.display='block';
  tip.style.left=Math.min(e.clientX+16,innerWidth-tip.offsetWidth-8)+'px';
  tip.style.top=Math.min(e.clientY+16,innerHeight-tip.offsetHeight-8)+'px'});
 svg.addEventListener('pointerleave',()=>{tip.style.display='none';mark.style.display='none'});
}
";

/// Text made safe for HTML content and quoted attributes.
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '"' => out += "&quot;",
            '\'' => out += "&#39;",
            _ => out.push(c),
        }
    }
    out
}

fn base64(data: &[u8]) -> String {
    const CHARS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let v = (0..3).fold(0u32, |v, i| v << 8 | chunk.get(i).copied().unwrap_or(0) as u32);
        for i in 0..4 {
            out.push(if i <= chunk.len() { CHARS[(v >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// 8-bit BMP file of the Mandelbrot picture.
fn fractal_bmp(pixels: &[u8]) -> Vec<u8> {
    let (w, h) = (FRACTAL_W as u32, FRACTAL_H as u32); // the width is a multiple of 4: no row padding
    let start = 14 + 40 + 256 * 4;
    let mut out = b"BM".to_vec();
    for v in [start + w * h, 0, start, 40, w, h, 1 | 8 << 16, 0, w * h, 0, 0, 0, 0] {
        out.extend(v.to_le_bytes());
    }
    out.extend(ext_bench::fractal_palette(0).iter().flat_map(|c| c.to_le_bytes()));
    pixels.as_chunks::<FRACTAL_W>().0.iter().rev().for_each(|row| out.extend(row)); // stored bottom row first
    out
}

/// Plot area inside the 640x250 view box of every chart.
const X0: f64 = 58.0;
const X1: f64 = 630.0;
const Y0: f64 = 12.0;
const Y1: f64 = 222.0;

struct Chart {
    y_max: f64,
    body: String,
    tips: Vec<String>, // JSON arrays
}

impl Chart {
    /// `ticks`: position 0..1 and label along the x axis.
    fn new(y_max: f64, ticks: &[(f64, String)]) -> Chart {
        let mut c = Chart { y_max, body: String::new(), tips: Vec::new() };
        for i in 0..=4 {
            let (v, y) = (y_max * i as f64 / 4.0, Y1 - (Y1 - Y0) * i as f64 / 4.0);
            let stroke = if i == 0 { "#55645c" } else { "#252b29" };
            c.body += &format!(
                "<path d='M{X0} {y:.1}H{X1}' stroke='{stroke}'/><text x='{}' y='{:.1}' text-anchor='end'>{v:.0}</text>",
                X0 - 7.0,
                y + 4.0
            );
        }
        for (t, label) in ticks {
            let anchor = if *t > 0.97 {
                "end"
            } else if *t < 0.03 {
                "start"
            } else {
                "middle"
            };
            c.body += &format!("<text x='{:.1}' y='{}' text-anchor='{anchor}'>{}</text>", Self::x(*t), Y1 + 18.0, esc(label));
        }
        c
    }

    fn x(t: f64) -> f64 {
        X0 + (X1 - X0) * t
    }

    fn y(&self, v: f64) -> f64 {
        Y1 - (Y1 - Y0) * (v / self.y_max).clamp(0.0, 1.0)
    }

    /// `points`: position 0..1 and value.
    fn line(&mut self, points: &[(f64, f64)], color: &str, area: bool, markers: bool) {
        let path: Vec<String> = points.iter().map(|&(t, v)| format!("{:.1} {:.1}", Self::x(t), self.y(v))).collect();
        let (Some(first), Some(last)) = (points.first(), points.last()) else { return };
        let path = path.join("L");
        if area {
            self.body +=
                &format!("<path d='M{path}L{:.1} {Y1}L{:.1} {Y1}Z' fill='{color}' fill-opacity='.25'/>", Self::x(last.0), Self::x(first.0));
        }
        self.body += &format!("<path d='M{path}' fill='none' stroke='{color}' stroke-width='2' stroke-linejoin='round'/>");
        for &(t, v) in points.iter().filter(|_| markers) {
            self.body +=
                &format!("<circle cx='{:.1}' cy='{:.1}' r='4' fill='{color}' stroke='#0b0e0d' stroke-width='2'/>", Self::x(t), self.y(v));
        }
    }

    /// `text` is shown near position `t`, or only near the point if `v` is given.
    fn tip(&mut self, t: f64, v: Option<f64>, text: &str) {
        let y = v.map_or("null".into(), |v| format!("{:.1}", self.y(v)));
        // Our own labels, checked by a test in `i18n`: no quotes, backslashes or control characters except line ends.
        self.tips.push(format!("[{:.1},{y},\"{}\"]", Self::x(t), text.replace('\n', "\\n")));
    }

    fn finish(self, label: &str) -> String {
        let mark = if self.tips.iter().any(|t| t.contains(",null,")) {
            format!("<path d='M0 {Y0}V{Y1}' stroke='#c4c8c6' stroke-opacity='.6'/>")
        } else {
            "<circle r='6' fill='none' stroke='#fff' stroke-width='2'/>".into()
        };
        format!(
            "<svg viewBox='0 0 640 250' role='img' aria-label=\"{}\" data-tips=\"{}\">{}<g class='mark' style='display:none'>{mark}</g></svg>",
            esc(label),
            esc(&format!("[{}]", self.tips.join(","))),
            self.body
        )
    }
}

fn position(t: &Texts, at: f64) -> String {
    fill(t.at_position, &[&format!("{:.0}", at * 100.0)])
}

fn percent_ticks() -> Vec<(f64, String)> {
    (0..=4).map(|q| (q as f64 / 4.0, format!("{}%", q * 25))).collect()
}

fn bar(o: &mut String, label: &str, t: f64, value: &str, me: bool) {
    let class = if me { "bar me" } else { "bar" };
    let _ = write!(
        o,
        "<div class='{class}'><span title=\"{0}\">{0}</span><i style='width:{1:.1}%'></i><span>{2}</span></div>",
        esc(label),
        t.clamp(0.005, 1.0) * 100.0,
        esc(value)
    );
}

/// Reference bars on a logarithmic scale, with this machine at the end.
fn comparison(o: &mut String, t: &Texts, table: &[(&str, f64)], min: f64, label: &str, value: f64) {
    let max = table.iter().map(|r| r.1).fold(value, f64::max);
    let length = |v: f64| (v / min).max(1.0).ln() / (max / min).ln();
    table.iter().for_each(|(name, v)| bar(o, name, length(*v), &format!("{v:.1}"), false));
    bar(o, label, length(value), &format!("{value:.1}"), true);
    let _ = write!(o, "<div class='dim'>{}</div>", esc(t.log_scale));
}

fn tile(o: &mut String, value: &str, label: &str) {
    let _ = write!(o, "<div class='tile'><b>{}</b><span>{}</span></div>", esc(value), esc(label));
}

fn verdict(ok: bool, good: &str, bad: &str) -> String {
    if ok { format!("<span class='ok'>&#10003; {good}</span>") } else { format!("<span class='bad'>&#10007; {bad}</span>") }
}

fn system(o: &mut String, t: &Texts, i: &SysInfo) -> fmt::Result {
    write!(o, "<section><h2>{}</h2><table>", esc(t.system_info))?;
    let mut rows = vec![
        (t.processor.to_string(), t.or_unknown(&i.cpu).to_string()),
        (String::new(), fill(t.cores_threads, &[&format!("{:.0}", i.mhz), &i.cores, &i.threads])),
        ("CPUID".into(), i.cpuid.clone()),
        (t.cache.into(), format!("L2 {}, L3 {}", block_size(i.l2_kb as f64), block_size(i.l3_kb as f64))),
        (t.memory_size.into(), format!("{:.0} MB, {}", i.ram_total_mb, fill(t.probe, &[&format!("{:.0}", i.ram_bandwidth)]))),
        (t.gpu.into(), format!("{}, {:.0} MB", t.or_unknown(&i.gpu), i.gpu_memory_mb)),
        (t.display_mode.into(), i.display_mode.clone()),
    ];
    rows.extend(i.disks.iter().map(|d| (fill(t.hard_disk, &[&d.index]), t.disk_details(d))));
    rows.extend([("BIOS".into(), i.bios.clone()), (t.system.into(), i.system.clone()), (t.os.into(), i.os.clone())]);
    for (k, v) in rows {
        write!(o, "<tr><th>{}</th><td>{}</td></tr>", esc(&k), esc(&v))?;
    }
    *o += "</table></section>";
    Ok(())
}

fn quick(o: &mut String, t: &Texts, r: &Shared, disk_name: &str) -> fmt::Result {
    if let Some(c) = r.cpu {
        write!(o, "<section><h2>{}</h2><div class='tiles'>", esc(t.processor_benchmark))?;
        tile(o, &format!("{:.0}", c.index), "x 386DX-40");
        tile(o, &format!("{:.1}", c.int), t.integer);
        tile(o, &format!("{:.2}", c.fp), t.float);
        *o += "</div>";
        comparison(o, t, &cpu::REFERENCES, 0.7, t.this_pc, c.index);
        *o += "</section>";
    }
    if let Some(passed) = r.mem_passed {
        let points = &r.mem_points;
        let at = |i: usize| i as f64 / (points.len() - 1).max(1) as f64;
        let ticks: Vec<_> = points.iter().enumerate().step_by(2).map(|(i, p)| (at(i), block_size(p.block_kb))).collect();
        let mut chart = Chart::new(scale(points.iter().flat_map(|p| [p.read, p.write, p.copy]), None), &ticks);
        type Get = fn(&crate::mem::Point) -> f64;
        let series: [(&str, &str, Get); 3] = [(t.read, BLUE, |p| p.read), (t.write, GREEN, |p| p.write), (t.copy, AMBER, |p| p.copy)];
        for (_, color, get) in series {
            let line: Vec<_> = points.iter().enumerate().map(|(i, p)| (at(i), get(p))).collect();
            chart.line(&line, color, false, true);
        }
        for (i, p) in points.iter().enumerate() {
            let lines: Vec<String> = series.iter().map(|(name, _, get)| format!("{name}: {:.0} MB/s", get(p))).collect();
            let text = format!("{}\n{}", block_size(p.block_kb), lines.join("\n"));
            chart.tip(at(i), None, &text);
        }
        write!(
            o,
            "<section class='mem'><h2>{}</h2>{}<div class='key'>",
            esc(t.memory_test),
            verdict(passed, t.data_verified, t.data_errors)
        )?;
        for (name, color, _) in series {
            write!(o, "<span><i style='background:{color}'></i>{name}</span>")?;
        }
        write!(
            o,
            "</div>{}<details><summary>{}</summary><table><tr><th>{}</th><th class='n'>{}</th><th class='n'>{}</th><th class='n'>{}</th></tr>",
            chart.finish(t.memory_test),
            t.table,
            t.block,
            t.read,
            t.write,
            t.copy
        )?;
        for p in points {
            write!(
                o,
                "<tr><td>{}</td><td class='n'>{:.0}</td><td class='n'>{:.0}</td><td class='n'>{:.0}</td></tr>",
                block_size(p.block_kb),
                p.read,
                p.write,
                p.copy
            )?;
        }
        *o += "</table></details></section>";
    }
    match &r.disk {
        Some(Ok(d)) => {
            write!(o, "<section class='disk'><h2>{}</h2><div class='tiles'>", esc(&fill(t.disk, &[&disk_name])))?;
            tile(o, &format!("{:.0}", d.linear_read), &format!("MB/s, {}", t.linear_read));
            tile(o, &format!("{:.3}", d.seek_ms), &format!("ms, {}", t.average_seek));
            tile(o, &format!("{:.3}", d.track_to_track_ms), &format!("ms, {}", t.track_to_track));
            tile(o, &format!("{:.0}", d.iops), &format!("IOPS, {}", t.random_read));
            write!(o, "</div><h3>{}</h3>", esc(t.read_across))?;
            let at = |i: usize| i as f64 / (disk::SWEEP_SAMPLES - 1) as f64;
            let mut chart = Chart::new(scale(r.sweep.iter().map(|s| s.mbps), None), &percent_ticks());
            let line: Vec<_> = r.sweep.iter().enumerate().map(|(i, s)| (at(i), s.mbps)).collect();
            chart.line(&line, BLUE, true, false);
            for (x, v) in line {
                chart.tip(x, None, &format!("{v:.0} MB/s\n{}", position(t, x)));
            }
            *o += &chart.finish(t.read_across);
            write!(o, "<h3>{}</h3>", esc(t.read_compared))?;
            comparison(o, t, &disk::REFERENCES, 10.0, disk_name, d.linear_read);
            *o += "</section>";
        }
        Some(Err(e)) => {
            write!(o, "<section class='disk'><h2>{}</h2><p class='bad'>{}</p></section>", esc(t.disk_test), esc(t.problem(*e)))?
        }
        None => {}
    }
    Ok(())
}

fn extended(o: &mut String, t: &Texts, r: &Shared, disk_name: &str) -> fmt::Result {
    let x = &r.ext;
    let note = if x.done { "" } else { t.incomplete };
    write!(o, "<section class='wide'><h2>{}: {} / {} {note}</h2>", t.extended_test, t.one_core, t.all_cores)?;
    if let Some((single, multi)) = x.scores {
        *o += "<div class='tiles big'>";
        tile(o, &format!("{single:.0}"), t.one_core);
        tile(o, &format!("{multi:.0}"), &format!("{} ({})", t.all_cores, fill(t.threads, &[&x.threads])));
        tile(o, &format!("x{:.2}", multi / single), t.scaling);
        write!(o, "</div><p class='dim'>{}</p>", t.score_unit)?;
    }
    write!(
        o,
        "<div class='scroll'><table><tr><th>{}</th><th class='n'>{}</th><th class='n'>{}</th><th>{}</th><th class='n'>{}</th><th style='width:32%'>{}</th><th>{}</th></tr>",
        t.workload, t.one_core, t.all_cores, t.unit, t.scaling, t.perfect_share, t.result
    )?;
    for (n, (w, row)) in WORKLOADS.iter().zip(&x.cpu).enumerate() {
        let Some(single) = row.single else { continue };
        let scaling = row.multi.map(|m| m / single.max(1e-9));
        let dash = || "--".to_string();
        write!(
            o,
            "<tr><td>{}</td><td class='n'>{single:.1}</td><td class='n'>{}</td><td>{}</td><td class='n'>{}</td><td><div class='bar' style='grid-template-columns:1fr 44px'><i style='width:{:.1}%'></i><span>{}</span></div></td><td>{}</td></tr>",
            esc(t.workload(n)),
            row.multi.map_or_else(dash, |m| format!("{m:.1}")),
            esc(w.unit),
            scaling.map_or_else(dash, |s| format!("x{s:.2}")),
            scaling.map_or(0.0, |s| s / x.threads.max(1) as f64 * 100.0).min(100.0),
            scaling.map_or_else(dash, |s| format!("{:.0}%", s / x.threads.max(1) as f64 * 100.0)),
            verdict(row.ok, "OK", t.error)
        )?;
    }
    *o += "</table></div></section>";

    if !x.latency.is_empty() {
        let at = |i: usize| i as f64 / (ext_bench::LATENCY_POINTS - 1) as f64;
        let ticks: Vec<_> = x.latency.iter().enumerate().step_by(3).map(|(i, p)| (at(i), block_size(p.0))).collect();
        let mut chart = Chart::new(scale(x.latency.iter().map(|p| p.1), None), &ticks);
        let line: Vec<_> = x.latency.iter().enumerate().map(|(i, p)| (at(i), p.1)).collect();
        chart.line(&line, BLUE, false, true);
        for (i, (kb, ns)) in x.latency.iter().enumerate() {
            chart.tip(at(i), None, &format!("{ns:.1} ns\n{}: {}", t.block, block_size(*kb)));
        }
        write!(
            o,
            "<section class='mem'><h2>{}</h2>{}<details><summary>{}</summary><table>",
            esc(t.latency),
            chart.finish(t.latency),
            t.table
        )?;
        for (kb, ns) in &x.latency {
            write!(o, "<tr><td>{}</td><td class='n'>{ns:.1} ns</td></tr>", block_size(*kb))?;
        }
        *o += "</table></details>";
        if x.mem.done {
            let text = format!("{:.0} MB, {}", x.mem.size_mb, fill(t.errors, &[&x.mem.errors]));
            write!(o, "<h3>{}</h3>{}", esc(t.pattern_test), verdict(x.mem.errors == 0, &text, &text))?;
        }
        *o += "</section>";
    }

    if let Some(e) = &x.disk.error {
        write!(o, "<section class='disk'><h2>{}</h2><p class='bad'>{}</p></section>", esc(t.disk_test), esc(t.problem(*e)))?;
    } else if let Some(s) = x.disk.stats {
        write!(o, "<section class='disk'><h2>{}</h2><div class='tiles'>", esc(&fill(t.disk, &[&disk_name])))?;
        tile(o, &format!("{:.0}", s.iops), &format!("IOPS, {}", fill(t.random_4k, &[&"QD1"])));
        tile(o, &x.disk.iops_q32.map_or("--".into(), |v| format!("{v:.0}")), &format!("IOPS, {}", fill(t.random_4k, &[&"QD32"])));
        tile(o, &format!("{:.0}", s.median), &format!("us, {}", t.access_median));
        write!(o, "</div><h3>{}</h3>", esc(t.sequential))?;
        let max = x.disk.blocks.iter().map(|b| b.1).fold(1e-9, f64::max);
        for (kb, v) in &x.disk.blocks {
            bar(o, &block_size(*kb as f64), v / max, &format!("{v:.1}"), false);
        }
        write!(o, "<h3>{}</h3>", esc(t.access_by_position))?;
        let mut chart = Chart::new(scale(x.disk.access.iter().map(|a| a.1), Some(s.p99 * 1.3)), &percent_ticks());
        for &(at, us) in &x.disk.access {
            let (cx, cy) = (Chart::x(at), chart.y(us));
            write!(chart.body, "<circle cx='{cx:.1}' cy='{cy:.1}' r='1.6' fill='{BLUE}'/>")?;
            chart.tip(at, Some(us), &format!("{us:.0} us\n{}", position(t, at)));
        }
        let times = access_times(t, &s).map(|(label, us)| format!("{label}: {us:.0} us"));
        let chart = chart.finish(t.access_by_position);
        write!(o, "{chart}<div class='dim'>{}<br>{}</div></section>", esc(&times.join("; ")), esc(t.top_note))?;
    }

    if !x.pi.is_empty() {
        write!(o, "<section class='math'><h2>{}</h2><p class='pi'>3.{}</p></section>", t.pi, &x.pi[1..])?;
    }
    if x.fractal.len() == FRACTAL_W * FRACTAL_H {
        let image = base64(&fractal_bmp(&x.fractal));
        write!(
            o,
            "<section class='math'><h2>mandelbrot</h2><img width='640' alt='Mandelbrot set' src='data:image/bmp;base64,{image}'></section>"
        )?;
    }
    Ok(())
}

fn write_page(o: &mut String, t: &Texts, i: &SysInfo, r: &Shared, disk_name: &str, when: &str) -> fmt::Result {
    write!(
        o,
        "<!DOCTYPE html>\n<html lang='{1}'><head><meta charset='utf-8'><meta name='viewport' content='width=device-width,initial-scale=1'>\
         <title>{2}, {0}</title><style>{STYLE}</style></head><body><main>\
         <header><h1>{2}</h1><span>{0}</span></header><div class='grid'>",
        esc(when),
        t.lang.code(),
        esc(t.report_title)
    )?;
    system(o, t, i)?;
    quick(o, t, r, disk_name)?;
    let have_ext = r.ext.cpu[0].single.is_some();
    if have_ext {
        extended(o, t, r, disk_name)?;
    }
    if r.cpu.is_none() && !have_ext {
        write!(o, "<section><h2>{}</h2><p>{}</p></section>", t.results, esc(t.no_results))?;
    }
    writeln!(o, "</div></main><div id='tip'></div><script>{SCRIPT}</script></body></html>")
}

pub fn build(t: &Texts, info: &SysInfo, results: &Shared, disk_name: &str, when: &str) -> String {
    let mut page = String::new();
    write_page(&mut page, t, info, results, disk_name, when).expect("writing to a String cannot fail");
    page
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::Problem;
    use crate::i18n::Lang;

    #[test]
    fn base64_padding() {
        assert_eq!([&b"Man"[..], b"Ma", b"M", b""].map(base64), ["TWFu", "TWE=", "TQ==", ""]);
    }

    #[test]
    fn page_escapes_names_and_works_without_results() {
        let info = SysInfo { cpu: "<b>\"Żółty\" & 'x'</b>".into(), ..Default::default() };
        let page = build(Lang::En.texts(), &info, &Shared::default(), "", "now");
        assert!(page.contains("&lt;b&gt;&quot;Żółty&quot; &amp; &#39;x&#39;&lt;/b&gt;") && !page.contains("<b>\""));
        assert!(page.contains("No benchmark results"));
        let r = Shared { disk: Some(Err(Problem::Open)), ..Default::default() };
        assert!(build(Lang::En.texts(), &info, &r, "", "now").contains("needs Administrator"));
    }
}
