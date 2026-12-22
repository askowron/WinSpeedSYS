# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

WinSpeedSYS is a native Win32/GDI remake of the DOS tool SpeedSys: a single window showing system info plus CPU, memory and raw-disk benchmarks. It is written in Rust, in `rust/`.

## Commands

Run in `rust/` (cargo is in `~/.cargo/bin`, which may not be on PATH):

```
cargo build --release                 # target/release/WinSpeedSYS.exe
cargo test --release                  # all quick tests
cargo test --release pi_and_primes    # a single test
cargo clippy --release --all-targets  # kept free of warnings
cargo fmt
cargo test --release calibrate -- --ignored --nocapture   # numbers behind the reference values
```

- The exe needs Administrator (for `\\.\PhysicalDriveN`), so launching it shows a UAC prompt. Linking fails while it is running. Judge benchmark numbers from release builds only.
- The only dependency is `windows-sys`. It has no COM interfaces, so `sysinfo::dxgi` calls DXGI through vtable slots.
- All code is in the library; `main.rs` is a stub. `build.rs` puts the administrator manifest only into the exe, so tests run without elevation.
- UI tests (`app/tests.rs`) drive the real window on a private desktop: nothing shows on screen and no focus is stolen. Set `WINSPEED_SHOTS=<existing folder>` to save the rendered frames as `.bmp`; do this to check visual changes.
- Disk code without elevation: `--features fake-disk` with `WINSPEED_FAKE_DISK=<file of 256 MB or more>` reads that file as drive 0. `cargo test --release --features fake-disk complete_runs -- --ignored --nocapture` runs both tests to the end (about 25 s).

## Architecture

- Modules: `cpu`, `mem`, `disk` (quick test), `ext_bench`, `ext_disk`, `hashes` (extended test), `drive` (the only place that opens drives), `worker`, `report`, `gdi` (safe wrapper), `theme`, `graph`, `crt`, `app` with `app/paint.rs` and `app/ext_paint.rs`.
- `monitor` samples CPU load per core and memory use on the UI timer; `app/live_paint.rs` draws it in the live panels.
- All visible texts are in the `texts!` table of `i18n.rs` (en, de, it, fr, es, pl, ru), used as `t.key` with `t = self.texts()`; a missing translation does not compile, and tests check the `{}` places and the maximum widths. Measurement code reports enums (`Phase`, `Problem`), never texts. The default is the Windows display language, else English; F9 changes it and stores the choice in `HKCU\Software\WinSpeedSYS`. Tests use English.
- `theme::Fonts` loads the `Fixedsys` file for the language's code page under a private name; texts it cannot show (e.g. a Cyrillic volume label in the German UI) are drawn with Lucida Console.
- `app/menu.rs` holds the F5 (report format) and F9 (language) menus. `report.rs` writes TXT, `report_html.rs` a self-contained HTML page with inline SVG charts. A new metric belongs in both. Escape every name with `esc`.
- Results use `Option` instead of `done` flags. `worker::Shared` is cloned once per frame.
- `App` is used only through `&self`, because Windows re-enters the window procedure (e.g. from `EnableWindow`). Its state is in `Cell`/`RefCell`; never hold a borrow across a call that sends messages.
- Benchmark loops need `black_box`, or LLVM removes them. The index weights in `cpu::run` and `REFERENCE` in `ext_bench` are calibrated for this code and must be re-measured (see `calibrate`) if a workload changes.

**Data flow.** `sysinfo::collect()` runs once at startup. `worker::Worker` runs a test on one thread: the quick test (F2) runs `cpu::run`, `mem::run`, `disk::run`; the extended test (F6) runs `ext_bench::run`, which calls `ext_disk::run`. Results go into `worker::Shared` under a mutex, and `WM_APP_*` messages only announce milestones. Live points are appended while a phase runs, so graphs draw live. Each mode clears only its own results; F4 selects the disk for both, F7 switches screens.

**Cancellation.** Benchmarks poll `util::Cancel`. A cancelled phase leaves no partial quick results; completed phases are kept. `WM_APP_ALL_DONE` is always posted, with `wParam = 1` if cancelled. `Worker::stop()` joins the thread and so blocks; the Stop button uses `request_cancel()`.

**Workloads.** The CPU part of the extended test is the `WORKLOADS` table; every workload verifies its own result against a known answer. The first `SCORED_ROWS` count towards the score (one i7-9700 core = 1000).

**Painting.** `render_frame()` in `app/paint.rs` is the pipeline: `paint_scene` draws on a canvas of at least 1600x1000 at 1:1, so bitmap fonts keep their shape (paint code uses canvas pixels and never applies `layout.scale`); the canvas is stretched to the client-sized frame; `crt::Effect` adds glow, scanlines and the power-on animation (F8). The buttons are real owner-drawn child controls (focus, Tab, accessibility), but `paint_footer` draws them and `WM_DRAWITEM` only copies their piece of the frame.

**Repainting.** One timer drives everything: fast during animations, slow when idle. During a test the interval grows with `frame_ms` so drawing stays around a tenth of one core and does not skew results; do not invalidate from progress. Animations are off when Windows animation effects are disabled.

**Adding a metric** touches the module's result, its panel in `app/paint.rs` or `app/ext_paint.rs`, `i18n.rs`, and both reports (saved next to the exe).

## Docs and release

- `README.md`, `readme/` and the pages in `docs/` (GitHub Pages) are generated: edit the texts in `tools/build_docs.py` and run `python tools/build_docs.py`. All seven languages are required.
- New pictures: run `complete_runs` with `fake-disk` and `WINSPEED_SHOTS` (tests then hide user, computer and volume names), save each `report_<lang>.html` as a 1200x900 `report_<lang>.png` with headless Chrome, then run the script with `--shots <folder>`.
- `powershell -ExecutionPolicy Bypass -File release.ps1` publishes a release: it bumps the version (`-Bump minor|major`), runs fmt, clippy and tests, builds, commits, tags, pushes and uploads the files. `-DryRun` stops before the commit. `-Notes <file>` sets the release text.

## Constraints

- Disk code must stay strictly read-only: `drive::open` opens without write access. It is unbuffered, so read offsets, sizes and buffers must be sector-aligned (`drive::ALIGN`, `AlignedBuf`).
- The retro look is deliberate, styled after btop: black background, bitmap fonts (`Fixedsys`, `Terminal`) and no bold; emphasis comes from color. Thin frames in one muted color per kind of panel, titles set into the top edge (function key in red), `Gradient`s from `theme.rs`, areas drawn as shaded text blocks (`graph::block_area`).
- The CPU and drive reference tables are illustrative, not measured.
