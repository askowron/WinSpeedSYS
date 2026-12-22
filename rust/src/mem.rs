//! Quick memory benchmark: read / write / copy throughput for block sizes from
//! L1 to main memory.

use crate::util::{Cancel, MB};
use std::hint::black_box;
use std::time::Instant;

pub const BLOCKS_KB: [usize; 14] = [8, 16, 32, 64, 128, 256, 512, 1024, 2048, 4096, 8192, 16384, 32768, 65536];

#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub block_kb: f64,
    pub read: f64, // MB/s
    pub write: f64,
    pub copy: f64,
}

/// MB/s of `op` over a constant byte budget, so every block size takes a
/// similar time.
fn rate(bytes: usize, mut op: impl FnMut(usize)) -> f64 {
    let reps = (512 * 1024 * 1024 / bytes).max(1);
    let start = Instant::now();
    (0..reps).for_each(&mut op);
    bytes as f64 * reps as f64 / MB / start.elapsed().as_secs_f64()
}

fn measure(kb: usize) -> (Point, bool) {
    let bytes = kb * 1024;
    let src: Vec<u64> = (0..bytes as u64 / 8).map(|i| i.wrapping_mul(0x9E37_79B9_7F4A_7C15)).collect();
    let mut dst = vec![0u64; src.len()];
    let read = rate(bytes, |_| {
        black_box(black_box(&src[..]).iter().fold(0u64, |s, &v| s.wrapping_add(v)));
    });
    let write = rate(bytes, |i| black_box(&mut dst[..]).fill((i as u64 & 0xFF) * 0x0101_0101_0101_0101));
    let copy = rate(bytes, |_| black_box(&mut dst[..]).copy_from_slice(black_box(&src)));
    (Point { block_kb: kb as f64, read, write, copy }, dst == src)
}

/// Returns whether all data survived, or `None` if cancelled. `on_point` gets
/// every finished block size.
pub fn run(cancel: &Cancel, mut on_point: impl FnMut(Point)) -> Option<bool> {
    let mut passed = true;
    for kb in BLOCKS_KB {
        if cancel.is_set() {
            return None;
        }
        let (point, ok) = measure(kb);
        passed &= ok;
        on_point(point);
    }
    Some(passed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_block_is_measured_and_verified() {
        let (p, ok) = measure(8);
        assert!(ok && p.read > 0.0 && p.write > 0.0 && p.copy > 0.0);
    }
}
