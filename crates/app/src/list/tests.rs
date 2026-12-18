//! The list's behaviour, run headless: every interaction a person has with a list (#112), each
//! sent as egui's input events, frame by frame, with no window.

use super::*;
use egui::{Context, PointerButton, RawInput};

/// Rows are 18 px high from y 10; the area is 200 x 190 with a 17 px bar at its right: ten rows
/// in view.
const ROW_H: f32 = 18.0;
const TOP: f32 = 10.0;

