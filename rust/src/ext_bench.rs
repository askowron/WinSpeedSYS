//! Extended test: verified CPU workloads on one core and on all cores, memory
//! access time, a memory pattern check and (in `ext_disk`) an in-depth
//! read-only disk test. Every step is published at once so the UI can show it.

use crate::drive::Problem;
use crate::util::{Cancel, MB, Rng};
use crate::{ext_disk, hashes, sysinfo};
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

pub const CPU_ROWS: usize = 10;
/// The first rows count towards the score; the RAM rows do not.
pub const SCORED_ROWS: usize = 8;
pub const FRACTAL_W: usize = 320;
pub const FRACTAL_H: usize = 200;
pub const FRACTAL_ITER: u8 = 200;
pub const MEM_CELLS: usize = 256;
pub const LATENCY_POINTS: usize = 16; // 4 KB .. 128 MB

#[derive(Clone, Copy, Debug)]
pub struct CpuRow {
    pub single: Option<f64>,
    pub multi: Option<f64>,
    pub ok: bool, // the workload produced the known correct answer
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cell {
    Untouched,
    Written,
    Verified,
    Bad,
}

#[derive(Clone, Default, Debug)]
pub struct MemCheck {
    pub size_mb: f64,
    pub pattern: &'static str,
    pub cells: Vec<Cell>,
    pub errors: u64,
    pub done: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct AccessStats {
    pub iops: f64, // queue depth 1
    pub min: f64,  // microseconds
    pub avg: f64,
    pub median: f64,
    pub p99: f64,
    pub max: f64,
}

#[derive(Clone, Default, Debug)]
pub struct DiskState {
    pub error: Option<Problem>,
    pub blocks: Vec<(u32, f64)>, // sequential read: block KB, MB/s
    pub access: Vec<(f64, f64)>, // random 4K read: position 0..1, microseconds
    pub stats: Option<AccessStats>,
    pub iops_q32: Option<f64>, // set last: the disk test is complete
}

/// What the test is doing; `i18n` has the words.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Starting,
    Workload { row: usize, all: bool },
    Latency { kb: u32 },
    Pattern(&'static str),
    DiskSequential { kb: u32 },
    DiskAccess,
    DiskQueue,
}

#[derive(Clone, Debug)]
pub struct State {
    pub cpu: [CpuRow; CPU_ROWS],
    pub threads: usize,
    pub active: Option<(usize, bool)>, // row being measured, on all cores?
    pub scores: Option<(f64, f64)>,    // single, all cores; see REFERENCE
    pub pi: String,                    // "31415..." as computed by the Pi workload
    pub fractal: Vec<u8>,              // iteration counts
    pub latency: Vec<(f64, f64)>,      // block KB, ns
    pub mem: MemCheck,
    pub disk: DiskState,
    pub phase: Phase,
    pub progress: f64, // 0..1
    pub done: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            cpu: [CpuRow { single: None, multi: None, ok: true }; CPU_ROWS],
            threads: 0,
            active: None,
            scores: None,
            pi: String::new(),
            fractal: Vec::new(),
            latency: Vec::new(),
            mem: MemCheck::default(),
            disk: DiskState::default(),
            phase: Phase::Starting,
            progress: 0.0,
            done: false,
        }
    }
}

/// Applies a change to the shared state; the caller provides the locking.
pub type Publish<'a> = &'a dyn Fn(&mut dyn FnMut(&mut State));

// ---- CPU workloads ----------------------------------------------------------

/// One small chunk of work: returns the units completed and whether the result
/// was verified as correct.
type Chunk = Box<dyn FnMut() -> (f64, bool)>;

/// What the Pi and fractal workloads leave behind for the screen.
#[derive(Default)]
struct Output {
    pi: String,
    fractal: Vec<u8>,
}

pub struct Workload {
    pub name: &'static str,
    pub unit: &'static str,
    /// Builds the per-thread state; the argument is the thread count.
    prepare: fn(usize) -> Chunk,
}

pub static WORKLOADS: [Workload; CPU_ROWS] = [
    Workload {
        name: "Pi, 1000 digits",
        unit: "runs/s",
        prepare: |_| {
            let mut terms = Vec::new();
            Box::new(move || (1.0, pi_is_correct(&compute_pi(&mut terms))))
        },
    },
    Workload {
        name: "Prime numbers",
        unit: "M/s",
        prepare: |_| {
            let mut sieve = Vec::new();
            Box::new(move || (PRIME_LIMIT as f64 / 1e6, count_primes(&mut sieve) == 78_498))
        },
    },
    Workload {
        name: "MD5",
        unit: "MB/s",
        prepare: |_| {
            let ok = hashes::hex(&hashes::md5(b"abc")) == "900150983cd24fb0d6963f7d28e17f72";
            hash_chunk(ok, |d| {
                black_box(hashes::md5(d));
            })
        },
    },
    Workload {
        name: "SHA-1",
        unit: "MB/s",
        prepare: |_| {
            let ok = hashes::hex(&hashes::sha1(b"abc")) == "a9993e364706816aba3e25717850c26c9cd0d89d";
            hash_chunk(ok, |d| {
                black_box(hashes::sha1(d));
            })
        },
    },
    Workload {
        name: "SHA-256",
        unit: "MB/s",
        prepare: |_| {
            let ok = hashes::hex(&hashes::sha256(b"abc")) == "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
            hash_chunk(ok, |d| {
                black_box(hashes::sha256(d));
            })
        },
    },
    Workload {
        name: "CRC-32",
        unit: "MB/s",
        prepare: |_| {
            hash_chunk(hashes::crc32(b"123456789") == 0xCBF43926, |d| {
                black_box(hashes::crc32(d));
            })
        },
    },
    Workload {
        name: "Sorting",
        unit: "M/s",
        prepare: |_| {
            let mut rng = Rng::new(12345);
            let input: Vec<u32> = (0..65536).map(|_| rng.next_u64() as u32).collect();
            let mut work = input.clone();
            Box::new(move || {
                work.copy_from_slice(&input);
                work.sort_unstable();
                (work.len() as f64 / 1e6, work.is_sorted())
            })
        },
    },
    Workload {
        name: "Mandelbrot (FPU)",
        unit: "Miter/s",
        prepare: |_| {
            let mut image = Vec::new();
            Box::new(move || {
                let iterations = mandelbrot(&mut image);
                let center = image[FRACTAL_H / 2 * FRACTAL_W + FRACTAL_W / 2]; // inside the set
                (iterations as f64 / 1e6, center == FRACTAL_ITER)
            })
        },
    },
    Workload {
        name: "RAM read",
        unit: "MB/s",
        prepare: |threads| {
            let Some(data) = ram_block(threads) else { return Box::new(|| (0.0, false)) };
            Box::new(move || {
                let sum = black_box(&data[..]).iter().fold(0u64, |s, &v| s.wrapping_add(v));
                (data.len() as f64 * 8.0 / MB, sum == data.len() as u64)
            })
        },
    },
    Workload {
        name: "RAM write",
        unit: "MB/s",
        prepare: |threads| {
            let Some(mut data) = ram_block(threads) else { return Box::new(|| (0.0, false)) };
            let mut n = 0u64;
            Box::new(move || {
                n += 1;
                black_box(&mut data[..]).fill(n);
                (data.len() as f64 * 8.0 / MB, data.last() == Some(&n))
            })
        },
    },
];

/// Rates that score 1000 points: one core of a Core i7-9700.
const REFERENCE: [f64; SCORED_ROWS] = [300.0, 1500.0, 610.0, 485.0, 220.0, 510.0, 76.0, 325.0];

fn hash_chunk(ok: bool, hash: fn(&[u8])) -> Chunk {
    let data: Vec<u8> = (0..64 * 1024usize).map(|i| (i * 131 + 7) as u8).collect();
    Box::new(move || {
        hash(black_box(&data));
        (data.len() as f64 / MB, ok)
    })
}

/// Far larger than the caches, but bounded on many-core machines. `None` if
/// the memory is not available.
fn ram_block(threads: usize) -> Option<Vec<u64>> {
    let words = (512 / threads.max(1)).clamp(4, 32) * 1024 * 1024 / 8;
    let mut v = Vec::new();
    v.try_reserve_exact(words).ok()?;
    v.resize(words, 1);
    Some(v)
}

const PI_DIGITS: usize = 1000;

/// Spigot algorithm (Rabinowitz-Wagon), 4 digits per step: "3" + 1000 decimals.
fn compute_pi(terms: &mut Vec<i32>) -> String {
    const BASE: i32 = 10_000;
    let mut n = (PI_DIGITS / 4 + 4) * 14;
    terms.clear();
    terms.resize(n, BASE / 5);
    terms.push(0);
    let mut digits = Vec::with_capacity(PI_DIGITS + 16);
    let mut carry = 0;
    while n > 0 {
        let mut d = 0i32;
        for b in (1..=n).rev() {
            let g = 2 * b as i32 - 1;
            d += terms[b] * BASE;
            terms[b] = d % g;
            d /= g;
            if b > 1 {
                d *= b as i32 - 1;
            }
        }
        let v = carry + d / BASE;
        carry = d % BASE;
        digits.extend([v / 1000, v / 100, v / 10, v].map(|x| b'0' + (x % 10) as u8));
        n -= 14;
    }
    digits.truncate(PI_DIGITS + 1);
    String::from_utf8(digits).expect("ASCII digits")
}

fn pi_is_correct(digits: &str) -> bool {
    digits.starts_with("31415926535") && digits.ends_with("2164201989")
}

const PRIME_LIMIT: usize = 1_000_000;

/// Sieve over the odd numbers below one million.
fn count_primes(sieve: &mut Vec<u8>) -> usize {
    sieve.clear();
    sieve.resize(PRIME_LIMIT / 2, 1);
    sieve[0] = 0; // 1 is not prime
    let mut i = 3;
    while i * i < PRIME_LIMIT {
        if sieve[i / 2] != 0 {
            sieve[i * i / 2..].iter_mut().step_by(i).for_each(|v| *v = 0);
        }
        i += 2;
    }
    1 + sieve.iter().map(|&v| v as usize).sum::<usize>() // 1 = the prime 2
}

fn mandelbrot(image: &mut Vec<u8>) -> u64 {
    image.clear();
    let mut total = 0;
    for py in 0..FRACTAL_H {
        let y0 = (py as f64 - FRACTAL_H as f64 / 2.0) * (2.4 / FRACTAL_H as f64);
        for px in 0..FRACTAL_W {
            let x0 = -0.65 + (px as f64 - FRACTAL_W as f64 / 2.0) * (3.2 / FRACTAL_W as f64);
            let (mut x, mut y, mut i) = (0.0f64, 0.0f64, 0u8);
            while i < FRACTAL_ITER {
                let (xx, yy) = (x * x, y * y);
                if xx + yy > 4.0 {
                    break;
                }
                y = 2.0 * x * y + y0;
                x = xx - yy + x0;
                i += 1;
            }
            image.push(i);
            total += i as u64;
        }
    }
    total
}

/// Colors 0x00RRGGBB for the iteration counts: classic VGA rainbow. The last entry (inside the set) stays black.
pub fn fractal_palette(shift: u64) -> [u32; 256] {
    std::array::from_fn(|i| {
        if i >= FRACTAL_ITER as usize {
            return 0;
        }
        let fade = (i as f64 / 6.0).min(1.0);
        let wave = |phase: f64| (((i as u64 + shift) as f64 * 0.16 + phase).sin() * 127.5 + 127.5) * fade;
        (wave(2.6) as u32) << 16 | (wave(4.2) as u32) << 8 | wave(0.0) as u32
    })
}

/// Runs a workload on `threads` threads at once. Returns the summed rate and
/// whether every result was correct.
fn measure(w: &Workload, threads: usize, cancel: &Cancel) -> (f64, bool) {
    const TIME: Duration = Duration::from_millis(450);
    let ready = AtomicUsize::new(0);
    let go = AtomicBool::new(false);
    let body = || {
        let mut chunk = (w.prepare)(threads);
        let mut ok = chunk().1; // warm-up: touches memory, wakes the core
        ready.fetch_add(1, Ordering::AcqRel);
        while !go.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
        let (start, mut units) = (Instant::now(), 0.0);
        while start.elapsed() < TIME && ok && !cancel.is_set() {
            let (n, good) = chunk();
            units += n;
            ok &= good;
        }
        (units / start.elapsed().as_secs_f64(), ok)
    };
    std::thread::scope(|s| {
        let pool: Vec<_> = (0..threads).map(|_| s.spawn(body)).collect();
        while ready.load(Ordering::Acquire) < threads {
            std::thread::yield_now();
        }
        go.store(true, Ordering::Release);
        pool.into_iter().map(|t| t.join().expect("workload thread")).fold((0.0, true), |(sum, all), (rate, ok)| (sum + rate, all && ok))
    })
}

/// Geometric mean against REFERENCE, so no single workload dominates.
fn score(rates: impl Iterator<Item = f64>) -> f64 {
    let logs: f64 = rates.zip(REFERENCE).map(|(v, r)| (v.max(1e-9) / r).ln()).sum();
    1000.0 * (logs / SCORED_ROWS as f64).exp()
}

fn run_cpu(threads: usize, cancel: &Cancel, publish: Publish, end: f64) {
    for (i, w) in WORKLOADS.iter().enumerate() {
        for all in [false, true] {
            publish(&mut |s| {
                s.phase = Phase::Workload { row: i, all };
                s.active = Some((i, all));
                s.progress = end * (i * 2 + all as usize) as f64 / (CPU_ROWS * 2) as f64;
            });
            let (rate, ok) = measure(w, if all { threads } else { 1 }, cancel);
            if cancel.is_set() {
                return;
            }
            let mut out = Output::default();
            if !all && i == 0 {
                out.pi = compute_pi(&mut Vec::new());
            } else if !all && w.name.starts_with("Mandelbrot") {
                mandelbrot(&mut out.fractal);
            }
            publish(&mut |s| {
                let row = &mut s.cpu[i];
                *(if all { &mut row.multi } else { &mut row.single }) = Some(rate);
                row.ok &= ok;
                if !out.pi.is_empty() {
                    s.pi = std::mem::take(&mut out.pi);
                }
                if !out.fractal.is_empty() {
                    s.fractal = std::mem::take(&mut out.fractal);
                }
            });
        }
    }
    publish(&mut |s| {
        s.active = None;
        let rows = s.cpu;
        let scored = &rows[..SCORED_ROWS];
        s.scores = Some((score(scored.iter().filter_map(|r| r.single)), score(scored.iter().filter_map(|r| r.multi))));
    });
}

// ---- Memory -------------------------------------------------------------------

/// Pointer chase through a random cycle of cache lines: every load depends on
/// the previous one, so the time per step is the true access time, in ns.
fn latency(bytes: usize, cancel: &Cancel) -> f64 {
    const LINE: usize = 8; // u64s per 64-byte line
    let n = bytes / 64;
    let mut order: Vec<u32> = (0..n as u32).collect();
    Rng::new(777).shuffle(&mut order);
    let mut mem = vec![0u64; n * LINE];
    for (i, &from) in order.iter().enumerate() {
        mem[from as usize * LINE] = order[(i + 1) % n] as u64 * LINE as u64;
    }
    drop(order);

    let mut p = 0usize;
    let mut walk = |steps: usize| {
        for _ in 0..steps {
            p = mem[p] as usize;
        }
        black_box(p);
    };
    walk(n.min(1_000_000)); // warm the caches
    const STEPS: usize = 20_000;
    let (start, mut steps) = (Instant::now(), 0);
    while start.elapsed() < Duration::from_millis(80) && !cancel.is_set() {
        walk(STEPS);
        steps += STEPS;
    }
    start.elapsed().as_nanos() as f64 / steps.max(1) as f64
}

fn run_latency(cancel: &Cancel, publish: Publish, p0: f64, p1: f64) {
    for i in 0..LATENCY_POINTS {
        let kb = 4usize << i;
        publish(&mut |s| {
            s.phase = Phase::Latency { kb: kb as u32 };
            s.progress = p0 + (p1 - p0) * i as f64 / LATENCY_POINTS as f64;
        });
        let ns = latency(kb * 1024, cancel);
        if cancel.is_set() {
            return;
        }
        publish(&mut |s| s.latency.push((kb as f64, ns)));
    }
}

fn run_mem_check(cancel: &Cancel, publish: Publish, p0: f64, p1: f64) {
    let bytes = (sysinfo::memory_status().available / 4).clamp(32 << 20, 512 << 20) as usize;
    check_memory(bytes, cancel, publish, p0, p1);
}

/// Writes six patterns over a buffer and verifies each one.
fn check_memory(bytes: usize, cancel: &Cancel, publish: Publish, p0: f64, p1: f64) {
    // value(i) = i * mul + add
    const PATTERNS: [(&str, u64, u64); 6] = [
        ("00000000", 0, 0),
        ("FFFFFFFF", 0, !0),
        ("55555555", 0, 0x5555_5555_5555_5555),
        ("AAAAAAAA", 0, 0xAAAA_AAAA_AAAA_AAAA),
        ("address", 8, 0),
        ("random", 0x9E37_79B9_7F4A_7C15, 0x0123_4567),
    ];
    let cell_words = bytes / MEM_CELLS / 8;
    let words = cell_words * MEM_CELLS;
    let mut mem: Vec<u64> = Vec::new();
    if mem.try_reserve_exact(words).is_err() {
        return;
    }
    mem.resize(words, 0);

    let mut errors = 0u64;
    for (k, (name, mul, add)) in PATTERNS.into_iter().enumerate() {
        let value = |i: usize| (i as u64).wrapping_mul(mul).wrapping_add(add);
        publish(&mut |s| {
            s.phase = Phase::Pattern(name);
            s.progress = p0 + (p1 - p0) * k as f64 / PATTERNS.len() as f64;
            s.mem.size_mb = words as f64 * 8.0 / MB;
            s.mem.pattern = name;
            s.mem.cells = vec![Cell::Untouched; MEM_CELLS];
        });
        for verify in [false, true] {
            for (c, cell) in mem.chunks_exact_mut(cell_words).enumerate() {
                if cancel.is_set() {
                    return;
                }
                let base = c * cell_words;
                let cell = black_box(cell);
                let state = if verify {
                    let bad = cell.iter().enumerate().filter(|&(i, &v)| v != value(base + i)).count();
                    errors += bad as u64;
                    if bad > 0 { Cell::Bad } else { Cell::Verified }
                } else {
                    cell.iter_mut().enumerate().for_each(|(i, v)| *v = value(base + i));
                    Cell::Written
                };
                publish(&mut |s| {
                    s.mem.cells[c] = state;
                    s.mem.errors = errors;
                });
            }
        }
    }
    publish(&mut |s| s.mem.done = true);
}

pub fn run(disk_index: u32, cancel: &Cancel, publish: Publish) {
    const CPU_END: f64 = 0.42;
    const LATENCY_END: f64 = 0.55;
    const MEM_END: f64 = 0.65;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    publish(&mut |s| s.threads = threads);

    let steps: [&dyn Fn(); 4] = [
        &|| run_cpu(threads, cancel, publish, CPU_END),
        &|| run_latency(cancel, publish, CPU_END, LATENCY_END),
        &|| run_mem_check(cancel, publish, LATENCY_END, MEM_END),
        &|| ext_disk::run(disk_index, cancel, publish, MEM_END),
    ];
    for step in steps {
        step();
        if cancel.is_set() {
            publish(&mut |s| s.active = None);
            return;
        }
    }
    publish(&mut |s| {
        s.progress = 1.0;
        s.done = true;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn every_workload_verifies_its_result() {
        for w in &WORKLOADS {
            let (units, ok) = (w.prepare)(64)();
            assert!(ok && units > 0.0, "{}", w.name);
        }
    }

    #[test]
    fn pi_and_primes() {
        let pi = compute_pi(&mut Vec::new());
        assert_eq!(pi.len(), 1001);
        assert!(pi_is_correct(&pi));
        assert!(!pi_is_correct(&pi.replace("999999", "999998").replace("31415", "31416")));
        assert_eq!(count_primes(&mut Vec::new()), 78_498);
    }

    #[test]
    fn reference_machine_scores_1000() {
        assert!((score(REFERENCE.into_iter()) - 1000.0).abs() < 1e-6);
        assert!((score(REFERENCE.into_iter().map(|v| v * 8.0)) - 8000.0).abs() < 1e-6);
    }

    #[test]
    fn memory_check_passes_and_can_be_cancelled() {
        let state = RefCell::new(State::default());
        let publish = |f: &mut dyn FnMut(&mut State)| f(&mut state.borrow_mut());
        let cancel = Cancel::default();
        check_memory(4 << 20, &cancel, &publish, 0.0, 1.0);
        let m = state.take().mem;
        assert!(m.done && m.errors == 0 && m.cells.iter().all(|&c| c == Cell::Verified));

        cancel.set(true);
        check_memory(4 << 20, &cancel, &publish, 0.0, 1.0);
        assert!(!state.take().mem.done);
    }

    /// Prints the numbers used to calibrate REFERENCE:
    /// `cargo test --release calibrate -- --ignored --nocapture`
    #[test]
    #[ignore = "benchmark, not a check"]
    fn calibrate() {
        let cancel = Cancel::default();
        for w in &WORKLOADS {
            let best = (0..3).map(|_| measure(w, 1, &cancel).0).fold(0.0, f64::max);
            println!("{:<18} {best:10.1} {}", w.name, w.unit);
        }
        let s = crate::cpu::run(&cancel).unwrap();
        println!("quick: int {:.1} fp {:.2} index {:.0}", s.int, s.fp, s.index);
        for kb in [4, 256, 4096, 131072] {
            println!("latency {kb} KB: {:.1} ns", latency(kb * 1024, &cancel));
        }
    }
}
