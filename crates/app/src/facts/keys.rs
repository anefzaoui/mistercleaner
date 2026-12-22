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

/// What the keys, or a screen reader, ask of the page.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    /// Fold or open the section.
    Fold(usize),
    /// Follow the row's link, if it has one.
    Open(usize, usize),
    /// Sort table `i` of section `s` by column `c`.
    Sort(usize, usize, usize),
    /// Copy the stop, or its part.
    Copy(usize, Option<usize>),
    /// Open the context menu there.
    Menu(usize, Option<usize>),
    /// Say it afresh.
    Say,
}

impl Place {
    /// Stop `n`, or its part.
    pub fn new(stops: &[Stop], n: usize, part: Option<usize>) -> Place {
        let head = stops[..=n].iter().rposition(|s| s.at == At::Head);
        Place {
            id: stops[n].id,
            part,
            section: stops[head.unwrap_or(n)].id,
            n,
        }
    }

    /// Where the place is among `stops` now: itself, else its section's heading, else what is
    /// there in its stead.
    pub fn find(&self, stops: &[Stop]) -> Option<Place> {
        let at = |id| stops.iter().position(|s| s.id == id);
        if let Some(n) = at(self.id) {
            let part = self.part.filter(|k| *k < stops[n].parts.len());
            return Some(Place::new(stops, n, part));
        }
        let n = at(self.section).unwrap_or(self.n.min(stops.len().checked_sub(1)?));
        Some(Place::new(stops, n, None))
    }

    pub fn index(&self) -> usize {
        self.n
    }

    #[cfg(test)]
    pub fn is_heading(&self) -> bool {
        self.id == self.section
    }
}

/// What Enter does at a stop, or its part.
pub fn enter(stop: &Stop, part: Option<usize>) -> Option<Do> {
    match (stop.at, part) {
        (At::Head, _) => Some(Do::Fold(stop.s)),
        (At::Fact { i }, None) => Some(Do::Open(stop.s, i)),
        (At::Row { i, r: 0 }, Some(c)) => Some(Do::Sort(stop.s, i, c)),
        _ => None,
    }
}
