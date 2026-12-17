//! System Info (Speccy's jobs) in Speccy's look: inset panels, Verdana 11 px, blue headings;
//! dark panels in the dark theme, our own light ones in the light theme (theme.rs). A list of parts on the left, the selected part's details on the right (Summary
//! shows every part). Positions are measured on the reference's own window and placed at the
//! same offsets inside the content area; the details panel takes the extra room.

use egui::{Color32, Pos2, Rect, Sense, Ui, pos2, vec2};

use super::{Facts, PageState};
use crate::nav::{Page, SYSINFO, Section};
use crate::text::{self, Style};
use crate::theme;

const VERDANA: Style = Style {
    face: "Verdana",
    px: 11,
    bold: false,
    underline: false,
};
fn px(ui: &Ui, r: Rect, c: Color32) {
    crate::widgets::fill_px(ui, r, c);
}

/// An inset panel over `r` (outer edge included).
fn panel(ui: &Ui, r: Rect) {
    let s = &theme::get().sysinfo;
    for (i, c) in s.rings.iter().enumerate() {
        px(ui, r.shrink(i as f32), *c);
    }
    px(ui, r.shrink(s.rings.len() as f32), s.panel);
}

pub fn sysinfo(ui: &mut Ui, r: Rect, page: usize, st: &mut PageState) -> Option<usize> {
    let s = &theme::get().sysinfo;
    px(ui, r, s.bg);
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
        let bg = if sel || resp.hovered() {
            s.hover
        } else {
            s.panel
        };
        if bg != s.panel {
            px(ui, row, bg);
        }
        part_icon(ui, pos2(o.x + 25.0, top - 1.0), pg.id);
        text::draw(ui, pos2(o.x + 50.0, top), pg.label, VERDANA, s.heading, bg);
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
        part_icon(ui, pos2(o.x + 199.0, y - 1.0), pg.id);
        text::draw(
            ui,
            pos2(o.x + 225.0, y),
            pg.label,
            VERDANA,
            s.heading,
            s.panel,
        );
        let lines = values(facts, pg.id);
        let mut vy = y + 16.0;
        for (line, known) in &lines {
            text::draw(
                ui,
                pos2(o.x + 245.0, vy),
                line,
                VERDANA,
                if *known { s.value } else { s.dim },
                s.panel,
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

/// A part's 16 px icon (icons.rs).
fn part_icon(ui: &Ui, at: Pos2, id: &str) {
    if let Some(icon) = crate::icons::page(Section::SysInfo, id) {
        let r = Rect::from_min_size(at, vec2(16.0, 16.0));
        crate::icons::draw(ui, icon, r, Color32::WHITE);
    }
}
