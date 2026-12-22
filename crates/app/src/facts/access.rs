//! A System Info page for screen readers (#130). The page is a group with its title; in it, from
//! top to bottom, each section's heading is a button that folds it, its facts are the items of a
//! list with the section's name, and a table has its column headers (the shared list's, with
//! their sort) and its rows, each with its cells. What each says is mcl-sysinfo's speak.rs. Facts
//! out of view are told too; of a long table, the rows around the view.
//!
//! Nothing is announced by itself but what the user did (a copy). The values change every
//! second, and some readers speak each change of the thing that has the focus, so that one keeps
//! the words it had when the user came to it ([`Held`]).
//!
//! All of it is made only while a reader listens ([`on`]).

use egui::accesskit::{Action, Node, NodeId, Role};
use egui::{Event, Id, Rect, Ui};
use mcl_sysinfo::speak::{self, Spoken};
use mcl_sysinfo::{Item, Page, Table};

use super::keys::{Do, Place, enter};
use super::stops::{At, Stop};
use crate::list;

/// Whether a screen reader (or another program that asks for the tree) is listening.
pub fn on(ui: &Ui) -> bool {
    ui.ctx().with_accesskit_parents(|_| ()).is_some()
}

/// The words of the thing that has the focus, as they were when it got it.
#[derive(Debug, PartialEq)]
pub struct Held {
    id: Id,
    part: Option<usize>,
    /// What else makes them new: a value that arrived, and the switch for copies.
    missing: bool,
    copies_hide: bool,
    words: Spoken,
}

fn table(page: &Page, s: usize, i: usize) -> Option<&Table> {
    match page.sections.get(s)?.items.get(i)? {
        Item::Table(t) => Some(t),
        _ => None,
    }
}

/// What `stop`, or its part, says.
fn words(page: &Page, stop: &Stop, part: Option<usize>, copies_hide: bool) -> Spoken {
    let sec = &page.sections[stop.s];
    let only = |name: String| Spoken { name, about: None };
    match stop.at {
        At::Head => only(sec.title.clone()),
        At::Fact { i } => match (&sec.items[i], part) {
            (Item::Row(r), _) => speak::row(r, copies_hide),
            (Item::Chips(c), Some(k)) => speak::chip(&c.chips[k], copies_hide),
            (Item::Chips(c), None) => speak::chips(c, copies_hide),
            (Item::Table(_), _) => Spoken::default(),
        },
        At::Row { i, r } => match (table(page, stop.s, i), part) {
            (Some(t), Some(c)) if r > 0 => speak::cell(t, r - 1, c, copies_hide),
            (Some(t), None) if r > 0 => only(speak::table_row(t, r - 1)),
            // A header: sorted, it says so instead (the shared list's words). The table has its section's name.
            (Some(t), Some(c)) => Spoken {
                name: t.columns[c].title.clone(),
                about: t.columns[c].hint.clone(),
            },
            _ => only(sec.title.clone()),
        },
    }
}
