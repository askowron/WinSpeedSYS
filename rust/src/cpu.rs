//! Quick CPU benchmark (integer + floating point) normalized to a single
//! index, plus a nostalgic table of historical CPUs as in the original SpeedSys.

use crate::util::Cancel;
use std::hint::black_box;
use std::time::Instant;

/// Illustrative reference points, not lab-measured. The index unit is one 386DX-40.
pub const REFERENCES: [(&str, f64); 15] = [
    ("386DX-40", 1.0),
    ("486DX2-50", 3.2),
    ("Am5x86-133", 6.4),
    ("Pentium-133", 8.1),
    ("P5SC-233", 14.0),
    ("PentiumII-233", 15.2),
    ("K6-2-266", 16.5),
    ("Celeron-333", 20.3),
    ("PentiumII-400", 27.4),
    ("Celeron-500", 30.6),
    ("K6-III-450", 35.0),
    ("Athlon-600", 42.8),
    ("Core i5 (2015)", 4200.0),
    ("Ryzen 5 (2019)", 9500.0),
    ("Core i9 (2023)", 26000.0),
];

#[derive(Clone, Copy, Debug)]
pub struct Score {
    pub int: f64,   // sieve throughput, M numbers/s
    pub fp: f64,    // matrix multiply, GFLOPS
    pub index: f64, // combined, same unit as REFERENCES
}

/// Sieve of Eratosthenes: scalar and branchy, like general integer code. Best
/// of three passes, to filter out scheduling noise and clock ramp-up.
fn integer_test(cancel: &Cancel) -> Option<f64> {
    const N: usize = 24_000_000;
    let mut sieve = vec![1u8; N];
    let mut best = 0.0f64;
    for _ in 0..3 {
        sieve.fill(1);
        let start = Instant::now();
        sieve[..2].fill(0);
        let mut i = 2;
        while i * i < N {
            if cancel.is_set() {
                return None;
            }
            if sieve[i] != 0 {
                sieve[i * i..].iter_mut().step_by(i).for_each(|v| *v = 0);
            }
            i += 1;
        }
        black_box(&sieve);
        best = best.max(N as f64 / start.elapsed().as_secs_f64() / 1e6);
    }
    Some(best)
}

/// Naive matrix multiply, repeated until the timing window is stable.
fn float_test(cancel: &Cancel) -> Option<f64> {
    const M: usize = 96;
    let a: Vec<f64> = (0..M * M).map(|i| (i % 97) as f64 * 0.5).collect();
    let b: Vec<f64> = (0..M * M).map(|i| (i % 89) as f64 * 0.25).collect();
    let mut c = vec![0.0f64; M * M];
    let start = Instant::now();
    let mut reps = 0u32;
    loop {
        if cancel.is_set() {
            return None;
        }
        for (row_a, row_c) in a.as_chunks::<M>().0.iter().zip(c.as_chunks_mut::<M>().0) {
            for (&aik, row_b) in row_a.iter().zip(b.as_chunks::<M>().0) {
                for (out, &bkj) in row_c.iter_mut().zip(row_b) {
                    *out += aik * bkj;
                }
            }
        }
        black_box(&mut c);
        reps += 1;
        let seconds = start.elapsed().as_secs_f64();
        if seconds >= 0.3 {
            return Some(2.0 * (M * M * M) as f64 * reps as f64 / seconds / 1e9);
        }
    }
}

/// `None` if cancelled.
pub fn run(cancel: &Cancel) -> Option<Score> {
    let int = integer_test(cancel)?;
    let fp = float_test(cancel)?;
    // Weights chosen so a modern desktop CPU lands near the Core i5/i9 anchors and
    // the index matches version 1.0 (C++), whose float loop ran 1.74x slower.
    Some(Score { int, fp, index: int * 10.0 + fp * 230.0 })
}
