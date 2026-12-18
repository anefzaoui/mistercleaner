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

