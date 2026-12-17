//! Each section's content, with placeholder data until its feature lands. Positions are pixels
//! from the content area's top-left.

use egui::{Align2, Color32, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::metrics as m;
use crate::nav::{Page, Section};

mod custom;
mod defrag;
mod health;
mod options;
mod recover;
mod registry;
mod sysinfo;
mod tools;
use crate::widgets::{self as w, at, bold, font};

/// Check box states, tabs, scroll positions and selections that live across frames.
pub struct PageState {
    pub custom_tab: usize,
    pub custom_win: Vec<bool>,
    pub custom_app: Vec<bool>,
    /// The first row shown in Custom Clean's list.
    pub custom_scroll: usize,
    /// The list's selected row (the first one when the page opens, as the reference).
    pub custom_sel: Option<usize>,
    pub registry: Vec<bool>,
    /// Registry's selected row: None is the group header (selected when the page opens).
    pub registry_sel: Option<usize>,
    /// The issues list's select-all box.
    pub registry_all: bool,
}

impl Default for PageState {
    fn default() -> Self {
        PageState {
            custom_tab: 0,
            custom_win: custom::defaults(custom::CUSTOM_WINDOWS),
            custom_app: custom::defaults(custom::CUSTOM_APPS),
            custom_scroll: 0,
            custom_sel: Some(0),
            registry: registry::REGISTRY.iter().map(|_| true).collect(),
            registry_sel: None,
            registry_all: true,
        }
    }
}

/// Draws the section; returns a newly picked sub-page index.
pub fn show(ui: &mut Ui, r: Rect, s: Section, page: usize, st: &mut PageState) -> Option<usize> {
    match s {
        Section::Health => health::health(ui, r),
        Section::Custom => custom::custom(ui, r, st),
        Section::Registry => registry::registry(ui, r, st),
        Section::Recover => recover::recover(ui, r),
        Section::Defrag => defrag::defrag(ui, r),
        _ => {}
    }
    let pages = s.pages();
    if pages.is_empty() {
        return None;
    }
    let (picked, body) = subnav(ui, r, pages, page);
    let pg = pages[picked.unwrap_or(page)];
    match s {
        Section::Tools => tools::tools_page(ui, body, pg),
        Section::Options => options::options_page(ui, body, pg),
        Section::SysInfo => sysinfo::sysinfo_page(ui, body, pg),
        _ => {}
    }
    picked
}

/// The second-level list on the left of a section, and the area right of it.
fn subnav(ui: &mut Ui, r: Rect, pages: &[Page], sel: usize) -> (Option<usize>, Rect) {
    let list = Rect::from_min_size(r.min, vec2(150.0, r.height()));
    ui.painter().rect_filled(list, 0.0, m::SUBNAV_BG);
    ui.painter().line_segment(
        [
            list.right_top() - vec2(0.5, 0.0),
            list.right_bottom() - vec2(0.5, 0.0),
        ],
        Stroke::new(1.0, m::BORDER),
    );
    let mut picked = None;
    for (i, pg) in pages.iter().enumerate() {
        let item = at(list.min, 0.0, 8.0 + i as f32 * 28.0, 149.0, 28.0);
        let resp = ui.interact(item, ui.scope_id().with(("sub", pg.id)), Sense::click());
        if resp.clicked() {
            picked = Some(i);
        }
        let on = picked.unwrap_or(sel) == i;
        if on {
            ui.painter().rect_filled(item, 0.0, m::SUBNAV_SEL);
            ui.painter().rect_filled(
                Rect::from_min_size(item.min, vec2(3.0, 28.0)),
                0.0,
                m::ACCENT,
            );
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(item, 0.0, Color32::from_rgb(0xE8, 0xE8, 0xE8));
        }
        ui.painter().text(
            pos2(item.min.x + 14.0, item.center().y),
            Align2::LEFT_CENTER,
            pg.label,
            if on {
                bold(m::FONT_UI)
            } else {
                font(m::FONT_UI)
            },
            m::TEXT,
        );
    }
    (picked, Rect::from_min_max(pos2(list.max.x, r.min.y), r.max))
}

pub(super) fn bottom_bar(_ui: &Ui, r: Rect) -> Rect {
    Rect::from_min_max(pos2(r.min.x, r.max.y - 44.0), r.max)
}

pub(super) fn heading(ui: &Ui, r: Rect, title: &str, sub: &str) {
    w::text(
        ui,
        r.min + vec2(16.0, 14.0),
        title,
        bold(m::FONT_HEADING),
        m::TEXT,
    );
    if !sub.is_empty() {
        w::text(
            ui,
            r.min + vec2(16.0, 38.0),
            sub,
            font(m::FONT_UI),
            m::TEXT_DIM,
        );
    }
}
