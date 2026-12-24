//! Debloat > Windows components (#30): Windows' optional features and capabilities, by group, each
//! with its state. It only shows them: nothing here turns anything on or off.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Rect, Ui, pos2, vec2};
use mcl_debloat::components::{Components, Group, Item, State as On, Why};

use super::super::custom::count_text;
use super::super::heading;
use super::super::table::{self, Col, Rows, Table};
use super::{SEARCH_W, line, search_box};
use crate::appicons::{Kind, Known, Stock};
use crate::list::{Command, SortKey};
use crate::theme;
use crate::widgets as w;

mod demo;
mod read;

use read::{Facts, Now};

/// The page's state while the window is open.
pub struct State {
    facts: Facts,
    /// Each component's number in the list, by Windows' name for it: the same after a new
    /// reading, so what is selected stays selected.
    numbers: HashMap<String, usize>,
    search: String,
    view: View,
    table: table::State,
}

impl Default for State {
    fn default() -> Self {
        State::from(Facts::default())
    }
}

/// The numbers under this are the groups' headings.
const FIRST_ITEM: usize = 100;

const HINT: &str = "Search components";

impl State {
    fn from(facts: Facts) -> State {
        State {
            facts,
            numbers: HashMap::new(),
            search: demo::search(),
            view: View::default(),
            table: table::State::default(),
        }
    }

    /// Works out the rows again when the list or the search changed since.
    fn look(&mut self, list: &Arc<Components>) {
        let same = self.view.of.as_ref().is_some_and(|a| Arc::ptr_eq(a, list));
        if same && self.view.search == self.search {
            return;
        }
        let mut rows = Vec::new();
        for item in list.items.iter().filter(|i| i.found(&self.search)) {
            // A feature and a capability may share a name.
            let key = format!("{}\n{}", item.kind.label(), item.id);
            let next = FIRST_ITEM + self.numbers.len();
            let id = *self.numbers.entry(key).or_insert(next);
            rows.push(Row::new(id, item));
        }
        self.view = View {
            of: Some(list.clone()),
            search: self.search.clone(),
            rows,
            ..View::default()
        };
        self.view.lay();
        self.table.changed();
    }
}

/// The rows as they are shown, and what they were worked out from.
#[derive(Default)]
struct View {
    of: Option<Arc<Components>>,
    search: String,
    /// By group, then by name; only what the search finds.
    rows: Vec<Row>,
    /// What the table is given: headings and rows by number, their levels, and each row's place.
    ids: Vec<usize>,
    levels: Vec<u8>,
    places: HashMap<usize, usize>,
}

impl View {
    /// Puts each group's heading before its rows.
    fn lay(&mut self) {
        let mut last = None;
        for (i, row) in self.rows.iter().enumerate() {
            if last != Some(row.item.group) {
                last = Some(row.item.group);
                self.ids.push(row.item.group as usize);
                self.levels.push(0);
            }
            self.ids.push(row.id);
            self.levels.push(1);
            self.places.insert(row.id, i);
        }
    }

    fn row(&self, id: usize) -> Option<&Row> {
        self.places.get(&id).map(|i| &self.rows[*i])
    }

    /// A heading's words: "Old components: 3 on, 9 off".
    fn heading(&self, id: usize) -> String {
        let Some(group) = Group::ALL.into_iter().find(|g| *g as usize == id) else {
            return String::new();
        };
        let own = self.rows.iter().map(|r| &r.item);
        let own = own.filter(|i| i.group == group);
        if group == Group::NotHere {
            return format!("{}: {}", group.label(), count_text(own.count() as u64));
        }
        format!("{}: {}", group.label(), counts(own.map(|i| i.state)))
    }
}

/// How many are in each state, those with none left out: "3 on, 9 off, 2 not added".
fn counts(states: impl Iterator<Item = On>) -> String {
    const ORDER: [On; 8] = [
        On::On,
        On::OnAfterRestart,
        On::Partly,
        On::OffAfterRestart,
        On::Off,
        On::Removed,
        On::NotAdded,
        On::NotKnown,
    ];
    let mut n = [0u64; ORDER.len()];
    for s in states {
        if let Some(i) = ORDER.iter().position(|o| *o == s) {
            n[i] += 1;
        }
    }
    let said = ORDER.iter().zip(n).filter(|(_, n)| *n > 0);
    let said = said.map(|(s, n)| {
        // Only its first letter: "removed from this PC".
        let label = s.label();
        let (first, rest) = label.split_at(1);
        format!("{} {}{rest}", count_text(n), first.to_lowercase())
    });
    said.collect::<Vec<_>>().join(", ")
}

const COLS: [Col; 4] = [
    Col {
        icon: true,
        fill: true,
        ..Col::new("Name", 260.0)
    },
    Col::new("State", 130.0),
    Col::new("Kind", 80.0),
    Col::new("Windows' name for it", 260.0),
];

impl Rows for View {
    fn cell(&self, id: usize, col: usize) -> String {
        match self.row(id) {
            Some(row) => row.cell(col).to_owned(),
            None => self.heading(id),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        match (self.row(id), col) {
            (None, _) => SortKey::Missing,
            // In the order of the states, not of their words.
            (Some(row), 1) => SortKey::Num(f64::from(row.item.state as u8)),
            (Some(row), col) => SortKey::text(row.cell(col)),
        }
    }

    /// The whole row, as a screen reader says it.
    fn name(&self, id: usize) -> String {
        let Some(row) = self.row(id) else {
            return self.heading(id);
        };
        let [name, state, kind, own] = std::array::from_fn(|col| row.cell(col));
        let what = row.item.what.map(|w| format!(". {w}")).unwrap_or_default();
        format!("{name}, state: {state}, kind: {kind}, Windows' name: {own}{what}")
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        self.row(id).map(|row| &row.icon)
    }

    fn dim(&self, id: usize) -> bool {
        let quiet = [On::Off, On::Removed, On::NotAdded, On::NotHere];
        self.row(id).is_some_and(|r| quiet.contains(&r.item.state))
    }

    /// What it is, and why it is where it is.
    fn note(&self, id: usize) -> Option<String> {
        let item = &self.row(id)?.item;
        let what = item.what.map(|w| format!("{w}."));
        let needs = item.needs.as_ref().map(|n| format!("Needs {n}."));
        let said: Vec<String> = (what.into_iter().chain(needs))
            .chain(item.why.clone())
            .collect();
        (!said.is_empty()).then(|| said.join(" "))
    }
}

struct Row {
    id: usize,
    item: Item,
    icon: Known,
}

impl Row {
    fn new(id: usize, item: &Item) -> Row {
        Row {
            id,
            item: item.clone(),
            icon: Known {
                name: item.name.clone(),
                // Windows gives a component no icon. The one in its own program or library, where
                // it has one and the file is there; else Windows' printer for the printing parts,
                // and our sign for a part of Windows.
                exe: item.icon.map(str::to_owned),
                stock: (item.group == Group::Print).then_some(Stock::Printer),
                kind: Kind::Component,
                ..Known::default()
            },
        }
    }

    /// The text in column `col`: name, state, kind, Windows' name.
    fn cell(&self, col: usize) -> &str {
        match col {
            0 => &self.item.name,
            1 => self.item.state.label(),
            2 => self.item.kind.label(),
            _ => &self.item.id,
        }
    }
}

/// Why a list isn't there, as the page says it.
fn reason(why: Why) -> &'static str {
    match why {
        Why::Denied => "Windows refused",
        Why::TimedOut => "Windows didn't answer in time",
        Why::Missing => "this Windows has no place to ask",
        Why::Empty => "Windows gave an empty list",
        Why::NoVersion => "Windows' version isn't known",
        Why::Failed => "Windows gave an error, which is in Mister Cleaner's log",
    }
}

/// The line under the title: how many are in which state, and what couldn't be read.
fn summary(c: &Components) -> String {
    let here = c.items.iter().filter(|i| i.state != On::NotHere);
    let mut said = format!("{}.", counts(here.map(|i| i.state)));
    if let Some(why) = c.no_features {
        said = format!(
            "{said} Windows' features couldn't be read: {}.",
            reason(why)
        );
    }
    if let Some(why) = c.no_packages {
        said = format!(
            "{said} The capabilities' states couldn't be read: {}.",
            reason(why)
        );
    }
    if c.restart {
        said = format!("{said} Windows waits for a restart: some may change with it.");
    }
    said
}

/// What the page says in place of a list, in lines; none when there is a list to show.
fn message(now: &Now, view: &View) -> Option<[String; 2]> {
    const AGAIN: &str = "Go to another page for a moment and come back to try again.";
    let said = match now {
        Now::Reading => ["Reading Windows' components...", ""],
        Now::TimedOut => [
            "Windows didn't give the list of its components in time.",
            AGAIN,
        ],
        Now::Failed => [
            "The list couldn't be read: something went wrong inside Mister Cleaner.",
            AGAIN,
        ],
        Now::Read(c) if c.items.is_empty() => {
            let why = c.no_features.map_or("", reason);
            let first = format!("Windows' features couldn't be read: {why}.");
            return Some([first, AGAIN.to_owned()]);
        }
        Now::Read(_) if view.rows.is_empty() => ["No component matches the search.", ""],
        Now::Read(_) => return None,
    };
    Some(said.map(str::to_owned))
}

/// The lines under the list: what the page does, and what it leaves out.
fn below(c: &Components) -> [&'static str; 2] {
    let before = c.build < mcl_debloat::components::FIRST_WITH_CAPABILITIES;
    // Without the version, the line above the list says so.
    let second = if before && c.no_packages.is_none() {
        "Windows gives a component's size only to administrators. Capabilities came with Windows 10."
    } else {
        "Sizes: only administrators get them. Not listed: language parts (in Windows' Settings) \
         and network drivers."
    };
    [
        "This page only shows Windows' components. Turning them on and off, with a way back, \
         comes later.",
        second,
    ]
}

pub fn page(ui: &mut Ui, r: Rect, st: &mut State) {
    let t = theme::get();
    let now = st.facts.now(ui.ctx());
    let list = match &now {
        Now::Read(c) => Some(c.clone()),
        _ => None,
    };
    let listed = list.as_ref().is_some_and(|c| !c.items.is_empty());
    if listed {
        let at = pos2(r.max.x - 16.0 - SEARCH_W, r.min.y + 10.0);
        let search = Rect::from_min_size(at, vec2(SEARCH_W, 24.0));
        search_box(ui, search, HINT, &mut st.search);
    }
    if let Some(c) = &list {
        st.look(c);
    }
    heading(ui, r, "Windows Components", "");
    if let Some(c) = list.as_ref().filter(|_| listed) {
        line(ui, r.min + vec2(16.0, 38.0), &summary(c), t.text_dim);
    }
    let frame = Rect::from_min_max(
        r.min + vec2(16.0, 62.0),
        pos2(r.max.x - 16.0, r.max.y - 58.0),
    );
    w::frame(ui, frame);
    let message = message(&now, &st.view);
    let none = View::default();
    let view = if message.is_some() { &none } else { &st.view };
    let table = Table {
        id: egui::Id::unique("debloat-components"),
        label: "Windows components",
        area: frame.shrink(1.0),
        head_h: 25.0,
        row_h: 20.0,
        cols: &COLS,
        ids: &view.ids,
        levels: &view.levels,
        message: message.as_ref().map(|m| m[0].as_str()),
        menu: &[Command::Copy],
        take_keys: false,
        dev: "debloat-components",
    };
    table::show(ui, &table, view, &mut st.table);
    if let Some([_, more]) = message.as_ref().filter(|m| !m[1].is_empty()) {
        let at = frame.min + vec2(13.0, 25.0 + 1.0 + 8.0 + 18.0);
        line(ui, at, more, t.panel_dim);
    }
    if let Some(c) = list.as_ref().filter(|_| listed) {
        for (i, words) in below(c).into_iter().enumerate() {
            let at = pos2(r.min.x + 16.0, r.max.y - 48.0 + 20.0 * i as f32);
            line(ui, at, words, t.text_dim);
        }
    }
}

#[cfg(test)]
mod tests;
