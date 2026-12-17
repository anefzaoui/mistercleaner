//! The main window: header band, left sidebar, bottom bar, and the selected section's content.
//! Every position is the measured one (metrics.rs), in pixels from the client area's top-left.

use egui::{Pos2, Rect, Sense, Ui, pos2, vec2};

use crate::metrics as m;
use crate::nav::Section;
use crate::pages;
use crate::text::{self, LINK, TITLE, UI};

pub struct App {
    pub section: Section,
    /// The selected sub-page of each section (index into `Section::pages()`), by section order.
    pub page: [usize; Section::ALL.len()],
    pub sys: (String, String),
    pub state: pages::PageState,
    /// The header's logo, uploaded on the first frame.
    logo: Option<egui::TextureHandle>,
}

impl App {
    pub fn new(start: Option<(Section, Option<String>)>) -> App {
        let mut app = App {
            section: Section::Health,
            page: [0; Section::ALL.len()],
            sys: system_lines(),
            state: pages::PageState::default(),
            logo: None,
        };
        if let Some((s, page)) = start {
            app.select(s, page.as_deref());
        }
        app
    }

    /// Show section `s`, on its sub-page `page` when it has one of that id (`--section`, a second
    /// launch's `/show`).
    pub fn select(&mut self, s: Section, page: Option<&str>) {
        self.section = s;
        if let Some(id) = page
            && let Some(i) = s.pages().iter().position(|p| p.id == id)
        {
            self.page[s as usize] = i;
        }
    }

    fn header(&mut self, ui: &Ui, o: Pos2, w: f32) {
        let r = Rect::from_min_size(o, vec2(w, m::HEADER_H));
        ui.painter().rect_filled(r, 0.0, m::HEADER_BG);
        // The logo, drawn 1:1 (a 50 px image built for this spot by tools/icon/build_icon.py).
        let logo = self.logo.get_or_insert_with(|| {
            let im = image::load_from_memory(include_bytes!("../assets/icons/app/header-50.png"))
                .expect("the bundled logo is a valid PNG")
                .to_rgba8();
            let size = [im.width() as usize, im.height() as usize];
            let img = egui::ColorImage::from_rgba_unmultiplied(size, im.as_raw());
            ui.ctx()
                .load_texture("logo", img, egui::TextureOptions::NEAREST)
        });
        let at = Rect::from_min_size(o + vec2(m::LOGO.0, m::LOGO.1), vec2(m::LOGO.2, m::LOGO.2));
        let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.painter().image(logo.id(), at, uv, egui::Color32::WHITE);
        let bg = m::HEADER_BG;
        text::draw(
            ui,
            o + vec2(m::TITLE_POS.0, m::TITLE_POS.1),
            "Mister Cleaner",
            TITLE,
            m::HEADER_TITLE,
            bg,
        );
        let bits = if cfg!(target_pointer_width = "64") {
            "64-bit"
        } else {
            "32-bit"
        };
        let version = format!("v{} ({bits})", env!("CARGO_PKG_VERSION"));
        text::draw(
            ui,
            o + vec2(m::VERSION_POS.0, m::VERSION_POS.1),
            &version,
            UI,
            m::HEADER_SUB,
            bg,
        );
        let right = o.x + w - m::SYS_RIGHT_MARGIN;
        text::draw_right(
            ui,
            right,
            o.y + m::SYS_TOP.0,
            &self.sys.0,
            UI,
            m::HEADER_SUB,
            bg,
        );
        text::draw_right(
            ui,
            right,
            o.y + m::SYS_TOP.1,
            &self.sys.1,
            UI,
            m::HEADER_SUB,
            bg,
        );
    }

    fn sidebar(&mut self, ui: &mut Ui, o: Pos2, h: f32) {
        let side = Rect::from_min_size(
            o + vec2(0.0, m::HEADER_H),
            vec2(m::SIDEBAR_W, h - m::HEADER_H),
        );
        ui.painter().rect_filled(side, 0.0, m::SIDEBAR_BG);
        let n = Section::ALL.len();
        let sel_i = Section::ALL.iter().position(|s| *s == self.section);
        for (i, s) in Section::ALL.into_iter().enumerate() {
            let top = m::sidebar_item(i);
            let item = Rect::from_min_size(
                o + vec2(1.0, top),
                vec2(m::SIDEBAR_W - 1.0, m::SIDEBAR_PITCH),
            );
            let resp = ui.interact(item, ui.scope_id().with(("side", s.id())), Sense::click());
            if resp.clicked() {
                self.section = s;
            }
            let sel = self.section == s;
            let bg = if sel {
                m::SIDEBAR_SEL
            } else if resp.hovered() {
                m::SIDEBAR_HOVER
            } else {
                m::SIDEBAR_BG
            };
            let p = ui.painter();
            if sel {
                p.rect_filled(item.with_max_y(item.max.y + 1.0), 0.0, bg);
            } else {
                if bg != m::SIDEBAR_BG {
                    p.rect_filled(item, 0.0, bg);
                }
                // Its separator, unless the item above is selected and covers it.
                if i == 0 || sel_i != Some(i - 1) {
                    p.rect_filled(
                        Rect::from_min_size(item.min, vec2(item.width(), 1.0)),
                        0.0,
                        m::SIDEBAR_SEP,
                    );
                }
                if i == n - 1 {
                    p.rect_filled(
                        Rect::from_min_size(item.left_bottom(), vec2(item.width(), 1.0)),
                        0.0,
                        m::SIDEBAR_SEP,
                    );
                }
            }
            let (icon_cy, label_top) = m::sidebar_glyphs(i);
            let d = if sel { m::SIDEBAR_SEL_SHIFT } else { 0.0 };
            let icon = Rect::from_center_size(
                o + vec2(m::SIDEBAR_ICON_CX + d, top + icon_cy + d),
                vec2(32.0, 32.0),
            );
            crate::icons::section(p, s, icon, m::SIDEBAR_LABEL, bg);
            text::draw_centered(
                ui,
                o.x + m::SIDEBAR_CX + d,
                o.y + top + label_top + d,
                s.label(),
                UI,
                m::SIDEBAR_LABEL,
                bg,
            );
        }
    }

    fn bottom_bar(&self, ui: &Ui, r: Rect) {
        ui.painter().rect_filled(r, 0.0, m::HEADER_BG);
        text::draw_right(
            ui,
            r.max.x - m::LINK_RIGHT_MARGIN,
            r.min.y + m::LINK_TOP,
            "Check for updates",
            LINK,
            egui::Color32::WHITE,
            m::HEADER_BG,
        );
        crate::icons::size_grip(ui.painter(), r.max);
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let full = ui.max_rect();
        let o = full.min;
        let content = Rect::from_min_max(
            pos2(o.x + m::SIDEBAR_W, o.y + m::HEADER_H),
            pos2(full.max.x, full.max.y - m::BOTTOM_H),
        );
        let bottom = Rect::from_min_max(pos2(content.min.x, content.max.y), full.max);
        ui.painter().rect_filled(content, 0.0, m::CONTENT_BG);
        self.header(ui, o, full.width());
        self.sidebar(ui, o, full.height());
        self.bottom_bar(ui, bottom);
        let s = self.section;
        let idx = self.page[s as usize];
        if let Some(new) = pages::show(ui, content, s, idx, &mut self.state) {
            self.page[s as usize] = new;
        }
    }
}

#[cfg(windows)]
fn system_lines() -> (String, String) {
    crate::win32::system_lines()
}

#[cfg(not(windows))]
fn system_lines() -> (String, String) {
    // Not built for other systems yet: Mister Cleaner is Windows-only for now.
    (String::new(), String::new())
}
