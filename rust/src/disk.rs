//! Quick read-only disk benchmark: seek times, linear reads and a transfer-rate
//! sweep across the whole drive.

use crate::drive::{self, AlignedBuf, Problem};
use crate::util::{Cancel, MB, Rng};
use std::time::Instant;

pub const SWEEP_SAMPLES: usize = 240;

/// Typical sequential speeds, MB/s, for the comparison chart.
pub const REFERENCES: [(&str, f64); 5] =
    [("5400 RPM HDD", 100.0), ("7200 RPM HDD", 165.0), ("SATA SSD", 550.0), ("NVMe Gen3 SSD", 3400.0), ("NVMe Gen4 SSD", 7000.0)];

#[derive(Clone, Copy, Debug)]
pub struct Stats {
    pub seek_ms: f64,
    pub track_to_track_ms: f64,
    pub buffered: f64, // MB/s of small random reads
    pub iops: f64,
    pub linear_read: f64, // MB/s
    pub linear_verify: f64,
}

/// One sample of the sweep, for the live graph.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    pub track: i64, // synthetic, for display
    pub tracks: i64,
    pub mbps: f64,
}

/// `None` if cancelled, `Some(Err)` if the drive cannot be tested.
pub fn run(index: u32, cancel: &Cancel, mut on_sample: impl FnMut(Sample)) -> Option<Result<Stats, Problem>> {
    const SMALL: usize = drive::ALIGN;
    const BIG: usize = 1024 * 1024;

    let Ok(file) = drive::open(index, 0) else {
        return Some(Err(Problem::Open));
    };
    let Ok(geo) = drive::geometry(&file) else {
        return Some(Err(Problem::Geometry));
    };
    if geo.bytes < 16 * 1024 * 1024 {
        return Some(Err(Problem::TooSmall));
    }
    let usable = geo.bytes - 8 * 1024 * 1024; // headroom at the very end
    let align = |v: u64| v - v % SMALL as u64;
    let mut small = AlignedBuf::new(SMALL);
    let mut big = AlignedBuf::new(BIG);

    // Average milliseconds of the successful 4K reads at the given offsets.
    let mut average_ms = |offsets: &mut dyn Iterator<Item = u64>| {
        let (mut total, mut done) = (0.0, 0u32);
        for off in offsets {
            if cancel.is_set() {
                break;
            }
            let t = Instant::now();
            if drive::read_at(&file, off, &mut small) {
                total += t.elapsed().as_secs_f64() * 1000.0;
                done += 1; // a failed read says nothing about latency
            }
        }
        if done > 0 { total / done as f64 } else { 0.0 }
    };

    let mut rng = Rng::new(0x5EED);
    let seek_ms = average_ms(&mut (0..200).map(|_| align(rng.below(usable))));
    let track = if geo.track_bytes > 0 { geo.track_bytes } else { BIG as u64 };
    let base = usable / 3;
    let track_to_track_ms = average_ms(&mut (0..200).map(|i| align(base + i * track)).take_while(|&o| o < usable));

    let mut linear = || {
        let (start, window) = (align(usable / 5), (usable / 4).min(256 * 1024 * 1024));
        let (t, mut read) = (Instant::now(), 0u64);
        while read < window && !cancel.is_set() && drive::read_at(&file, start + read, &mut big) {
            read += BIG as u64;
        }
        read as f64 / MB / t.elapsed().as_secs_f64()
    };
    let linear_read = linear();
    let linear_verify = linear(); // same region again

    let tracks = if geo.cylinders > 0 { geo.cylinders.min(100_000) } else { SWEEP_SAMPLES as i64 };
    for i in 0..SWEEP_SAMPLES as u64 {
        if cancel.is_set() {
            return None;
        }
        let off = align(usable / SWEEP_SAMPLES as u64 * i);
        let t = Instant::now();
        let ok = drive::read_at(&file, off, &mut big);
        let mbps = if ok { BIG as f64 / MB / t.elapsed().as_secs_f64() } else { 0.0 };
        on_sample(Sample { track: i as i64 * tracks / SWEEP_SAMPLES as i64, tracks, mbps });
    }
    if cancel.is_set() {
        return None;
    }
    let iops = if seek_ms > 0.0 { 1000.0 / seek_ms } else { 0.0 };
    Some(Ok(Stats { seek_ms, track_to_track_ms, buffered: iops * SMALL as f64 / MB, iops, linear_read, linear_verify }))
}
