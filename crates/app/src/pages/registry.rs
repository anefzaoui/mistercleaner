//! Registry: the kinds of issues to look for (left), and the issues found (right). Positions are
//! client-area pixels (the content area starts at x 106, y 60), measured from the reference.

use egui::{Rect, Sense, Ui, pos2, vec2};

use super::PageState;
use super::custom::{GroupIcon, ROW_H, TICK, button, button_off, group_icon, px};
use crate::list::{self, BarShow, Command, Geometry, List};
use crate::text::{self, UI, UI_BOLD};
use crate::theme;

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

/// The checks' list: the group heading (row 0), then a row per check, on the shared list
/// ([`crate::list`]). A click on a name selects; a check box (or Space) ticks, the heading's icon
/// ticks every check.
fn checks(ui: &mut Ui, o: egui::Pos2, st: &mut PageState) {
    let t = theme::get();
    let at = |x: f32, y: f32| pos2(o.x + x, o.y + y);
    let top = 68.0;
    let ids: Vec<usize> = (0..=REGISTRY.len()).collect();
    let levels: Vec<u8> = ids.iter().map(|i| u8::from(*i > 0)).collect();
    let check_box = |id: usize, r: Rect| {
        Some(if id == 0 {
            Rect::from_min_max(pos2(o.x + 114.0, r.top()), pos2(o.x + 132.0, r.bottom()))
        } else {
            Rect::from_min_max(pos2(o.x + 136.0, r.top()), pos2(o.x + 150.0, r.bottom()))
        })
    };
    let title = "Registry Cleaner";
    let name = |id: usize| {
        if id == 0 {
            title.to_string()
        } else {
            REGISTRY[id - 1].to_string()
        }
    };
    let list = List {
        id: egui::Id::unique("registry-checks"),
        geo: Geometry {
            area: Rect::from_min_max(at(106.0, top), at(326.0, 621.0)),
            rows: Rect::from_min_max(at(106.0, top), at(326.0, 621.0)),
            row_h: ROW_H,
            bar: None,
        },
        rows: &ids,
        levels: &levels,
        check_box: &check_box,
        name: &name,
        menu: &[Command::Check, Command::Uncheck],
        take_keys: true,
    };
    let ticks = &st.registry;
    let out = list::show(ui, &mut st.registry_list, &list, |ui, row| {
        let y = row.rect.top() - o.y;
        if row.id == 0 {
            group_icon(ui, at(115.0, y), GroupIcon::Registry);
            let (fg, bg) = row.colors(t.group_text, t.left_bg);
            let lit = Rect::from_min_size(
                at(135.0, y),
                vec2(text::width(ui, title, UI_BOLD) + 4.0, ROW_H),
            );
            if row.lit() {
                crate::widgets::fill_px(ui, lit, bg);
            }
            text::draw(ui, at(137.0, y + 2.0), title, UI_BOLD, fg, bg);
            if row.caret {
                list::focus_mark(ui, lit, fg);
            }
            return;
        }
        let name = REGISTRY[row.id - 1];
        let on = ticks[row.id - 1];
        px(ui, o.x + 137.0, o.y + y + 3.0, 12.0, 12.0, t.box_border);
        px(ui, o.x + 138.0, o.y + y + 4.0, 10.0, 10.0, t.box_fill);
        if on {
            for &(dx, dy, len) in TICK {
                px(ui, o.x + 140.0 + dx, o.y + y + 6.0 + dy, len, 1.0, t.tick);
            }
        }
        let ink = if on { t.item_on } else { t.item_off };
        let (fg, bg) = row.colors(ink, t.left_bg);
        let lit = Rect::from_min_size(at(155.0, y), vec2(text::width(ui, name, UI) + 4.0, ROW_H));
        if row.lit() {
            crate::widgets::fill_px(ui, lit, bg);
        }
        text::draw_unclipped(ui, at(157.0, y + 2.0), name, UI, fg, bg);
        if row.caret {
            list::focus_mark(ui, lit, fg);
        }
    });
    list::dev(ui, &mut st.registry_list, "registry", list.id);
    // The checks a box, Space or the menu ticks: the heading stands for every check.
    let checks_of = |ids: &[usize]| -> Vec<usize> {
        if ids.contains(&0) {
            (0..REGISTRY.len()).collect()
        } else {
            ids.iter().map(|i| i - 1).collect()
        }
    };
    let all_on = |cs: &[usize]| cs.iter().all(|c| st.registry[*c]);
    let set = if let Some(id) = out.box_clicked {
        let cs = checks_of(&[id]);
        let on = !all_on(&cs);
        Some((cs, on))
    } else if let Some(ids) = &out.space {
        let cs = checks_of(ids);
        let on = !all_on(&cs);
        Some((cs, on))
    } else if let Some((command, ids)) = &out.command {
        Some((checks_of(ids), *command == Command::Check))
    } else {
        None
    };
    if let Some((cs, on)) = set {
        for c in cs {
            st.registry[c] = on;
        }
    }
}

pub fn registry(ui: &mut Ui, r: Rect, st: &mut PageState) {
    let t = theme::get();
    let o = r.min - vec2(106.0, 60.0);
    let at = |x: f32, y: f32| pos2(o.x + x, o.y + y);

    // Left column: one group, "Registry Cleaner", and its check boxes. The tree sits 2 px right of
    // Custom Clean's.
    px(ui, o.x + 106.0, o.y + 60.0, 220.0, r.height(), t.left_bg);
    let top = 68.0;
    group_icon(ui, at(115.0, top), GroupIcon::Registry);
    let title = "Registry Cleaner";
    let sel = st.registry_sel.is_none();
    let (fg, bg) = if sel {
        (t.select_text, t.select)
    } else {
        (t.group_text, t.left_bg)
    };
    if sel {
        px(
            ui,
            o.x + 135.0,
            o.y + top,
            text::width(ui, title, UI_BOLD) + 4.0,
            ROW_H,
            t.select,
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
        px(ui, o.x + 137.0, o.y + y + 3.0, 12.0, 12.0, t.box_border);
        px(ui, o.x + 138.0, o.y + y + 4.0, 10.0, 10.0, t.box_fill);
        if on {
            for &(dx, dy, len) in TICK {
                px(ui, o.x + 140.0 + dx, o.y + y + 6.0 + dy, len, 1.0, t.tick);
            }
        }
        let selected = st.registry_sel == Some(i);
        let (fg, bg) = if selected {
            (t.select_text, t.select)
        } else if on {
            (t.item_on, t.left_bg)
        } else {
            (t.item_off, t.left_bg)
        };
        if selected {
            px(
                ui,
                o.x + 155.0,
                o.y + y,
                text::width(ui, name, UI) + 4.0,
                ROW_H,
                t.select,
            );
        }
        text::draw_unclipped(ui, at(157.0, y + 2.0), name, UI, fg, bg);
    }

    // The issues list: a 1 px frame, a 34 px header with column dividers, and an empty body.
    let list = Rect::from_min_max(at(330.0, 115.0), at(998.0, 572.0));
    ui.painter().rect_stroke(
        list,
        0.0,
        egui::Stroke::new(1.0, t.panel_border),
        egui::StrokeKind::Inside,
    );
    px(ui, o.x + 331.0, o.y + 149.0, 666.0, 1.0, t.panel_border);
    for &(title, x) in COLUMNS.iter().skip(1) {
        px(ui, o.x + x, o.y + 116.0, 1.0, 33.0, t.panel_border);
        text::draw(
            ui,
            at(x + 14.0, 126.0),
            title,
            UI,
            t.panel_text,
            t.content_bg,
        );
    }
    px(
        ui,
        o.x + LAST_DIVIDER,
        o.y + 116.0,
        1.0,
        33.0,
        t.panel_border,
    );
    // Select-all check box (13 px, its own border colour and a larger mark).
    let cb = Rect::from_min_size(at(344.0, 127.0), vec2(13.0, 13.0));
    if ui
        .interact(cb, ui.scope_id().with("reg-all"), Sense::click())
        .clicked()
    {
        st.registry_all = !st.registry_all;
    }
    px(ui, cb.min.x, cb.min.y, 13.0, 13.0, t.header_box_border);
    px(
        ui,
        cb.min.x,
        cb.min.y + 12.0,
        13.0,
        1.0,
        t.header_box_bottom,
    );
    px(ui, cb.min.x + 1.0, cb.min.y + 1.0, 11.0, 11.0, t.box_fill);
    if st.registry_all {
        for &(dx, dy, len) in HEADER_TICK {
            px(
                ui,
                cb.min.x + 2.0 + dx,
                cb.min.y + 3.0 + dy,
                len,
                1.0,
                t.tick,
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
}
