//! A list's column headers (#111), adapted from Mister Download Manager's: a click on a column's
//! title sorts by it (ascending, descending, unsorted); the title under the pointer is lit, and
//! darker while the mouse button is held on it; the sorted column's header is highlighted, with
//! a chevron at its right edge (pointing up ascending, down descending). The page draws its own
//! titles, in its own places, on the colour each cell returns, so a header nobody touched keeps
//! its pixels.

use egui::{Color32, Id, Rect, Sense, Ui};

use super::ListState;
use super::sort::cycle;
use crate::theme;
use crate::widgets::fill_px;

/// A column's header cell: where it is (the part a click sorts, and that lights), and whether
/// a click sorts by it.
#[derive(Clone, Copy, Debug)]
pub struct Column {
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
}

impl Cell {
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
    let mut cells = Vec::with_capacity(cols.len());
    for (i, col) in cols.iter().enumerate() {
        let mut look = Look::Rest;
        if col.sortable {
            // Not a keyboard stop: a list's headers are reached with the mouse, as Windows' are.
            let resp = ui.interact(col.rect, id.with(("header", i)), Sense::CLICK);
            if resp.clicked() {
                st.sort = cycle(st.sort, i);
            }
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
        });
    }
    st.header_rect = cols.iter().map(|c| c.rect).reduce(|a, b| a.union(b));
    let t = theme::get();
    for cell in &cells {
        if cell.look != Look::Rest || cell.sorted.is_some() {
            fill_px(ui, cell.rect, cell.bg(Color32::TRANSPARENT));
        }
        if let Some(asc) = cell.sorted {
            chevron(ui, cell.rect, asc, t.sort_arrow);
        }
    }
    cells
}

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
