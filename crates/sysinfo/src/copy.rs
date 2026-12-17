//! A page as plain text, whole or in part: what the copy buttons, the context menu and Ctrl+C put
//! on the clipboard. One "Label: value" per line, each section under its heading, chips after
//! their label separated by commas, tables as aligned columns.
//!
//! Every piece of text a page shows has a place in reading order ([`pieces`]); a copy is the
//! page rendered with only some pieces, or parts of them, picked ([`render`]). The copy buttons
//! pick whole pieces; a mouse selection picks a range of characters across them.

use std::ops::Range;

use crate::model::{Item, Page};

/// One piece of text on a page, by where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Piece {
    /// The page's title.
    Title,
    /// Section `s`'s heading.
    Heading(usize),
    /// The label of item `i` of section `s` (a row's or a chip list's).
    Label(usize, usize),
    /// A row's value.
    Value(usize, usize),
    /// Chip `k` of a chip list.
    Chip(usize, usize, usize),
    /// A table's cell: row 0 is the header, then the table's rows; then the column.
    Cell(usize, usize, usize, usize),
}

impl Piece {
    /// The section the piece is in (none for the title).
    pub fn section(self) -> Option<usize> {
        match self {
            Piece::Title => None,
            Piece::Heading(s)
            | Piece::Label(s, _)
            | Piece::Value(s, _)
            | Piece::Chip(s, _, _)
            | Piece::Cell(s, _, _, _) => Some(s),
        }
    }

    /// The section and item the piece belongs to (none for the title and headings).
    pub fn item(self) -> Option<(usize, usize)> {
        match self {
            Piece::Title | Piece::Heading(_) => None,
            Piece::Label(s, i) | Piece::Value(s, i) | Piece::Chip(s, i, _) => Some((s, i)),
            Piece::Cell(s, i, _, _) => Some((s, i)),
        }
    }
}
