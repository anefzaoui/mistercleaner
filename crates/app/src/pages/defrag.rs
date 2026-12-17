//! Defrag (Defraggler's jobs): drives, the drive map and the defragmentation buttons.

use egui::{Align2, Color32, Rect, Ui, pos2, vec2};

use super::bottom_bar;
use crate::metrics as m;
use crate::widgets::{self as w, at, font};

pub fn defrag(ui: &mut Ui, r: Rect) {
    let list = Rect::from_min_max(
        r.min + vec2(12.0, 12.0),
        pos2(r.max.x - 12.0, r.min.y + 130.0),
    );
    w::frame(ui, list);
    let hdr = Rect::from_min_size(list.min + vec2(1.0, 1.0), vec2(list.width() - 2.0, 22.0));
    w::list_header(
        ui,
        hdr,
        &[
            ("Drive", 150.0),
            ("Media Type", 90.0),
            ("Capacity", 80.0),
            ("Used", 110.0),
            ("Free Space", 110.0),
            ("Fragmentation", 100.0),
            ("Status", 100.0),
        ],
    );
    let map = Rect::from_min_max(
        pos2(list.min.x, list.max.y + 8.0),
        pos2(list.max.x, list.max.y + 230.0),
    );
    w::frame(ui, map);
    let p = ui.painter();
    let (cw, ch) = (9.0, 9.0);
    let cols = ((map.width() - 8.0) / cw) as i32;
    let rows = ((map.height() - 8.0) / ch) as i32;
    for j in 0..rows {
        for i in 0..cols {
            let c = map.min + vec2(4.0 + i as f32 * cw, 4.0 + j as f32 * ch);
            p.rect_filled(
                Rect::from_min_size(c, vec2(cw - 1.0, ch - 1.0)),
                0.0,
                Color32::from_rgb(0xF0, 0xF0, 0xF0),
            );
        }
    }
    p.text(
        map.center(),
        Align2::CENTER_CENTER,
        "Analyze a drive to see its map",
        font(14.0),
        m::TEXT_DIM,
    );
    let bb = bottom_bar(ui, r);
    w::button(
        ui,
        at(bb.min, 12.0, 6.0, 110.0, 30.0),
        "Analyze",
        false,
        true,
    );
    w::button(
        ui,
        at(bb.min, 130.0, 6.0, 110.0, 30.0),
        "Defrag",
        true,
        false,
    );
    w::button(
        ui,
        at(bb.min, 248.0, 6.0, 90.0, 30.0),
        "Pause",
        false,
        false,
    );
    w::button(ui, at(bb.min, 346.0, 6.0, 90.0, 30.0), "Stop", false, false);
}
