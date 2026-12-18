//! A list's scroll bar in the window's classic look: a 17 px band, an arrow box at each end and
//! a thumb sized as Win32 sizes it. The thumb drags, a click on the track pages, the arrows step,
//! and an arrow or the track held repeats. Its behaviour is adapted from Mister Download
//! Manager's `scrollbar.rs` (same owner, GPL-3.0); its look is Mister Cleaner's own.

use egui::{Pos2, Rect, Response, Sense, Ui, pos2, vec2};

use crate::theme;

/// The bar's width, and each arrow box's height (SM_CXVSCROLL at 96 DPI).
pub const THICK: f32 = 17.0;

/// A part of the bar, for the one under the pointer or held down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Up,
    Down,
    Thumb,
    Track,
}

