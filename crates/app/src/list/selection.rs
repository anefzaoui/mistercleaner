//! A list's selection, as a Windows list or tree keeps it: a set of selected rows, the focused
//! row (the caret: the dotted outline, where the keys move from) and the anchor (where a Shift
//! range starts). Kept by the row's own id (its place in the list's own order), so it survives
//! sorting. Adapted from Mister Download Manager's `selection.rs` (same owner, GPL-3.0).

use std::collections::HashSet;

/// What a click or key asked for, by row index in the list as shown.
#[derive(Clone, Debug, PartialEq)]
pub enum Pick {
    /// Click / arrow keys: only this row.
    Only(usize),
    /// Ctrl+click, Ctrl+Space: this row in or out; the anchor moves to it.
    Toggle(usize),
    /// Shift+click / Shift+arrows: anchor to this row (`add`: Ctrl too, the rest stays).
    Range { to: usize, add: bool },
    /// Ctrl+arrows: the focus moves, the selection stays.
    Focus(usize),
    /// Ctrl+A.
    All,
    /// A click on blank space.
    Clear,
}

/// The selected rows, by id.
#[derive(Clone, Debug, Default)]
pub struct Selection {
    /// Selected rows, in the order they were selected.
    ids: Vec<usize>,
    focus: Option<usize>,
    anchor: Option<usize>,
}

impl Selection {
    /// Just `id`, focused, as a list opens with its first row selected.
    pub fn one(id: usize) -> Selection {
        let mut s = Selection::default();
        s.set(id);
        s
    }

    /// `rows`: the ids of the list's rows as shown.
    pub fn apply(&mut self, pick: Pick, rows: &[usize]) {
        let at = |i: usize| rows.get(i).copied();
        match pick {
            Pick::Only(i) => {
                if let Some(id) = at(i) {
                    self.set(id);
                }
            }
            Pick::Toggle(i) => {
                if let Some(id) = at(i) {
                    if self.contains(id) {
                        self.ids.retain(|s| *s != id);
                    } else {
                        self.ids.push(id);
                    }
                    self.focus = Some(id);
                    self.anchor = Some(id);
                }
            }
            Pick::Range { to, add } => {
                let Some(id) = at(to) else { return };
                let from = self
                    .anchor
                    .and_then(|a| rows.iter().position(|r| *r == a))
                    .unwrap_or(to);
                let (lo, hi) = (from.min(to), from.max(to));
                if !add {
                    self.ids.clear();
                }
                let mut chosen: HashSet<usize> = self.ids.iter().copied().collect();
                for r in &rows[lo..=hi] {
                    if chosen.insert(*r) {
                        self.ids.push(*r);
                    }
                }
                self.focus = Some(id);
                self.anchor.get_or_insert(id);
            }
            Pick::Focus(i) => {
                if let Some(id) = at(i) {
                    self.focus = Some(id);
                }
            }
            Pick::All => {
                self.ids = rows.to_vec();
                if self.focus.is_none_or(|f| !rows.contains(&f)) {
                    self.focus = rows.first().copied();
                }
            }
            Pick::Clear => self.ids.clear(),
        }
    }

    /// A selection box: `base` (the rows Ctrl kept) and the rows it touches, `focus` focused
    /// and the anchor (where it ends now).
    pub fn boxed(&mut self, base: &[usize], touched: &[usize], focus: Option<usize>) {
        self.ids = base.to_vec();
        // Once each, in one pass (a box over thousands of rows is redone every frame).
        let mut chosen: HashSet<usize> = base.iter().copied().collect();
        for id in touched {
            if chosen.insert(*id) {
                self.ids.push(*id);
            }
        }
        if let Some(f) = focus {
            self.focus = Some(f);
            self.anchor = Some(f);
        }
    }

    /// Just this row, focused and the anchor.
    pub fn set(&mut self, id: usize) {
        self.ids = vec![id];
        self.focus = Some(id);
        self.anchor = Some(id);
    }

    /// The list as shown now (another tab's rows, fewer rows): what isn't shown stops being
    /// selected, so no command acts on a row out of sight.
    pub fn retain(&mut self, rows: &[usize]) {
        let shown: HashSet<usize> = rows.iter().copied().collect();
        self.ids.retain(|id| shown.contains(id));
        if self.focus.is_some_and(|f| !shown.contains(&f)) {
            self.focus = None;
        }
        if self.anchor.is_some_and(|a| !shown.contains(&a)) {
            self.anchor = None;
        }
    }

    pub fn contains(&self, id: usize) -> bool {
        self.ids.contains(&id)
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    #[cfg(test)]
    pub fn focus(&self) -> Option<usize> {
        self.focus
    }

    /// Every selected row, in list order (`rows`, as shown); ids not shown are left out.
    pub fn ids_in(&self, rows: &[usize]) -> Vec<usize> {
        let chosen: HashSet<usize> = self.ids.iter().copied().collect();
        rows.iter()
            .copied()
            .filter(|r| chosen.contains(r))
            .collect()
    }

    /// The focused row's place in `rows` (as shown).
    pub fn focus_in(&self, rows: &[usize]) -> Option<usize> {
        self.focus.and_then(|f| rows.iter().position(|r| *r == f))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROWS: [usize; 6] = [10, 11, 12, 13, 14, 15];

    #[test]
    fn click_ctrl_click_and_shift_click_select_like_windows() {
        let mut s = Selection::default();
        s.apply(Pick::Only(1), &ROWS);
        assert_eq!(s.ids_in(&ROWS), [11]);
        s.apply(Pick::Toggle(3), &ROWS);
        assert_eq!(s.ids_in(&ROWS), [11, 13]);
        // Shift from the anchor (13, the last Ctrl+click) replaces the selection.
        s.apply(Pick::Range { to: 5, add: false }, &ROWS);
        assert_eq!(s.ids_in(&ROWS), [13, 14, 15]);
        // The anchor stays: Shift again goes the other way from it.
        s.apply(Pick::Range { to: 2, add: false }, &ROWS);
        assert_eq!(s.ids_in(&ROWS), [12, 13]);
        assert_eq!(s.focus(), Some(12));
        // Ctrl+Shift adds the range.
        s.apply(Pick::Only(0), &ROWS);
        s.apply(Pick::Toggle(4), &ROWS);
        s.apply(Pick::Range { to: 5, add: true }, &ROWS);
        assert_eq!(s.ids_in(&ROWS), [10, 14, 15]);
        // Ctrl+click on a selected row takes it out.
        s.apply(Pick::Toggle(0), &ROWS);
        assert_eq!(s.ids_in(&ROWS), [14, 15]);
    }

    #[test]
    fn select_all_focus_and_clear() {
        let mut s = Selection::default();
        s.apply(Pick::All, &ROWS);
        assert_eq!(s.ids_in(&ROWS), ROWS);
        assert_eq!(s.focus(), Some(10));
        s.apply(Pick::Focus(2), &ROWS);
        assert_eq!(s.ids_in(&ROWS).len(), 6, "Ctrl+arrows only move the focus");
        assert_eq!(s.focus_in(&ROWS), Some(2));
        s.apply(Pick::Clear, &ROWS);
        assert!(s.is_empty());
        assert_eq!(
            s.focus(),
            Some(12),
            "a click on blank space keeps the caret"
        );
    }

    /// The selection is kept by id: sorted, the same rows stay selected, in the new order.
    #[test]
    fn the_selection_follows_its_rows_through_a_sort() {
        let mut s = Selection::default();
        s.apply(Pick::Only(1), &ROWS);
        s.apply(Pick::Range { to: 2, add: false }, &ROWS);
        let sorted = [15, 14, 13, 12, 11, 10];
        assert_eq!(s.ids_in(&sorted), [12, 11]);
        assert_eq!(s.focus_in(&sorted), Some(3));
    }

    #[test]
    fn rows_no_longer_shown_leave_the_selection() {
        let mut s = Selection::one(13);
        s.apply(Pick::Range { to: 5, add: false }, &ROWS);
        s.retain(&[10, 11, 14]);
        assert_eq!(s.ids_in(&ROWS), [14]);
        assert_eq!(s.focus(), None, "the focused row went");
        // Shift with no anchor starts at the row itself.
        s.apply(Pick::Range { to: 1, add: false }, &ROWS);
        assert_eq!(s.ids_in(&ROWS), [11]);
    }

    #[test]
    fn a_box_keeps_the_rows_before_it_and_adds_each_touched_once() {
        let mut s = Selection::default();
        s.boxed(&[13, 10], &[12, 13, 14], Some(14));
        assert_eq!(
            s.ids,
            [13, 10, 12, 14],
            "the kept ones first, then the new, once each"
        );
        assert_eq!(s.focus(), Some(14));
        // Redone as the box moves: from the kept ones again, not on top of the last frame's.
        s.boxed(&[13, 10], &[15], Some(15));
        assert_eq!(s.ids_in(&ROWS), [10, 13, 15]);
        // A long list: every row once.
        let all: Vec<usize> = (0..50_000).collect();
        s.boxed(&all[..100], &all, None);
        assert_eq!(s.ids.len(), all.len());
        assert_eq!(
            s.focus(),
            Some(15),
            "no row under the pointer: the focus stays"
        );
    }
}
