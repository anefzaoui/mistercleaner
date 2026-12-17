//! Defrag (Defraggler's jobs) in Defraggler's look: standard Windows controls in Segoe UI. The
//! drive list (this PC's drives, read only), the drive map (empty until an analysis), the tabs,
//! the Status and Properties boxes with a pie of used and free space, and the buttons. Positions
//! are measured on the reference's own window and placed at the same offsets inside the content
//! area; parts that reach its right or bottom edge stretch to the content's edges.

use egui::{Color32, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};

use super::{DriveRow, PageState};
use crate::text::{self, Style};
use crate::widgets::fill_px;

const SEGOE: Style = Style {
    face: "Segoe UI",
    px: 12,
    bold: false,
    underline: false,
};
const NO_DATA: Style = Style {
    face: "Segoe UI",
    px: 48,
    bold: true,
    underline: false,
};
const WINDOW: Color32 = Color32::from_rgb(0xF0, 0xF0, 0xF0);
const LIST_BORDER: Color32 = Color32::from_rgb(0x82, 0x87, 0x90);
const DIVIDER: Color32 = Color32::from_rgb(0xE5, 0xE5, 0xE5);
const MAP_BORDER: Color32 = Color32::from_rgb(0xA0, 0xA0, 0xA0);
const MAP_BG: Color32 = Color32::from_rgb(0xF4, 0xF4, 0xF4);
const MAP_TEXT: Color32 = Color32::from_rgb(0x6D, 0x6D, 0x6D);
const TAB_ON: Color32 = Color32::from_rgb(0xF9, 0xF9, 0xF9);
const TAB_OFF: Color32 = Color32::from_rgb(0xF3, 0xF3, 0xF3);
const GROUP: Color32 = Color32::from_rgb(0xDC, 0xDC, 0xDC);
const USED: Color32 = Color32::from_rgb(0x64, 0x64, 0xC8);
const USED_SIDE: Color32 = Color32::from_rgb(0x4E, 0x4E, 0xA6);
const FREE: Color32 = Color32::from_rgb(0xEE, 0xEE, 0xF6);
const FREE_SIDE: Color32 = Color32::from_rgb(0xD6, 0xD6, 0xE2);
const BTN: Color32 = Color32::from_rgb(0xFD, 0xFD, 0xFD);
const BTN_BORDER: Color32 = Color32::from_rgb(0xD0, 0xD0, 0xD0);
const BTN_OFF: Color32 = Color32::from_rgb(0xF9, 0xF9, 0xF9);
const BTN_OFF_BORDER: Color32 = Color32::from_rgb(0xE9, 0xE9, 0xE9);
const TEXT_OFF: Color32 = Color32::from_rgb(0x9A, 0x9A, 0x9A);

/// The list's columns: title, left edge, and whether values are right-aligned.
const COLUMNS: &[(&str, f32, bool)] = &[
    ("Drive", 3.0, false),
    ("Media Type", 155.0, false),
    ("Capacity", 235.0, true),
    ("Used", 315.0, true),
    ("Free Space", 415.0, true),
    ("Fragmentation", 515.0, true),
    ("Status", 605.0, false),
];

fn frame(ui: &Ui, r: Rect, c: Color32) {
    ui.painter()
        .rect_stroke(r, 0.0, Stroke::new(1.0, c), egui::StrokeKind::Inside);
}

/// "930.5 GB", "7.3 TB": one decimal, binary units as Windows shows them.
pub fn size(bytes: u64) -> String {
    let units = ["bytes", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < units.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} bytes")
    } else {
        format!("{v:.1} {}", units[u])
    }
}

/// 999129346048 → "999,129,346,048".
fn grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn drive_name(d: &DriveRow) -> String {
    let label = if d.label.is_empty() {
        if d.kind == "Fixed" {
            "Local Disk".to_string()
        } else {
            d.kind.to_string()
        }
    } else {
        d.label.clone()
    };
    format!("{label} ({}:)", d.letter)
}

pub fn defrag(ui: &mut Ui, r: Rect, st: &mut PageState) {
    fill_px(ui, r, WINDOW);
    let o = r.min;
    let right = r.max.x - 5.0;
    let at = |x: f32, y: f32| pos2(o.x + x, o.y + y);
    let drives: Vec<(String, String, u64, u64)> = st
        .facts()
        .drives
        .iter()
        .map(|d| {
            (
                drive_name(d),
                format!("{} ({})", d.kind, if d.fs.is_empty() { "-" } else { &d.fs }),
                d.total,
                d.free,
            )
        })
        .collect();

    // Drive list.
    let list = Rect::from_min_max(at(3.0, 5.0), pos2(right + 1.0, o.y + 114.0));
    fill_px(ui, list, Color32::WHITE);
    frame(ui, list, LIST_BORDER);
    for (i, &(title, x, right_aligned)) in COLUMNS.iter().enumerate() {
        let end = COLUMNS.get(i + 1).map(|c| c.1).unwrap_or(list.max.x - o.x);
        if i > 0 {
            fill_px(
                ui,
                Rect::from_min_size(at(x - 1.0, 6.0), vec2(1.0, 24.0)),
                DIVIDER,
            );
        }
        let ty = o.y + 11.0;
        if right_aligned {
            text::draw_right(
                ui,
                o.x + end - 7.0,
                ty,
                title,
                SEGOE,
                Color32::BLACK,
                Color32::WHITE,
            );
        } else {
            text::draw(
                ui,
                pos2(o.x + x + 8.0, ty),
                title,
                SEGOE,
                Color32::BLACK,
                Color32::WHITE,
            );
        }
    }
    for (row, (name, media, total, free)) in drives.iter().enumerate() {
        let y = o.y + 33.0 + 17.0 * row as f32;
        if y > list.max.y - 20.0 {
            break;
        }
        let used = total.saturating_sub(*free);
        let pct = |v: u64| if *total > 0 { v * 100 / total } else { 0 };
        drive_icon(ui, at(9.0, y - o.y + 1.0));
        let cells = [
            name.clone(),
            media.clone(),
            size(*total),
            format!("{} ({}%)", size(used), pct(used)),
            format!("{} ({}%)", size(*free), pct(*free)),
            "Unknown".to_string(),
            "Ready".to_string(),
        ];
        for (i, cell) in cells.iter().enumerate() {
            let (_, x, right_aligned) = COLUMNS[i];
            let end = COLUMNS.get(i + 1).map(|c| c.1).unwrap_or(list.max.x - o.x);
            if right_aligned {
                text::draw_right(
                    ui,
                    o.x + end - 7.0,
                    y,
                    cell,
                    SEGOE,
                    Color32::BLACK,
                    Color32::WHITE,
                );
            } else {
                let x = if i == 0 { x + 23.0 } else { x + 6.0 };
                text::draw(
                    ui,
                    pos2(o.x + x, y),
                    cell,
                    SEGOE,
                    Color32::BLACK,
                    Color32::WHITE,
                );
            }
        }
    }
    // The list's empty horizontal scroll indicator.
    fill_px(
        ui,
        Rect::from_min_max(at(22.0, 103.0), pos2(right - 26.0, o.y + 105.0)),
        Color32::from_rgb(0x85, 0x85, 0x85),
    );

    // Drive map, empty until a drive is analysed.
    let map = Rect::from_min_max(at(3.0, 125.0), pos2(right + 2.0, o.y + 216.0));
    fill_px(ui, map, MAP_BG);
    frame(ui, map, MAP_BORDER);
    text::draw_centered(
        ui,
        map.center().x,
        map.min.y + 18.0,
        "NO DATA",
        NO_DATA,
        MAP_TEXT,
        MAP_BG,
    );

    // Tabs and their panel; the panel takes the extra height.
    let bottom = r.max.y;
    let panel = Rect::from_min_max(at(3.0, 251.0), pos2(right + 2.0, bottom - 77.0));
    fill_px(ui, panel, Color32::WHITE);
    frame(ui, panel, DIVIDER);
    let tabs = [
        ("Drive C:", 3.0, 78.0),
        ("File list", 79.0, 141.0),
        ("Search", 142.0, 209.0),
        ("Drive map", 210.0, 291.0),
        ("Statistics", 292.0, 365.0),
    ];
    for (i, (label, x0, x1)) in tabs.iter().enumerate() {
        let on = i == 0;
        let tr = Rect::from_min_max(at(*x0, if on { 230.0 } else { 232.0 }), at(*x1, 251.0));
        let bg = if on { TAB_ON } else { TAB_OFF };
        fill_px(ui, tr, bg);
        frame(ui, tr, DIVIDER);
        tab_icon(ui, pos2(tr.min.x + 6.0, o.y + 234.0), i);
        text::draw(
            ui,
            pos2(tr.min.x + 27.0, o.y + 234.0),
            label,
            SEGOE,
            Color32::BLACK,
            bg,
        );
    }

    // Status and Properties boxes.
    let stat = Rect::from_min_max(at(16.0, 272.0), pos2(o.x + 346.0, panel.max.y - 15.0));
    let prop = Rect::from_min_max(
        at(358.0, 272.0),
        pos2(panel.max.x - 12.0, panel.max.y - 15.0),
    );
    for (b, title) in [(stat, "Status"), (prop, "Properties")] {
        frame(ui, b, GROUP);
        let w = text::width(ui, title, SEGOE);
        fill_px(
            ui,
            Rect::from_min_size(b.min + vec2(5.0, -1.0), vec2(w + 3.0, 2.0)),
            Color32::WHITE,
        );
        text::draw(
            ui,
            b.min + vec2(6.0, -7.0),
            title,
            SEGOE,
            Color32::BLACK,
            Color32::WHITE,
        );
    }
    big_drive_icon(ui, at(30.0, 283.0));
    text::draw(
        ui,
        at(113.0, 298.0),
        "Ready",
        SEGOE,
        Color32::BLACK,
        Color32::WHITE,
    );
    small_button(
        ui,
        Rect::from_min_max(at(114.0, 326.0), at(212.0, 350.0)),
        "Benchmark drive",
        true,
    );

    // Pie and legend for the first drive (C: on most PCs).
    let (total, free) = drives.first().map(|d| (d.2, d.3)).unwrap_or((0, 0));
    let used = total.saturating_sub(free);
    let frac = if total > 0 {
        used as f32 / total as f32
    } else {
        0.0
    };
    pie(
        ui,
        pos2(prop.center().x, prop.min.y + 68.0),
        100.0,
        47.0,
        22.0,
        frac,
    );
    let ly = prop.min.y + 141.0;
    let lx = prop.min.x + 34.0;
    let num_right = prop.max.x - 127.0;
    for (k, (label, color, value)) in [("Used space:", USED, used), ("Free space:", FREE, free)]
        .into_iter()
        .enumerate()
    {
        let y = ly + 18.0 * k as f32;
        fill_px(
            ui,
            Rect::from_min_size(pos2(lx, y), vec2(15.0, 15.0)),
            Color32::from_rgb(0x30, 0x30, 0x30),
        );
        fill_px(
            ui,
            Rect::from_min_size(pos2(lx + 1.0, y + 1.0), vec2(13.0, 13.0)),
            color,
        );
        text::draw(
            ui,
            pos2(lx + 20.0, y + 1.0),
            label,
            SEGOE,
            Color32::BLACK,
            Color32::WHITE,
        );
        text::draw_right(
            ui,
            num_right,
            y + 1.0,
            &grouped(value),
            SEGOE,
            Color32::BLACK,
            Color32::WHITE,
        );
        text::draw(
            ui,
            pos2(num_right + 7.0, y + 1.0),
            "bytes",
            SEGOE,
            Color32::BLACK,
            Color32::WHITE,
        );
        text::draw_right(
            ui,
            prop.max.x - 33.0,
            y + 1.0,
            &size(value),
            SEGOE,
            Color32::BLACK,
            Color32::WHITE,
        );
    }
    let cy = ly + 48.0;
    text::draw(
        ui,
        pos2(lx + 20.0, cy),
        "Capacity:",
        SEGOE,
        Color32::BLACK,
        Color32::WHITE,
    );
    text::draw_right(
        ui,
        num_right,
        cy,
        &grouped(total),
        SEGOE,
        Color32::BLACK,
        Color32::WHITE,
    );
    text::draw(
        ui,
        pos2(num_right + 7.0, cy),
        "bytes",
        SEGOE,
        Color32::BLACK,
        Color32::WHITE,
    );
    text::draw_right(
        ui,
        prop.max.x - 33.0,
        cy,
        &size(total),
        SEGOE,
        Color32::BLACK,
        Color32::WHITE,
    );

    // Buttons under the panel.
    let by = bottom - 64.0;
    small_button(
        ui,
        Rect::from_min_max(pos2(o.x + 12.0, by), pos2(o.x + 130.0, by + 31.0)),
        "Analyze",
        true,
    );
    let opt = Rect::from_min_max(pos2(o.x + 136.0, by), pos2(o.x + 254.0, by + 31.0));
    small_button(ui, opt, "Optimize", true);
    fill_px(
        ui,
        Rect::from_min_size(pos2(opt.max.x - 19.0, by + 1.0), vec2(1.0, 29.0)),
        Color32::from_rgb(0xA0, 0xA0, 0xA0),
    );
    let tri = pos2(opt.max.x - 10.0, by + 17.0);
    ui.painter().add(Shape::convex_polygon(
        vec![
            tri + vec2(-3.5, -2.0),
            tri + vec2(3.5, -2.0),
            tri + vec2(0.0, 2.0),
        ],
        Color32::BLACK,
        Stroke::NONE,
    ));
    small_button(
        ui,
        Rect::from_min_max(pos2(o.x + 261.0, by), pos2(o.x + 379.0, by + 31.0)),
        "Pause",
        false,
    );
    small_button(
        ui,
        Rect::from_min_max(pos2(o.x + 385.0, by), pos2(o.x + 503.0, by + 31.0)),
        "Stop",
        false,
    );
}

fn small_button(ui: &mut Ui, r: Rect, label: &str, enabled: bool) {
    let hovered = enabled
        && ui
            .interact(r, ui.scope_id().with(("dbtn", label)), Sense::click())
            .hovered();
    let (bg, border, fg) = match (enabled, hovered) {
        (false, _) => (BTN_OFF, BTN_OFF_BORDER, TEXT_OFF),
        (true, true) => (
            Color32::from_rgb(0xE5, 0xF1, 0xFB),
            Color32::from_rgb(0x00, 0x78, 0xD7),
            Color32::BLACK,
        ),
        (true, false) => (BTN, BTN_BORDER, Color32::BLACK),
    };
    fill_px(ui, r, bg);
    frame(ui, r, border);
    text::draw_centered(ui, r.center().x, r.center().y - 8.0, label, SEGOE, fg, bg);
}

/// A 3-D pie: the top ellipse split into used (from 12 o'clock, anticlockwise) and free, and the
/// front band below it.
fn pie(ui: &Ui, c: Pos2, rx: f32, ry: f32, depth: f32, used: f32) {
    use std::f32::consts::{PI, TAU};
    let p = ui.painter();
    let pt = |a: f32, dy: f32| c + vec2(rx * a.cos(), ry * a.sin() + dy);
    // Angles grow clockwise on screen (y down); 12 o'clock is -PI/2. Used runs anticlockwise.
    let start = -PI / 2.0;
    let end = start - used * TAU;
    let n = 120;
    // Front band: the visible half (0..PI), in each slice's darker colour.
    for k in 0..n {
        let a0 = k as f32 / n as f32 * PI;
        let a1 = (k + 1) as f32 / n as f32 * PI;
        let mid = (a0 + a1) / 2.0;
        let in_used = {
            let mut t = (start - mid).rem_euclid(TAU);
            if t == 0.0 {
                t = TAU;
            }
            t <= used * TAU
        };
        let col = if in_used { USED_SIDE } else { FREE_SIDE };
        p.add(Shape::convex_polygon(
            vec![pt(a0, 0.0), pt(a1, 0.0), pt(a1, depth), pt(a0, depth)],
            col,
            Stroke::NONE,
        ));
    }
    // Top: free first, then used over it.
    let ellipse: Vec<Pos2> = (0..n).map(|k| pt(k as f32 / n as f32 * TAU, 0.0)).collect();
    p.add(Shape::convex_polygon(
        ellipse,
        FREE,
        Stroke::new(1.0, Color32::from_rgb(0xDF, 0xDF, 0xE5)),
    ));
    if used > 0.0 {
        let steps = ((used * n as f32) as usize).max(2);
        let mut fan = vec![c];
        for k in 0..=steps {
            fan.push(pt(start + (end - start) * k as f32 / steps as f32, 0.0));
        }
        // A fan over more than half a turn isn't convex: draw it as triangles from the centre.
        for w in fan[1..].windows(2) {
            p.add(Shape::convex_polygon(
                vec![c, w[0], w[1]],
                USED,
                Stroke::NONE,
            ));
        }
    }
}

/// Our own drive icons.
fn drive_icon(ui: &Ui, at: Pos2) {
    fill_px(
        ui,
        Rect::from_min_size(at + vec2(0.0, 4.0), vec2(14.0, 6.0)),
        Color32::from_rgb(0x50, 0x50, 0x50),
    );
    fill_px(
        ui,
        Rect::from_min_size(at + vec2(11.0, 6.0), vec2(2.0, 2.0)),
        Color32::from_rgb(0x5C, 0xD0, 0x5C),
    );
}

fn big_drive_icon(ui: &Ui, at: Pos2) {
    let body = Rect::from_min_size(at + vec2(0.0, 14.0), vec2(46.0, 18.0));
    ui.painter()
        .rect_filled(body, 3.0, Color32::from_rgb(0x55, 0x58, 0x5C));
    ui.painter().rect_filled(
        Rect::from_min_size(body.min, vec2(46.0, 6.0)),
        3.0,
        Color32::from_rgb(0xA8, 0xAC, 0xB0),
    );
    fill_px(
        ui,
        Rect::from_min_size(body.min + vec2(6.0, 11.0), vec2(3.0, 3.0)),
        Color32::from_rgb(0x5C, 0xD0, 0x5C),
    );
}

fn tab_icon(ui: &Ui, at: Pos2, i: usize) {
    let p = ui.painter();
    let r = Rect::from_min_size(at, vec2(16.0, 16.0));
    match i {
        0 => drive_icon(ui, at),
        1 => {
            fill_px(
                ui,
                Rect::from_min_size(at + vec2(1.0, 3.0), vec2(6.0, 3.0)),
                Color32::from_rgb(0xE8, 0xB0, 0x30),
            );
            fill_px(
                ui,
                Rect::from_min_size(at + vec2(1.0, 5.0), vec2(14.0, 9.0)),
                Color32::from_rgb(0xF6, 0xC8, 0x4C),
            );
        }
        2 => {
            p.circle_stroke(
                r.center() - vec2(2.0, 2.0),
                4.5,
                Stroke::new(1.5, Color32::from_rgb(0x40, 0x70, 0xB0)),
            );
            p.line_segment(
                [r.center() + vec2(1.5, 1.5), r.center() + vec2(6.0, 6.0)],
                Stroke::new(2.0, Color32::from_rgb(0x70, 0x50, 0x30)),
            );
        }
        3 => {
            for (k, col) in [
                Color32::from_rgb(0xD0, 0x30, 0x30),
                Color32::from_rgb(0x30, 0x90, 0xD0),
                Color32::from_rgb(0x50, 0xB0, 0x40),
                Color32::from_rgb(0x30, 0x90, 0xD0),
            ]
            .into_iter()
            .enumerate()
            {
                let (dx, dy) = ((k % 2) as f32 * 7.0, (k / 2) as f32 * 7.0);
                fill_px(
                    ui,
                    Rect::from_min_size(at + vec2(1.0 + dx, 1.0 + dy), vec2(6.0, 6.0)),
                    col,
                );
            }
        }
        _ => {
            for (k, h) in [6.0, 11.0, 8.0, 13.0].into_iter().enumerate() {
                fill_px(
                    ui,
                    Rect::from_min_size(at + vec2(1.0 + 4.0 * k as f32, 15.0 - h), vec2(3.0, h)),
                    Color32::from_rgb(0x40, 0x80, 0xD0),
                );
            }
        }
    }
}
