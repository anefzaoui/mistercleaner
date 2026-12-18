//! A list's sort (#111), adapted from Mister Download Manager's (`view_items` and `sort_key`):
//! a click on a column's header sorts by it, ascending, then descending, then not at all (the
//! list's own order). Each row's key is worked out once per sort, not at every comparison: a
//! number where the column shows one (sizes in bytes, counts, dates), else the text in lower
//! case. Rows without a value ("needs its own code, not yet", "not reported") come last in both
//! directions, and rows with equal keys keep their own order (a stable sort).

use std::cmp::Ordering;

/// A row's value in the sorted column.
#[derive(Clone, Debug, PartialEq)]
pub enum Key {
    /// A number: sizes in bytes, counts, times.
    Num(f64),
    /// Text, compared in lower case.
    Text(String),
    /// No value: after every row that has one, in both directions.
    Missing,
}

impl Key {
    /// Text as it sorts: lower-cased once, here.
    pub fn text(s: &str) -> Key {
        Key::Text(s.to_lowercase())
    }

