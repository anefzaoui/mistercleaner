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

/// The keys pressed this frame, from `place` in `stops`: where they go, and what they ask. A page
/// up or down goes `page` points; `open` says whether a section is.
pub fn pressed(
    ui: &Ui,
    stops: &[Stop],
    place: Place,
    page: f32,
    open: &dyn Fn(usize) -> bool,
) -> (Option<Place>, Option<Do>) {
    let n = place.n;
    let (stop, part) = (&stops[n], place.part);
    let last = stops.len() - 1;
    let to = |m: usize| {
        // Down a table the column stays.
        let same = matches!((stop.at, stops[m].at),
            (At::Row { i: a, .. }, At::Row { i: b, .. }) if a == b && stop.s == stops[m].s);
        Some(Place::new(stops, m, part.filter(|_| same)))
    };
    let inside = |part| Some(Place::new(stops, n, part));
    let (plain, menu, copy) = ui.input(|i| {
        let menu =
            i.key_pressed(Key::Menu) || (i.key_pressed(Key::F10) && i.modifiers.shift_only());
        let copy = i.events.iter().any(|e| matches!(e, Event::Copy));
        (i.modifiers.is_none(), menu, copy)
    });
    if menu {
        return (inside(part), Some(Do::Menu(n, part)));
    }
    if copy {
        return (None, Some(Do::Copy(n, part)));
    }
    if !plain {
        return (None, None);
    }
    let key = |k| ui.input(|i| i.key_pressed(k));
    if key(Key::ArrowDown) {
        return (to((n + 1).min(last)), None);
    }
    if key(Key::ArrowUp) {
        return (to(n.saturating_sub(1)), None);
    }
    if key(Key::Home) {
        return (to(0), None);
    }
    if key(Key::End) {
        return (to(last), None);
    }
    let y = stop.rect.min.y;
    if key(Key::PageDown) {
        let next = stops.iter().position(|s| s.rect.min.y >= y + page);
        return (to(next.unwrap_or(last)), None);
    }
    if key(Key::PageUp) {
        let before = stops.iter().rposition(|s| s.rect.min.y <= y - page);
        return (to(before.unwrap_or(0)), None);
    }
    let head = stop.at == At::Head;
    if key(Key::ArrowRight) {
        return match part {
            None if head && !open(stop.s) => (inside(None), Some(Do::Fold(stop.s))),
            None if head => (to((n + 1).min(last)), None),
            None if stop.parts.is_empty() => (None, None),
            None => (inside(Some(0)), None),
            Some(k) => (inside(Some((k + 1).min(stop.parts.len() - 1))), None),
        };
    }
    if key(Key::ArrowLeft) {
        return match part {
            Some(k) => (inside(k.checked_sub(1)), None),
            None if head && open(stop.s) => (inside(None), Some(Do::Fold(stop.s))),
            None if head => (None, None),
            None => (
                stops[..n]
                    .iter()
                    .rposition(|s| s.at == At::Head)
                    .and_then(to),
                None,
            ),
        };
    }
    if key(Key::Enter) {
        return (inside(part), enter(stop, part));
    }
    if key(Key::Space) {
        // A button's other key; elsewhere the value is said again, as it is now.
        let act = match enter(stop, part) {
            Some(Do::Open(..)) | None => Do::Say,
            Some(act) => act,
        };
        return (inside(part), Some(act));
    }
    (None, None)
}

/// The scroll that shows `at` (content coordinates) in a view `height` high.
pub fn scrolled_to(scroll: f32, height: f32, at: Rect) -> f32 {
    let (top, bottom) = (at.min.y - 4.0, at.max.y + 4.0);
    if top < scroll || bottom - top > height {
        top.max(0.0)
    } else if bottom > scroll + height {
        bottom - height
    } else {
        scroll
    }
}
