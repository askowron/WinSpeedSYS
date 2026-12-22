//! The text report. See `report_html` for the graphical one.

use crate::ext_bench::{AccessStats, WORKLOADS};
use crate::i18n::{Texts, block_size, fill};
use crate::sysinfo::SysInfo;
use crate::worker::Shared;
use std::fmt::{self, Write};

const LABEL: usize = 28;

fn write(o: &mut String, t: &Texts, i: &SysInfo, r: &Shared, disk: &str) -> fmt::Result {
    let title = format!("{} - System Speed Test", t.report_title);
    writeln!(o, "{title}\n{}\n", "=".repeat(title.chars().count()))?;
    let mut row = |label: &str, value: String| writeln!(o, "{label:<LABEL$}: {value}");
    row(t.processor, t.or_unknown(&i.cpu).into())?;
    row("", fill(t.cores_threads, &[&format!("{:.0}", i.mhz), &i.cores, &i.threads]))?;
    row("CPUID (TFMS)", i.cpuid.clone())?;
    row(t.cache, format!("L2 {}, L3 {}", block_size(i.l2_kb as f64), block_size(i.l3_kb as f64)))?;
    row(t.memory_size, format!("{:.0} MB", i.ram_total_mb))?;
    row(t.memory_bandwidth, fill(t.probe, &[&format!("{:.1}", i.ram_bandwidth)]))?;
    row(t.gpu, t.or_unknown(&i.gpu).into())?;
    row(t.gpu_memory, format!("{:.0} MB", i.gpu_memory_mb))?;
    row(t.display_mode, i.display_mode.clone())?;
    for d in &i.disks {
        row(&fill(t.hard_disk, &[&d.index]), t.disk_details(d))?;
    }
    row("CD-ROM", t.cdrom(i))?;
    row("BIOS", i.bios.clone())?;
    row(t.system, i.system.clone())?;
    row(t.os, i.os.clone())?;

    let x = &r.ext;
    let have_ext = x.cpu[0].single.is_some();
    if r.cpu.is_none() && !have_ext {
        writeln!(o, "\n{}", t.no_results)?;
    }
    if let Some(c) = r.cpu {
        writeln!(o)?;
        writeln!(o, "{:<LABEL$}: {:.2}", t.index, c.index)?;
        writeln!(o, "{:<LABEL$}: {:.2}", t.integer, c.int)?;
        writeln!(o, "{:<LABEL$}: {:.2}", t.float, c.fp)?;
    }
    if let Some(passed) = r.mem_passed {
        writeln!(o, "\n{:<LABEL$}: {}", t.memory, if passed { t.passed } else { t.failed })?;
        writeln!(o, "{:>10}{:>14}{:>14}{:>14}  MB/s", t.block, t.read, t.write, t.copy)?;
        for p in &r.mem_points {
            writeln!(o, "{:>10}{:14.1}{:14.1}{:14.1}", block_size(p.block_kb), p.read, p.write, p.copy)?;
        }
    }
    match &r.disk {
        Some(Ok(d)) => {
            writeln!(o, "\n{:<LABEL$}: {disk}", t.tested_disk)?;
            writeln!(o, "{:<LABEL$}: {:.3} ms", t.average_seek, d.seek_ms)?;
            writeln!(o, "{:<LABEL$}: {:.3} ms", t.track_to_track, d.track_to_track_ms)?;
            writeln!(o, "{:<LABEL$}: {:.1} MB/s", t.buffered_read, d.buffered)?;
            writeln!(o, "{:<LABEL$}: {:.0} IOPS", t.random_read, d.iops)?;
            writeln!(o, "{:<LABEL$}: {:.1} MB/s", t.linear_read, d.linear_read)?;
            writeln!(o, "{:<LABEL$}: {:.1} MB/s", t.linear_verify, d.linear_verify)?;
        }
        Some(Err(e)) => writeln!(o, "\n{:<LABEL$}: {}", t.disk_test, t.problem(*e))?,
        None => {}
    }
    if !have_ext {
        return Ok(());
    }

    let title = if x.done { t.extended_test.to_string() } else { format!("{} {}", t.extended_test, t.incomplete) };
    writeln!(o, "\n{title}\n{}", "-".repeat(title.chars().count()))?;
    writeln!(o, "{:<20}{:>14}{:>16}{:>11}{:>16}  {}", t.workload, t.one_core, t.all_cores, t.unit, t.scaling, t.result)?;
    for (n, (w, row)) in WORKLOADS.iter().zip(&x.cpu).enumerate() {
        let Some(single) = row.single else { continue };
        write!(o, "{:<20}{single:>14.1}", t.workload(n))?;
        match row.multi {
            Some(multi) => write!(o, "{multi:>16.1}{:>11}{:>16.2}", w.unit, multi / single.max(1e-9))?,
            None => write!(o, "{:>16}{:>11}{:>16}", "--", w.unit, "--")?,
        }
        writeln!(o, "  {}", if row.ok { "OK" } else { t.error })?;
    }
    if let Some((single, multi)) = x.scores {
        writeln!(o, "\n{}", t.score_unit)?;
        writeln!(o, "{:<LABEL$}: {single:.0}", t.one_core)?;
        writeln!(o, "{:<LABEL$}: {multi:.0} ({})", t.all_cores, fill(t.threads, &[&x.threads]))?;
    }
    if !x.latency.is_empty() {
        writeln!(o, "\n{}", t.latency)?;
        for (kb, ns) in &x.latency {
            writeln!(o, "{:>10}{ns:10.1}", block_size(*kb))?;
        }
    }
    if x.mem.done {
        writeln!(o, "\n{}: {:.0} MB, {}", t.pattern_test, x.mem.size_mb, fill(t.errors, &[&x.mem.errors]))?;
    }
    if let Some(e) = x.disk.error {
        writeln!(o, "\n{:<LABEL$}: {}", t.disk_test, t.problem(e))?;
    }
    if let (Some(s), Some(q32)) = (x.disk.stats, x.disk.iops_q32) {
        writeln!(o, "\n{:<LABEL$}: {disk}\n{}", t.tested_disk, t.sequential)?;
        for (kb, rate) in &x.disk.blocks {
            writeln!(o, "{:>10}{rate:10.1}", block_size(*kb as f64))?;
        }
        writeln!(o, "{:<LABEL$}: {:.0} IOPS", fill(t.random_4k, &[&"QD1"]), s.iops)?;
        writeln!(o, "{:<LABEL$}: {q32:.0} IOPS", fill(t.random_4k, &[&"QD32"]))?;
        for (label, us) in access_times(t, &s) {
            writeln!(o, "{label:<LABEL$}: {us:.1} us")?;
        }
    }
    Ok(())
}

pub(crate) fn access_times(t: &Texts, s: &AccessStats) -> [(&'static str, f64); 5] {
    [(t.access_min, s.min), (t.access_median, s.median), (t.access_average, s.avg), (t.access_p99, s.p99), (t.access_max, s.max)]
}

/// The whole report as UTF-8 with BOM and CRLF line ends, ready for Notepad.
pub fn build(t: &Texts, info: &SysInfo, results: &Shared, disk: &str) -> String {
    let mut text = String::from("\u{FEFF}");
    write(&mut text, t, info, results, disk).expect("writing to a String cannot fail");
    text.replace('\n', "\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::Problem;
    use crate::i18n::Lang;

    #[test]
    fn report_format() {
        let mut info = SysInfo { cpu: "Procesor Żółty".into(), ..Default::default() };
        let mut r = Shared::default();
        let text = build(Lang::En.texts(), &info, &r, "");
        assert!(text.starts_with('\u{FEFF}') && text.contains("Żółty") && text.contains("No benchmark results"));
        assert!(!text.replace("\r\n", "").contains(['\r', '\n']));

        info.cpu.clear();
        r.disk = Some(Err(Problem::TooSmall));
        r.ext.cpu[0].single = Some(100.0);
        r.ext.cpu[0].multi = Some(750.0);
        let text = build(Lang::En.texts(), &info, &r, "");
        assert!(text.contains("The drive is too small to test.") && text.contains("(incomplete)") && text.contains("7.50  OK"));
        assert!(!text.contains("No benchmark results"));
    }
}
