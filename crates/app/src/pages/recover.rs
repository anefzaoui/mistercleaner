//! Recover (Recuva's jobs): where to look, the deleted files found, and recovery.

use egui::{Rect, Ui, pos2, vec2};

use super::bottom_bar;
use crate::metrics as m;
use crate::widgets::{self as w, at, font};

pub fn recover(ui: &mut Ui, r: Rect) {
    w::text(
        ui,
        r.min + vec2(14.0, 18.0),
        "Look in:",
        font(m::FONT_UI),
        m::TEXT,
    );
    let combo = at(r.min, 70.0, 13.0, 220.0, 24.0);
    w::frame(ui, combo);
    w::text(
        ui,
        combo.min + vec2(6.0, 5.0),
        "All local disks",
        font(m::FONT_UI),
        m::TEXT,
    );
    w::button(ui, at(r.min, 300.0, 13.0, 90.0, 24.0), "Scan", true, true);
    let list = Rect::from_min_max(
        r.min + vec2(12.0, 48.0),
        pos2(r.max.x - 12.0, r.max.y - 56.0),
    );
    w::frame(ui, list);
    let hdr = Rect::from_min_size(list.min + vec2(1.0, 1.0), vec2(list.width() - 2.0, 24.0));
    w::list_header(
        ui,
        hdr,
        &[
            ("", 28.0),
            ("Filename", 200.0),
            ("Path", 230.0),
            ("Last Modified", 120.0),
            ("Size", 70.0),
            ("State", 80.0),
        ],
    );
    w::list_body(
        ui,
        Rect::from_min_max(pos2(list.min.x + 1.0, hdr.max.y), list.max - vec2(1.0, 1.0)),
        "Placeholder: deleted files found by a scan are listed here.",
    );
    let bb = bottom_bar(ui, r);
    w::button(
        ui,
        Rect::from_min_size(pos2(bb.max.x - 132.0, bb.min.y + 6.0), vec2(120.0, 30.0)),
        "Recover...",
        true,
        false,
    );
}
