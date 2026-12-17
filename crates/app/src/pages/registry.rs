//! Registry: the kinds of issues to look for (left), and the issues found (right). Positions are
//! client-area pixels (the content area starts at x 106, y 60), measured from the reference.

use egui::{Color32, Rect, Sense, Ui, pos2, vec2};

use super::PageState;
use super::custom::{
    BOX_BORDER, GROUP_TEXT, GroupIcon, ITEM_OFF, ITEM_ON, LEFT_BG, PANEL_BORDER, ROW_H, SELECT,
    TICK, button, button_off, group_icon, px,
};
use crate::text::{self, UI, UI_BOLD};

pub const REGISTRY: &[&str] = &[
    "Missing Shared DLLs",
    "Unused File Extensions",
    "ActiveX and Class Issues",
    "Type Libraries",
    "Applications",
    "Fonts",
    "Application Paths",
    "Help Files",
    "Installer",
    "Obsolete Software",
    "Run At Startup",
    "Start Menu Ordering",
    "MUI Cache",
    "Sound Events",
    "Windows Services",
];

/// The list's columns: title and left edge (each edge is a 1 px divider; titles start 14 px
/// right of it). The first column holds the select-all check box.
const COLUMNS: &[(&str, f32)] = &[
    ("", 330.0),
    ("Problem", 372.0),
    ("Data", 439.0),
    ("Registry Key", 491.0),
    ("User", 581.0),
];
const LAST_DIVIDER: f32 = 632.0;

/// The list header's check box mark (9 x 7), as pixel runs (dx, dy, length) from its top-left.
const HEADER_TICK: &[(f32, f32, f32)] = &[
    (7.0, 0.0, 1.0),
    (6.0, 1.0, 3.0),
    (1.0, 2.0, 1.0),
    (5.0, 2.0, 3.0),
    (0.0, 3.0, 3.0),
    (4.0, 3.0, 3.0),
    (1.0, 4.0, 5.0),
    (2.0, 5.0, 3.0),
    (3.0, 6.0, 1.0),
];

pub fn registry(ui: &mut Ui, r: Rect, st: &mut PageState) {
    let o = r.min - vec2(106.0, 60.0);
    let at = |x: f32, y: f32| pos2(o.x + x, o.y + y);

    // Left column: one group, "Registry Cleaner", and its check boxes. The tree sits 2 px right of
    // Custom Clean's.
    px(ui, o.x + 106.0, o.y + 60.0, 220.0, r.height(), LEFT_BG);
    let top = 68.0;
    group_icon(ui, at(115.0, top), GroupIcon::Registry);
    let title = "Registry Cleaner";
    let sel = st.registry_sel.is_none();
    let (fg, bg) = if sel {
        (Color32::WHITE, SELECT)
    } else {
        (GROUP_TEXT, LEFT_BG)
    };
    if sel {
        px(
            ui,
            o.x + 135.0,
            o.y + top,
            text::width(ui, title, UI_BOLD) + 4.0,
            ROW_H,
            SELECT,
        );
    }
    let head = Rect::from_min_size(at(106.0, top), vec2(220.0, ROW_H));
    if ui
        .interact(head, ui.scope_id().with("reg-head"), Sense::click())
        .clicked()
    {
        st.registry_sel = None;
    }
    text::draw(ui, at(137.0, top + 2.0), title, UI_BOLD, fg, bg);
    for (i, name) in REGISTRY.iter().enumerate() {
        let y = top + ROW_H * (i as f32 + 1.0);
        let row = Rect::from_min_size(at(106.0, y), vec2(220.0, ROW_H));
        if ui
            .interact(row, ui.scope_id().with(("reg", i)), Sense::click())
            .clicked()
        {
            st.registry[i] = !st.registry[i];
            st.registry_sel = Some(i);
        }
        let on = st.registry[i];
        px(ui, o.x + 137.0, o.y + y + 3.0, 12.0, 12.0, BOX_BORDER);
        px(ui, o.x + 138.0, o.y + y + 4.0, 10.0, 10.0, Color32::WHITE);
        if on {
            for &(dx, dy, len) in TICK {
                px(
                    ui,
                    o.x + 140.0 + dx,
                    o.y + y + 6.0 + dy,
                    len,
                    1.0,
                    Color32::BLACK,
                );
            }
        }
        let selected = st.registry_sel == Some(i);
        let (fg, bg) = if selected {
            (Color32::WHITE, SELECT)
        } else if on {
            (ITEM_ON, LEFT_BG)
        } else {
            (ITEM_OFF, LEFT_BG)
        };
        if selected {
            px(
                ui,
                o.x + 155.0,
                o.y + y,
                text::width(ui, name, UI) + 4.0,
                ROW_H,
                SELECT,
            );
        }
        text::draw_unclipped(ui, at(157.0, y + 2.0), name, UI, fg, bg);
    }

    // The issues list: a 1 px frame, a 34 px header with column dividers, and an empty body.
    let list = Rect::from_min_max(at(330.0, 115.0), at(998.0, 572.0));
    ui.painter().rect_stroke(
        list,
        0.0,
        egui::Stroke::new(1.0, PANEL_BORDER),
        egui::StrokeKind::Inside,
    );
    px(ui, o.x + 331.0, o.y + 149.0, 666.0, 1.0, PANEL_BORDER);
    for &(title, x) in COLUMNS.iter().skip(1) {
        px(ui, o.x + x, o.y + 116.0, 1.0, 33.0, PANEL_BORDER);
        text::draw(
            ui,
            at(x + 14.0, 126.0),
            title,
            UI,
            Color32::BLACK,
            Color32::WHITE,
        );
    }
    px(ui, o.x + LAST_DIVIDER, o.y + 116.0, 1.0, 33.0, PANEL_BORDER);
    // Select-all check box (13 px, its own border colour and a larger mark).
    let cb = Rect::from_min_size(at(344.0, 127.0), vec2(13.0, 13.0));
    if ui
        .interact(cb, ui.scope_id().with("reg-all"), Sense::click())
        .clicked()
    {
        st.registry_all = !st.registry_all;
    }
    px(
        ui,
        cb.min.x,
        cb.min.y,
        13.0,
        13.0,
        Color32::from_rgb(0xC3, 0xC3, 0xC3),
    );
    px(
        ui,
        cb.min.x,
        cb.min.y + 12.0,
        13.0,
        1.0,
        Color32::from_rgb(0xCB, 0xCB, 0xCB),
    );
    px(
        ui,
        cb.min.x + 1.0,
        cb.min.y + 1.0,
        11.0,
        11.0,
        Color32::WHITE,
    );
    if st.registry_all {
        for &(dx, dy, len) in HEADER_TICK {
            px(
                ui,
                cb.min.x + 2.0 + dx,
                cb.min.y + 3.0 + dy,
                len,
                1.0,
                Color32::BLACK,
            );
        }
    }

    button(
        ui,
        Rect::from_min_max(at(330.0, 582.0), at(451.0, 614.0)),
        "Scan for Issues",
    );
    button_off(
        ui,
        Rect::from_min_max(at(877.0, 582.0), at(998.0, 614.0)),
        "Fix selected Issues...",
    );
    let _ = (ITEM_OFF, ITEM_ON);
}
