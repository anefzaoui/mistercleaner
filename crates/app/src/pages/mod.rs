//! Each section's content, with placeholder data until its feature lands. Positions are pixels
//! from the content area's top-left.

use egui::{Rect, Sense, Ui, pos2, vec2};

use crate::metrics as m;
use crate::nav::{Page, Section};
use crate::theme;

mod custom;
mod health;
mod options;
mod registry;
mod sysinfo;
mod tools;
use crate::widgets::{self as w, bold, font};

/// Check box states, tabs, scroll positions and selections that live across frames.
pub struct PageState {
    pub custom_tab: usize,
    /// Custom Clean's lists, ticks, the applications found and Analyze.
    pub custom: crate::cleaning::Custom,
    /// The first row shown in Custom Clean's results.
    pub custom_results_scroll: usize,
    /// Whether Custom Clean's development switches were read (its first frame).
    pub custom_started: bool,
    /// The first row shown in Custom Clean's list.
    pub custom_scroll: usize,
    /// The list's selected row (the first one when the page opens, as the reference).
    pub custom_sel: Option<usize>,
    pub registry: Vec<bool>,
    /// Registry's selected row: None is the group header (selected when the page opens).
    pub registry_sel: Option<usize>,
    /// The issues list's select-all box.
    pub registry_all: bool,
    /// The theme the user picked (Options > Settings), until the settings store keeps it.
    pub theme: theme::Choice,
    /// What System Info shows about this PC, read once when first needed.
    facts: Option<Facts>,
}

/// Read-only facts about this PC (processor, memory, disks...), for System Info.
#[derive(Default)]
pub struct Facts {
    pub os: String,
    pub cpu: String,
    pub ram: String,
    pub board: String,
    pub gpu: String,
    pub disks: Vec<String>,
    pub optical: Vec<String>,
}

impl PageState {
    pub fn facts(&mut self) -> &Facts {
        self.facts.get_or_insert_with(read_facts)
    }
}

#[cfg(windows)]
fn read_facts() -> Facts {
    let m = crate::win32::machine();
    Facts {
        os: m.os,
        cpu: m.cpu,
        ram: m.ram,
        board: m.board,
        gpu: m.gpu,
        disks: m.disks,
        optical: m.optical,
    }
}

#[cfg(not(windows))]
fn read_facts() -> Facts {
    // Not built for other systems yet: Mister Cleaner is Windows-only for now.
    Facts::default()
}

impl Default for PageState {
    fn default() -> Self {
        PageState {
            custom_tab: 0,
            custom: crate::cleaning::Custom::default(),
            custom_results_scroll: 0,
            custom_started: false,
            custom_scroll: 0,
            custom_sel: Some(0),
            registry: registry::REGISTRY.iter().map(|_| true).collect(),
            registry_sel: None,
            registry_all: true,
            theme: theme::Choice::default(),
            facts: None,
        }
    }
}

/// Draws the section; returns a newly picked sub-page index.
pub fn show(ui: &mut Ui, r: Rect, s: Section, page: usize, st: &mut PageState) -> Option<usize> {
    match s {
        Section::Health => health::health(ui, r),
        Section::Custom => custom::custom(ui, r, st),
        Section::Registry => registry::registry(ui, r, st),
        Section::SysInfo => return sysinfo::sysinfo(ui, r, page, st),
        Section::Tools | Section::Options => {
            let pages = s.pages();
            let (picked, body) = subnav(ui, r, s, page);
            let pg = pages[picked.unwrap_or(page)];
            if s == Section::Tools {
                tools::tools_page(ui, body, pg);
            } else {
                options::options_page(ui, body, pg, &mut st.theme);
            }
            return picked;
        }
    }
    None
}

/// The second-level list of Tools and Options: buttons 150 x 34 px, every 35 px from the content
/// area's top (measured). Their colours and insides weren't captured yet: these follow Custom
/// Clean's column, with each page's 16 px icon (icons.rs) before its label.
fn subnav(ui: &mut Ui, r: Rect, s: Section, sel: usize) -> (Option<usize>, Rect) {
    let t = theme::get();
    let pages: &[Page] = s.pages();
    let list = Rect::from_min_size(r.min, vec2(150.0, r.height()));
    crate::widgets::fill_px(ui, list, t.left_bg);
    let mut picked = None;
    for (i, pg) in pages.iter().enumerate() {
        let item = Rect::from_min_size(r.min + vec2(0.0, 35.0 * i as f32), vec2(150.0, 34.0));
        let resp = ui.interact(item, ui.scope_id().with(("sub", pg.id)), Sense::click());
        if resp.clicked() {
            picked = Some(i);
        }
        let on = picked.unwrap_or(sel) == i;
        let bg = if on {
            t.subnav_sel
        } else if resp.hovered() {
            t.subnav_hover
        } else {
            t.left_bg
        };
        crate::widgets::fill_px(ui, item, bg);
        if on {
            crate::widgets::fill_px(ui, Rect::from_min_size(item.min, vec2(3.0, 34.0)), t.accent);
        }
        if let Some(icon) = crate::icons::page(s, pg.id) {
            let at = Rect::from_min_size(item.min + vec2(12.0, 9.0), vec2(16.0, 16.0));
            crate::icons::draw(ui, icon, at, egui::Color32::WHITE);
        }
        crate::text::draw(
            ui,
            pos2(item.min.x + 36.0, item.min.y + 10.0),
            pg.label,
            if on {
                crate::text::UI_BOLD
            } else {
                crate::text::UI
            },
            t.subnav_text,
            bg,
        );
    }
    (picked, Rect::from_min_max(pos2(list.max.x, r.min.y), r.max))
}

pub(super) fn bottom_bar(_ui: &Ui, r: Rect) -> Rect {
    Rect::from_min_max(pos2(r.min.x, r.max.y - 44.0), r.max)
}

pub(super) fn heading(ui: &Ui, r: Rect, title: &str, sub: &str) {
    let t = theme::get();
    w::text(
        ui,
        r.min + vec2(16.0, 14.0),
        title,
        bold(m::FONT_HEADING),
        t.text,
    );
    if !sub.is_empty() {
        w::text(
            ui,
            r.min + vec2(16.0, 38.0),
            sub,
            font(m::FONT_UI),
            t.text_dim,
        );
    }
}
