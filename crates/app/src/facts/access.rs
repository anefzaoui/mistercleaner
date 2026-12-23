//! A System Info page for screen readers (#130). The page is a group with its title; in it, from
//! top to bottom, each section's heading is a button that folds it, its facts are the items of a
//! list with the section's name, and a table has its column headers (the shared list's, with
//! their sort) and its rows, each with its cells. What each says is mcl-sysinfo's speak.rs. Facts
//! out of view are told too; of a long table, the rows around the view.
//!
//! Nothing is announced by itself but what the user did (a copy, a value asked for again). The values change every
//! second, and some readers speak each change of the thing that has the focus, so that one keeps
//! the words it had when the user came to it ([`Held`]), or asked for them again ([`announce`]).
//!
//! All of it is made only while a reader listens ([`on`]).

use egui::accesskit::{Action, Live, Node, NodeId, Role};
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
#[derive(Clone, Debug, PartialEq)]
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

/// The words to hold for the thing that has the focus, given those `held` so far; `again` when
/// the user asks to hear it as it is now.
pub fn hold(
    held: Option<Held>,
    page: &Page,
    stops: &[Stop],
    place: &Place,
    again: bool,
    copies_hide: bool,
) -> Held {
    let stop = &stops[place.index()];
    let missing = match stop.at {
        At::Fact { i } => matches!(&page.sections[stop.s].items[i], Item::Row(r) if r.missing),
        _ => false,
    };
    let (id, part) = (place.id, place.part);
    match held {
        Some(h)
            if !again
                && (h.id, h.part) == (id, part)
                && (h.missing, h.copies_hide) == (missing, copies_hide) =>
        {
            h
        }
        _ => Held {
            id,
            part,
            missing,
            copies_hide,
            words: words(page, stop, part, copies_hide),
        },
    }
}

impl Held {
    /// What it is called: all of it in one sentence.
    pub fn name(&self) -> &str {
        &self.words.name
    }
}

/// How long a sentence said again stays in the tree (seconds): long enough for a reader to fetch.
pub const AGAIN: f64 = 1.0;

/// The value asked for again that is the same as before: its words didn't change, so a reader has
/// nothing new to say. It is announced instead, by a node that wasn't there before and is gone
/// soon after; `id` is another one each time.
pub fn announce(ui: &Ui, (id, view): (Id, Id), name: &str, at: Rect) {
    ui.ctx().register_accesskit_parent(id, view);
    ui.ctx().accesskit_node_builder(id, |b| {
        b.set_role(Role::Label);
        // A label's name is its value.
        b.set_value(name);
        b.set_live(Live::Polite);
        b.set_bounds(list::bounds(at));
    });
}

/// What a reader asked for this frame: to go somewhere (and take the keys there), to show a
/// place, or to act there.
#[derive(Default)]
pub struct Asks {
    pub go: Option<Place>,
    pub show: Option<Rect>,
    pub act: Option<Do>,
}

pub fn asks(ui: &Ui, stops: &[Stop], open: &dyn Fn(usize) -> bool) -> Asks {
    let requests: Vec<(Action, NodeId)> = ui.input(|i| {
        let ask = |e: &Event| match e {
            Event::AccessKitActionRequest(r) => Some((r.action, r.target_node)),
            _ => None,
        };
        i.events.iter().filter_map(ask).collect()
    });
    let mut out = Asks::default();
    for (action, target) in requests {
        let found = stops.iter().enumerate().find_map(|(n, s)| {
            if s.id.accesskit_id() == target {
                return Some((n, None));
            }
            let part = (0..s.parts.len()).find(|k| s.part_id(*k).accesskit_id() == target)?;
            Some((n, Some(part)))
        });
        let Some((n, part)) = found else { continue };
        let stop = &stops[n];
        match action {
            Action::Focus => {
                out.go = Some(Place::new(stops, n, part));
                out.show = Some(stop.place(part));
            }
            Action::ScrollIntoView => out.show = Some(stop.place(part)),
            // A header takes its own click (the shared list's).
            Action::Click if !matches!(stop.at, At::Row { r: 0, .. }) => {
                out.act = enter(stop, part);
            }
            Action::Expand if stop.at == At::Head && !open(stop.s) => {
                out.act = Some(Do::Fold(stop.s));
            }
            Action::Collapse if stop.at == At::Head && open(stop.s) => {
                out.act = Some(Do::Fold(stop.s));
            }
            _ => {}
        }
    }
    out
}

/// What the page's tree is made from.
pub struct Tree<'a> {
    /// The page's widget, which has the keyboard focus.
    pub view: Id,
    pub page: &'a Page,
    pub stops: &'a [Stop],
    /// The scrolled area on screen, and how far it is scrolled.
    pub area: Rect,
    pub scroll: f32,
    pub copies_hide: bool,
    /// The thing that has the focus, while the page has the keys.
    pub held: Option<&'a Held>,
}

/// Makes the page's nodes, before its widgets add theirs (a table's headers): a node's children
/// are read in the order they were made.
pub fn expose(ui: &Ui, t: &Tree, open: &dyn Fn(usize) -> bool) {
    let mut make = Make {
        ctx: ui.ctx(),
        t,
        origin: t.area.min.to_vec2() - egui::vec2(0.0, t.scroll.round()),
        active: None,
    };
    make.ctx.accesskit_node_builder(t.view, |b| {
        b.set_role(Role::Group);
        b.set_label(t.page.title.as_str());
    });
    let mut rest = t.stops;
    while let Some(stop) = rest.first() {
        // The facts up to the next table or section are one list; a table's rows are together.
        let of = |s: &&Stop| match (stop.at, s.at) {
            (At::Fact { .. }, At::Fact { .. }) => true,
            (At::Row { i, .. }, At::Row { i: j, .. }) => i == j && s.s == stop.s,
            _ => false,
        };
        let n = rest.iter().take_while(of).count().max(1);
        let (these, after) = rest.split_at(n);
        match stop.at {
            At::Head => make.heading(stop, open(stop.s)),
            At::Fact { .. } => make.facts(these),
            At::Row { i, .. } => make.table(these, i),
        }
        rest = after;
    }
    if let Some(id) = make.active {
        make.ctx
            .accesskit_node_builder(t.view, |b| b.set_active_descendant(id.accesskit_id()));
    }
}

struct Make<'a> {
    ctx: &'a egui::Context,
    t: &'a Tree<'a>,
    /// From content to screen.
    origin: egui::Vec2,
    /// The node of the thing that has the focus.
    active: Option<Id>,
}

impl Make<'_> {
    /// A node at `at` (content coordinates), and what else `more` says of it.
    fn node(
        &self,
        (id, parent): (Id, Id),
        role: Role,
        words: Spoken,
        at: Rect,
        more: impl FnOnce(&mut Node),
    ) {
        self.ctx.register_accesskit_parent(id, parent);
        self.ctx.accesskit_node_builder(id, |b| {
            b.set_role(role);
            b.set_label(words.name);
            if let Some(about) = words.about {
                b.set_description(about);
            }
            // In points: egui's root node scales the whole tree to the display's pixels.
            b.set_bounds(list::bounds(at.translate(self.origin)));
            more(b);
        });
    }

    /// The node of a stop, or of its part, which a reader can go to and bring into view.
    fn stop(
        &mut self,
        stop: &Stop,
        part: Option<usize>,
        parent: Id,
        role: Role,
        more: impl FnOnce(&mut Node),
    ) {
        let id = part.map_or(stop.id, |k| stop.part_id(k));
        let held = self.t.held.filter(|h| (h.id, h.part) == (stop.id, part));
        if held.is_some() {
            self.active = Some(id);
        }
        let words = held.map_or_else(
            || words(self.t.page, stop, part, self.t.copies_hide),
            |h| h.words.clone(),
        );
        self.node((id, parent), role, words, stop.place(part), |b| {
            // A header is no stop of its own, as in the shared list: its row is.
            if role != Role::ColumnHeader {
                b.add_action(Action::Focus);
            }
            b.add_action(Action::ScrollIntoView);
            more(b);
        });
    }

    fn heading(&mut self, stop: &Stop, open: bool) {
        self.stop(stop, None, self.t.view, Role::Button, |b| {
            b.set_expanded(open);
            b.add_action(Action::Click);
            b.add_action(if open {
                Action::Collapse
            } else {
                Action::Expand
            });
        });
    }

    fn facts(&mut self, facts: &[Stop]) {
        let first = &facts[0];
        let sec = &self.t.page.sections[first.s];
        let list = first.id.with("facts-list");
        let all = facts.iter().map(|s| s.rect).fold(first.rect, Rect::union);
        let named = Spoken {
            name: sec.title.clone(),
            about: None,
        };
        // How many there are is asked of what holds them (Windows' "3 of 7").
        self.node((list, self.t.view), Role::List, named, all, |b| {
            b.set_size_of_set(facts.len());
        });
        for (n, fact) in facts.iter().enumerate() {
            let link = matches!(fact.at, At::Fact { i }
                if matches!(&sec.items[i], Item::Row(r) if r.link.is_some()));
            self.stop(fact, None, list, Role::ListItem, |b| {
                // AccessKit counts from 0.
                b.set_position_in_set(n);
                if !fact.parts.is_empty() {
                    b.set_size_of_set(fact.parts.len());
                }
                if link {
                    b.add_action(Action::Click);
                }
            });
            // A chip list's chips, one by one.
            for k in 0..fact.parts.len() {
                self.stop(fact, Some(k), fact.id, Role::ListItem, |b| {
                    b.set_position_in_set(k);
                });
            }
        }
    }

    /// Table `i`: its headers' row, then its rows (`stops`).
    fn table(&mut self, stops: &[Stop], i: usize) {
        let (head, rows) = (&stops[0], &stops[1..]);
        let Some(t) = table(self.t.page, head.s, i) else {
            return;
        };
        self.stop(head, None, self.t.view, Role::Table, |b| {
            b.set_row_count(t.rows.len());
            b.set_column_count(t.columns.len());
        });
        let all = stops.iter().map(|s| s.rect).fold(head.rect, Rect::union);
        self.ctx.accesskit_node_builder(head.id, |b| {
            b.set_bounds(list::bounds(all.translate(self.origin)));
        });
        for c in 0..head.parts.len() {
            self.stop(head, Some(c), head.id, Role::ColumnHeader, |b| {
                b.set_column_index(c);
            });
        }
        // A long table's rows around the view.
        let row = rows.first().map_or(1.0, |r| r.rect.height());
        let above = ((self.t.scroll - head.rect.max.y) / row).max(0.0) as usize;
        let page = (self.t.area.height() / row).ceil() as usize;
        let reach = list::access::reachable(rows.len(), above.min(rows.len()), page);
        // The row that has the focus stays, wherever the wheel went.
        let held = self.t.held.map(|h| h.id);
        let there = |(r, stop): &(usize, &Stop)| reach.contains(r) || Some(stop.id) == held;
        for (r, stop) in rows.iter().enumerate().filter(there) {
            self.stop(stop, None, head.id, Role::Row, |b| b.set_row_index(r));
            for c in 0..stop.parts.len() {
                self.stop(stop, Some(c), stop.id, Role::Cell, |b| {
                    b.set_row_index(r);
                    b.set_column_index(c);
                });
            }
        }
    }
}
