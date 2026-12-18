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

/// The thumb's length and its top (from the band's top) for `pos` of `max`: Win32's sizing, the
/// arrows' span times one page of whole rows over all rows, never shorter than a grip.
fn thumb(len: f32, total: f32, page: f32, pos: f32) -> (f32, f32) {
    let span = (len - 2.0 * THICK).max(0.0);
    let length = (span * page / total.max(1.0))
        .floor()
        .clamp(8.0_f32.min(span), span);
    let max = (total - page).max(0.0);
    let start = THICK + ((span - length) * pos / max.max(1.0)).round();
    (length, start)
}

/// What the pointer did to the bar this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bar {
    /// The position moved.
    pub changed: bool,
    /// The bar was pressed (the list takes the keys, as a Windows list does).
    pub pressed: bool,
}

