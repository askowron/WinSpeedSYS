//! The small menus drawn over the screen: report format (F5) and language (F9).

use super::App;
use crate::gdi::{Dc, rect};
use crate::i18n::{self, Lang};
use crate::theme;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Menu {
    Report,
    Language,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Format {
    Html,
    Txt,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Html => "html",
            Format::Txt => "txt",
        }
    }
}

const FORMATS: [Format; 2] = [Format::Html, Format::Txt];

struct Entry {
    key: char, // picks the entry at once
    name: String,
    about: &'static str,
}

impl App {
    pub(super) fn toggle_menu(&self, menu: Menu, open: Option<Menu>) {
        if open != Some(menu) {
            self.menu.set(Some(menu));
            self.menu_index.set(match menu {
                Menu::Report => FORMATS.iter().position(|&f| f == self.format.get()).unwrap_or(0),
                Menu::Language => self.lang_choice.get().map_or(0, |l| l as usize + 1),
            });
        }
        self.invalidate();
    }

    fn entries(&self, menu: Menu) -> Vec<Entry> {
        let t = self.texts();
        match menu {
            Menu::Report => vec![
                Entry { key: 'H', name: "HTML".into(), about: t.about_html },
                Entry { key: 'T', name: "TXT".into(), about: t.about_txt },
            ],
            Menu::Language => {
                let automatic = Entry { key: '0', name: format!("{} ({})", t.automatic, Lang::system().code()), about: "" };
                let languages = Lang::ALL.iter().zip('1'..).map(|(l, key)| Entry { key, name: l.name().into(), about: "" });
                std::iter::once(automatic).chain(languages).collect()
            }
        }
    }

    /// The menu box and its entries in two columns, in canvas pixels.
    pub(super) fn menu_rects(&self, menu: Menu) -> (RECT, Vec<RECT>) {
        const W: i32 = 530;
        let (count, entry_h) = match menu {
            Menu::Report => (FORMATS.len() as i32, 70),
            Menu::Language => (Lang::ALL.len() as i32 + 1, 40),
        };
        let h = 80 + count / 2 * (entry_h + 10) - 10;
        let l = self.layout.get();
        let (x, y) = ((l.canvas_w - W) / 2, (l.canvas_h - h) / 2);
        let entry = |i: i32| {
            let (left, top) = (x + 20 + i % 2 * 250, y + 28 + i / 2 * (entry_h + 10));
            rect(left, top, left + 240, top + entry_h)
        };
        (rect(x, y, x + W, y + h), (0..count).map(entry).collect())
    }

    pub(super) fn paint_menu(&self, dc: Dc, menu: Menu) {
        let (font, t) = (&self.fonts().text, self.texts());
        let (area, rects) = self.menu_rects(menu);
        let (key, title) = match menu {
            Menu::Report => ("F5", t.save_report),
            Menu::Language => ("F9", t.language),
        };
        dc.fill(rect(area.left - 10, area.top - 10, area.right + 10, area.bottom + 10), theme::BG);
        theme::panel(dc, area, theme::HEADING, key, title, font);
        for (i, (entry, r)) in self.entries(menu).iter().zip(rects).enumerate() {
            let selected = i == self.menu_index.get();
            dc.fill(r, if selected { theme::ACTIVE } else { theme::BG });
            dc.frame(r, if selected { theme::YELLOW } else { theme::BORDER });
            let y = if entry.about.is_empty() { r.top + 13 } else { r.top + 16 };
            dc.text(r.left + 14, y, &entry.key.to_string(), font, theme::RED);
            // Languages in their own fonts.
            let name_font = if menu == Menu::Language && i > 0 { &self.fonts[i - 1].text } else { font };
            dc.text(r.left + 38, y, &entry.name, name_font, theme::WHITE);
            dc.text(r.left + 38, r.top + 38, entry.about, font, theme::TEXT);
        }
        dc.text(area.left + 20, area.bottom - 34, t.menu_hint, font, theme::GRAY);
    }

    /// Any key while a menu is open.
    pub(super) fn menu_key(&self, menu: Menu, key: VIRTUAL_KEY) {
        let entries = self.entries(menu);
        let step = |delta: usize| self.menu_index.set((self.menu_index.get() + delta) % entries.len());
        let digit = if (VK_NUMPAD0..=VK_NUMPAD9).contains(&key) { key - VK_NUMPAD0 + VK_0 } else { key };
        match key {
            VK_RETURN | VK_SPACE => self.choose(menu, self.menu_index.get()),
            VK_RIGHT | VK_TAB => step(1),
            VK_LEFT => step(entries.len() - 1),
            VK_DOWN => step(2),
            VK_UP => step(entries.len() - 2),
            VK_ESCAPE => self.menu.set(None),
            VK_F5 if menu == Menu::Report => self.menu.set(None),
            VK_F9 if menu == Menu::Language => self.menu.set(None),
            _ => {
                if let Some(i) = entries.iter().position(|e| e.key as u16 == digit) {
                    self.choose(menu, i);
                }
            }
        }
        self.invalidate();
    }

    /// Mouse at a client position while a menu is open.
    pub(super) fn menu_mouse(&self, x: i32, y: i32, click: bool) {
        let Some(menu) = self.menu.get() else { return };
        let scale = self.layout.get().scale;
        let (x, y) = ((x as f64 / scale) as i32, (y as f64 / scale) as i32);
        let inside = |r: &RECT| (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y);
        let (area, rects) = self.menu_rects(menu);
        if let Some(i) = rects.iter().position(inside) {
            if click {
                self.choose(menu, i);
            } else if self.menu_index.replace(i) != i {
                self.invalidate();
            }
        } else if click && !inside(&area) {
            self.menu.set(None);
            self.invalidate();
        }
    }

    fn choose(&self, menu: Menu, i: usize) {
        self.menu.set(None);
        match menu {
            Menu::Report => {
                self.format.set(FORMATS[i]); // offered first next time
                self.save_report(FORMATS[i]);
            }
            Menu::Language => {
                let choice = i.checked_sub(1).map(|i| Lang::ALL[i]);
                self.set_language(choice);
                if cfg!(not(test)) {
                    i18n::save_choice(i18n::SETTINGS, choice);
                }
            }
        }
    }
}
