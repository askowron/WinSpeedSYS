//! Drives the real window on a private desktop, so nothing appears on screen
//! and no focus is stolen.
//!
//! With `WINSPEED_SHOTS=<folder>` the tests also save the rendered frames.

use super::*;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::GENERIC_ALL;
use windows_sys::Win32::System::StationsAndDesktops::{CreateDesktopW, SetThreadDesktop};
use windows_sys::Win32::System::Threading::{GR_GDIOBJECTS, GetCurrentProcess, GetGuiResources};

/// Runs `test` with a visible window on a hidden desktop.
fn with_window(test: impl FnOnce(&App) + Send) {
    std::thread::scope(|s| {
        s.spawn(|| {
            // SAFETY: this thread has no windows yet; the desktop lives until
            // the process exits.
            unsafe {
                let name = wide(&format!("winspeedsys-test-{:?}", std::thread::current().id()));
                let desktop = CreateDesktopW(name.as_ptr(), null(), null(), 0, GENERIC_ALL, null());
                assert!(!desktop.is_null() && SetThreadDesktop(desktop) != 0, "no private desktop");
            }
            let mut info = sysinfo::collect();
            if std::env::var_os("WINSPEED_SHOTS").is_some() {
                anonymize(&mut info);
            }
            let app = App::new(info, Some(Lang::En));
            assert!(app.create(SW_SHOWNORMAL));
            test(&app);
        });
    });
}

/// Saved pictures get published, so they must not name the user, the computer
/// or the volumes. Drive 0 is an ordinary file with `--features fake-disk`.
fn anonymize(info: &mut SysInfo) {
    info.machine = r"RETRO-PC \ user".into();
    for v in &mut info.volumes {
        let letter = v.name.chars().next().unwrap_or('?');
        v.name = format!("{letter}: {}", if letter == 'C' { "System" } else { "Data" });
    }
    if cfg!(feature = "fake-disk") {
        info.disks.iter_mut().filter(|d| d.index == 0).for_each(|d| d.model = "Test file".into());
    }
}

impl App {
    /// Handles messages until `done` holds; false on timeout.
    fn pump(&self, limit: Duration, done: impl Fn(&App) -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < limit {
            // SAFETY: standard message loop.
            unsafe {
                let mut msg: MSG = std::mem::zeroed();
                while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                    self.dispatch(&msg);
                }
            }
            if done(self) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    fn wait(&self, ms: u64) {
        self.pump(Duration::from_millis(ms), |_| false);
    }

    fn key(&self, vk: VIRTUAL_KEY) {
        // SAFETY: posts an ordinary key message to our own window.
        unsafe { PostMessageW(self.hwnd.get(), WM_KEYDOWN, vk as usize, 1) };
        self.wait(30);
    }

    fn resize_client(&self, w: i32, h: i32) {
        self.on_size(w, h);
        self.render_frame();
    }

    /// Saves the last frame as a .bmp file if WINSPEED_SHOTS is set.
    fn shot(&self, name: &str) {
        let Ok(folder) = std::env::var("WINSPEED_SHOTS") else { return };
        self.render_frame();
        let mut frame = self.frame.borrow_mut();
        let (w, h) = (frame.w as u32, frame.h as u32);
        let mut out = b"BM".to_vec();
        for v in [54 + w * h * 4, 0, 54, 40, w, h.wrapping_neg(), 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
            out.extend(v.to_le_bytes());
        }
        out.extend(frame.pixels().iter().flat_map(|p| p.to_le_bytes()));
        std::fs::write(format!("{folder}/{name}.bmp"), out).unwrap();
    }
}

#[test]
fn keys_drive_the_program() {
    with_window(|app| {
        app.wait(200);
        app.shot("boot");
        app.wait(2300);
        app.shot("idle");
        assert!(!app.animating() || !app.animate);

        app.key(VK_F7);
        assert!(app.ext_view.get());
        app.shot("ext_idle");
        app.key(VK_F7);
        app.key(VK_F8);
        assert!(!app.crt_on.get());
        app.key(VK_F8);

        // Fullscreen and back, by F11 and Esc.
        app.key(VK_F11);
        assert!(app.fullscreen.get());
        app.key(VK_ESCAPE);
        assert!(!app.fullscreen.get());

        // Stop works in the middle of both tests.
        for (key, extended) in [(VK_F2, false), (VK_F6, true)] {
            app.key(key);
            assert!(app.is_running() && app.ext_view.get() == extended);
            app.key(key); // ignored while running
            app.wait(400);
            app.key(VK_F3);
            assert!(app.pump(Duration::from_secs(5), |a| a.status_text() == "Test stopped."), "{}", app.status_text());
            assert!(!app.is_running());
            let looks = app.button_looks();
            assert!(looks[Button::Start as usize].enabled && !looks[Button::Stop as usize].enabled);
        }

        app.key(VK_F10);
        assert!(app.hwnd.get().is_null(), "F10 closes the window");
    });
}

#[test]
fn closing_during_a_test_is_clean() {
    with_window(|app| {
        app.key(VK_F6);
        app.wait(150);
        app.key(VK_F10);
        assert!(app.hwnd.get().is_null() && !app.is_running());
    });
}

#[test]
fn tab_and_enter_reach_the_buttons() {
    with_window(|app| {
        // SAFETY: plain window calls on our own windows.
        unsafe {
            SetFocus(app.window_of(Button::Extended));
            PostMessageW(app.window_of(Button::Extended), WM_KEYDOWN, VK_TAB as usize, 1);
            app.wait(50);
            assert_eq!(GetFocus(), app.window_of(Button::View));
            PostMessageW(GetFocus(), WM_KEYDOWN, VK_RETURN as usize, 1);
            app.wait(50);
            assert!(app.ext_view.get());
            SendMessageW(app.window_of(Button::View), BM_CLICK, 0, 0); // what a mouse click ends in
            assert!(!app.ext_view.get());
        }
    });
}

#[test]
fn report_format_is_chosen_in_a_menu() {
    with_window(|app| {
        let saved = |extension: &str| {
            let status = app.status_text();
            let path = status.strip_prefix("Report saved: ").expect("saved").to_string();
            assert!(path.ends_with(extension) && app.menu.get().is_none(), "{path}");
            std::fs::remove_file(path).unwrap();
        };
        let before = app.status_text();
        app.key(VK_F5);
        assert!(app.menu.get().is_some());
        app.key(VK_F2); // other keys do nothing while the menu is open
        assert!(!app.is_running());
        app.key(VK_ESCAPE);
        assert!(app.menu.get().is_none() && app.status_text() == before);

        app.key(VK_F5);
        app.key(VK_RIGHT);
        app.key(VK_RETURN);
        saved(".txt");
        app.key(VK_F5);
        app.key(VK_H);
        saved(".html");

        // Mouse: a click on the second choice, at the current scale.
        app.key(VK_F5);
        let (r, scale) = (app.menu_rects(Menu::Report).1[1], app.layout.get().scale);
        let (x, y) = (((r.left + 9) as f64 * scale) as usize, ((r.top + 9) as f64 * scale) as usize);
        // SAFETY: an ordinary mouse message to our own window.
        unsafe { SendMessageW(app.hwnd.get(), WM_LBUTTONDOWN, 0, (x | y << 16) as isize) };
        saved(".txt");
        app.key(VK_F5);
        // SAFETY: as above.
        unsafe { SendMessageW(app.hwnd.get(), WM_LBUTTONDOWN, 0, 5 | 5 << 16) }; // outside: cancel
        assert!(app.menu.get().is_none());
    });
}

#[test]
fn language_is_chosen_in_a_menu() {
    with_window(|app| {
        app.wait(1000);
        app.key(VK_F9);
        assert_eq!((app.menu.get(), app.menu_index.get()), (Some(Menu::Language), 1));
        app.shot("language_menu");
        app.key(VK_6);
        assert_eq!((app.lang.get(), app.menu.get()), (Lang::Pl, None));
        assert!(app.status_text().starts_with("Gotowy"));
        let mut label = [0u16; 32];
        // SAFETY: the buffer is passed with its size.
        unsafe { GetWindowTextW(app.window_of(Button::Exit), label.as_mut_ptr(), 32) };
        assert_eq!(crate::util::from_wide(&label), "Wyjście");

        // Automatic: whatever Windows uses.
        app.key(VK_F9);
        app.key(VK_NUMPAD0);
        assert_eq!((app.lang_choice.get(), app.lang.get()), (None, Lang::system()));

        // While a test runs, and with room for the status line in every language.
        app.key(VK_F2);
        for lang in Lang::ALL {
            app.set_language(Some(lang));
            assert_eq!(app.status_text(), lang.texts().running_cpu);
            let l = app.layout.get();
            let room = l.canvas_w - 14 - (l.buttons[BUTTONS.len() - 1].right + 24);
            assert!(room >= 58 * 8, "{lang:?}: {room}");
        }
        app.key(VK_F3);
        assert!(app.pump(Duration::from_secs(5), |a| !a.is_running()));
    });
}

/// The bitmap fonts are found for every language, not just that of Windows.
#[test]
fn bitmap_fonts_for_every_language() {
    for lang in Lang::ALL {
        assert!(Fonts::load(lang).text.is_bitmap(), "{lang:?}");
    }
}

#[test]
fn any_size_renders_without_leaks() {
    with_window(|app| {
        app.wait(50);
        // SAFETY: plain query.
        let objects = || unsafe { GetGuiResources(GetCurrentProcess(), GR_GDIOBJECTS) };
        app.resize_client(1600, 1000);
        let before = objects();
        for i in 0..30 {
            app.resize_client(1024 + i * 40, 660 + i * 20);
            app.ext_view.set(i % 2 == 0);
        }
        app.resize_client(1, 1); // degenerate, but must not crash
        app.resize_client(1600, 1000);
        // Other tests run in this process too, so allow for their windows.
        assert!(objects() < before + 60, "{before} -> {} GDI objects", objects());

        for (name, w, h) in [("small", 1024, 660), ("large", 2560, 1440)] {
            app.resize_client(w, h);
            app.shot(name);
        }
        println!("frame at 2560x1440: {:.1} ms", app.frame_ms.get());
    });
}

/// Both complete tests with pictures and a report, about 40 s. Run alone, best
/// with `--features fake-disk` and WINSPEED_FAKE_DISK pointing to a large file:
/// `cargo test --release complete_runs -- --ignored`
#[test]
#[ignore = "takes long and loads the whole machine"]
fn complete_runs() {
    with_window(|app| {
        for (key, live, done) in [(VK_F2, "quick_live", "quick_done"), (VK_F6, "ext_live", "ext_done")] {
            app.key(key);
            let half_way = |a: &App| {
                let w = a.worker.borrow();
                let s = w.shared();
                s.mem_points.len() > 6 && (key == VK_F2 || s.ext.progress > 0.6)
            };
            assert!(app.pump(Duration::from_secs(60), half_way));
            app.shot(live);
            assert!(app.pump(Duration::from_secs(90), |a| !a.is_running() && a.status_text().contains("finished")));
            app.wait(1200);
            app.shot(done);
        }
        app.key(VK_F7);
        app.shot("load_history");
        app.key(VK_F7);
        {
            let worker = app.worker.borrow();
            let s = worker.shared();
            assert!(s.ext.cpu.iter().all(|r| r.ok && r.multi.is_some()));
            assert!(s.ext.done && s.ext.mem.done && s.ext.mem.errors == 0 && s.mem_passed == Some(true));
            println!("quick {:?}\nscores {:?}", s.cpu, s.ext.scores);
        }
        for (key, parts) in [(VK_T, ["Processor index", "Extended test\r\n"]), (VK_H, ["processor benchmark</h2>", "mandelbrot</h2>"])] {
            if key == VK_T {
                // Every language with full screens; the report below stays English.
                for lang in Lang::ALL {
                    app.set_language(Some(lang));
                    for (view, name) in [(false, "quick"), (true, "ext")] {
                        app.ext_view.set(view);
                        app.shot(&format!("{}_{name}", lang.code()));
                    }
                    if let Ok(folder) = std::env::var("WINSPEED_SHOTS") {
                        let results = app.worker.borrow().shared().clone();
                        let page = report_html::build(app.texts(), &app.info, &results, "Test disk", "2026-12-22 23:49");
                        std::fs::write(format!("{folder}/report_{}.html", lang.code()), page).unwrap();
                        let text = report::build(app.texts(), &app.info, &results, "Test disk");
                        std::fs::write(format!("{folder}/report_{}.txt", lang.code()), text).unwrap();
                    }
                }
                app.set_language(Some(Lang::En));
            }
            app.key(VK_F5);
            app.shot("save_menu");
            app.key(key);
            let status = app.status_text();
            println!("{status}");
            let path = status.strip_prefix("Report saved: ").expect("saved");
            let text = std::fs::read_to_string(path).unwrap();
            assert!(parts.iter().all(|p| text.contains(p)));
            if let Ok(folder) = std::env::var("WINSPEED_SHOTS") {
                std::fs::copy(path, format!("{folder}/report.{}", path.rsplit('.').next().unwrap())).unwrap();
            }
            std::fs::remove_file(path).unwrap();
        }
    });
}
