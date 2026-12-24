//! A list for screen readers and UI Automation (#112), as Mister Download Manager exposes its
//! download list (`crates/app/src/list.rs` and `winui.rs`, same owner, GPL-3.0): the list is a
//! list box (a tree when its rows have levels) and its rows are its options (tree items), each
//! with its name, whether it is selected, its check box's state, its place among its siblings
//! and where it is on the screen. The focused row is the one a reader says has the focus while
//! the list has the keys. A reader can move the focus to the list or to a row, select a row (its
//! click) and scroll one into view.

use std::ops::Range;

use egui::accesskit::{Action, NodeId, Role, Toggled};
use egui::{Event, Id, Rect, Sense, Ui, UiBuilder};

/// How many rows of a list a screen reader reaches at most: every row of a shorter list, else
/// that many around the view, so a long list costs no more than a short one. Further rows come
/// within reach as the list scrolls.
pub const REACH: usize = 300;

/// The rows (as shown) a screen reader reaches, of `n`, the view showing `page` from `first`.
pub fn reachable(n: usize, first: usize, page: usize) -> Range<usize> {
    if n <= REACH {
        return 0..n;
    }
    let before = REACH.saturating_sub(page) / 2;
    let start = first.saturating_sub(before).min(n - REACH);
    start..start + REACH
}

/// Row `id`'s widget id in list `list`.
pub fn row_id(list: Id, id: usize) -> Id {
    list.with(("row", id))
}

/// Whether screen readers are listening (AccessKit is on this frame), asked of the list's own
/// node, which egui made for its widget.
pub fn on(ui: &Ui, list: Id) -> bool {
    ui.ctx().accesskit_node_builder(list, |_| {}).is_some()
}

/// The row of `reach` (as shown; ids `rows`) a screen reader asked for one of `actions`.
pub fn asked(
    ui: &Ui,
    list: Id,
    rows: &[usize],
    reach: Range<usize>,
    actions: &[Action],
) -> Option<usize> {
    let targets: Vec<NodeId> = ui.input(|i| {
        i.events
            .iter()
            .filter_map(|e| match e {
                Event::AccessKitActionRequest(r) if actions.contains(&r.action) => {
                    Some(r.target_node)
                }
                _ => None,
            })
            .collect()
    });
    if targets.is_empty() {
        return None;
    }
    reach
        .into_iter()
        .find(|i| targets.contains(&row_id(list, rows[*i]).accesskit_id()))
}

/// Whether a screen reader asked to move the focus to the list itself.
pub fn list_asked(ui: &Ui, list: Id) -> bool {
    ui.input(|i| i.has_accesskit_action_request(list, Action::Focus))
}

/// What the list tells about itself and a row.
pub struct Node<'a> {
    pub list: Id,
    pub label: &'a str,
    /// The rows' ids as shown, and a tree's levels (empty: a flat list).
    pub rows: &'a [usize],
    pub levels: &'a [u8],
    /// The focused row (as shown), told while the list has the keys.
    pub active: Option<usize>,
}

/// Describes the list and the rows of `reach` (as shown) for screen readers: row `i` at
/// `rect(i)`, its name `name(id)`, selected or not, its check box `checked(id)`.
pub fn expose(
    ui: &mut Ui,
    node: &Node,
    reach: Range<usize>,
    rect: impl Fn(usize) -> Rect,
    name: impl Fn(usize) -> String,
    selected: impl Fn(usize) -> bool,
    checked: impl Fn(usize) -> Option<bool>,
) {
    let tree = !node.levels.is_empty();
    let n = node.rows.len();
    let ctx = ui.ctx().clone();
    ctx.accesskit_node_builder(node.list, |b| {
        b.set_role(if tree { Role::Tree } else { Role::ListBox });
        b.set_label(node.label);
        b.set_multiselectable();
        b.set_size_of_set(n);
        b.add_action(Action::Focus);
        // Only a row that is there for them (in reach): a far one has no node to point to.
        if let Some(f) = node.active.filter(|f| reach.contains(f)) {
            b.set_active_descendant(row_id(node.list, node.rows[f]).accesskit_id());
        }
    });
    // The rows are the list's children (UI Automation reads "3 of 12" from them and finds them
    // under it): widgets of a Ui whose parent is the list, clipped to nothing so they take no
    // pointer from it.
    let area = ui.max_rect();
    let mut rows_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(area)
            .accessibility_parent(node.list),
    );
    rows_ui.set_clip_rect(Rect::NOTHING);
    let level = |i: usize| node.levels.get(i).copied().unwrap_or(0);
    for i in reach {
        let id = node.rows[i];
        let bounds = rect(i);
        let rid = row_id(node.list, id);
        rows_ui.interact(bounds, rid, Sense::hover());
        // A tree row's place is among its siblings: the headings, or its heading's rows.
        // (A row past the levels given, as a page still filling them, is placed as a flat one.)
        let (place, size) = if tree && i < node.levels.len() {
            siblings(node.levels, i)
        } else {
            (i, n)
        };
        ctx.accesskit_node_builder(rid, |b| {
            b.set_role(if tree {
                Role::TreeItem
            } else {
                Role::ListBoxOption
            });
            b.set_label(match checked(id) {
                Some(on) => with_box(&name(id), on),
                None => name(id),
            });
            b.set_selected(selected(id));
            if tree {
                b.set_level(usize::from(level(i)) + 1);
            }
            if let Some(on) = checked(id) {
                b.set_toggled(Toggled::from(on));
            }
            // AccessKit counts from 0 (UI Automation and AT-SPI say place + 1).
            b.set_position_in_set(place);
            b.set_size_of_set(size);
            b.add_action(Action::ScrollIntoView);
            b.add_action(Action::Click);
            b.add_action(Action::Focus);
            // In points: egui's root node scales the whole tree to the display's pixels.
            b.set_bounds(egui::accesskit::Rect {
                x0: f64::from(bounds.left()),
                y0: f64::from(bounds.top()),
                x1: f64::from(bounds.right()),
                y1: f64::from(bounds.bottom()),
            });
        });
    }
}

/// A row's name with its check box. Windows gives a reader of a row either whether it is selected
/// or whether it is checked, never both (accesskit_windows: a selection item has no toggle), and a
/// row here has both. So the box is said in words, which every reader on every Windows gets; a tick
/// changes the name.
pub fn with_box(name: &str, on: bool) -> String {
    format!("{name}, {}", if on { "checked" } else { "not checked" })
}

/// Adds what a row says besides its name, for screen readers, to a row shown this frame (after
/// [`super::show`]).
pub fn describe(ui: &Ui, list: Id, row: usize, text: &str) {
    ui.ctx()
        .accesskit_node_builder(row_id(list, row), |b| b.set_description(text));
}

/// Row `i`'s place among its siblings in a tree of `levels`, and how many they are.
fn siblings(levels: &[u8], i: usize) -> (usize, usize) {
    let level = levels[i];
    // The siblings run between the rows of a lower level around it.
    let start = levels[..i]
        .iter()
        .rposition(|l| *l < level)
        .map_or(0, |p| p + 1);
    let end = levels[i + 1..]
        .iter()
        .position(|l| *l < level)
        .map_or(levels.len(), |p| i + 1 + p);
    let same = |r: Range<usize>| levels[r].iter().filter(|l| **l == level).count();
    (same(start..i), same(start..end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_list_reaches_the_rows_around_its_view() {
        assert_eq!(reachable(10, 0, 5), 0..10);
        assert_eq!(reachable(1000, 0, 20), 0..REACH);
        let r = reachable(1000, 500, 20);
        assert!(r.contains(&500) && r.contains(&519) && r.len() == REACH);
        assert_eq!(reachable(1000, 990, 20).end, 1000);
    }

    #[test]
    fn a_tree_row_counts_among_its_siblings() {
        // Two headings, the first with three rows, the second with one.
        let levels = [0, 1, 1, 1, 0, 1];
        assert_eq!(siblings(&levels, 0), (0, 2));
        assert_eq!(siblings(&levels, 4), (1, 2));
        assert_eq!(siblings(&levels, 2), (1, 3));
        assert_eq!(siblings(&levels, 5), (0, 1));
    }
}
