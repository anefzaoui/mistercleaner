//! A list's selection, as a Windows list or tree keeps it: a set of selected rows, the focused
//! row (the caret: the dotted outline, where the keys move from) and the anchor (where a Shift
//! range starts). Kept by the row's own id (its place in the list's own order), so it survives
//! sorting. Adapted from Mister Download Manager's `selection.rs` (same owner, GPL-3.0).

