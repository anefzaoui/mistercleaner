//! The one list behaviour every list, tree and table of the window shares (#112), adapted from
//! Mister Download Manager's list (`crates/app/src/list.rs`, same owner, GPL-3.0) and painted in
//! Mister Cleaner's own look by each page:
//!
//! - **Selection, separate from ticking.** A click selects a row; Ctrl adds or takes one out,
//!   Shift selects from the anchor, Ctrl+Shift adds that range; a click on blank space clears.
//!   Only a row's check box (a click on it) or Space ticks.
//! - **Keys**, while the list has them (a click in it, Tab, or the page opening on it): Up and
//!   Down move the selection, with Shift they extend it, with Ctrl only the focus moves; Home,
//!   End, Page Up and Page Down move further; Ctrl+A selects all; Space ticks the selected rows
//!   (all on if any is off); Ctrl+Space puts the focused row in or out of the selection; in a
//!   tree, Left goes to a row's group heading and Right to a heading's first row (the groups
//!   don't fold); letters typed select the next row whose name starts with them; Ctrl+C copies
//!   where the list copies; Shift+F10 or the Menu key opens the context menu.
//! - **Scrolling**, by whole rows: the wheel by the lines Windows is set to, the scroll bar
//!   ([`scrollbar`]), and the keys keep the focused row in view.
//! - **Looks:** the selected rows in the selection colour while the list has the keys and in a
//!   quieter one when it hasn't, the row under the pointer, and a dotted focus mark on the
//!   focused row once the keyboard is in use.
//! - **A context menu** ([`Command`]) over the selection.
//! - **Sorting** (#111), where a list has column headers ([`header`]): a click on a title sorts
//!   by it, ascending, descending, then the list's own order; numbers by value, text as the
//!   user's language sorts it (case aside, numbers inside names by value), rows without a value
//!   last ([`sort`]); the focused row stays in view through a new sort.
//! - **A selection box** dragged from blank space selects the rows whose content it touches (Ctrl
//!   adds them), scrolling while it is dragged past the top or bottom.
//! - **A row's whole text**, when the page cut it short, in a tip over it once the pointer rests
//!   there ([`tip`]).
//! - **Ctrl+A** on the page selects all in its main list, even before the list was clicked,
//!   unless a text field or another list has the keys.
//! - **Screen readers** ([`access`]): the list and its rows, their names, selection, check boxes
//!   and places, and the focused row.

pub mod access;
mod dev;
mod header;
mod menu;
mod scrollbar;
mod selection;
mod sort;

pub use access::describe;
pub use dev::dev;
pub use header::{
    CHEVRON_ROOM, Cell, Column, Look, bounds, header, header_cells, header_id, paint_header,
};
pub use menu::Command;
pub use scrollbar::{across, bar};
pub use selection::{Pick, Selection};
#[cfg(test)]
pub use sort::text_keys;
pub use sort::{Key as SortKey, cycle};

use std::collections::HashMap;

use egui::{
    Color32, Event, EventFilter, Id, Key, Modifiers, Order, Pos2, Rect, Sense, Ui, pos2, vec2,
};

use crate::theme;

/// A scroll bar's width.
pub const BAR_W: f32 = scrollbar::THICK;

/// When a list's scroll bar shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarShow {
    /// Always, its thumb filling the band when every row fits (Custom Clean's tree, as measured).
    Always,
    /// Only while the rows don't fit; the rows then end at its left edge.
    WhenNeeded,
}

/// Where a list lies, in window points.
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    /// The list's inside: the pointer picks rows here (a click on its blank space clears the
    /// selection) and the wheel scrolls it.
    pub area: Rect,
    /// The rows: their left and right edges, the first row's top, and where they are cut off.
    pub rows: Rect,
    pub row_h: f32,
    /// The scroll bar's band, arrows included, and when it shows.
    pub bar: Option<(Rect, BarShow)>,
}

impl Geometry {
    /// How many whole rows fit.
    pub fn page(&self) -> usize {
        ((self.rows.height() / self.row_h).floor() as usize).max(1)
    }

    /// Whether the scroll bar shows for `n` rows.
    pub fn bar_shown(&self, n: usize) -> bool {
        match self.bar {
            Some((_, BarShow::Always)) => true,
            Some((_, BarShow::WhenNeeded)) => n > self.page(),
            None => false,
        }
    }

    /// The rows' right edge for `n` rows: the bar's left edge while it shows beside them.
    pub fn right(&self, n: usize) -> f32 {
        match self.bar {
            Some((bar, BarShow::WhenNeeded)) if self.bar_shown(n) => bar.left(),
            _ => self.rows.right(),
        }
    }
}

/// A list's state across frames.
#[derive(Clone, Debug)]
pub struct ListState {
    /// The first row shown (lists scroll by whole rows, as Windows' do).
    pub scroll: usize,
    pub sel: Selection,
    /// Bring this row (as shown) into view on the next frame.
    scroll_to: Option<usize>,
    /// Wheel movement short of a whole row (a touchpad's), kept for the next.
    wheel_rest: f32,
    /// The context menu, while it is open.
    menu: Option<menu::Open>,
    /// The frame this list was last drawn in: shown again after a gap, a page's main list
    /// takes the keys.
    drawn: Option<u64>,
    /// The press that closed the menu: its click does nothing more.
    swallow: bool,
    /// Type-ahead: the letters typed so far, and when the last one came (seconds).
    typed: String,
    typed_at: f64,
    /// Development switches (debug builds and the `dev` feature): this row (as shown) is drawn
    /// as under the pointer, for a screenshot of that state without a mouse.
    pub dev_hover: Option<usize>,
    /// Development switches: open the context menu on the focused row, once, as the keys open it
    /// (its first item lit) or as a right-click does (none lit).
    dev_menu: Option<bool>,
    /// Development switches: applied (they set the selection once).
    dev_done: bool,
    /// Select the first row once there is one (a page's list that opens on its first row).
    select_first: bool,
    /// The rows (ids) in the order shown at the last frame, for what reads rows by their place
    /// (the development switches).
    shown: Vec<usize>,
    /// A selection box being dragged.
    marquee: Option<Marquee>,
    /// The scroll short of a whole row while the box is dragged past an edge.
    marquee_rest: f32,
    /// The row under the pointer, and since when (seconds): its tip shows after a rest.
    tip: Option<(usize, f64)>,
    /// The keys were used after the pointer last moved: the tip is the focused row's.
    tip_by_keys: bool,
    /// Development switches: the tip of the row drawn as under the pointer shows.
    dev_tip: bool,
    /// Development switches: a selection box held with the pointer here (window points).
    dev_box: Option<Pos2>,
    /// The first row's top and the rows' height at the last frame, for the development switches.
    dev_rows: (f32, f32),
    /// The sorted column and whether ascending (`None`: the list's own order).
    pub sort: Option<(usize, bool)>,
    /// The last sort worked out: for which sort, of which rows, and their order.
    sorted: Option<SortedRows>,
    /// Development switches: this header cell drawn as lit or held, for a screenshot.
    pub dev_header: Option<(usize, Look)>,
    /// Where the list's column headers were drawn this frame (their cells together).
    header_rect: Option<Rect>,
    /// The sort changed: the focused row is brought into view where the sort put it.
    reveal: bool,
}

/// A sort worked out: kept until the sort or the rows change.
#[derive(Clone, Debug)]
struct SortedRows {
    sort: Option<(usize, bool)>,
    ids: Vec<usize>,
    order: Vec<usize>,
}

/// A selection box: where it started (x in points, y in rows from the first row, fractional),
/// the rows that stay selected under it (with Ctrl, those selected before), and where the rows'
/// own content ends, for each row seen while it is dragged.
#[derive(Clone, Debug)]
struct Marquee {
    x: f32,
    row: f32,
    base: Vec<usize>,
    ends: HashMap<usize, f32>,
}

/// How long the pointer rests on a row before its whole text shows (Windows' hover time).
pub const TIP_DELAY: f64 = 0.5;

impl Default for ListState {
    fn default() -> Self {
        ListState::with(Selection::default())
    }
}

impl ListState {
    /// A list that opens with `sel` selected.
    pub fn with(sel: Selection) -> ListState {
        ListState {
            scroll: 0,
            sel,
            scroll_to: None,
            wheel_rest: 0.0,
            menu: None,
            drawn: None,
            swallow: false,
            typed: String::new(),
            typed_at: 0.0,
            dev_hover: None,
            dev_menu: None,
            dev_done: false,
            select_first: false,
            shown: Vec::new(),
            marquee: None,
            marquee_rest: 0.0,
            tip: None,
            tip_by_keys: false,
            dev_tip: false,
            dev_box: None,
            dev_rows: (0.0, 1.0),
            sort: None,
            sorted: None,
            dev_header: None,
            header_rect: None,
            reveal: false,
        }
    }

    /// `ids` (the list's own order) in the list's sort. Each row's key, `key(id, column)`, is
    /// worked out once per sort: again only when the sort or the rows change (a page whose
    /// rows' values change under the same ids shows them in a [`ListState::renewed`] state).
    pub fn sorted(&mut self, ids: &[usize], key: impl Fn(usize, usize) -> SortKey) -> Vec<usize> {
        if let Some(s) = &self.sorted
            && s.sort == self.sort
            && s.ids == ids
        {
            return s.order.clone();
        }
        // A new sort of the same list (not new rows): the focused row may have moved out of view.
        if self.sorted.as_ref().is_some_and(|s| s.sort != self.sort) {
            self.reveal = true;
        }
        let order = sort::order(ids, self.sort, key);
        self.sorted = Some(SortedRows {
            sort: self.sort,
            ids: ids.to_vec(),
            order: order.clone(),
        });
        order
    }

    /// The rows' values changed under the same ids (a live refresh): the sort, kept, is worked
    /// out again from the new ones.
    pub fn values_changed(&mut self) {
        self.sorted = None;
    }

    /// A list state for the same list shown again with new rows: its sort kept, the rest new.
    pub fn renewed(&self) -> ListState {
        ListState {
            sort: self.sort,
            ..ListState::default()
        }
    }

    /// A list that opens with its first row selected and focused, whatever its id, as the
    /// reference's lists open.
    pub fn first_selected() -> ListState {
        ListState {
            select_first: true,
            ..ListState::default()
        }
    }

    /// Whether the context menu is open.
    #[cfg(test)]
    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    /// Where the open menu was drawn, for tests that click its items.
    #[cfg(test)]
    pub fn menu_rect(&self) -> Option<Rect> {
        self.menu.as_ref().and_then(|m| m.rect)
    }
}

/// One list, as a page describes it for a frame.
pub struct List<'a> {
    /// The list's own id (its keyboard focus is kept by it).
    pub id: Id,
    /// Its name, for screen readers.
    pub label: &'a str,
    pub geo: Geometry,
    /// The rows' ids, as shown (each row's place in the list's own order).
    pub rows: &'a [usize],
    /// A tree's rows' levels, as shown: 0 for a group heading, 1 for its rows. Empty: a flat list.
    pub levels: &'a [u8],
    /// The check box that ticks row `id` drawn at `rect`, if it has one: a click on it ticks.
    pub check_box: &'a dyn Fn(usize, Rect) -> Option<Rect>,
    /// Row `id`'s check box ticked or not, for screen readers; none: it has no box.
    pub checked: &'a dyn Fn(usize) -> Option<bool>,
    /// Row `id`'s name, for type-ahead and screen readers.
    pub name: &'a dyn Fn(usize) -> String,
    /// The context menu's items; none: no menu.
    pub menu: &'a [Command],
    /// The page's main list: it takes the keys when the page is shown.
    pub take_keys: bool,
}

/// A row as the page paints it this frame.
#[derive(Clone, Copy, Debug)]
pub struct RowView {
    /// The list it is a row of.
    pub list: Id,
    pub id: usize,
    /// The row's rectangle (its right edge is the bar's left edge while the bar shows).
    pub rect: Rect,
    pub selected: bool,
    /// The list has the keys: its selected rows in the selection colour.
    pub active: bool,
    pub hovered: bool,
    /// Draw the focus mark around it (the focused row, the keyboard in use).
    pub caret: bool,
}

impl RowView {
    /// The text and background colours of a row whose own are `fg` on `bg`: the selection's, the
    /// quieter selection's, the pointer's, or its own.
    pub fn colors(&self, fg: Color32, bg: Color32) -> (Color32, Color32) {
        let t = theme::get();
        if self.selected && self.active {
            (t.select_text, t.select)
        } else if self.selected {
            (t.select_off_text, t.select_off)
        } else if self.hovered {
            (fg, t.row_hover)
        } else {
            (fg, bg)
        }
    }

    /// Whether the row has a background of its own (selected or under the pointer).
    pub fn lit(&self) -> bool {
        self.selected || self.hovered
    }

    /// Fills `r` (the row's lit part, from [`RowView::colors`]'s `bg`) when the row is lit; under
    /// the pointer (not selected, no focus mark), with an edge too, which tells it from both a
    /// grey and a white list.
    pub fn fill(&self, ui: &Ui, r: Rect, bg: Color32) {
        if !self.lit() {
            return;
        }
        crate::widgets::fill_px(ui, r, bg);
        if self.edged() {
            edge(ui, r, theme::get().row_hover_border);
        }
    }

    /// Whether [`RowView::fill`] draws the pointer's edge: hovered, neither selected (the
    /// selection's colour tells it) nor framed by the focus mark.
    pub fn edged(&self) -> bool {
        self.hovered && !self.selected && !self.caret
    }

    /// The row's own content (its box, icon and name) ends at `x`: right of it is blank space,
    /// where a drag starts a selection box (a click still selects the row), as in Explorer's
    /// details view. Without it, the whole row is the row's own.
    pub fn ends_at(&self, ui: &Ui, x: f32) {
        ui.ctx().data_mut(|d| {
            d.get_temp_mut_or_default::<Vec<(usize, f32)>>(ends_key(self.list))
                .push((self.id, x));
        });
    }
}

/// What happened to a list this frame, for its page to act on.
#[derive(Debug, Default, PartialEq)]
pub struct Output {
    /// A click on row `id`'s check box.
    pub box_clicked: Option<usize>,
    /// Space: tick or untick these rows (the selected ones, as shown).
    pub space: Option<Vec<usize>>,
    /// A context menu command, for these rows (the selection, as shown).
    pub command: Option<(Command, Vec<usize>)>,
    /// Ctrl+C: copy these rows (the selected ones, as shown).
    pub copy: Option<Vec<usize>>,
    /// The pointer has rested on row `id`: if the page cut its text short, it shows the whole
    /// text ([`tip`]).
    pub tip: Option<usize>,
}

/// Draws list `list` with `paint` for each row in view, and runs its pointer, wheel and keys.
pub fn show(
    ui: &mut Ui,
    st: &mut ListState,
    list: &List,
    mut paint: impl FnMut(&mut Ui, &RowView),
) -> Output {
    let mut out = Output::default();
    let g = list.geo;
    let n = list.rows.len();
    let page = g.page();
    let right = g.right(n);
    // Rows no longer shown leave the selection (a list still being filled keeps it).
    if n > 0 {
        if st.select_first {
            st.select_first = false;
            st.sel = Selection::one(list.rows[0]);
        }
        st.sel.retain(list.rows);
    }
    st.shown.clear();
    st.shown.extend_from_slice(list.rows);
    // Re-sorted: the focused row stays in view, as a Windows list keeps it.
    if std::mem::take(&mut st.reveal) {
        st.scroll_to = st.sel.focus_in(list.rows);
    }
    st.dev_rows = (g.rows.top(), g.row_h);

    let resp = ui.interact(g.area, list.id, Sense::click_and_drag());
    remember(ui.ctx(), list.id);
    // Where the rows' own content ended when they were last painted (`RowView::ends_at`).
    let ends: Vec<(usize, f32)> = ui
        .ctx()
        .data_mut(|d| d.remove_temp(ends_key(list.id)))
        .unwrap_or_default();
    let pass = ui.ctx().cumulative_frame_nr();
    // Shown again after a gap (the page was opened): the main list takes the keys, as a
    // dialog's first control does.
    if list.take_keys && st.drawn.is_none_or(|d| d + 1 < pass) {
        focus(ui, list.id);
    }
    st.drawn = Some(pass);

    // The menu first: a press outside it closes it and goes no further (its click neither).
    if let Some(open) = &st.menu
        && let Some(rect) = open.rect
        && ui.input(|i| i.pointer.any_pressed())
        && ui
            .input(|i| i.pointer.press_origin())
            .is_some_and(|p| !rect.contains(p))
    {
        st.menu = None;
        st.swallow = true;
    }
    let eaten = st.swallow;
    if st.swallow && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
        st.swallow = false;
    }

    // A press in the list or on its bar gives it the keys.
    let bar_rect = g.bar.map(|(b, _)| b).filter(|_| g.bar_shown(n));
    if !eaten
        && ui.input(|i| i.pointer.any_pressed())
        && ui.input(|i| i.pointer.press_origin()).is_some_and(|p| {
            on_top(ui, p) && (g.area.contains(p) || bar_rect.is_some_and(|b| b.contains(p)))
        })
    {
        focus(ui, list.id);
    }
    // A click on its column headers keeps the keys in the list, as a Windows list view's header
    // does: egui would give them up on the click, outside the list's own area.
    if let Some(head) = st.header_rect
        && ui.input(|i| i.pointer.any_pressed() || i.pointer.any_released())
        && ui
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|p| on_top(ui, p) && head.contains(p))
    {
        focus(ui, list.id);
    }

    // A screen reader moves the focus to the list or a row (the row is selected and the list
    // takes the keys), selects a row (its click) or asks for one to be scrolled into view.
    let a11y = access::on(ui, list.id);
    if a11y && n > 0 {
        use egui::accesskit::Action;
        let reach = access::reachable(n, st.scroll, page);
        let ask =
            |actions: &[Action]| access::asked(ui, list.id, list.rows, reach.clone(), actions);
        if let Some(i) = ask(&[Action::Focus]) {
            st.sel.apply(Pick::Only(i), list.rows);
            st.scroll_to = Some(i);
            focus(ui, list.id);
        } else if let Some(i) = ask(&[Action::Click]) {
            st.sel.apply(Pick::Only(i), list.rows);
            st.scroll_to = Some(i);
        } else if let Some(i) = ask(&[Action::ScrollIntoView]) {
            st.scroll_to = Some(i);
        }
    }
    if a11y && access::list_asked(ui, list.id) {
        focus(ui, list.id);
    }

    // Ctrl+A on the page selects all in its main list, even before the list was clicked (the
    // list then takes the keys), unless a text field or another list has them.
    if list.take_keys
        && n > 0
        && st.menu.is_none()
        && !ui.memory(|m| m.has_focus(list.id))
        && !ui.ctx().text_edit_focused()
        && !ui
            .memory(|m| m.focused())
            .is_some_and(|f| known(ui.ctx()).contains(&f))
        && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A))
    {
        st.sel.apply(Pick::All, list.rows);
        focus(ui, list.id);
    }
    let has_keys = ui.memory(|m| m.has_focus(list.id));
    let keys_used = keyboard_in_use(ui.ctx());
    if has_keys {
        // The arrows and Escape are the list's while it has the keys; Tab moves on.
        keep_keys(ui, list.id);
    }

    let row_at = |pos: Pos2, scroll: usize| -> Option<usize> {
        if !g.area.contains(pos)
            || pos.x >= right
            || pos.y < g.rows.top()
            || pos.y >= g.rows.bottom()
        {
            return None;
        }
        let idx = scroll + ((pos.y - g.rows.top()) / g.row_h).floor() as usize;
        (idx < n).then_some(idx)
    };
    let row_rect = |idx: usize, scroll: usize| {
        let top = g.rows.top() + (idx as f32 - scroll as f32) * g.row_h;
        Rect::from_min_max(pos2(g.rows.left(), top), pos2(right, top + g.row_h))
    };

    // ---- keys --------------------------------------------------------------------------------
    let mut menu_key = false;
    if has_keys && st.menu.is_none() && n > 0 {
        menu_key = keyboard(ui, st, list, page, &mut out);
    }

    // ---- pointer -----------------------------------------------------------------------------
    let mods = ui.input(|i| i.modifiers);
    let pointer_click = ui.input(|i| i.pointer.any_click());
    if !eaten
        && let Some(pos) = resp.interact_pointer_pos()
        && g.area.contains(pos)
    {
        if resp.clicked() && pointer_click {
            let row = row_at(pos, st.scroll);
            let on_box = row.is_some_and(|i| {
                (list.check_box)(list.rows[i], row_rect(i, st.scroll))
                    .is_some_and(|b| b.contains(pos))
            });
            if let (Some(i), true) = (row, on_box) {
                // The box ticks its row and leaves the selection as it is; the focus moves there.
                out.box_clicked = Some(list.rows[i]);
                st.sel.apply(Pick::Focus(i), list.rows);
            } else {
                // Windows: Ctrl+click puts a row in or out, Shift+click selects from the anchor,
                // Ctrl+Shift+click adds that range; a click on blank space clears (not with Ctrl).
                let pick = match (row, mods.command, mods.shift) {
                    (Some(i), false, false) => Some(Pick::Only(i)),
                    (Some(i), true, false) => Some(Pick::Toggle(i)),
                    (Some(to), ctrl, true) => Some(Pick::Range { to, add: ctrl }),
                    (None, false, _) => Some(Pick::Clear),
                    (None, true, _) => None,
                };
                if let Some(pick) = pick {
                    st.sel.apply(pick, list.rows);
                }
            }
        }
        if resp.secondary_clicked() {
            // A right-click inside the selection keeps it (the menu acts on all of it); outside,
            // the row alone is selected; on blank space the selection is cleared.
            let row = row_at(pos, st.scroll);
            let pick = match row {
                Some(i) if st.sel.contains(list.rows[i]) => Pick::Focus(i),
                Some(i) => Pick::Only(i),
                None => Pick::Clear,
            };
            st.sel.apply(pick, list.rows);
            if !list.menu.is_empty() && row.is_some() {
                st.menu = Some(menu::Open::new(pos, false));
            }
        }
    }
    // A selection box, dragged from blank space (below the rows, or right of a row's own
    // content), as in Explorer: the rows whose content it touches are selected, with Ctrl added
    // to those selected before; dragged past the top or bottom, the list scrolls (30 rows a
    // second).
    let blank = |o: Pos2| match row_at(o, st.scroll) {
        None => true,
        Some(i) => ends
            .iter()
            .rfind(|(id, _)| *id == list.rows[i])
            .is_some_and(|(_, end)| o.x > *end),
    };
    if !eaten
        // An empty list has nothing to select: no box shows on it.
        && n > 0
        && st.menu.is_none()
        && resp.drag_started()
        && let Some(o) = ui.input(|i| i.pointer.press_origin())
        && g.area.contains(o)
        && o.x < right
        && blank(o)
    {
        st.marquee = Some(Marquee {
            x: o.x,
            row: st.scroll as f32 + (o.y - g.rows.top()) / g.row_h,
            base: if mods.command {
                st.sel.ids_in(list.rows)
            } else {
                Vec::new()
            },
            ends: HashMap::new(),
        });
        st.marquee_rest = 0.0;
    }
    let mut marquee_rect = None;
    if let Some(m) = &mut st.marquee {
        m.ends.extend(ends.iter().copied());
        if let Some(p) = st.dev_box.or_else(|| ui.input(|i| i.pointer.latest_pos())) {
            // Let go: the box ends on the rows as last shown, without a scroll that would bring
            // in a row whose content isn't known yet.
            let let_go = st.dev_box.is_none() && !ui.input(|i| i.pointer.primary_down());
            let dt = ui.input(|i| i.stable_dt).min(0.1);
            let max_scroll = n.saturating_sub(page);
            if let_go {
                st.marquee_rest = 0.0;
            } else if p.y < g.rows.top() {
                st.marquee_rest -= 30.0 * dt;
            } else if p.y > g.rows.bottom() {
                st.marquee_rest += 30.0 * dt;
            }
            let whole = st.marquee_rest.trunc();
            if whole != 0.0 {
                st.marquee_rest -= whole;
                st.scroll = (st.scroll as f32 + whole).clamp(0.0, max_scroll as f32) as usize;
            }
            if p.y < g.rows.top() || p.y > g.rows.bottom() {
                ui.ctx().request_repaint();
            }
            let now = st.scroll as f32 + (p.y - g.rows.top()) / g.row_h;
            let (a, b) = (m.row.min(now), m.row.max(now));
            // Of the rows it spans, those whose own content it reaches from its left edge (as
            // in Explorer, a box beside the names selects none). A row never shown counts as
            // whole: one just scrolled in until the next frame knows, one jumped over for good.
            let left = m.x.min(p.x);
            // The rows can go while the box is dragged (a list filled anew): `n` again.
            let touched: Vec<usize> = if n == 0 || b < 0.0 || a >= n as f32 {
                Vec::new()
            } else {
                let (mut lo, mut hi) = (a.max(0.0) as usize, (b as usize).min(n - 1));
                // Let go past the view: the box ends at the last row in view on that side.
                if let_go && now < m.row {
                    lo = lo.max(st.scroll);
                } else if let_go {
                    let in_view = (g.rows.height() / g.row_h).ceil() as usize;
                    hi = hi.min((st.scroll + in_view).saturating_sub(1));
                }
                (lo..=hi)
                    .map(|i| list.rows[i])
                    .filter(|id| m.ends.get(id).is_none_or(|end| left <= *end))
                    .collect()
            };
            let at = (now.max(0.0) as usize).min(n.saturating_sub(1));
            st.sel.boxed(&m.base, &touched, list.rows.get(at).copied());
            // On the screen, from where it started (scrolled with the rows) to the pointer.
            let top = g.rows.top() + (m.row - st.scroll as f32) * g.row_h;
            marquee_rect = Some(Rect::from_two_pos(pos2(m.x, top), p));
        }
        if st.dev_box.is_none() && !ui.input(|i| i.pointer.primary_down()) {
            st.marquee = None;
            marquee_rect = None;
        }
    }

    // Shift+F10 / the Menu key: the menu under the focused row.
    let dev_menu = st.dev_menu.take();
    if (menu_key || dev_menu.is_some()) && !list.menu.is_empty() {
        let at = st.sel.focus_in(list.rows).map_or(g.rows.left_top(), |f| {
            let r = row_rect(f, st.scroll);
            pos2(
                r.left() + 20.0,
                r.bottom().clamp(g.rows.top(), g.rows.bottom()),
            )
        });
        st.menu = Some(menu::Open::new(at, dev_menu.unwrap_or(true)));
    }

    // ---- wheel -------------------------------------------------------------------------------
    // Over the list or its bar, unless something else is on top there (a menu).
    let over = ui.input(|i| i.pointer.hover_pos()).is_some_and(|p| {
        (g.area.contains(p) || bar_rect.is_some_and(|b| b.contains(p))) && on_top(ui, p)
    });
    if over && st.menu.is_none() {
        let turned = ui.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, Event::MouseWheel { .. }))
        });
        let lines = if turned { wheel_lines() } else { None };
        let rows = ui.input(|i| wheel_rows(&i.events, lines, page, g.row_h));
        if rows != 0.0 {
            let total = st.wheel_rest + rows;
            let whole = total.trunc();
            st.wheel_rest = total - whole;
            // Within the rows (an empty list, or one still being filled, doesn't move).
            let max_scroll = n.saturating_sub(page);
            st.scroll = (st.scroll as f32 + whole).clamp(0.0, max_scroll as f32) as usize;
        }
    }

    // ---- scrolled into view, kept in range ---------------------------------------------------
    let max_scroll = n.saturating_sub(page);
    if let Some(row) = st.scroll_to.take() {
        if row < st.scroll {
            st.scroll = row;
        } else if row >= st.scroll + page {
            st.scroll = row + 1 - page;
        }
    }
    // A list still being filled keeps a scroll asked for its rows (a development switch).
    if n > 0 {
        st.scroll = st.scroll.min(max_scroll);
    }

    // ---- rows --------------------------------------------------------------------------------
    let hover_pos = resp.hover_pos();
    let hovered = st
        .dev_hover
        .or_else(|| hover_pos.and_then(|p| row_at(p, st.scroll)))
        .filter(|_| st.menu.is_none());
    // The pointer resting on a row, or the keys' focus on it, whichever was used last: after a
    // while, its whole text if the page cut it, and what else it has to say.
    let now = ui.input(|i| i.time);
    let caret_shown = keys_used && has_keys;
    let focus_idx = st.sel.focus_in(list.rows);
    let (moved, keyed) = ui.input(|i| {
        let any = |f: fn(&Event) -> bool| i.events.iter().any(f);
        (
            any(|e| matches!(e, Event::PointerMoved(_))),
            any(|e| matches!(e, Event::Key { pressed: true, .. })),
        )
    });
    st.tip_by_keys = (st.tip_by_keys || keyed) && !moved;
    let under = if st.tip_by_keys && caret_shown {
        focus_idx
    } else {
        hover_pos.and_then(|p| row_at(p, st.scroll))
    };
    let under = under
        .filter(|_| st.menu.is_none() && st.marquee.is_none())
        .map(|i| list.rows[i]);
    let pressed = ui.input(|i| i.pointer.any_down());
    st.tip = match (under, st.tip) {
        (Some(id), Some((was, since))) if was == id && !pressed => Some((id, since)),
        (Some(id), _) => Some((id, now)),
        (None, _) => None,
    };
    out.tip = match st.tip {
        Some((id, since)) if now - since >= TIP_DELAY => Some(id),
        Some((_, since)) => {
            let wait = (TIP_DELAY - (now - since)).max(0.0);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs_f64(wait));
            None
        }
        None => None,
    };
    if st.dev_tip {
        out.tip = hovered.and_then(|i| list.rows.get(i).copied());
    }
    let clip = ui.clip_rect();
    ui.set_clip_rect(
        Rect::from_min_max(
            pos2(g.rows.left(), g.area.top()),
            pos2(right, g.rows.bottom()),
        )
        .intersect(clip),
    );
    let in_view = (g.rows.height() / g.row_h).ceil() as usize;
    let end = (st.scroll + in_view).min(n);
    for (idx, &id) in list.rows.iter().enumerate().take(end).skip(st.scroll) {
        let view = RowView {
            list: list.id,
            id,
            rect: row_rect(idx, st.scroll),
            selected: st.sel.contains(id),
            active: has_keys,
            hovered: hovered == Some(idx),
            caret: caret_shown && focus_idx == Some(idx),
        };
        // Shown, and all its own unless the page says where its content ends (the last told
        // counts).
        view.ends_at(ui, f32::INFINITY);
        paint(ui, &view);
    }
    if let Some(r) = marquee_rect {
        let t = theme::get();
        let r = r.intersect(g.area);
        if r.width() > 0.0 && r.height() > 0.0 {
            ui.painter().rect_filled(r, 0.0, t.marquee);
            ui.painter().rect_stroke(
                r,
                0.0,
                egui::Stroke::new(1.0, t.marquee_border),
                egui::StrokeKind::Inside,
            );
        }
    }
    ui.set_clip_rect(clip);
    // The keys are here and on no row (an empty list, or none picked yet): the mark goes around
    // the rows' place, so that Tab never seems to have gone nowhere.
    if caret_shown && focus_idx.is_none() {
        let place = Rect::from_min_max(g.rows.min, pos2(right, g.rows.bottom()));
        focus_mark(ui, place.shrink(1.0), theme::get().panel_text);
    }

    // For screen readers: the list, its rows in reach (in view and around it), the focused row
    // while the list has the keys.
    if a11y {
        let node = access::Node {
            list: list.id,
            label: list.label,
            rows: list.rows,
            levels: list.levels,
            active: focus_idx.filter(|_| has_keys),
        };
        let scroll = st.scroll;
        access::expose(
            ui,
            &node,
            access::reachable(n, scroll, page),
            |i| row_rect(i, scroll),
            |id| (list.name)(id),
            |id| st.sel.contains(id),
            |id| (list.checked)(id),
        );
    }

    // ---- scroll bar --------------------------------------------------------------------------
    if let Some(band) = bar_rect {
        let mut pos = st.scroll as f32;
        let bar = scrollbar::bar(
            ui,
            list.id.with("bar"),
            band,
            n as f32,
            page as f32,
            &mut pos,
        );
        if bar.changed {
            st.scroll = (pos.round() as usize).min(max_scroll);
            ui.ctx().request_repaint();
        }
    }

    // ---- the context menu --------------------------------------------------------------------
    if let Some(open) = &mut st.menu {
        match menu::show(ui, list.id, open, list.menu) {
            menu::Menu::Stays => {}
            menu::Menu::Closed => st.menu = None,
            menu::Menu::Picked(c) => {
                st.menu = None;
                let rows = st.sel.ids_in(list.rows);
                if c == Command::Copy {
                    out.copy = Some(rows);
                } else {
                    out.command = Some((c, rows));
                }
            }
        }
    }
    out
}

/// Whether nothing else (a menu, a window) lies over `ui`'s layer at `p`.
fn on_top(ui: &Ui, p: Pos2) -> bool {
    ui.ctx()
        .layer_id_at(p)
        .is_none_or(|top| top == ui.layer_id())
}

/// Where list `list`'s rows' content ends, kept from one frame to the next.
fn ends_key(list: Id) -> Id {
    list.with("row-ends")
}

/// The lists drawn so far (their ids), so a page's main list leaves Ctrl+A to another list that
/// has the keys.
fn known(ctx: &egui::Context) -> Vec<Id> {
    ctx.data(|d| d.get_temp::<Vec<Id>>(Id::unique("mcl-lists")))
        .unwrap_or_default()
}

fn remember(ctx: &egui::Context, id: Id) {
    ctx.data_mut(|d| {
        let all = d.get_temp_mut_or_default::<Vec<Id>>(Id::unique("mcl-lists"));
        if !all.contains(&id) {
            all.push(id);
        }
    });
}

/// A row's whole text `text`, which the page cut short, in a tip laid over the cut text (its
/// first letter at `at`, in `style`), as Windows shows a list's cut names: drawn above
/// everything, not taking the pointer, kept inside the window.
pub fn tip(ui: &Ui, at: Pos2, text: &str, style: crate::text::Style) {
    tip_as(ui, "mcl-list-tip", at, text, style);
}

/// What a row has to say besides its name (Custom Clean: what cleaning it loses), in a tip like
/// [`tip`]'s, under the row: its first letter at `at`. Both can show at once.
pub fn note(ui: &Ui, at: Pos2, text: &str) {
    tip_as(ui, "mcl-list-note", at, text, crate::text::UI);
}

fn tip_as(ui: &Ui, id: &'static str, at: Pos2, text: &str, style: crate::text::Style) {
    let t = theme::get();
    let w = crate::text::width(ui, text, style);
    let screen = ui.ctx().content_rect();
    let size = vec2(w + 8.0, 18.0);
    let min = pos2(
        (at.x - 4.0).min(screen.max.x - size.x).max(screen.min.x),
        at.y - 2.0,
    );
    let r = Rect::from_min_size(min, size);
    egui::Area::new(Id::unique(id))
        .order(Order::Tooltip)
        .fixed_pos(min)
        .interactable(false)
        .show(ui.ctx(), |ui| {
            crate::widgets::fill_px(ui, r, t.border);
            crate::widgets::fill_px(ui, r.shrink(1.0), t.content_bg);
            crate::text::draw(ui, min + vec2(4.0, 2.0), text, style, t.text, t.content_bg);
        });
}

/// Gives list `id` the keys (a tab of its page was clicked, the page opened on it).
pub fn take_keys(ui: &Ui, id: Id) {
    focus(ui, id);
}

/// While list `id` has the keys, the arrows and Escape are its own; Tab moves on.
pub fn keep_keys(ui: &Ui, id: Id) {
    ui.memory_mut(|m| {
        m.set_focus_lock_filter(
            id,
            EventFilter {
                tab: false,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            },
        )
    });
}

/// Gives list `id` the keys, the arrows and Escape its own.
fn focus(ui: &Ui, id: Id) {
    ui.memory_mut(|m| {
        m.request_focus_with_filter(
            id,
            EventFilter {
                tab: false,
                horizontal_arrows: true,
                vertical_arrows: true,
                escape: true,
            },
        )
    });
}

/// A Windows list's keys while the list has them. Up / Down, Page Up / Page Down (a page of rows)
/// and Home / End move the focus: alone they select that row, with Shift they select from the
/// anchor to it, with Ctrl they only move the focus, with Ctrl+Shift they add that range. Space
/// ticks the selected rows, Ctrl+Space puts the focused row in or out, Ctrl+A selects all, Ctrl+C
/// copies (where the menu has Copy). Left / Right move between a heading and its rows. Typing
/// selects the next row whose name starts with the letters typed (within a second of each other;
/// one letter again and again goes through the names starting with it). Returns true for
/// Shift+F10 / the Menu key: the context menu. Adapted from Mister Download Manager's.
fn keyboard(ui: &Ui, st: &mut ListState, list: &List, page: usize, out: &mut Output) -> bool {
    let rows = list.rows;
    let n = rows.len();
    let focus = st.sel.focus_in(rows);
    if ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A)) {
        st.sel.apply(Pick::All, rows);
        return false;
    }
    let copy = ui.input(|i| {
        i.events.iter().any(|e| {
            matches!(e, Event::Copy)
                || matches!(e, Event::Key { key: Key::C, pressed: true, modifiers, .. } if modifiers.command)
        })
    });
    if copy && list.menu.contains(&Command::Copy) {
        out.copy = Some(st.sel.ids_in(rows));
        return false;
    }
    let page = page as isize;
    let top = st.scroll as isize;
    let last = n as isize - 1;
    let cur = focus.map(|s| s as isize);
    let (to, mods) = ui.input(|i| {
        let k = |key| i.key_pressed(key) && !i.modifiers.alt;
        let to = if k(Key::ArrowDown) {
            Some(cur.map_or(0, |c| c + 1))
        } else if k(Key::ArrowUp) {
            Some(cur.map_or(0, |c| c - 1))
        // As Explorer: first to the last (first) row in view, then a page on.
        } else if k(Key::PageDown) {
            let bottom = top + page - 1;
            Some(cur.map_or(0, |c| if c < bottom { bottom } else { c + page }))
        } else if k(Key::PageUp) {
            Some(cur.map_or(0, |c| if c > top { top } else { c - page }))
        } else if k(Key::Home) {
            Some(0)
        } else if k(Key::End) {
            Some(last)
        } else {
            None
        };
        (to, i.modifiers)
    });
    if let Some(to) = to {
        let to = to.clamp(0, last) as usize;
        st.sel.apply(
            match (mods.command, mods.shift) {
                (false, false) => Pick::Only(to),
                (true, false) => Pick::Focus(to),
                (ctrl, true) => Pick::Range { to, add: ctrl },
            },
            rows,
        );
        st.scroll_to = Some(to);
        st.typed.clear();
        return false;
    }
    // A tree's Left and Right: to the group heading, to the heading's first row.
    let (left, right) = ui.input(|i| {
        (
            i.key_pressed(Key::ArrowLeft) && i.modifiers.is_none(),
            i.key_pressed(Key::ArrowRight) && i.modifiers.is_none(),
        )
    });
    if (left || right)
        && let Some(f) = focus
        && !list.levels.is_empty()
    {
        let level = |i: usize| list.levels.get(i).copied().unwrap_or(0);
        let to = if left {
            (0..f).rev().find(|i| level(*i) < level(f))
        } else {
            (f + 1 < n && level(f + 1) > level(f)).then_some(f + 1)
        };
        if let Some(to) = to {
            st.sel.apply(Pick::Only(to), rows);
            st.scroll_to = Some(to);
        }
        return false;
    }
    let (menu, space) = ui.input(|i| {
        (
            i.key_pressed(Key::Menu) || (i.key_pressed(Key::F10) && i.modifiers.shift_only()),
            i.key_pressed(Key::Space),
        )
    });
    // Type-ahead (a Space while typing is part of the name).
    let now = ui.input(|i| i.time);
    if now - st.typed_at > 1.0 {
        st.typed.clear();
    }
    let typed: String = ui.input(|i| {
        if i.modifiers.command || i.modifiers.alt {
            return String::new();
        }
        i.events
            .iter()
            .filter_map(|e| match e {
                Event::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect()
    });
    let typing = !typed.is_empty() && !(typed == " " && st.typed.is_empty());
    if typing {
        st.typed.push_str(&typed.to_lowercase());
        st.typed_at = now;
        let one_letter = st.typed.chars().all(|c| st.typed.starts_with(c));
        let (prefix, from) = if one_letter {
            // The same letter again: the next name starting with it.
            (
                st.typed.chars().take(1).collect::<String>(),
                focus.map_or(0, |f| f + 1),
            )
        } else {
            (st.typed.clone(), focus.unwrap_or(0))
        };
        if let Some(i) = (0..n)
            .map(|k| (from + k) % n)
            .find(|i| (list.name)(rows[*i]).to_lowercase().starts_with(&prefix))
        {
            st.sel.apply(Pick::Only(i), rows);
            st.scroll_to = Some(i);
        }
    } else if space && let Some(f) = focus {
        match (mods.command, mods.shift) {
            (true, _) => st.sel.apply(Pick::Toggle(f), rows),
            (false, true) => st.sel.apply(Pick::Range { to: f, add: false }, rows),
            (false, false) => {
                // The selected rows; with none, the focused one (as a list with check boxes).
                let picked = st.sel.ids_in(rows);
                out.space = Some(if picked.is_empty() {
                    vec![rows[f]]
                } else {
                    picked
                });
            }
        }
    }
    menu
}

/// Whether the keyboard is in use in the window: a navigation key (Tab, the arrows, Space, Enter,
/// Home / End, Page Up / Down) turns it on, a mouse press off. Focus marks show only for someone
/// moving with the keys, as Windows shows them. Adapted from Mister Download Manager's
/// `winui::keyboard_in_use`.
pub fn keyboard_in_use(ctx: &egui::Context) -> bool {
    let key = Id::unique("mcl-keyboard-in-use");
    let (keys, press) = ctx.input(|i| {
        let nav = i.events.iter().any(|e| {
            matches!(
                e,
                Event::Key {
                    key: Key::Tab
                        | Key::ArrowUp
                        | Key::ArrowDown
                        | Key::ArrowLeft
                        | Key::ArrowRight
                        | Key::Space
                        | Key::Enter
                        | Key::Home
                        | Key::End
                        | Key::PageUp
                        | Key::PageDown,
                    pressed: true,
                    ..
                }
            )
        });
        (nav, i.pointer.any_pressed())
    });
    let mut on = ctx.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
    if keys {
        on = true;
    } else if press {
        on = false;
    }
    ctx.data_mut(|d| d.insert_temp(key, on));
    on
}

/// Turns the focus marks on, as if a key had been pressed (development switches: a screenshot of
/// the focused row's mark).
pub fn show_focus_marks(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(Id::unique("mcl-keyboard-in-use"), true));
}

/// The rows the wheel `events` scroll: Windows' lines per notch (`lines`; `None`: a page per
/// notch, Windows' "one screen at a time"), a page per page, and points as rows for a touchpad.
/// With Ctrl or Shift held the wheel does something else, not this.
pub fn wheel_rows(events: &[Event], lines: Option<f32>, page: usize, row_h: f32) -> f32 {
    let page = page as f32;
    let notch = lines.unwrap_or(page);
    events
        .iter()
        .map(|e| match e {
            Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } if !(modifiers.ctrl || modifiers.command || modifiers.shift) => match unit {
                egui::MouseWheelUnit::Line => -delta.y * notch,
                egui::MouseWheelUnit::Page => -delta.y * page,
                egui::MouseWheelUnit::Point => -delta.y / row_h,
            },
            _ => 0.0,
        })
        .sum()
}

/// The lines one notch of the wheel scrolls, as Windows is set ("Choose how many lines to scroll
/// each time"); `None`: a screen at a time.
fn wheel_lines() -> Option<f32> {
    #[cfg(windows)]
    {
        crate::win32::wheel_lines()
    }
    #[cfg(not(windows))]
    {
        Some(3.0)
    }
}

/// A 1 px edge inside `r`, on whole pixels.
fn edge(ui: &Ui, r: Rect, c: Color32) {
    let mut mesh = egui::Mesh::default();
    let (l, t, rr, b) = (r.left(), r.top(), r.right(), r.bottom());
    for side in [
        Rect::from_min_max(pos2(l, t), pos2(rr, t + 1.0)),
        Rect::from_min_max(pos2(l, b - 1.0), pos2(rr, b)),
        Rect::from_min_max(pos2(l, t + 1.0), pos2(l + 1.0, b - 1.0)),
        Rect::from_min_max(pos2(rr - 1.0, t + 1.0), pos2(rr, b - 1.0)),
    ] {
        mesh.add_colored_rect(side, c);
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// A focus mark around `r`: a dotted rectangle, every other pixel of its edge.
pub fn focus_mark(ui: &Ui, r: Rect, c: Color32) {
    let mut mesh = egui::Mesh::default();
    let mut dot =
        |x: f32, y: f32| mesh.add_colored_rect(Rect::from_min_size(pos2(x, y), vec2(1.0, 1.0)), c);
    let (l, t, rr, b) = (r.left(), r.top(), r.right() - 1.0, r.bottom() - 1.0);
    let mut x = l;
    while x <= rr {
        dot(x, t);
        dot(x, b);
        x += 2.0;
    }
    let mut y = t;
    while y <= b {
        dot(l, y);
        dot(rr, y);
        y += 2.0;
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

/// Tests: where a frame's shapes have a [`focus_mark`]: a mesh of many boxes a point wide.
#[cfg(test)]
pub fn marks(shapes: &[egui::epaint::ClippedShape]) -> Vec<Rect> {
    let mesh = |s: &egui::Shape| match s {
        egui::Shape::Mesh(m) if m.vertices.len() >= 80 => {
            let first = Rect::from_points(&[m.vertices[0].pos, m.vertices[3].pos]);
            let dots = first.size() == vec2(1.0, 1.0);
            let gap = m.vertices[8].pos.x - m.vertices[0].pos.x;
            (dots && gap == 2.0).then(|| m.calc_bounds())
        }
        _ => None,
    };
    shapes.iter().filter_map(|c| mesh(&c.shape)).collect()
}

/// The rows `ids` as text for the clipboard: one line each, its cells (`cells`) apart by tabs, in
/// the order given (the order shown).
pub fn copy_text(ids: &[usize], cells: impl Fn(usize) -> Vec<String>) -> String {
    ids.iter()
        .map(|id| cells(*id).join("\t"))
        .collect::<Vec<_>>()
        .join("\r\n")
}

#[cfg(test)]
mod tests;
