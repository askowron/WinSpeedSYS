//! WinSpeedSYS: a system speed test in the spirit of the DOS tool SpeedSys.
//!
//! Measurement modules (`cpu`, `mem`, `disk`, `ext_bench`, `ext_disk`) know
//! nothing about the UI. `worker` runs them on a background thread and collects
//! the results in `worker::Shared`; `app` draws whatever is there.

pub mod app;
pub mod cpu;
pub mod crt;
pub mod disk;
pub mod drive;
pub mod ext_bench;
pub mod ext_disk;
pub mod gdi;
pub mod graph;
pub mod hashes;
pub mod i18n;
pub mod mem;
pub mod monitor;
pub mod report;
pub mod report_html;
pub mod sysinfo;
pub mod theme;
pub mod util;
pub mod worker;
