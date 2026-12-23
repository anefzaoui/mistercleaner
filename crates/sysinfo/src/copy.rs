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

/// What a copy shows in place of an identifying value when the user hides them.
pub const HIDDEN: &str = "[hidden]";

/// The page as text with only the picked pieces: `pick(index, piece, text)` gives the range of
/// characters (not bytes) of piece `index` (in [`pieces`]' order) to keep, or None. With
/// `hide_private`, an identifying value that is picked at all reads [`HIDDEN`].
pub fn render(
    page: &Page,
    hide_private: bool,
    pick: impl Fn(usize, Piece, &str) -> Option<Range<usize>>,
) -> String {
    let all = pieces(page);
    // The picked part of each piece: (text, whole piece?).
    let picked: Vec<Option<(String, bool)>> = all
        .iter()
        .enumerate()
        .map(|(n, (piece, text))| {
            let len = text.chars().count();
            let r = pick(n, *piece, text)?;
            let r = r.start.min(len)..r.end.min(len);
            if r.is_empty() && len > 0 {
                return None;
            }
            let part: String = text.chars().skip(r.start).take(r.len()).collect();
            Some((part, r.len() == len))
        })
        .collect();
    let index = |p: Piece| all.iter().position(|(q, _)| *q == p);
    let get = |p: Piece| index(p).and_then(|n| picked[n].clone());

    let mut blocks: Vec<Vec<String>> = Vec::new();
    if let Some((t, whole)) = get(Piece::Title) {
        let mut b = vec![t.clone()];
        if whole {
            b.push(underline(&t, '='));
            // A whole page's copy says how old its values are; a part of it doesn't.
            b.extend(page.note.clone());
        }
        blocks.push(b);
    }
    for (s, sec) in page.sections.iter().enumerate() {
        let mut lines = Vec::new();
        if let Some((h, whole)) = get(Piece::Heading(s)) {
            lines.push(h.clone());
            if whole {
                lines.push(underline(&h, '-'));
            }
        }
        for (i, item) in sec.items.iter().enumerate() {
            match item {
                Item::Row(row) => {
                    let label = get(Piece::Label(s, i));
                    let value = get(Piece::Value(s, i)).map(|(v, whole)| {
                        if hide_private && row.private {
                            (row.hidden_value(), true)
                        } else {
                            (v, whole)
                        }
                    });
                    match (label, value) {
                        (Some((l, _)), Some((v, _))) => lines.push(format!("{l}: {v}")),
                        (Some((l, _)), None) => lines.push(l),
                        (None, Some((v, _))) => lines.push(v),
                        (None, None) => {}
                    }
                }
                Item::Chips(list) => {
                    let label = get(Piece::Label(s, i));
                    let chips: Vec<String> = list
                        .chips
                        .iter()
                        .enumerate()
                        .filter_map(|(k, chip)| {
                            let (part, whole) = get(Piece::Chip(s, i, k))?;
                            Some(if hide_private && chip.private {
                                HIDDEN.to_string()
                            } else if whole {
                                chip.copy_text()
                            } else {
                                part
                            })
                        })
                        .collect();
                    match (label, chips.is_empty()) {
                        (Some((l, _)), false) => lines.push(format!("{l}: {}", chips.join(", "))),
                        (Some((l, _)), true) => lines.push(l),
                        (None, false) => lines.push(chips.join(", ")),
                        (None, true) => {}
                    }
                }
                Item::Table(t) => {
                    let ncols = t.columns.len();
                    let rows: Vec<Vec<Option<String>>> = (0..=t.rows.len())
                        .map(|r| {
                            (0..ncols)
                                .map(|c| {
                                    let cell = get(Piece::Cell(s, i, r, c))?.0;
                                    // Row 0 is the header, never masked.
                                    Some(if hide_private && r > 0 && t.is_private(r - 1, c) {
                                        HIDDEN.to_string()
                                    } else {
                                        cell
                                    })
                                })
                                .collect::<Vec<_>>()
                        })
                        .filter(|cells: &Vec<Option<String>>| cells.iter().any(Option::is_some))
                        .collect();
                    let cols: Vec<usize> = (0..ncols)
                        .filter(|&c| rows.iter().any(|r| r[c].is_some()))
                        .collect();
                    lines.extend(table_lines(
                        &rows,
                        &cols,
                        &t.columns.iter().map(|c| c.right).collect::<Vec<_>>(),
                    ));
                }
            }
        }
        if !lines.is_empty() {
            blocks.push(lines);
        }
    }
    blocks
        .iter()
        .map(|b| b.join("\n"))
        .collect::<Vec<_>>()
        .join("\n\n")
}

fn underline(s: &str, c: char) -> String {
    std::iter::repeat_n(c, s.chars().count()).collect()
}

/// Rows of cells as aligned columns, two spaces apart; a missing cell is blank.
fn table_lines(rows: &[Vec<Option<String>>], cols: &[usize], right: &[bool]) -> Vec<String> {
    let width = |c: usize| {
        rows.iter()
            .map(|r| r[c].as_deref().map_or(0, |s| s.chars().count()))
            .max()
            .unwrap_or(0)
    };
    let widths: Vec<usize> = cols.iter().map(|&c| width(c)).collect();
    rows.iter()
        .map(|r| {
            let cells: Vec<String> = cols
                .iter()
                .zip(&widths)
                .map(|(&c, &w)| {
                    let s = r[c].as_deref().unwrap_or("");
                    if right[c] {
                        format!("{s:>w$}")
                    } else {
                        format!("{s:<w$}")
                    }
                })
                .collect();
            cells.join("  ").trim_end().to_string()
        })
        .collect()
}

/// The whole page.
pub fn page_text(page: &Page, hide_private: bool) -> String {
    render(page, hide_private, |_, _, t| Some(0..t.chars().count()))
}

/// Section `s`, under its heading.
pub fn section_text(page: &Page, s: usize, hide_private: bool) -> String {
    render(page, hide_private, |_, p, t| {
        (p.section() == Some(s)).then(|| 0..t.chars().count())
    })
}

/// Item `i` of section `s`: "Label: value", a chip list, or a whole table.
pub fn item_text(page: &Page, s: usize, i: usize, hide_private: bool) -> String {
    render(page, hide_private, |_, p, t| {
        (p.item() == Some((s, i))).then(|| 0..t.chars().count())
    })
}

/// A table's row `r` (1 and on; 0 is the header) under the header.
pub fn table_row_text(page: &Page, s: usize, i: usize, r: usize, hide_private: bool) -> String {
    render(page, hide_private, |_, p, t| match p {
        Piece::Cell(ps, pi, pr, _) if (ps, pi) == (s, i) && (pr == 0 || pr == r) => {
            Some(0..t.chars().count())
        }
        _ => None,
    })
}

/// One piece alone: a value, a chip, a cell or a label.
pub fn piece_text(page: &Page, piece: Piece, hide_private: bool) -> String {
    render(page, hide_private, |_, p, t| {
        (p == piece).then(|| 0..t.chars().count())
    })
}

/// The page with every identifying value (a private row's value, chip or table cell) reading
/// [`HIDDEN`], as a copy with the switch on has them: what a published screenshot shows.
pub fn masked(page: &Page) -> Page {
    let mut out = page.clone();
    for sec in &mut out.sections {
        for item in &mut sec.items {
            match item {
                Item::Row(r) if r.private => r.value = r.hidden_value(),
                Item::Row(_) => {}
                Item::Chips(c) => {
                    for chip in c.chips.iter_mut().filter(|c| c.private) {
                        chip.text = HIDDEN.to_string();
                    }
                }
                Item::Table(t) => {
                    let ncols = t.columns.len();
                    for r in 0..t.rows.len() {
                        for c in 0..ncols {
                            if t.is_private(r, c)
                                && let Some(cell) = t.rows[r].get_mut(c)
                            {
                                *cell = HIDDEN.to_string();
                            }
                        }
                    }
                }
            }
        }
    }
    out
}
