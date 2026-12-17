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

/// Every piece of text on the page in reading order, with the text the page shows for it.
pub fn pieces(page: &Page) -> Vec<(Piece, String)> {
    let mut out = vec![(Piece::Title, page.title.clone())];
    for (s, sec) in page.sections.iter().enumerate() {
        out.push((Piece::Heading(s), sec.title.clone()));
        for (i, item) in sec.items.iter().enumerate() {
            match item {
                Item::Row(r) => {
                    out.push((Piece::Label(s, i), r.label.clone()));
                    out.push((Piece::Value(s, i), r.value.clone()));
                }
                Item::Chips(c) => {
                    out.push((Piece::Label(s, i), c.label.clone()));
                    for (k, chip) in c.chips.iter().enumerate() {
                        out.push((Piece::Chip(s, i, k), chip.text.clone()));
                    }
                }
                Item::Table(t) => {
                    for (c, col) in t.columns.iter().enumerate() {
                        out.push((Piece::Cell(s, i, 0, c), col.title.clone()));
                    }
                    for (r, row) in t.rows.iter().enumerate() {
                        for c in 0..t.columns.len() {
                            let cell = row.get(c).cloned().unwrap_or_default();
                            out.push((Piece::Cell(s, i, r + 1, c), cell));
                        }
                    }
                }
            }
        }
    }
    out
}
