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

