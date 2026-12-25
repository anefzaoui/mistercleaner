//! Registry: the kinds of issues to look for (left), and the issues found (right). Positions are
//! client-area pixels (the content area starts at x 106, y 60), measured from the reference.

use egui::{Rect, Sense, Ui, pos2, vec2};

use super::custom::{GroupIcon, ROW_H, TICK, button_off, group_icon, px};
use super::{PageState, soon};
use crate::list::{self, BarShow, Command, Geometry, List};
use crate::metrics::Place;
use crate::text::{self, UI, UI_BOLD};
use crate::theme;

// The button for it is drawn off, and starts nothing.
const _: () = assert!(
    !crate::abilities::FIX_REGISTRY,
    "no button fixes the registry yet"
);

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

/// What the page will do; it isn't built yet.
const WILL_HOLD: &[&str] = &["Here you will find registry entries that lead nowhere."];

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
fn checks(ui: &mut Ui, p: Place, st: &mut PageState) {
    let t = theme::get();
    let o = p.origin();
    // The list reaches as close to the bottom as on the reference.
    let bottom = p.bottom(621.0);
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
    let all_on = st.registry.iter().all(|on| *on);
    let checked = |id: usize| {
        if id == 0 {
            Some(all_on)
        } else {
            st.registry.get(id - 1).copied()
        }
    };
    let list = List {
        id: egui::Id::unique("registry-checks"),
        label: title,
        geo: Geometry {
            area: Rect::from_min_max(at(106.0, top), pos2(p.x(326.0), bottom)),
            rows: Rect::from_min_max(at(106.0, top), pos2(p.x(326.0), bottom)),
            row_h: ROW_H,
            bar: None,
        },
        rows: &ids,
        levels: &levels,
        check_box: &check_box,
        checked: &checked,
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
            row.fill(ui, lit, bg);
            text::draw(ui, at(137.0, y + 2.0), title, UI_BOLD, fg, bg);
            if row.caret {
                list::focus_mark(ui, lit, fg);
            }
            row.ends_at(ui, lit.right());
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
        row.fill(ui, lit, bg);
        text::draw_unclipped(ui, at(157.0, y + 2.0), name, UI, fg, bg);
        if row.caret {
            list::focus_mark(ui, lit, fg);
        }
        row.ends_at(ui, lit.right());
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
    // Measured from the top-left, or kept at their distance from the bottom-right (metrics.rs).
    let p = Place::new(r);
    let o = p.origin();
    let at = |x: f32, y: f32| p.at(x, y);

    // Left column: one group, "Registry Cleaner", and its check boxes. The tree sits 2 px right of
    // Custom Clean's.
    px(ui, o.x + 106.0, o.y + 60.0, 220.0, r.height(), t.left_bg);
    checks(ui, p, st);

    // The issues list: a 1 px frame, a 34 px header with column dividers, and an empty body. It
    // stretches: its bottom and right edges keep the reference's distance from the window's.
    let list = Rect::from_min_max(at(330.0, 115.0), pos2(p.right(998.0), p.bottom(572.0)));
    ui.painter().rect_stroke(
        list,
        0.0,
        egui::Stroke::new(1.0, t.panel_border),
        egui::StrokeKind::Inside,
    );
    px(
        ui,
        o.x + 331.0,
        o.y + 149.0,
        list.width() - 2.0,
        1.0,
        t.panel_border,
    );
    // The titles sort (#111), each cell between its dividers; the check box's column doesn't.
    let columns: Vec<list::Column> = COLUMNS
        .iter()
        .skip(1)
        .enumerate()
        .map(|(i, &(title, x))| {
            let next = COLUMNS.get(i + 2).map_or(LAST_DIVIDER, |c| c.1);
            list::Column {
                title,
                rect: Rect::from_min_max(at(x + 1.0, 116.0), at(next, 149.0)),
                sortable: true,
            }
        })
        .collect();
    let cells = list::header(ui, issues_id(), &columns, &mut st.registry_issues);
    for (cell, &(title, x)) in cells.iter().zip(COLUMNS.iter().skip(1)) {
        px(ui, o.x + x, o.y + 116.0, 1.0, 33.0, t.panel_border);
        text::draw(
            ui,
            at(x + 14.0, 126.0),
            title,
            UI,
            t.panel_text,
            cell.bg(t.content_bg),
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

    // The issues found: none until Scan for Issues is written; the list takes the keys and the
    // pointer as every list does.
    let issues = List {
        id: issues_id(),
        label: "Issues",
        geo: Geometry {
            area: Rect::from_min_max(at(331.0, 150.0), list.max - vec2(1.0, 1.0)),
            rows: Rect::from_min_max(at(331.0, 150.0), list.max - vec2(1.0, 1.0)),
            row_h: ROW_H,
            bar: Some((
                Rect::from_min_max(
                    pos2(list.max.x - 1.0 - list::BAR_W, o.y + 150.0),
                    list.max - vec2(1.0, 1.0),
                ),
                BarShow::WhenNeeded,
            )),
        },
        rows: &[],
        levels: &[],
        check_box: &|_, _| None,
        checked: &|_| None,
        name: &|_| String::new(),
        menu: &[],
        take_keys: false,
    };
    list::show(ui, &mut st.registry_issues, &issues, |_, _| {});
    list::dev(ui, &mut st.registry_issues, "registry-issues", issues_id());
    let c = issues.geo.area.center();
    let top = (c.y - soon::height(WILL_HOLD.len()) / 2.0).round();
    soon::centred(ui, c.x, top, WILL_HOLD);

    button_off(
        ui,
        Rect::from_min_max(
            pos2(p.x(330.0), p.bottom(582.0)),
            pos2(p.x(451.0), p.bottom(614.0)),
        ),
        "Scan for Issues",
    );
    button_off(
        ui,
        Rect::from_min_max(
            pos2(p.right(877.0), p.bottom(582.0)),
            pos2(p.right(998.0), p.bottom(614.0)),
        ),
        "Fix selected Issues...",
    );
}

/// The issues list's id (its keyboard focus is kept by it).
fn issues_id() -> egui::Id {
    egui::Id::unique("registry-issues")
}
