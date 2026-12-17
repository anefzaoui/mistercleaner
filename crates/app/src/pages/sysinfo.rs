//! System Info (Speccy's jobs) in Speccy's look: dark inset panels, Verdana 11 px, light-blue
//! headings. A list of parts on the left, the selected part's details on the right (Summary
//! shows every part). Positions are measured on the reference's own window and placed at the
//! same offsets inside the content area; the details panel takes the extra room.

use egui::{Color32, Pos2, Rect, Sense, Ui, pos2, vec2};

use super::{Facts, PageState};
use crate::nav::{Page, SYSINFO};
use crate::text::{self, Style};

const VERDANA: Style = Style {
    face: "Verdana",
    px: 11,
    bold: false,
    underline: false,
};
const BG: Color32 = Color32::from_rgb(0x50, 0x50, 0x50);
const PANEL: Color32 = Color32::from_rgb(0x51, 0x51, 0x51);
/// The inset border, outside in: one light line, then four steps from dark to the panel's colour.
const RINGS: [Color32; 5] = [
    Color32::from_rgb(0x64, 0x64, 0x64),
    Color32::from_rgb(0x40, 0x40, 0x40),
    Color32::from_rgb(0x46, 0x46, 0x46),
    Color32::from_rgb(0x4A, 0x4A, 0x4A),
    Color32::from_rgb(0x4E, 0x4E, 0x4E),
];
const HEADING: Color32 = Color32::from_rgb(0x87, 0xCE, 0xFA);
const VALUE: Color32 = Color32::WHITE;
const DIM: Color32 = Color32::from_rgb(0xB0, 0xB0, 0xB0);
const HOVER: Color32 = Color32::from_rgb(0x5C, 0x5C, 0x5C);

fn px(ui: &Ui, r: Rect, c: Color32) {
    crate::widgets::fill_px(ui, r, c);
}

/// A dark inset panel over `r` (outer edge included).
fn panel(ui: &Ui, r: Rect) {
    for (i, c) in RINGS.iter().enumerate() {
        px(ui, r.shrink(i as f32), *c);
    }
    px(ui, r.shrink(RINGS.len() as f32), PANEL);
}

pub fn sysinfo(ui: &mut Ui, r: Rect, page: usize, st: &mut PageState) -> Option<usize> {
    px(ui, r, BG);
    let o = r.min;
    // Parts list: the reference's panel spans (7,7)-(170,317) of its window.
    let nav = Rect::from_min_max(o + vec2(7.0, 7.0), o + vec2(171.0, 318.0));
    panel(ui, nav);
    let mut picked = None;
    for (i, pg) in SYSINFO.iter().enumerate() {
        let top = o.y + 23.0 + 25.0 * i as f32;
        let row = Rect::from_min_max(
            pos2(nav.min.x + 5.0, top - 4.0),
            pos2(nav.max.x - 5.0, top + 17.0),
        );
        let resp = ui.interact(row, ui.scope_id().with(("si", pg.id)), Sense::click());
        if resp.clicked() {
            picked = Some(i);
        }
        let sel = picked.unwrap_or(page) == i;
        let bg = if sel || resp.hovered() { HOVER } else { PANEL };
        if bg != PANEL {
            px(ui, row, bg);
        }
        part_icon(ui, pos2(o.x + 25.0, top - 1.0), i, bg);
        text::draw(ui, pos2(o.x + 50.0, top), pg.label, VERDANA, HEADING, bg);
    }
    // Details: the reference's panel starts at (183,7); here it runs to the content's edges.
    let details = Rect::from_min_max(o + vec2(183.0, 7.0), r.max - vec2(7.0, 7.0));
    panel(ui, details);
    let page = picked.unwrap_or(page);
    let facts = st.facts();
    let parts: Vec<usize> = if page == 0 {
        (1..SYSINFO.len()).collect()
    } else {
        vec![page]
    };
    let mut y = o.y + 23.0;
    let clip = ui.clip_rect();
    ui.set_clip_rect(details.shrink(5.0).intersect(clip));
    for i in parts {
        let pg: Page = SYSINFO[i];
        part_icon(ui, pos2(o.x + 199.0, y - 1.0), i, PANEL);
        text::draw(ui, pos2(o.x + 225.0, y), pg.label, VERDANA, HEADING, PANEL);
        let lines = values(facts, pg.id);
        let mut vy = y + 16.0;
        for (line, known) in &lines {
            text::draw(
                ui,
                pos2(o.x + 245.0, vy),
                line,
                VERDANA,
                if *known { VALUE } else { DIM },
                PANEL,
            );
            vy += 13.0;
        }
        y = vy + 11.0;
    }
    ui.set_clip_rect(clip);
    picked
}

/// The lines under a part's heading; `false` marks a placeholder.
fn values(f: &Facts, id: &str) -> Vec<(String, bool)> {
    let some = |s: &str| {
        if s.is_empty() {
            vec![("Not read yet".to_string(), false)]
        } else {
            vec![(s.to_string(), true)]
        }
    };
    match id {
        "os" => some(&f.os),
        "cpu" => some(&f.cpu),
        "ram" => some(&f.ram),
        "motherboard" => some(&f.board),
        "graphics" => some(&f.gpu),
        "storage" if !f.disks.is_empty() => f.disks.iter().map(|d| (d.clone(), true)).collect(),
        "optical" if f.optical.is_empty() => vec![("No optical disk drives detected".into(), true)],
        "optical" => f.optical.iter().map(|d| (d.clone(), true)).collect(),
        _ => vec![("Placeholder: details come with System Info.".into(), false)],
    }
}

/// Our own 16 px icons for the parts (simple shapes in the panel's palette).
fn part_icon(ui: &Ui, at: Pos2, i: usize, bg: Color32) {
    let p = ui.painter();
    let r = Rect::from_min_size(at, vec2(16.0, 16.0));
    let c = r.center();
    let light = Color32::from_rgb(0xD8, 0xD8, 0xD8);
    let green = Color32::from_rgb(0x6C, 0xC0, 0x4A);
    match SYSINFO[i].id {
        "summary" => {
            px(
                ui,
                Rect::from_min_size(at + vec2(3.0, 1.0), vec2(10.0, 14.0)),
                light,
            );
            for k in 0..4 {
                px(
                    ui,
                    Rect::from_min_size(at + vec2(5.0, 4.0 + 3.0 * k as f32), vec2(6.0, 1.0)),
                    bg,
                );
            }
        }
        "os" => {
            for (k, col) in [
                (0, Color32::from_rgb(0xF2, 0x50, 0x22)),
                (1, Color32::from_rgb(0x7F, 0xBA, 0x00)),
                (2, Color32::from_rgb(0x00, 0xA4, 0xEF)),
                (3, Color32::from_rgb(0xFF, 0xB9, 0x00)),
            ] {
                let (dx, dy) = ((k % 2) as f32 * 7.0, (k / 2) as f32 * 7.0);
                px(
                    ui,
                    Rect::from_min_size(at + vec2(1.0 + dx, 1.0 + dy), vec2(6.0, 6.0)),
                    col,
                );
            }
        }
        "cpu" => {
            px(ui, r.shrink(3.0), light);
            px(ui, r.shrink(5.0), bg);
        }
        "ram" => {
            px(
                ui,
                Rect::from_min_size(at + vec2(0.0, 5.0), vec2(16.0, 7.0)),
                green,
            );
            for k in 0..4 {
                px(
                    ui,
                    Rect::from_min_size(at + vec2(2.0 + 4.0 * k as f32, 6.0), vec2(2.0, 4.0)),
                    Color32::from_rgb(0x20, 0x20, 0x20),
                );
            }
        }
        "motherboard" => {
            px(ui, r.shrink(1.0), green);
            px(
                ui,
                Rect::from_min_size(at + vec2(4.0, 4.0), vec2(5.0, 5.0)),
                Color32::from_rgb(0x30, 0x30, 0x30),
            );
        }
        "graphics" => {
            px(
                ui,
                Rect::from_min_size(at + vec2(1.0, 2.0), vec2(14.0, 9.0)),
                light,
            );
            px(
                ui,
                Rect::from_min_size(at + vec2(2.0, 3.0), vec2(12.0, 7.0)),
                Color32::from_rgb(0x2E, 0x7D, 0xC8),
            );
            px(
                ui,
                Rect::from_min_size(at + vec2(5.0, 12.0), vec2(6.0, 2.0)),
                light,
            );
        }
        "storage" => {
            px(
                ui,
                Rect::from_min_size(at + vec2(1.0, 3.0), vec2(14.0, 10.0)),
                light,
            );
            p.circle_filled(c, 3.0, Color32::from_rgb(0x90, 0x90, 0x90));
        }
        "optical" | "audio" => {
            p.circle_filled(
                c,
                7.0,
                if SYSINFO[i].id == "audio" {
                    Color32::from_rgb(0xD8, 0xB0, 0x30)
                } else {
                    light
                },
            );
            p.circle_filled(c, 2.0, bg);
        }
        "peripherals" => {
            p.circle_filled(c + vec2(0.0, 1.0), 5.5, light);
            px(
                ui,
                Rect::from_min_size(at + vec2(7.0, 1.0), vec2(2.0, 6.0)),
                bg,
            );
        }
        _ => {
            px(
                ui,
                Rect::from_min_size(at + vec2(1.0, 4.0), vec2(14.0, 8.0)),
                green,
            );
            for k in 0..3 {
                px(
                    ui,
                    Rect::from_min_size(at + vec2(3.0 + 4.0 * k as f32, 6.0), vec2(2.0, 4.0)),
                    Color32::from_rgb(0x20, 0x40, 0x20),
                );
            }
        }
    }
}
