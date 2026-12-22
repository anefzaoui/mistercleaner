//! How the facts view's tables sort (#111): each table keeps the shared list's state for its
//! sort ([`crate::list`]), and the page is drawn and copied with its rows in that order
//! ([`mcl_sysinfo::order`]).

use std::collections::HashMap;

use egui::accesskit::Role;
use egui::{Id, Rect, Ui};
use mcl_sysinfo::order::Orders;
use mcl_sysinfo::{Item, Page, Table};

use crate::list::{self, Cell, ListState, SortKey};

/// Which table of which page: by its section's title (sections come and go as facts arrive) and
/// its place among the tables under that title.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Key {
    page: String,
    section: String,
    nth: usize,
}

/// One table's sort.
#[derive(Default)]
struct Sort {
    list: ListState,
    /// The sorted column by its title, and whether ascending: a column may appear before it
    /// (the cores' load, once read), and the sort waits for a column that is gone for now.
    by: Option<(String, bool)>,
    /// The table last sorted: a live value that changed is sorted again.
    of: Option<Table>,
}

/// Every table's sort, kept while the app runs.
#[derive(Default)]
pub struct Sorts {
    tables: HashMap<Key, Sort>,
    /// This frame's tables, by section and item.
    keys: HashMap<(usize, usize), Key>,
}

/// The cell in row `r` and column `c` as the sort compares it: without a fact it is missing, and
/// in a column of numbers so is one without a number ("empty" among sizes); else its number, or
/// its text.
fn sort_key(t: &Table, r: usize, c: usize) -> SortKey {
    if t.missing(r, c).is_some() {
        return SortKey::Missing;
    }
    match t.sort_key(r, c) {
        Some(n) => SortKey::Num(n),
        None if t.is_numeric(c) => SortKey::Missing,
        None => SortKey::text(t.rows[r].get(c).map_or("", String::as_str)),
    }
}

impl Sort {
    /// The table's rows as its sort shows them.
    fn order(&mut self, t: &Table) -> Vec<usize> {
        self.list.sort = self.by.as_ref().and_then(|(title, asc)| {
            let c = t.columns.iter().position(|c| c.title == *title)?;
            Some((c, *asc))
        });
        if self.list.sort.is_some() && self.of.as_ref() != Some(t) {
            self.list.values_changed();
            self.of = Some(t.clone());
        }
        let own: Vec<usize> = (0..t.rows.len()).collect();
        self.list.sorted(&own, |r, c| sort_key(t, r, c))
    }
}

impl Sorts {
    /// The order each table of `page` is shown in this frame.
    pub fn orders(&mut self, page: &Page) -> Orders {
        self.keys.clear();
        let mut orders = Orders::default();
        let mut seen: HashMap<&str, usize> = HashMap::new();
        for (s, sec) in page.sections.iter().enumerate() {
            for (i, item) in sec.items.iter().enumerate() {
                let Item::Table(t) = item else { continue };
                let nth = seen.entry(&sec.title).or_default();
                let key = Key {
                    page: page.id.clone(),
                    section: sec.title.clone(),
                    nth: *nth,
                };
                *nth += 1;
                let sort = self.tables.entry(key.clone()).or_default();
                orders.set(s, i, sort.order(t));
                self.keys.insert((s, i), key);
            }
        }
        orders
    }

    /// The column table `i` of section `s` is sorted by.
    pub fn column(&self, s: usize, i: usize) -> Option<usize> {
        let sort = self.tables.get(self.keys.get(&(s, i))?)?;
        sort.list.sort.map(|(c, _)| c)
    }

    /// The headers of table `t` (item `i` of section `s`), at `cells`: a click sorts by one.
    /// `ui` is the table's own ([`table_ui`]).
    pub fn headers(
        &mut self,
        ui: &mut Ui,
        id: Id,
        (s, i): (usize, usize),
        t: &Table,
        cells: &[Rect],
    ) -> Vec<Cell> {
        let Some((key, sort)) = self
            .keys
            .get(&(s, i))
            .and_then(|k| Some((k, self.tables.get_mut(k)?)))
        else {
            return Vec::new();
        };
        let columns: Vec<list::Column> = t
            .columns
            .iter()
            .zip(cells)
            .map(|(c, &rect)| list::Column {
                title: &c.title,
                rect,
                sortable: true,
            })
            .collect();
        let before = sort.list.sort;
        let drawn = list::header_cells(ui, id, &columns, &mut sort.list);
        list::dev(ui, &mut sort.list, &dev_name(key), id);
        if sort.list.sort != before {
            sort.by = sort
                .list
                .sort
                .and_then(|(c, asc)| Some((t.columns.get(c)?.title.clone(), asc)));
            ui.ctx().request_repaint();
        }
        drawn
    }
}

/// A table's name for the development switches (`MCL_LIST`): `sysinfo-` and its section's title
/// in lower case with dashes, then `-2` for the section's second table.
fn dev_name(key: &Key) -> String {
    let title = key.section.to_lowercase().replace(' ', "-");
    match key.nth {
        0 => format!("sysinfo-{title}"),
        n => format!("sysinfo-{title}-{}", n + 1),
    }
}

/// Tells screen readers of the table `id` at `rect`, named `label`, and gives the `Ui` its
/// headers and rows are put in, so they are found inside it.
pub fn table_ui(ui: &mut Ui, id: Id, rect: Rect, label: &str, t: &Table) -> Ui {
    ui.interact(rect, id, egui::Sense::hover());
    ui.ctx().accesskit_node_builder(id, |b| {
        b.set_role(Role::Table);
        b.set_label(label);
        b.set_bounds(list::bounds(rect));
        b.set_row_count(t.rows.len());
        b.set_column_count(t.columns.len());
    });
    let clip = ui.clip_rect();
    let mut inside = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .accessibility_parent(id),
    );
    inside.set_clip_rect(clip);
    inside
}

/// Tells screen readers of a table's row `id`, shown at `place` (from 0): each cell after its
/// column's title.
pub fn describe_row(ui: &Ui, id: Id, t: &Table, place: usize) {
    ui.ctx().accesskit_node_builder(id, |b| {
        let cells: Vec<String> = t
            .columns
            .iter()
            .zip(t.rows.get(place).into_iter().flatten())
            .map(|(c, cell)| format!("{}: {cell}", c.title))
            .collect();
        b.set_role(Role::Row);
        b.set_label(cells.join(", "));
        b.set_row_index(place);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tables_switch_name_is_its_sections() {
        let key = |section: &str, nth| Key {
            page: "x".into(),
            section: section.into(),
            nth,
        };
        assert_eq!(dev_name(&key("Cores", 0)), "sysinfo-cores");
        assert_eq!(dev_name(&key("PCI devices", 1)), "sysinfo-pci-devices-2");
    }
}
