//! A list's column headers (#111), adapted from Mister Download Manager's: a click on a column's
//! title sorts by it (ascending, descending, unsorted); the title under the pointer is lit, and
//! darker while the mouse button is held on it; the sorted column's header is highlighted, with
//! a chevron at its right edge (pointing up ascending, down descending). The page draws its own
//! titles, in its own places, on the colour each cell returns, so a header nobody touched keeps
//! its pixels. For screen readers each header that sorts is a column header with its title and
//! its sort; their click sorts, as the mouse's does.

use egui::accesskit::{Action, Role, SortDirection};
use egui::{Color32, Id, Rect, Sense, Ui};

use super::ListState;
use super::sort::cycle;
use crate::theme;
use crate::widgets::fill_px;

/// A column's header cell: its title (for screen readers: the page draws it), where it is (the
/// part a click sorts, and that lights), and whether a click sorts by it.
#[derive(Clone, Copy, Debug)]
pub struct Column<'a> {
    pub title: &'a str,
    pub rect: Rect,
    pub sortable: bool,
}

/// How a header cell looks to the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    Rest,
    /// Under the pointer.
    Hot,
    /// The mouse button held on it.
    Pressed,
}

/// A header cell as drawn this frame.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub rect: Rect,
    pub look: Look,
    /// Sorted by this column: ascending or not.
    pub sorted: Option<bool>,
    /// Right-clicked this frame, for a page whose headers have a menu.
    pub menu: bool,
}

impl Cell {
    /// Whether the cell has a background of its own (sorted, or under the pointer).
    pub fn lit(&self) -> bool {
        self.look != Look::Rest || self.sorted.is_some()
    }

    /// The cell's background, for the title drawn on it: `rest` while it is neither lit nor
    /// sorted.
    pub fn bg(&self, rest: Color32) -> Color32 {
        let t = theme::get();
        match self.look {
            Look::Pressed => t.header_press,
            Look::Hot => t.header_hot,
            Look::Rest if self.sorted.is_some() => t.header_sorted,
            Look::Rest => rest,
        }
    }
}

/// The header of list `id`, with `cols`: sorts `st` on a click, paints each lit or sorted cell's
/// background and the sort chevron, and gives the cells back for the page to draw its titles.
pub fn header(ui: &mut Ui, id: Id, cols: &[Column], st: &mut ListState) -> Vec<Cell> {
    let cells = header_cells(ui, id, cols, st);
    paint_header(ui, &cells);
    cells
}

/// Column `i`'s header's widget id in list `list`.
pub fn header_id(list: Id, i: usize) -> Id {
    list.with(("header", i))
}

/// [`header`] without its painting, for a page that paints its own backgrounds later in the
/// frame, then [`paint_header`] over them.
pub fn header_cells(ui: &mut Ui, id: Id, cols: &[Column], st: &mut ListState) -> Vec<Cell> {
    let mut cells = Vec::with_capacity(cols.len());
    for (i, col) in cols.iter().enumerate() {
        let mut look = Look::Rest;
        let mut menu = false;
        if col.sortable {
            // Not a keyboard stop: a list's headers are reached with the mouse, as Windows' are.
            let resp = ui.interact(col.rect, header_id(id, i), Sense::CLICK);
            if resp.clicked() {
                st.sort = cycle(st.sort, i);
            }
            menu = resp.secondary_clicked();
            look = if resp.is_pointer_button_down_on() {
                Look::Pressed
            } else if resp.hovered() {
                Look::Hot
            } else {
                Look::Rest
            };
            if let Some((c, dev)) = st.dev_header
                && c == i
            {
                look = dev;
            }
        }
        let sorted = st.sort.filter(|(c, _)| *c == i).map(|(_, asc)| asc);
        cells.push(Cell {
            rect: col.rect,
            look,
            sorted,
            menu,
        });
        if col.sortable {
            describe(ui, header_id(id, i), col, sorted);
        }
    }
    st.header_rect = cols.iter().map(|c| c.rect).reduce(|a, b| a.union(b));
    cells
}

/// `r` as a screen reader's node takes it: in points, since egui scales the whole tree to pixels
/// at its root.
pub fn bounds(r: Rect) -> egui::accesskit::Rect {
    egui::accesskit::Rect {
        x0: r.left().into(),
        y0: r.top().into(),
        x1: r.right().into(),
        y1: r.bottom().into(),
    }
}

/// Tells screen readers of header `id`: its title and, sorted by it, which way, before what the
/// table already said of the column.
fn describe(ui: &Ui, id: Id, col: &Column, sorted: Option<bool>) {
    ui.ctx().accesskit_node_builder(id, |b| {
        b.set_role(Role::ColumnHeader);
        b.set_label(col.title);
        b.add_action(Action::Click);
        b.set_bounds(bounds(col.rect));
        if let Some(asc) = sorted {
            let (dir, words) = if asc {
                (SortDirection::Ascending, "sorted ascending")
            } else {
                (SortDirection::Descending, "sorted descending")
            };
            b.set_sort_direction(dir);
            // In words too, for readers that don't tell the direction.
            let words = match b.description() {
                Some(about) => format!("{words}. {about}"),
                None => words.to_string(),
            };
            b.set_description(words);
        }
    });
}

/// Paints the lit and sorted cells' backgrounds and the sort chevron.
pub fn paint_header(ui: &Ui, cells: &[Cell]) {
    let t = theme::get();
    for cell in cells {
        if cell.lit() {
            fill_px(ui, cell.rect, cell.bg(Color32::TRANSPARENT));
        }
        if let Some(asc) = cell.sorted {
            chevron(ui, cell.rect, asc, t.sort_arrow);
        }
    }
}

/// The room the chevron takes at a cell's right edge, with a gap: a title that would reach into
/// it is drawn further left while its column is sorted.
pub const CHEVRON_ROOM: f32 = 14.0;

/// The sort chevron at a cell's right edge, centred on its height: 7 px wide, 4 high, pointing
/// up for ascending.
fn chevron(ui: &Ui, r: Rect, asc: bool, c: Color32) {
    let cx = r.right() - 7.0;
    let top = (r.center().y - 2.0).floor();
    for i in 0..4 {
        let y = top + if asc { i as f32 } else { 3.0 - i as f32 };
        let half = i as f32;
        fill_px(
            ui,
            Rect::from_min_max(
                egui::pos2(cx - half, y),
                egui::pos2(cx + half + 1.0, y + 1.0),
            ),
            c,
        );
    }
}
