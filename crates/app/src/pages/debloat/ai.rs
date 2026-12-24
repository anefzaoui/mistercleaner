//! Debloat > AI features (#31): Copilot, Recall, Click to Do and the like, each with its state on
//! this Windows and what decides it. It only shows them. Its switches come as data later and join
//! the rows by their fixed names (`mcl_debloat::ai::Feature::id`).

use std::sync::Arc;

use egui::{Rect, Ui, pos2, vec2};
use mcl_debloat::ai::{Facts as Ai, Feature, Group, State as Stands};

use super::super::heading;
use super::super::table::{self, Col, Rows, Table};
use super::line;
use crate::appicons::{Kind, Known};
use crate::list::{Command, SortKey};
use crate::theme;
use crate::widgets as w;

mod demo;
mod read;

use read::{Facts, Now};

/// The page's state while the window is open.
#[derive(Default)]
pub struct State {
    facts: Facts,
    view: View,
    table: table::State,
}

/// The rows' numbers start here, in the features' own order; the ones under it are the groups'.
const FIRST: usize = 100;

/// The rows as they are shown.
#[derive(Default)]
struct View {
    of: Option<Arc<Ai>>,
    rows: Vec<(Feature, Known)>,
    ids: Vec<usize>,
    levels: Vec<u8>,
}

impl View {
    fn new(facts: &Arc<Ai>) -> View {
        let mut view = View {
            of: Some(facts.clone()),
            ..View::default()
        };
        let mut last = None;
        for (i, f) in facts.features().into_iter().enumerate() {
            if last != Some(f.group) {
                last = Some(f.group);
                view.ids.push(f.group as usize);
                view.levels.push(0);
            }
            view.ids.push(FIRST + i);
            view.levels.push(1);
            let icon = Known {
                name: f.name.to_owned(),
                // Microsoft's own Store apps all have this publisher.
                package: f.package.map(|p| format!("{p}_8wekyb3d8bbwe")),
                kind: match f.group {
                    Group::Recall | Group::Windows => Kind::SystemTool,
                    Group::Copilot | Group::Apps => Kind::App,
                },
                ..Known::default()
            };
            view.rows.push((f, icon));
        }
        view
    }

    fn row(&self, id: usize) -> Option<&(Feature, Known)> {
        self.rows.get(id.checked_sub(FIRST)?)
    }

    fn heading(&self, id: usize) -> &'static str {
        let group = Group::ALL.into_iter().find(|g| *g as usize == id);
        group.map_or("", Group::label)
    }
}

const COLS: [Col; 3] = [
    Col {
        icon: true,
        fill: true,
        ..Col::new("Name", 260.0)
    },
    Col::new("State", 150.0),
    Col::new("Known from", 200.0),
];

impl Rows for View {
    fn cell(&self, id: usize, col: usize) -> String {
        let Some((f, _)) = self.row(id) else {
            return self.heading(id).to_owned();
        };
        match col {
            0 => f.name,
            1 => f.state.label(),
            _ => f.by,
        }
        .to_owned()
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        match (self.row(id), col) {
            (None, _) => SortKey::Missing,
            (Some((f, _)), 1) => SortKey::Num(f64::from(f.state as u8)),
            _ => SortKey::text(&self.cell(id, col)),
        }
    }

    /// The whole row, as a screen reader says it.
    fn name(&self, id: usize) -> String {
        let Some((f, _)) = self.row(id) else {
            return self.heading(id).to_owned();
        };
        let state = f.state.label();
        format!(
            "{}, state: {state}, known from: {}. {}",
            f.name, f.by, f.what
        )
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        self.row(id).map(|(_, icon)| icon)
    }

    fn dim(&self, id: usize) -> bool {
        self.row(id).is_some_and(|(f, _)| {
            !matches!(
                f.state,
                Stands::Installed | Stands::Available | Stands::DependsOnPc
            )
        })
    }

    fn note(&self, id: usize) -> Option<String> {
        self.row(id).map(|(f, _)| f.what.to_owned())
    }
}

/// The line under the title.
fn summary(view: &View) -> String {
    let count = |of: &[Stands]| {
        let own = view.rows.iter().filter(|(f, _)| of.contains(&f.state));
        own.count()
    };
    let here = count(&[Stands::Installed, Stands::Available]);
    let off = count(&[Stands::Off, Stands::ByPolicy]);
    let unread = count(&[Stands::NotKnown]);
    let maybe = count(&[Stands::DependsOnPc]);
    let not = view.rows.len() - here - off - unread - maybe;
    let mut said = format!("{here} here, {off} off, {not} not on this PC.");
    if maybe > 0 {
        said = format!("{said} {maybe} depend on the PC's speed.");
    }
    if unread > 0 {
        said = format!("{said} {unread} not known: the log says why.");
    }
    said
}

/// What the page says of the hardware.
fn hardware(facts: &Ai) -> &'static str {
    match facts.npu {
        Some(true) => {
            "This PC has a neural processor. Windows doesn't say whether it is fast enough for a \
             Copilot+ PC, which some of these need."
        }
        Some(false) => {
            "Windows lists no neural processor in this PC: what needs a Copilot+ PC can't run."
        }
        None => "Whether this PC has a neural processor couldn't be read.",
    }
}

pub fn page(ui: &mut Ui, r: Rect, st: &mut State) {
    let t = theme::get();
    let now = st.facts.now(ui.ctx());
    heading(ui, r, "AI Features", "");
    let mut below = None;
    let message = match &now {
        Now::Reading => Some("Reading Windows' AI features..."),
        Now::TimedOut => {
            Some("Windows didn't answer in time. Come back to this page to try again.")
        }
        Now::Failed => {
            Some("Something went wrong inside Mister Cleaner. Come back to this page to try again.")
        }
        Now::Read(facts) => {
            if !st.view.of.as_ref().is_some_and(|f| Arc::ptr_eq(f, facts)) {
                st.view = View::new(facts);
                st.table.changed();
            }
            line(ui, r.min + vec2(16.0, 38.0), &summary(&st.view), t.text_dim);
            below = Some(hardware(facts));
            None
        }
    };
    let frame = Rect::from_min_max(
        r.min + vec2(16.0, 62.0),
        pos2(r.max.x - 16.0, r.max.y - 58.0),
    );
    w::frame(ui, frame);
    let none = View::default();
    let view = if message.is_some() { &none } else { &st.view };
    let table = Table {
        id: egui::Id::unique("debloat-ai"),
        label: "AI features",
        area: frame.shrink(1.0),
        head_h: 25.0,
        row_h: 20.0,
        cols: &COLS,
        ids: &view.ids,
        levels: &view.levels,
        message,
        menu: &[Command::Copy],
        take_keys: false,
        dev: "debloat-ai",
    };
    table::show(ui, &table, view, &mut st.table);
    if let Some(hardware) = below {
        let at = |i: f32| pos2(r.min.x + 16.0, r.max.y - 48.0 + 20.0 * i);
        line(ui, at(0.0), hardware, t.text_dim);
        let next = "This page only shows them. Turning them off, with a way back, comes next.";
        line(ui, at(1.0), next, t.text_dim);
    }
}

#[cfg(test)]
mod tests;
