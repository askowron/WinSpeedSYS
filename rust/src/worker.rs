//! Runs the tests on a background thread. Results land in `Shared`; the window
//! is told about milestones with `PostMessageW`, so it never blocks.

use crate::drive::Problem;
use crate::util::Cancel;
use crate::{cpu, disk, ext_bench, mem};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

pub const WM_APP_CPU_DONE: u32 = WM_APP + 1;
pub const WM_APP_MEM_DONE: u32 = WM_APP + 2;
pub const WM_APP_DISK_DONE: u32 = WM_APP + 3;
/// Always the last message of a run; wParam is 1 if it was cancelled.
pub const WM_APP_ALL_DONE: u32 = WM_APP + 4;

/// All results. `None` means not measured (yet); points of the running phase
/// are appended live. A phase cancelled midway leaves nothing behind.
#[derive(Clone, Default)]
pub struct Shared {
    pub cpu: Option<cpu::Score>,
    pub mem_points: Vec<mem::Point>,
    pub mem_passed: Option<bool>,
    pub sweep: Vec<disk::Sample>,
    pub disk: Option<Result<disk::Stats, Problem>>,
    pub ext: ext_bench::State,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Quick,
    Extended,
}

#[derive(Default)]
struct Link {
    shared: Mutex<Shared>,
    cancel: Cancel,
    running: AtomicBool,
}

impl Link {
    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns whether every phase completed.
    fn quick(&self, disk_index: u32, notify: &dyn Fn(u32, usize)) -> bool {
        let Some(score) = cpu::run(&self.cancel) else { return false };
        self.lock().cpu = Some(score);
        notify(WM_APP_CPU_DONE, 0);

        let passed = mem::run(&self.cancel, |p| self.lock().mem_points.push(p));
        if passed.is_none() {
            self.lock().mem_points.clear();
            return false;
        }
        self.lock().mem_passed = passed;
        notify(WM_APP_MEM_DONE, 0);

        let result = disk::run(disk_index, &self.cancel, |s| self.lock().sweep.push(s));
        if result.is_none() {
            self.lock().sweep.clear();
            return false;
        }
        self.lock().disk = result;
        notify(WM_APP_DISK_DONE, 0);
        true
    }
}

#[derive(Default)]
pub struct Worker {
    link: Arc<Link>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// Each mode clears and fills only its own results.
    pub fn start(&mut self, window: HWND, disk_index: u32, mode: Mode) {
        self.stop();
        self.link.cancel.set(false);
        self.link.running.store(true, Ordering::Release);
        {
            let mut s = self.link.lock();
            match mode {
                Mode::Extended => s.ext = Default::default(),
                Mode::Quick => *s = Shared { ext: std::mem::take(&mut s.ext), ..Default::default() },
            }
        }
        let link = self.link.clone();
        let window = window as usize; // raw pointers are not Send, but a window handle is just a number
        self.thread = Some(std::thread::spawn(move || {
            let notify = |msg: u32, wparam: usize| {
                // SAFETY: posting to a window that no longer exists just fails.
                unsafe { PostMessageW(window as HWND, msg, wparam, 0) };
            };
            let completed = match mode {
                Mode::Quick => link.quick(disk_index, &notify),
                Mode::Extended => {
                    ext_bench::run(disk_index, &link.cancel, &|update| update(&mut link.lock().ext));
                    link.lock().ext.done
                }
            };
            link.running.store(false, Ordering::Release);
            notify(WM_APP_ALL_DONE, !completed as usize);
        }));
    }

    pub fn request_cancel(&self) {
        self.link.cancel.set(true);
    }

    /// Cancels and waits for the thread.
    pub fn stop(&mut self) {
        self.request_cancel();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }

    pub fn is_running(&self) -> bool {
        self.link.running.load(Ordering::Acquire)
    }

    pub fn shared(&self) -> MutexGuard<'_, Shared> {
        self.link.lock()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn cancelled_run_leaves_no_partial_results() {
        for mode in [Mode::Quick, Mode::Extended] {
            let mut w = Worker::default();
            w.start(std::ptr::null_mut(), 999, mode);
            std::thread::sleep(Duration::from_millis(60));
            assert!(w.is_running());
            let t = Instant::now();
            w.stop();
            assert!(t.elapsed() < Duration::from_secs(5) && !w.is_running());
            let s = w.shared();
            assert!(s.cpu.is_none() && s.mem_points.is_empty() && s.disk.is_none());
            assert!(!s.ext.done && s.ext.active.is_none() && s.ext.scores.is_none());
        }
    }
}
