//! Each section's content, with placeholder data until its feature lands. Positions are pixels
//! from the content area's top-left.

use egui::{Rect, Ui, pos2, vec2};

use crate::list::ListState;
use crate::metrics as m;
use crate::nav::{Page, Section};
use crate::navlist::NavList;
use crate::theme;

mod custom;
mod debloat;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Startup's switch (#22) and Run Cleaner (#19) ask with it"
    )
)]
pub mod dialog;
mod health;
pub(crate) mod options;
mod registry;
#[cfg(any(test, debug_assertions, feature = "dev"))]
pub(crate) mod storage_demo;
pub(crate) mod sysinfo;
mod table;
mod tools;
use crate::widgets::{self as w, bold, font};

/// A list item's icon, square, at 100 % (scaled with the window at higher display scales).
pub(super) const LIST_ICON: f32 = 16.0;

/// The space between a list item's icon and its label, in every list that has both: the
/// sub-page lists of Tools, System Info and Options, and Custom Clean's rows with an icon of
/// their own. Measured on the sub-page lists: 8 px from the icon's right edge to the label's
/// first ink at 100 %.
pub(super) const ICON_TEXT_GAP: f32 = 8.0;

/// A sub-page's icon, from its button's left edge.
const SUBNAV_ICON_X: f32 = 12.0;

/// A sub-page's label, from its button's left edge: after its icon and the gap (36 px).
const SUBNAV_TEXT_X: f32 = SUBNAV_ICON_X + LIST_ICON + ICON_TEXT_GAP;

/// Check box states, tabs, scroll positions and selections that live across frames.
pub struct PageState {
    pub custom_tab: usize,
    /// Custom Clean's lists, ticks, the applications found and Analyze.
    pub custom: crate::cleaning::Custom,
    /// Custom Clean's results table: its scroll and selection.
    pub custom_results: ListState,
    /// Whether Custom Clean's development switches were read (its first frame).
    pub custom_started: bool,
    /// The rows a development switch ticks, once the list has them.
    pub custom_tick: Vec<usize>,
    /// The Windows and Applications tabs' lists: scroll and selection (the first row selected
    /// when the page opens, as the reference).
    pub custom_lists: [ListState; 2],
    pub registry: Vec<bool>,
    /// Registry's checks: the group heading (row 0, selected when the page opens), then a row
    /// per check.
    pub registry_list: ListState,
    /// Registry's issues list.
    pub registry_issues: ListState,
    /// Each Tools page's list, by the page's id.
    pub tools_lists: std::collections::HashMap<&'static str, ListState>,
    /// Tools > Startup: its list and how its reading stands.
    pub startup: tools::startup::State,
    /// The issues list's select-all box.
    pub registry_all: bool,
    /// The theme in use; the one just picked in Options > Settings, for prefs.rs to keep (the one
    /// in use too: a run's own theme, picked, becomes the person's); and whether picks are kept.
    pub theme: theme::Choice,
    pub picked: Option<theme::Choice>,
    pub kept: crate::prefs::Kept,
    /// The language chosen in Options > Settings, and the one just picked there.
    pub language: crate::languages::State,
    /// System Info's facts, read when first needed, and its view's state.
    pub sysinfo: sysinfo::State,
    /// Debloat's facts, read when its page is first shown.
    pub debloat: debloat::State,
}

impl Default for PageState {
    fn default() -> Self {
        PageState {
            custom_tab: 0,
            custom: crate::cleaning::Custom::default(),
            custom_results: ListState::default(),
            custom_started: false,
            custom_tick: Vec::new(),
            custom_lists: std::array::from_fn(|_| ListState::first_selected()),
            registry: registry::REGISTRY.iter().map(|_| true).collect(),
            registry_list: ListState::first_selected(),
            registry_issues: ListState::default(),
            tools_lists: std::collections::HashMap::new(),
            startup: tools::startup::State::default(),
            registry_all: true,
            theme: theme::Choice::default(),
            picked: None,
            kept: crate::prefs::Kept::Yes,
            language: crate::languages::State::default(),
            sysinfo: sysinfo::State::default(),
            debloat: debloat::State::default(),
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
        Section::Debloat => return debloat::debloat(ui, r, page, &mut st.debloat),
        Section::Tools | Section::Options => {
            let pages = s.pages();
            let (picked, body) = subnav(ui, r, s, page);
            let pg = pages[picked.unwrap_or(page)];
            if s == Section::Tools && pg.id == "startup" {
                tools::startup::startup(ui, r, &mut st.startup);
            } else if s == Section::Tools {
                let list = st.tools_lists.entry(pg.id).or_default();
                tools::tools_page(ui, body, pg, list);
            } else if let Some(c) =
                options::options_page(ui, body, pg, st.theme, st.kept, &mut st.language)
            {
                st.theme = c;
                st.picked = Some(c);
            }
            return picked;
        }
    }
    None
}

/// The second-level list of Tools, Debloat, System Info and Options: buttons 150 x 34 px, every 35 px from the content
/// area's top (measured). Their colours and insides weren't captured yet: these follow Custom
/// Clean's column, with each page's 16 px icon (icons.rs) before its label. What the keys and a
/// screen reader have of it is navlist.rs.
pub(crate) fn subnav(ui: &mut Ui, r: Rect, s: Section, sel: usize) -> (Option<usize>, Rect) {
    let t = theme::get();
    let pages: &[Page] = s.pages();
    let list = Rect::from_min_size(r.min, vec2(150.0, r.height()));
    crate::widgets::fill_px(ui, list, t.left_bg);
    let mut picked = None;
    let nav = NavList::new(ui, s.label(), pages.len(), list);
    for (i, pg) in pages.iter().enumerate() {
        let item = Rect::from_min_size(r.min + vec2(0.0, 35.0 * i as f32), vec2(150.0, 34.0));
        let resp = nav.place(ui.scope_id().with(("sub", pg.id)), item);
        if resp.clicked() {
            picked = Some(i);
        }
        let on = picked.unwrap_or(sel) == i;
        // The other sections' names are translated once they are marked in nav.rs.
        let name = match s {
            Section::Options => mcl_language::tc(s.id(), pg.label),
            _ => pg.label,
        };
        nav.tell(&resp, i, name, on);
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
            let at = Rect::from_min_size(
                item.min + vec2(SUBNAV_ICON_X, 9.0),
                vec2(LIST_ICON, LIST_ICON),
            );
            crate::icons::draw(ui, icon, at, egui::Color32::WHITE);
        }
        let at = pos2(item.min.x + SUBNAV_TEXT_X, item.min.y + 10.0);
        let style = if on {
            crate::text::UI_BOLD
        } else {
            crate::text::UI
        };
        // The English names were chosen to fit; a longer translation is cut, and shown whole under
        // the pointer.
        let shown = match name == pg.label {
            true => name.to_owned(),
            false => dialog::cut(ui, name, style, item.max.x - 4.0 - at.x),
        };
        crate::text::draw(ui, at, &shown, style, t.subnav_text, bg);
        if shown != name && resp.hovered() {
            crate::list::tip(ui, at, name, style);
        }
        // Clear of the open page's bar at the left.
        nav.mark(&resp, item.shrink2(vec2(5.0, 3.0)), t.subnav_text);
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
