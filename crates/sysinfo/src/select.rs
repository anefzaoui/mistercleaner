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

    /// Everything on a page whose pieces are `pieces` (their texts, in order).
    pub fn all<S: AsRef<str>>(pieces: &[S]) -> Selection {
        let last = pieces.len().saturating_sub(1);
        let len = pieces.last().map_or(0, |s| s.as_ref().chars().count());
        Selection {
            anchor: Caret::new(0, 0),
            focus: Caret::new(last, len),
        }
    }

    /// The two ends in reading order.
    pub fn ordered(&self) -> (Caret, Caret) {
        if self.anchor <= self.focus {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.focus
    }
