//! Disk half of the extended test: sequential speed by block size, access time
//! across the drive and random reads with a deep queue. Strictly read-only.

use crate::drive::{self, ALIGN, AlignedBuf, Problem};
use crate::ext_bench::{AccessStats, Phase, Publish};
use crate::util::{Cancel, MB, Rng};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{ERROR_IO_PENDING, GetLastError};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OVERLAPPED, ReadFile};
use windows_sys::Win32::System::IO::{CreateIoCompletionPort, GetQueuedCompletionStatus, OVERLAPPED};

pub const BLOCKS_KB: [u32; 6] = [4, 16, 64, 256, 1024, 4096];
const BIG: usize = 4 * 1024 * 1024;
const QUEUE: usize = 32;

/// Random 4K reads with `QUEUE` requests in flight, through a completion port.
fn queued_iops(index: u32, blocks: u64, time: Duration, cancel: &Cancel) -> f64 {
    let Ok(file) = drive::open(index, FILE_FLAG_OVERLAPPED) else { return 0.0 };
    // SAFETY: the file handle is valid; a null result is checked before use.
    let port = unsafe { CreateIoCompletionPort(file.as_raw_handle(), null_mut(), 0, 1) };
    if port.is_null() {
        return 0.0;
    }
    // SAFETY: a freshly created handle that nothing else owns.
    let port = unsafe { OwnedHandle::from_raw_handle(port) };

    let mut buf = AlignedBuf::new(ALIGN * QUEUE);
    let data = buf.as_mut_ptr();
    // SAFETY: OVERLAPPED is a plain C struct for which all-zero is valid.
    let mut requests: Box<[OVERLAPPED; QUEUE]> = Box::new(unsafe { std::mem::zeroed() });
    let slots = requests.as_mut_ptr();
    let mut rng = Rng::new(4242);

    // Starts a read in the given slot; false if it could not be queued.
    let mut issue = |slot: usize| {
        let offset = rng.below(blocks) * ALIGN as u64;
        // SAFETY: slot < QUEUE and has no request in flight. `requests` and
        // `buf` outlive every request because the loop below drains them all.
        unsafe {
            let request = slots.add(slot);
            *request = std::mem::zeroed();
            (*request).Anonymous.Anonymous.Offset = offset as u32;
            (*request).Anonymous.Anonymous.OffsetHigh = (offset >> 32) as u32;
            ReadFile(file.as_raw_handle(), data.add(slot * ALIGN), ALIGN as u32, null_mut(), request) != 0
                || GetLastError() == ERROR_IO_PENDING
        }
    };

    let start = Instant::now();
    let mut in_flight = (0..QUEUE).filter(|&slot| issue(slot)).count();
    let (mut done, mut last) = (0u64, Duration::ZERO);
    while in_flight > 0 {
        let (mut bytes, mut key, mut finished) = (0u32, 0usize, null_mut::<OVERLAPPED>());
        // SAFETY: all out-pointers are valid locals.
        let ok = unsafe { GetQueuedCompletionStatus(port.as_raw_handle(), &mut bytes, &mut key, &mut finished, u32::MAX) };
        if finished.is_null() {
            // The port itself failed: the kernel may still write to the
            // buffers, so leak them rather than free memory in use.
            std::mem::forget((buf, requests));
            return 0.0;
        }
        in_flight -= 1;
        let now = start.elapsed();
        if ok != 0 && bytes == ALIGN as u32 {
            done += 1;
            last = now;
        }
        // SAFETY: completed requests always point into `requests`.
        let slot = unsafe { finished.offset_from(slots) } as usize;
        if now < time && !cancel.is_set() && issue(slot) {
            in_flight += 1;
        }
    }
    if done > 0 { done as f64 / last.as_secs_f64() } else { 0.0 }
}

fn statistics(mut us: Vec<f64>) -> AccessStats {
    us.sort_by(f64::total_cmp);
    let (n, sum) = (us.len(), us.iter().sum::<f64>());
    AccessStats {
        iops: n as f64 / (sum / 1e6),
        min: us[0],
        avg: sum / n as f64,
        median: us[n / 2],
        p99: us[(n * 99 / 100).min(n - 1)],
        max: us[n - 1],
    }
}

/// Covers overall progress `p0..1`.
pub fn run(index: u32, cancel: &Cancel, publish: Publish, p0: f64) {
    let fail = |why: Problem| publish(&mut |s| s.disk.error = Some(why));
    let step = |phase: Phase, t: f64| {
        publish(&mut |s| {
            s.phase = phase;
            s.progress = p0 + (1.0 - p0) * t;
        })
    };

    let Ok(file) = drive::open(index, 0) else { return fail(Problem::Open) };
    let Ok(geo) = drive::geometry(&file) else { return fail(Problem::Geometry) };
    if geo.bytes < 256 << 20 {
        return fail(Problem::TooSmall);
    }
    let mut buf = AlignedBuf::new(BIG);
    let blocks = (geo.bytes - BIG as u64) / ALIGN as u64; // 4K positions, clear of the very end

    // Sequential read by block size, each in its own region of the drive.
    for (i, kb) in BLOCKS_KB.into_iter().enumerate() {
        step(Phase::DiskSequential { kb }, 0.5 * i as f64 / BLOCKS_KB.len() as f64);
        let size = kb as usize * 1024;
        let begin = (geo.bytes as f64 * (0.08 + 0.14 * i as f64)) as u64 / BIG as u64 * BIG as u64;
        let (start, mut bytes) = (Instant::now(), 0u64);
        while start.elapsed() < Duration::from_millis(600)
            && !cancel.is_set()
            && begin + bytes + size as u64 <= geo.bytes
            && drive::read_at(&file, begin + bytes, &mut buf[..size])
        {
            bytes += size as u64;
        }
        let rate = bytes as f64 / MB / start.elapsed().as_secs_f64();
        if cancel.is_set() {
            return;
        }
        publish(&mut |s| s.disk.blocks.push((kb, rate)));
    }

    // Access time: random 4K reads, one at a time.
    const SAMPLES: usize = 1000;
    step(Phase::DiskAccess, 0.5);
    let mut rng = Rng::new(99);
    let mut us = Vec::with_capacity(SAMPLES);
    let start = Instant::now();
    for i in 0..SAMPLES {
        if cancel.is_set() {
            return;
        }
        if start.elapsed() > Duration::from_secs(6) {
            break; // slow hard disk: fewer samples are enough
        }
        let block = rng.below(blocks);
        let t = Instant::now();
        if !drive::read_at(&file, block * ALIGN as u64, &mut buf[..ALIGN]) {
            continue;
        }
        let time = t.elapsed().as_secs_f64() * 1e6;
        us.push(time);
        publish(&mut |s| {
            s.disk.access.push((block as f64 / blocks as f64, time));
            s.progress = p0 + (1.0 - p0) * (0.5 + 0.3 * i as f64 / SAMPLES as f64);
        });
    }
    if us.is_empty() {
        return fail(Problem::Read);
    }
    let stats = statistics(us);
    publish(&mut |s| s.disk.stats = Some(stats));

    step(Phase::DiskQueue, 0.82);
    let iops = queued_iops(index, blocks, Duration::from_millis(1500), cancel);
    if !cancel.is_set() {
        publish(&mut |s| s.disk.iops_q32 = Some(iops));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statistics_of_known_samples() {
        let s = statistics((1..=100).rev().map(f64::from).collect());
        assert_eq!((s.min, s.median, s.p99, s.max, s.avg), (1.0, 51.0, 100.0, 100.0, 50.5));
        assert!((s.iops - 1e6 / 50.5).abs() < 1e-6);
    }
}
