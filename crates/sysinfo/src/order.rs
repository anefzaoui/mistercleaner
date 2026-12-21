//! Tables shown in another order than their page gives them (#111). A page keeps its tables' own
//! order; the app works out how each sorted table's rows are shown and draws and copies the
//! page [`Orders::shown`] gives. A row's identity is its place in its table's own order, so what
//! belongs to a row (its icon, its private cells, the selected text) follows it through a sort.

use std::collections::{BTreeMap, HashMap};

use crate::copy::{self, Piece};
use crate::model::{Item, Page};
use crate::select::{Caret, Selection};

/// How the rows of a page's sorted tables are shown: for a table (its section and item), its
/// rows (by their place in the table's own order) from top to bottom. A table without an entry
/// is in its own order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Orders(BTreeMap<(usize, usize), Vec<usize>>);

impl Orders {
    /// Table `i` of section `s` is shown as `rows`, every one of its rows once.
    pub fn set(&mut self, s: usize, i: usize, rows: Vec<usize>) {
        if rows.is_sorted() {
            self.0.remove(&(s, i));
        } else {
            self.0.insert((s, i), rows);
        }
    }

    /// Whether every table is in its own order.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `page` with its tables' rows as shown.
    pub fn shown(&self, page: &Page) -> Page {
        let mut out = page.clone();
        for (&(s, i), rows) in &self.0 {
            if let Some(Item::Table(t)) = out.sections.get_mut(s).and_then(|x| x.items.get_mut(i)) {
                *t = t.reordered(rows);
            }
        }
        out
    }

    /// The table row at `place` as shown (0 is the header, then the rows), by its own place.
    pub fn own_row(&self, s: usize, i: usize, place: usize) -> usize {
        match self.0.get(&(s, i)) {
            Some(rows) if place > 0 => rows.get(place - 1).map_or(place, |r| r + 1),
            _ => place,
        }
    }

    /// Where the table's own row `row` (0 is the header) is shown.
    pub fn shown_row(&self, s: usize, i: usize, row: usize) -> usize {
        match self.0.get(&(s, i)) {
            Some(rows) if row > 0 => rows
                .iter()
                .position(|r| r + 1 == row)
                .map_or(row, |p| p + 1),
            _ => row,
        }
    }

    /// A piece of the page as shown, as the page's own piece.
    pub fn own(&self, p: Piece) -> Piece {
        match p {
            Piece::Cell(s, i, r, c) => Piece::Cell(s, i, self.own_row(s, i, r), c),
            other => other,
        }
    }

    /// The page's own piece `p`, as a piece of the page as shown.
    pub fn shown_piece(&self, p: Piece) -> Piece {
        match p {
            Piece::Cell(s, i, r, c) => Piece::Cell(s, i, self.shown_row(s, i, r), c),
            other => other,
        }
    }
}

/// A selection with the order the tables had when it was made: what it covers stays the same
/// text when a table is sorted another way, whatever comes to lie between its ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    pub sel: Selection,
    orders: Orders,
}

impl Picked {
    /// `sel`, made on a page shown in `orders`.
    pub fn new(sel: Selection, orders: &Orders) -> Picked {
        Picked {
            sel,
            orders: orders.clone(),
        }
    }

    /// For each piece of `page` (shown in `now`), its place among the pieces when the selection
    /// was made: what [`Selection::range`] takes.
    pub fn places(&self, page: &Page, now: &Orders) -> Vec<usize> {
        let pieces = copy::pieces(page);
        if self.orders == *now {
            return (0..pieces.len()).collect();
        }
        moved(&pieces, now, &self.orders)
    }

    /// The same two ends on the page as shown in `now`, for a selection about to be extended:
    /// it then covers what lies between them there.
    pub fn rebased(&self, page: &Page, now: &Orders) -> Picked {
        if self.orders == *now {
            return self.clone();
        }
        let places = moved(&copy::pieces(page), &self.orders, now);
        let end = |c: Caret| Caret::new(places.get(c.piece).copied().unwrap_or(c.piece), c.char);
        Picked::new(
            Selection {
                anchor: end(self.sel.anchor),
                focus: end(self.sel.focus),
            },
            now,
        )
    }

    /// The selected text of `page` (shown in `now`), in the order shown.
    pub fn text(&self, page: &Page, now: &Orders, hide_private: bool) -> String {
        if self.sel.is_empty() {
            return String::new();
        }
        let places = self.places(page, now);
        copy::render(page, hide_private, |n, _, t| {
            self.sel.range(places[n], t.chars().count())
        })
    }
}

/// For each of `pieces` on a page shown in `from`, its place on the page shown in `to`. The
/// pieces' places don't depend on the order (every row of a table has the same number of them).
fn moved(pieces: &[(Piece, String)], from: &Orders, to: &Orders) -> Vec<usize> {
    let at: HashMap<Piece, usize> = pieces
        .iter()
        .enumerate()
        .map(|(n, (p, _))| (*p, n))
        .collect();
    pieces
        .iter()
        .enumerate()
        .map(|(n, (p, _))| at.get(&to.shown_piece(from.own(*p))).copied().unwrap_or(n))
        .collect()
}
