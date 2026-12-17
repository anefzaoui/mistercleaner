//! A text selection across a page's pieces (copy.rs's reading order), as the mouse or Ctrl+A
//! makes it, and the text it copies.

use std::ops::Range;

use crate::copy::{self, Piece};
use crate::model::Page;

/// A place between two characters: piece `piece` (by its index in [`copy::pieces`]), before
/// character `char` (counted in characters, not bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Caret {
    pub piece: usize,
    pub char: usize,
}

impl Caret {
    pub fn new(piece: usize, char: usize) -> Caret {
        Caret { piece, char }
    }
}

/// From where the selection started (`anchor`) to where it is now (`focus`), in either order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Selection {
    pub anchor: Caret,
    pub focus: Caret,
}

impl Selection {
    /// A selection with nothing in it yet, at `at`.
    pub fn at(at: Caret) -> Selection {
        Selection {
            anchor: at,
            focus: at,
        }
    }
