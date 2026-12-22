//! The keys on a System Info page (#130), with or without a screen reader: the page is one stop
//! for Tab, and while it has the keys Up / Down, Page Up / Page Down and Home / End go from one
//! stop to the next (facts/stops.rs), Left / Right fold a section or go through a row's cells or
//! chips, Enter opens a link, folds or sorts, Ctrl+C copies what the keys are on when no text is
//! selected, and Shift+F10 or the Menu key opens its menu. A press of the mouse moves the place
//! there too; the wheel and the selection by dragging are the page's own (facts.rs).

use egui::{Event, Id, Key, Rect, Ui};

use super::stops::{At, Stop};

/// Where the keys are.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub id: Id,
    /// The chip or cell inside it.
    pub part: Option<usize>,
    /// Its section's heading, and its place among the stops: where to go when it is gone.
    section: Id,
    n: usize,
}
