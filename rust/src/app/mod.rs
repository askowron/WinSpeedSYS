//! The window: input, test control and saving reports. Layout and drawing are
//! in `paint` (quick test screen) and `ext_paint` (extended test screen).
//!
//! Windows calls the window procedure re-entrantly (e.g. from `EnableWindow`),
//! so `App` is only ever used through `&self`. Its state sits in `Cell`s and
//! `RefCell`s that must not stay borrowed across a call that sends messages.

mod ext_paint;
mod live_paint;
mod menu;
mod paint;
#[cfg(test)]
mod tests;

use crate::crt::Effect;
use crate::gdi::{Dc, Surface};
use crate::i18n::{self, Lang, Texts, fill};
use crate::monitor::Monitor;
use crate::sysinfo::{self, SysInfo};
use crate::theme::{self, Fonts};
use crate::util::wide;
use crate::worker::{self, Mode, Worker};
use crate::{report, report_html};
use menu::{Format, Menu};
use paint::Layout;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SYSTEMTIME, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, GetStockObject, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MapWindowPoints,
    MonitorFromWindow, NULL_BRUSH, PAINTSTRUCT, RDW_ALLCHILDREN, RDW_INVALIDATE, RedrawWindow, UpdateWindow,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetTickCount64};
use windows_sys::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, SetProcessDpiAwarenessContext};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const BASE_W: i32 = 1600; // client area at 96 DPI: canvas shown 1:1
const BASE_H: i32 = 1000;
const MIN_W: i32 = 1040; // below this the text is unreadable
const MIN_H: i32 = 700;

const TIMER_ID: usize = 1;
const TICK_ANIMATION: i32 = 33; // ms
const TICK_TEST: i32 = 120; // slower while measuring, to leave the machine alone
const TICK_IDLE: i32 = 500; // clock and blinking cursor

const FIRST_BUTTON_ID: usize = 1001;

/// The function-key bar, in display order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Button {
    Start,
    Stop,
    Disk,
    Save,
    Extended,
    View,
    Crt,
    Language,
    Exit,
}

const BUTTONS: [(Button, &str); 9] = [
    (Button::Start, "F2"),
    (Button::Stop, "F3"),
    (Button::Disk, "F4"),
    (Button::Save, "F5"),
    (Button::Extended, "F6"),
    (Button::View, "F7"),
    (Button::Crt, "F8"),
    (Button::Language, "F9"),
    (Button::Exit, "F10"),
];

impl Button {
    fn label(self, t: &Texts) -> &'static str {
        match self {
            Button::Start => t.key_quick,
            Button::Stop => t.key_stop,
            Button::Disk => t.key_disk,
            Button::Save => t.key_report,
            Button::Extended => t.key_extended,
            Button::View => t.key_view,
            Button::Crt => "CRT",
            Button::Language => t.key_language,
            Button::Exit => t.key_exit,
        }
    }
}

/// The status line, kept without words so it follows a change of language.
#[derive(Clone, PartialEq, Debug)]
enum Status {
    Ready,
    Disk(usize), // index into info.disks
    RunningCpu,
    RunningMem,
    RunningDisk,
    RunningExtended,
    Stopping,
    Stopped,
    Finished { disk_ok: bool },
    Saved(PathBuf),
    SaveFailed(PathBuf),
}

/// Everything that decides how a button looks.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct ButtonLook {
    enabled: bool,
    hover: bool,
    focus: bool,
    pushed: bool,
}

fn now() -> u64 {
    // SAFETY: no preconditions.
    unsafe { GetTickCount64() }
}

fn local_time() -> SYSTEMTIME {
    // SAFETY: fills the plain struct it is given.
    unsafe {
        let mut st = std::mem::zeroed();
        GetLocalTime(&mut st);
        st
    }
}

struct App {
    hwnd: Cell<HWND>,
    buttons: Cell<[HWND; BUTTONS.len()]>,
    windowed: Cell<WINDOWPLACEMENT>, // restored when leaving fullscreen
    fullscreen: Cell<bool>,

    info: SysInfo,
    lang: Cell<Lang>,
    lang_choice: Cell<Option<Lang>>, // None: follow Windows
    fonts: [Fonts; Lang::ALL.len()],
    worker: RefCell<Worker>,
    monitor: RefCell<Monitor>,
    status: RefCell<Status>,
    stopping: Cell<bool>, // Stop pressed, worker not finished yet
    mode: Cell<Mode>,     // of the last started test
    ext_view: Cell<bool>, // showing the extended test screen
    menu: Cell<Option<Menu>>,
    menu_index: Cell<usize>, // highlighted entry
    format: Cell<Format>,    // offered first
    disk: Cell<usize>,       // selected disk, index into info.disks

    // The UI is drawn at 1:1 on a canvas of at least 1600x1000 and stretched to
    // the client-sized frame, so bitmap fonts keep their shape.
    layout: Cell<Layout>,
    canvas: RefCell<Surface>,
    frame: RefCell<Surface>,
    effect: RefCell<Effect>,
    crt_on: Cell<bool>,
    drawn_buttons: Cell<[ButtonLook; BUTTONS.len()]>,

    // Animation start times (tick counts).
    animate: bool, // follows the Windows "animation effects" setting
    boot_at: Cell<Option<u64>>,
    cpu_done_at: Cell<Option<u64>>,
    disk_done_at: Cell<Option<u64>>,
    ext_done_at: Cell<Option<u64>>,
    pi_at: Cell<Option<u64>>,
    timer_ms: Cell<i32>,
    frame_ms: Cell<f64>, // smoothed cost of a frame, limits the refresh rate
}

impl App {
    /// `choice`: the language, or `None` for that of Windows.
    fn new(info: SysInfo, choice: Option<Lang>) -> App {
        let lang = choice.unwrap_or_else(Lang::system);
        let mut animate = 1i32;
        // SAFETY: writes one BOOL.
        unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut animate).cast(), 0) };
        App {
            hwnd: Cell::new(null_mut()),
            buttons: Cell::new([null_mut(); BUTTONS.len()]),
            // SAFETY: a plain C struct for which all-zero is valid.
            windowed: Cell::new(unsafe { std::mem::zeroed() }),
            fullscreen: Cell::new(false),
            info,
            lang: Cell::new(lang),
            lang_choice: Cell::new(choice),
            fonts: Lang::ALL.map(Fonts::load),
            worker: RefCell::default(),
            monitor: RefCell::default(),
            status: RefCell::new(Status::Ready),
            stopping: Cell::new(false),
            mode: Cell::new(Mode::Quick),
            ext_view: Cell::new(false),
            menu: Cell::new(None),
            menu_index: Cell::new(0),
            format: Cell::new(Format::Html),
            disk: Cell::new(0),
            layout: Cell::new(Layout::new(BASE_W, BASE_H, lang.texts())),
            canvas: RefCell::new(Surface::new(1, 1)),
            frame: RefCell::new(Surface::new(1, 1)),
            effect: RefCell::default(),
            crt_on: Cell::new(true),
            drawn_buttons: Cell::default(),
            animate: animate != 0,
            boot_at: Cell::new(None),
            cpu_done_at: Cell::new(None),
            disk_done_at: Cell::new(None),
            ext_done_at: Cell::new(None),
            pi_at: Cell::new(None),
            timer_ms: Cell::new(0),
            frame_ms: Cell::new(0.0),
        }
    }

    fn texts(&self) -> &'static Texts {
        self.lang.get().texts()
    }

    fn fonts(&self) -> &Fonts {
        &self.fonts[self.lang.get() as usize]
    }

    fn set_language(&self, choice: Option<Lang>) {
        self.lang_choice.set(choice);
        self.lang.set(choice.unwrap_or_else(Lang::system));
        for ((button, _), child) in BUTTONS.into_iter().zip(self.buttons.get()) {
            // SAFETY: a valid string for our own child; screen readers read it.
            unsafe { SetWindowTextW(child, wide(button.label(self.texts())).as_ptr()) };
        }
        let (w, h) = {
            let frame = self.frame.borrow();
            (frame.w as i32, frame.h as i32)
        };
        self.on_size(w, h); // the buttons have new widths
        self.invalidate_buttons();
    }

    /// Creates the window and shows it with the given `SW_*` command. The
    /// window refers to `self` until it is destroyed.
    fn create(&self, show: SHOW_WINDOW_CMD) -> bool {
        let class = wide("WinSpeedSYS_MainWindow");
        // SAFETY: all strings and structs outlive the calls. `self` is passed
        // as a pointer that `window_proc` only uses while the window exists;
        // `Drop` destroys the window first.
        unsafe {
            let instance = GetModuleHandleW(null());
            let mut wc: WNDCLASSEXW = std::mem::zeroed(); // no background: we paint everything
            wc.cbSize = size_of::<WNDCLASSEXW>() as u32;
            wc.style = CS_HREDRAW | CS_VREDRAW;
            wc.lpfnWndProc = Some(window_proc);
            wc.hInstance = instance;
            wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
            wc.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
            wc.lpszClassName = class.as_ptr();
            RegisterClassExW(&wc);

            // Scale the initial size with DPI, but never beyond the usable desktop.
            let style = WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN;
            let dpi = GetDpiForSystem().max(96) as i32;
            let mut work = RECT { left: 0, top: 0, right: BASE_W, bottom: BASE_H };
            SystemParametersInfoW(SPI_GETWORKAREA, 0, (&raw mut work).cast(), 0);
            let mut want = RECT { left: 0, top: 0, right: BASE_W * dpi / 96, bottom: BASE_H * dpi / 96 };
            AdjustWindowRect(&mut want, style, 0);
            let (work_w, work_h) = (work.right - work.left, work.bottom - work.top);
            let (w, h) = ((want.right - want.left).min(work_w), (want.bottom - want.top).min(work_h));
            let (x, y) = (work.left + (work_w - w) / 2, work.top + (work_h - h) / 2);
            let title = wide("WinSpeedSYS - System Speed Test");
            let param = (self as *const App).cast();
            let hwnd = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), style, x, y, w, h, null_mut(), null_mut(), instance, param);
            if hwnd.is_null() {
                return false;
            }
            ShowWindow(hwnd, show);
            UpdateWindow(hwnd);
        }
        true
    }

    fn on_create(&self, hwnd: HWND) {
        self.hwnd.set(hwnd);
        // Dark title bar in the panel colors; silently ignored before Windows 11.
        const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
        const DWMWA_BORDER_COLOR: u32 = 34;
        const DWMWA_CAPTION_COLOR: u32 = 35;
        const DWMWA_TEXT_COLOR: u32 = 36;
        for (attribute, value) in [
            (DWMWA_USE_IMMERSIVE_DARK_MODE, 1),
            (DWMWA_BORDER_COLOR, theme::FRAME_CPU),
            (DWMWA_CAPTION_COLOR, theme::BG),
            (DWMWA_TEXT_COLOR, theme::CYAN),
        ] {
            // SAFETY: every attribute used here is a 4-byte value.
            unsafe { DwmSetWindowAttribute(hwnd, attribute, (&raw const value).cast(), 4) };
        }

        // Real (owner-drawn) buttons keep focus, Tab order and screen readers working.
        let class = wide("BUTTON");
        let mut id = FIRST_BUTTON_ID;
        self.buttons.set(BUTTONS.map(|(button, _)| {
            let disabled = if button == Button::Stop { WS_DISABLED } else { 0 };
            let style = WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_OWNERDRAW as u32 | disabled;
            let label = wide(button.label(self.texts()));
            // SAFETY: valid strings; the parent is the window being created.
            let child =
                unsafe { CreateWindowExW(0, class.as_ptr(), label.as_ptr(), style, 0, 0, 10, 10, hwnd, id as HMENU, null_mut(), null()) };
            id += 1;
            child
        }));
    }

    fn on_size(&self, w: i32, h: i32) {
        if w <= 0 || h <= 0 {
            return; // minimized
        }
        let layout = Layout::new(w, h, self.texts());
        self.layout.set(layout);
        self.canvas.replace(Surface::new(layout.canvas_w as usize, layout.canvas_h as usize));
        self.frame.replace(Surface::new(w as usize, h as usize));
        for (child, r) in self.buttons.get().into_iter().zip(layout.buttons) {
            let px = |v: i32| (v as f64 * layout.scale) as i32;
            let len = |v: i32| (v as f64 * layout.scale).ceil() as i32;
            // SAFETY: plain window calls on our own children.
            unsafe { MoveWindow(child, px(r.left), px(r.top), len(r.right - r.left), len(r.bottom - r.top), 1) };
        }
        self.invalidate();
    }

    fn invalidate(&self) {
        // SAFETY: invalidating a window that no longer exists just fails.
        unsafe { InvalidateRect(self.hwnd.get(), null(), 0) };
    }

    fn invalidate_buttons(&self) {
        for child in self.buttons.get() {
            // SAFETY: as above.
            unsafe { InvalidateRect(child, null(), 0) };
        }
    }

    /// Repaints and adapts the timer. Button hover has no message of its own,
    /// so every tick also looks for changed buttons.
    fn on_timer(&self) {
        let frame_ms = self.frame_ms.get();
        let wanted = if self.is_running() {
            ((frame_ms * 10.0) as i32).clamp(TICK_TEST, TICK_IDLE) // drawing takes a tenth of one core
        } else if self.animating() {
            TICK_ANIMATION.max((frame_ms * 1.5) as i32)
        } else {
            TICK_IDLE
        };
        let current = self.timer_ms.get();
        if current == 0 || (wanted - current).abs() > current / 5 {
            // ignore small jitter
            self.timer_ms.set(wanted);
            // SAFETY: a timer of our own window, without callback.
            unsafe { SetTimer(self.hwnd.get(), TIMER_ID, wanted as u32, None) };
        }
        // SAFETY: plain query.
        if unsafe { IsIconic(self.hwnd.get()) } != 0 {
            return;
        }
        self.monitor.borrow_mut().update(now());
        self.invalidate();
        if self.booting() {
            self.invalidate_buttons(); // the power-on effect covers them too
        }
    }

    fn on_paint(&self) {
        // SAFETY: BeginPaint/EndPaint pair on our own window.
        unsafe {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = Dc::new(BeginPaint(self.hwnd.get(), &mut ps));
            self.render_frame();
            {
                let frame = self.frame.borrow();
                dc.blit(frame.w as i32, frame.h as i32, frame.dc(), 0, 0);
            }
            EndPaint(self.hwnd.get(), &ps);
        }
        if self.timer_ms.get() == 0 {
            self.on_timer(); // starts the clock once the window is visible
        }
    }

    /// Buttons are drawn as part of the scene; the controls just show their
    /// piece of it.
    fn on_draw_button(&self, item: &DRAWITEMSTRUCT) {
        if self.button_looks() != self.drawn_buttons.get() {
            self.render_frame();
        }
        let mut p = POINT { x: 0, y: 0 };
        // SAFETY: maps one point between our own windows.
        unsafe { MapWindowPoints(item.hwndItem, self.hwnd.get(), &mut p, 1) };
        Dc::new(item.hDC).blit(item.rcItem.right, item.rcItem.bottom, self.frame.borrow().dc(), p.x, p.y);
    }

    fn button_looks(&self) -> [ButtonLook; BUTTONS.len()] {
        // SAFETY: plain window queries; a null window is never under the cursor.
        unsafe {
            let mut cursor = POINT { x: 0, y: 0 };
            GetCursorPos(&mut cursor);
            let (under, focus) = (WindowFromPoint(cursor), GetFocus());
            self.buttons.get().map(|b| ButtonLook {
                enabled: IsWindowEnabled(b) != 0,
                hover: b == under,
                focus: b == focus,
                pushed: SendMessageW(b, BM_GETSTATE, 0, 0) & BST_PUSHED as isize != 0,
            })
        }
    }

    fn window_of(&self, button: Button) -> HWND {
        self.buttons.get()[button as usize]
    }

    fn enable(&self, button: Button, on: bool) {
        // SAFETY: plain window call on our own child.
        unsafe { EnableWindow(self.window_of(button), on as i32) };
    }

    /// Function keys and Enter; true if handled.
    fn on_key(&self, msg: &MSG) -> bool {
        if msg.message != WM_KEYDOWN && msg.message != WM_SYSKEYDOWN {
            return false;
        }
        let (key, flags) = (msg.wParam as VIRTUAL_KEY, msg.lParam as u32 >> 16);
        let alt = msg.message == WM_SYSKEYDOWN && flags & KF_ALTDOWN != 0;
        if flags & KF_REPEAT != 0 {
            return (VK_F1..=VK_F12).contains(&key) && !alt;
        }
        if let Some(menu) = self.menu.get()
            && !alt
        {
            self.menu_key(menu, key);
            return true;
        }
        let button = match key {
            VK_RETURN if alt => {
                self.toggle_fullscreen();
                return true;
            }
            _ if alt => return false, // leave Alt+F4 etc. to Windows
            VK_F2 => Button::Start,
            VK_F3 => Button::Stop,
            VK_F4 => Button::Disk,
            VK_F5 => Button::Save,
            VK_F6 => Button::Extended,
            VK_F7 => Button::View,
            VK_F8 => Button::Crt,
            VK_F9 => Button::Language,
            VK_F10 => Button::Exit,
            VK_F11 => {
                self.toggle_fullscreen();
                return true;
            }
            VK_ESCAPE if self.fullscreen.get() => {
                self.toggle_fullscreen();
                return true;
            }
            // Owner-drawn buttons do not react to Enter by themselves.
            VK_RETURN => match self.buttons.get().iter().position(|&b| b == msg.hwnd) {
                Some(i) => BUTTONS[i].0,
                None => return false,
            },
            _ => return false,
        };
        // SAFETY: plain query.
        if unsafe { IsWindowEnabled(self.window_of(button)) } != 0 {
            self.on_button(button);
        }
        true
    }

    fn on_button(&self, button: Button) {
        let open = self.menu.take();
        match button {
            Button::Start => self.start_test(Mode::Quick),
            Button::Extended => self.start_test(Mode::Extended),
            Button::Stop => self.stop_test(),
            Button::Disk => self.select_next_disk(),
            Button::Save => self.toggle_menu(Menu::Report, open),
            Button::Language => self.toggle_menu(Menu::Language, open),
            Button::View => {
                self.ext_view.set(!self.ext_view.get());
                self.on_timer();
            }
            Button::Crt => {
                self.crt_on.set(!self.crt_on.get());
                // SAFETY: plain window calls on our own window.
                unsafe { RedrawWindow(self.hwnd.get(), null(), null_mut(), RDW_INVALIDATE | RDW_ALLCHILDREN) };
            }
            Button::Exit => {
                // SAFETY: as above.
                unsafe { DestroyWindow(self.hwnd.get()) };
            }
        }
    }

    fn toggle_fullscreen(&self) {
        let hwnd = self.hwnd.get();
        // SAFETY: structs carry their size fields; all calls are on our window.
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            if self.fullscreen.get() {
                self.fullscreen.set(false);
                SetWindowLongPtrW(hwnd, GWL_STYLE, (style | WS_OVERLAPPEDWINDOW) as isize);
                SetWindowPlacement(hwnd, &self.windowed.get());
                let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_FRAMECHANGED;
                SetWindowPos(hwnd, null_mut(), 0, 0, 0, 0, flags);
                return;
            }
            let mut placement: WINDOWPLACEMENT = std::mem::zeroed();
            placement.length = size_of::<WINDOWPLACEMENT>() as u32;
            let mut monitor: MONITORINFO = std::mem::zeroed();
            monitor.cbSize = size_of::<MONITORINFO>() as u32;
            if GetWindowPlacement(hwnd, &mut placement) == 0
                || GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut monitor) == 0
            {
                return;
            }
            self.windowed.set(placement);
            self.fullscreen.set(true);
            SetWindowLongPtrW(hwnd, GWL_STYLE, (style & !WS_OVERLAPPEDWINDOW) as isize);
            let r = monitor.rcMonitor;
            SetWindowPos(hwnd, HWND_TOP, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOOWNERZORDER | SWP_FRAMECHANGED);
        }
    }

    // ---- Test control -------------------------------------------------------

    fn is_running(&self) -> bool {
        self.worker.borrow().is_running()
    }

    fn set_status(&self, status: Status) {
        *self.status.borrow_mut() = status;
    }

    fn status_text(&self) -> String {
        let t = self.texts();
        match &*self.status.borrow() {
            Status::Ready if !self.info.raw_disk_access => t.ready_no_access.into(),
            Status::Ready => t.ready.into(),
            Status::Disk(i) => fill(t.disk_to_test, &[&self.info.disks[*i].index, &t.disk_model(&self.info.disks[*i])]),
            Status::RunningCpu => t.running_cpu.into(),
            Status::RunningMem => t.running_mem.into(),
            Status::RunningDisk => t.running_disk.into(),
            Status::RunningExtended => t.running_extended.into(),
            Status::Stopping => t.stopping.into(),
            Status::Stopped => t.stopped.into(),
            Status::Finished { disk_ok } => if *disk_ok { t.finished } else { t.finished_no_disk }.into(),
            Status::Saved(path) => fill(t.saved, &[&path.display()]),
            Status::SaveFailed(path) => fill(t.save_failed, &[&path.display()]),
        }
    }

    fn select_next_disk(&self) {
        let disks = &self.info.disks;
        if self.is_running() || disks.is_empty() {
            return;
        }
        let next = (self.disk.get() + 1) % disks.len();
        if next != self.disk.replace(next) {
            // These results belonged to the previous disk.
            let worker = self.worker.borrow();
            let mut s = worker.shared();
            s.sweep.clear();
            s.disk = None;
            s.ext.disk = Default::default();
            s.ext.done = false;
        }
        self.set_status(Status::Disk(next));
        self.on_timer();
    }

    fn start_test(&self, mode: Mode) {
        if self.is_running() {
            return;
        }
        let disk = self.info.disks.get(self.disk.get()).map_or(0, |d| d.index);
        self.worker.borrow_mut().start(self.hwnd.get(), disk, mode);
        self.stopping.set(false);
        self.mode.set(mode);
        self.ext_view.set(mode == Mode::Extended);
        match mode {
            Mode::Extended => {
                self.ext_done_at.set(None);
                self.pi_at.set(None);
                self.set_status(Status::RunningExtended);
            }
            Mode::Quick => {
                self.cpu_done_at.set(None);
                self.disk_done_at.set(None);
                self.set_status(Status::RunningCpu);
            }
        }
        self.enable(Button::Extended, false);
        self.enable(Button::Disk, false);
        self.enable(Button::Stop, true);
        // The pressed button is about to be disabled, so move the focus first.
        // SAFETY: plain window call on our own child.
        unsafe { SetFocus(self.window_of(Button::Stop)) };
        self.enable(Button::Start, false);
        self.on_timer();
    }

    /// Only asks the worker to stop: joining it here would freeze the window.
    fn stop_test(&self) {
        if !self.is_running() {
            return;
        }
        self.worker.borrow().request_cancel();
        self.stopping.set(true);
        self.set_status(Status::Stopping);
        self.on_timer();
    }

    fn on_milestone(&self, message: u32) {
        let status = match message {
            worker::WM_APP_CPU_DONE => {
                self.cpu_done_at.set(Some(now()));
                Status::RunningMem
            }
            worker::WM_APP_MEM_DONE => Status::RunningDisk,
            _ => {
                self.disk_done_at.set(Some(now()));
                Status::RunningDisk // the end follows at once
            }
        };
        if !self.stopping.get() {
            self.set_status(status);
        }
        self.on_timer();
    }

    fn on_all_done(&self, cancelled: bool) {
        self.stopping.set(false);
        if cancelled {
            self.set_status(Status::Stopped);
        } else {
            let extended = self.mode.get() == Mode::Extended;
            let disk_ok = {
                let worker = self.worker.borrow();
                let s = worker.shared();
                if extended { s.ext.disk.iops_q32.is_some() } else { matches!(s.disk, Some(Ok(_))) }
            };
            self.set_status(Status::Finished { disk_ok });
            if extended {
                self.ext_done_at.set(Some(now()));
            }
        }
        self.enable(Button::Start, true);
        self.enable(Button::Extended, true);
        self.enable(Button::Disk, true);
        // SAFETY: plain window calls on our own children.
        unsafe {
            if GetFocus() == self.window_of(Button::Stop) {
                SetFocus(self.window_of(Button::Start));
            }
        }
        self.enable(Button::Stop, false);
        self.on_timer();
    }

    fn save_report(&self, format: Format) {
        let t = local_time();
        let name = format!(
            "WinSpeedSYS_Report_{:04}{:02}{:02}_{:02}{:02}{:02}.{}",
            t.wYear,
            t.wMonth,
            t.wDay,
            t.wHour,
            t.wMinute,
            t.wSecond,
            format.extension()
        );
        let path = std::env::current_exe().unwrap_or_default().with_file_name(name);
        let disk = self.info.disks.get(self.disk.get()).map_or("--", |d| self.texts().disk_model(d));
        let results = self.worker.borrow().shared().clone();
        let text = match format {
            Format::Txt => report::build(self.texts(), &self.info, &results, disk),
            Format::Html => {
                let when = format!("{:04}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute);
                report_html::build(self.texts(), &self.info, &results, disk, &when)
            }
        };
        let saved = std::fs::write(&path, text);
        self.set_status(match saved {
            Ok(()) => Status::Saved(path),
            Err(_) => Status::SaveFailed(path),
        });
        self.invalidate();
    }

    fn on_message(&self, hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        match msg {
            WM_CREATE => self.on_create(hwnd),
            WM_SIZE => self.on_size((lparam & 0xFFFF) as i32, (lparam >> 16 & 0xFFFF) as i32),
            WM_GETMINMAXINFO => {
                // SAFETY: for this message lparam points to a MINMAXINFO.
                unsafe { (*(lparam as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: MIN_W, y: MIN_H } };
            }
            WM_DPICHANGED => {
                // SAFETY: for this message lparam points to the suggested RECT.
                unsafe {
                    let r = *(lparam as *const RECT);
                    SetWindowPos(hwnd, null_mut(), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
            }
            WM_ERASEBKGND => return 1, // avoid the default flash; everything is double-buffered
            WM_PAINT => self.on_paint(),
            WM_DRAWITEM => {
                // SAFETY: for this message lparam points to a DRAWITEMSTRUCT.
                self.on_draw_button(unsafe { &*(lparam as *const DRAWITEMSTRUCT) });
                return 1;
            }
            // No default (white) button background before WM_DRAWITEM.
            // SAFETY: stock objects always exist.
            WM_CTLCOLORBTN => return unsafe { GetStockObject(NULL_BRUSH) } as LRESULT,
            WM_TIMER => self.on_timer(),
            WM_LBUTTONDOWN | WM_MOUSEMOVE if self.menu.get().is_some() => {
                let (x, y) = (lparam as i16 as i32, (lparam >> 16) as i16 as i32);
                self.menu_mouse(x, y, msg == WM_LBUTTONDOWN);
            }
            WM_COMMAND => {
                let (id, code) = (wparam & 0xFFFF, (wparam >> 16) as u32);
                if let Some(b) = id.checked_sub(FIRST_BUTTON_ID).and_then(|i| BUTTONS.get(i))
                    && code == BN_CLICKED
                {
                    self.on_button(b.0);
                }
            }
            worker::WM_APP_CPU_DONE | worker::WM_APP_MEM_DONE | worker::WM_APP_DISK_DONE => self.on_milestone(msg),
            worker::WM_APP_ALL_DONE => self.on_all_done(wparam != 0),
            WM_DESTROY => {
                self.worker.borrow_mut().stop();
                self.hwnd.set(null_mut());
                // SAFETY: plain calls; the timer belongs to this window.
                unsafe {
                    KillTimer(hwnd, TIMER_ID);
                    PostQuitMessage(0);
                }
            }
            // SAFETY: forwards exactly what the system passed in.
            _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
        0
    }

    fn dispatch(&self, msg: &MSG) {
        if self.on_key(msg) {
            return;
        }
        // SAFETY: `msg` comes from the message queue.
        unsafe {
            if IsDialogMessageW(self.hwnd.get(), msg) == 0 {
                // Tab / Space / arrows on the buttons
                TranslateMessage(msg);
                DispatchMessageW(msg);
            }
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if !self.hwnd.get().is_null() {
            // SAFETY: the window must not outlive the App it points to.
            unsafe { DestroyWindow(self.hwnd.get()) };
        }
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: WM_NCCREATE carries the App pointer given to CreateWindowExW; the
    // App outlives its window and is only used by shared reference.
    unsafe {
        if msg == WM_NCCREATE {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (*(lparam as *const CREATESTRUCTW)).lpCreateParams as isize);
        }
        match (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const App).as_ref() {
            Some(app) => app.on_message(hwnd, msg, wparam, lparam),
            None => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// Runs the program; returns the process exit code.
pub fn run() -> i32 {
    // SAFETY: called before any window exists.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let app = App::new(sysinfo::collect(), i18n::saved_choice(i18n::SETTINGS));
    if !app.create(SW_SHOWDEFAULT) {
        return 1;
    }
    // SAFETY: standard message loop; GetMessageW returns 0 on quit, -1 on error.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            app.dispatch(&msg);
        }
        msg.wParam as i32
    }
}
