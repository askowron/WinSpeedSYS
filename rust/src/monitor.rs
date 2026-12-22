//! Live load of the machine: CPU history per core and memory use.

use crate::sysinfo::{MemoryStatus, memory_status};
use std::collections::VecDeque;
use std::ffi::c_void;

const INTERVAL_MS: u64 = 450; // a bit below the idle timer, so every idle tick counts
const HISTORY: usize = 1024;

/// Load samples 0..1, oldest first.
pub type History = VecDeque<f64>;

#[derive(Default)]
pub struct Monitor {
    pub total: History,
    pub cores: Vec<History>,
    pub memory: MemoryStatus,
    ticks: Vec<(i64, i64)>, // idle, all: running counters per core
    last_ms: Option<u64>,
}

/// Idle and total time counters of every core (of the current processor group).
fn core_ticks() -> Vec<(i64, i64)> {
    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct Times {
        idle: i64,
        kernel: i64, // includes idle
        user: i64,
        reserved: [i64; 2],
        reserved2: u32,
    }
    const SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION: i32 = 8;
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQuerySystemInformation(class: i32, out: *mut c_void, size: u32, needed: *mut u32) -> i32;
    }
    let mut times = [Times::default(); 64];
    let mut got = 0;
    // SAFETY: the buffer is passed with its size in bytes.
    let status = unsafe {
        let size = size_of_val(&times) as u32;
        NtQuerySystemInformation(SYSTEM_PROCESSOR_PERFORMANCE_INFORMATION, times.as_mut_ptr().cast(), size, &mut got)
    };
    let count = if status >= 0 { got as usize / size_of::<Times>() } else { 0 };
    times.iter().take(count).map(|t| (t.idle, t.kernel + t.user)).collect()
}

fn push(history: &mut History, load: f64) {
    if history.len() == HISTORY {
        history.pop_front();
    }
    history.push_back(load);
}

impl Monitor {
    /// Takes a sample if the last one is old enough.
    pub fn update(&mut self, now_ms: u64) {
        if self.last_ms.is_some_and(|t| now_ms.saturating_sub(t) < INTERVAL_MS) {
            return;
        }
        self.last_ms = Some(now_ms);
        self.memory = memory_status();
        self.add(core_ticks());
    }

    fn add(&mut self, ticks: Vec<(i64, i64)>) {
        let before = std::mem::replace(&mut self.ticks, ticks);
        if before.len() != self.ticks.len() || before.is_empty() {
            return; // the first sample only sets the counters
        }
        self.cores.resize(self.ticks.len(), History::new());
        let mut sum = 0.0;
        for ((history, old), new) in self.cores.iter_mut().zip(&before).zip(&self.ticks) {
            let (idle, all) = (new.0 - old.0, new.1 - old.1);
            let load = if all > 0 { (1.0 - idle as f64 / all as f64).clamp(0.0, 1.0) } else { 0.0 };
            push(history, load);
            sum += load;
        }
        push(&mut self.total, sum / before.len() as f64);
    }

    /// Latest total load.
    pub fn load(&self) -> f64 {
        self.total.back().copied().unwrap_or(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_comes_from_counter_differences() {
        let mut m = Monitor::default();
        m.add(vec![(100, 1000), (0, 0)]);
        assert!(m.total.is_empty());
        m.add(vec![(150, 1100), (100, 100)]);
        assert_eq!((m.cores[0][0], m.cores[1][0], m.load()), (0.5, 0.0, 0.25));
        for i in 0..HISTORY as i64 + 5 {
            m.add(vec![(i, i), (0, i)]);
        }
        assert_eq!(m.total.len(), HISTORY);
    }

    #[test]
    fn real_counters_are_read_at_intervals() {
        let mut m = Monitor::default();
        m.update(1000);
        std::thread::sleep(std::time::Duration::from_millis(60));
        m.update(1100); // too early
        assert!(m.total.is_empty() && m.memory.total > 0);
        m.update(1500);
        assert!(m.total.len() == 1 && !m.cores.is_empty() && (0.0..=1.0).contains(&m.load()));
    }
}
