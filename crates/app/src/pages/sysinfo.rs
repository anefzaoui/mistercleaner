//! System Info (Speccy's jobs): the summary and one page per part of the PC.

use egui::{Rect, Ui, pos2};

use super::heading;
use crate::metrics as m;
use crate::nav::Page;
use crate::widgets::{self as w, bold, font};

pub fn sysinfo_page(ui: &mut Ui, r: Rect, pg: Page) {
    heading(ui, r, pg.label, "");
    let rows: &[&str] = match pg.id {
        "summary" => &[
            "Operating System",
            "CPU",
            "RAM",
            "Motherboard",
            "Graphics",
            "Storage",
            "Optical Drives",
            "Audio",
        ],
        _ => &["Placeholder: details come with System Info."],
    };
    let mut y = r.min.y + 50.0;
    for row in rows {
        w::text(
            ui,
            pos2(r.min.x + 20.0, y),
            row,
            bold(m::FONT_UI),
            m::ACCENT,
        );
        w::text(
            ui,
            pos2(r.min.x + 40.0, y + 17.0),
            "…",
            font(m::FONT_UI),
            m::TEXT,
        );
        y += 42.0;
    }
}
