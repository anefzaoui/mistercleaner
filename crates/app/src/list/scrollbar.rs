//! A list's scroll bar in the window's classic look: a 17 px band, an arrow box at each end and
//! a thumb sized as Win32 sizes it. The thumb drags, a click on the track pages, the arrows step,
//! and an arrow or the track held repeats. Its behaviour is adapted from Mister Download
//! Manager's `scrollbar.rs` (same owner, GPL-3.0); its look is Mister Cleaner's own.

use egui::{Pos2, Rect, Response, Sense, Ui, pos2, vec2};

use crate::theme;

