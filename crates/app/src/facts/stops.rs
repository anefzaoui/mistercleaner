//! The places on a page the keys stop at (#130): each section's heading, each fact and each
//! table row, and inside them each chip and each cell. They are the same places a screen reader
//! is told of (facts/access.rs), so both know a place by the same id: by what it is, not by
//! where it is, so it stays with its fact when others come and go, and with its row through a
//! sort.

use std::collections::HashMap;

use egui::{Id, Rect, pos2};
use mcl_sysinfo::order::Orders;
use mcl_sysinfo::{Item, Page};

use super::{HotKind, Layout, fold_key};
use crate::list;

/// What a stop is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    /// The section's heading.
    Head,
    /// A row or a chip list (item `i`).
    Fact { i: usize },
    /// Row `r` of table `i`, as shown: 0 is its headers.
    Row { i: usize, r: usize },
}

/// One stop, where the layout has it (content coordinates).
#[derive(Debug)]
pub struct Stop {
    pub id: Id,
    pub s: usize,
    pub at: At,
    pub rect: Rect,
    /// Its chips' or cells' places.
    pub parts: Vec<Rect>,
}

impl Stop {
    /// Part `k`'s id: a table's header is known by the shared list's own.
    pub fn part_id(&self, k: usize) -> Id {
        match self.at {
            At::Row { r: 0, .. } => list::header_id(self.id, k),
            _ => self.id.with(("part", k)),
        }
    }

    /// Where the stop, or its part, is.
    pub fn place(&self, part: Option<usize>) -> Rect {
        part.and_then(|k| self.parts.get(k))
            .map_or(self.rect, |r| *r)
    }
}

/// Section `s` of `page`'s id; `base` is the page's.
fn section_id(base: Id, page: &Page, s: usize) -> Id {
    base.with(("facts-section", fold_key(page, s)))
}

/// The ids of section `s`'s items, each by its own name; a table's is what its headers and rows
/// go by too.
pub fn item_ids(base: Id, page: &Page, s: usize) -> Vec<Id> {
    let section = section_id(base, page, s);
    // Several of one name: the first, the second...
    let mut seen: HashMap<Option<&str>, usize> = HashMap::new();
    let items = page.sections[s].items.iter();
    items
        .map(|item| {
            let name = match item {
                Item::Row(r) => Some(r.label.as_str()),
                Item::Chips(c) => Some(c.label.as_str()),
                Item::Table(_) => None,
            };
            let nth = seen.entry(name).or_default();
            *nth += 1;
            section.with(("facts-item", name, *nth))
        })
        .collect()
}

/// The stops of `page` as laid out in `l`, from top to bottom.
pub fn stops(base: Id, page: &Page, l: &Layout, orders: &Orders) -> Vec<Stop> {
    let mut out: Vec<Stop> = Vec::with_capacity(l.hots.len());
    // The table the rows that follow belong to: its columns' places.
    let mut columns: &[Rect] = &[];
    // The section's items' ids, from its heading on.
    let mut ids = Vec::new();
    for h in &l.hots {
        let s = h.s;
        let (id, at, rect, parts) = match &h.kind {
            HotKind::Header => {
                ids = item_ids(base, page, s);
                (section_id(base, page, s), At::Head, h.rect, Vec::new())
            }
            HotKind::Row { i, .. } => (ids[*i], At::Fact { i: *i }, h.rect, Vec::new()),
            HotKind::Chip { .. } => {
                // After its list's own.
                if let Some(list) = out.last_mut() {
                    list.parts.push(h.rect);
                }
                continue;
            }
            HotKind::Table { i, cells, .. } => {
                columns = cells;
                let head = cells.iter().copied().reduce(|a, b| a.union(b));
                let at = At::Row { i: *i, r: 0 };
                (ids[*i], at, head.unwrap_or(h.rect), cells.clone())
            }
            HotKind::TableRow { i, r, .. } => {
                let own = orders.own_row(s, *i, *r);
                let id = ids[*i].with(("facts-table-row", own));
                let cell = |c: &Rect| {
                    Rect::from_min_max(pos2(c.min.x, h.rect.min.y), pos2(c.max.x, h.rect.max.y))
                };
                let at = At::Row { i: *i, r: *r };
                (id, at, h.rect, columns.iter().map(cell).collect())
            }
        };
        out.push(Stop {
            id,
            s,
            at,
            rect,
            parts,
        });
    }
    out
}
