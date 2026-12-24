//! The second tab of Debloat > Apps (#30): Microsoft Edge, OneDrive, classic Teams and Office's
//! preinstalled apps, which are ordinary programs. Each has its facts and, for the selected one,
//! whether and how it can be removed on this PC, what is lost and the way back.
//!
//! It only describes a removal: nothing here starts one. The code that will has to be the one
//! place that starts a program's own uninstaller (Tools > Uninstall).

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};
use mcl_debloat::programs::{
    Cloud, Facts as Programs, Plan, Removal, Row as Item, State as Stands, Which,
};

use super::super::custom::size_text;
use super::super::heading;
use super::super::table::{self, Col, Rows, Table};
use super::line;
use crate::appicons::{Kind, Known};
use crate::list::{Command, ListState, SortKey};
use crate::text::{self, UI};
use crate::theme;
use crate::widgets as w;

mod demo;
pub(super) mod look;
mod read;

use read::{Facts, Now};

const _: () = assert!(
    !crate::abilities::REMOVE_PROGRAMS,
    "\"Remove...\" starts nothing yet"
);

/// Why "Remove..." is off.
const OFF: &str = "Removing isn't switched on yet: this page only shows what it would do.";

/// The tab's state while the window is open.
pub struct State {
    /// This tab is in front, not the Store apps.
    open: bool,
    facts: Facts,
    /// Each row's number, by what it is: the same after a new reading.
    numbers: HashMap<String, usize>,
    view: View,
    table: table::State,
    /// The row a shot has selected, once.
    pick: Option<usize>,
}

impl Default for State {
    fn default() -> Self {
        State::from(Facts::default())
    }
}

impl State {
    fn from(facts: Facts) -> State {
        // The first row is selected, so its details show.
        let mut table = table::State::default();
        table.list = ListState::first_selected();
        State {
            open: demo::open(),
            facts,
            numbers: HashMap::new(),
            view: View::default(),
            table,
            pick: demo::row(),
        }
    }

    /// Works out the rows again when the facts changed since.
    fn look(&mut self, facts: &Arc<Programs>, measured: bool) {
        let same = self.view.of.as_ref().is_some_and(|f| Arc::ptr_eq(f, facts));
        if same && self.view.measured == measured {
            return;
        }
        let mut now = facts.as_ref().clone();
        if measured && now.onedrive.cloud == Cloud::Counting {
            // The counting ended without an answer.
            now.onedrive.cloud = Cloud::Unread;
        }
        let mut rows = Vec::new();
        for item in now.rows() {
            let next = self.numbers.len();
            let id = *self.numbers.entry(item.key()).or_insert(next);
            rows.push(Row::new(id, item, &now));
        }
        self.view = View {
            of: Some(facts.clone()),
            measured,
            ids: rows.iter().map(|r| r.id).collect(),
            rows,
        };
        self.table.changed();
        if let Some(id) = self.pick.take().and_then(|at| self.view.ids.get(at)) {
            self.table.list = ListState::with(crate::list::Selection::one(*id));
        }
    }
}

/// The rows as they are shown.
#[derive(Default)]
struct View {
    of: Option<Arc<Programs>>,
    measured: bool,
    rows: Vec<Row>,
    ids: Vec<usize>,
}

struct Row {
    id: usize,
    item: Item,
    removal: Removal,
    icon: Known,
}

impl Row {
    fn new(id: usize, item: Item, facts: &Programs) -> Row {
        let icon = Known {
            name: item.name().to_owned(),
            display_icon: item.program.as_ref().and_then(|p| p.icon.clone()),
            kind: match item.which {
                Which::Edge | Which::WebView2 => Kind::Browser,
                Which::Office => Kind::Office,
                _ => Kind::App,
            },
            ..Known::default()
        };
        Row {
            id,
            removal: mcl_debloat::programs::removal(&item, facts),
            item,
            icon,
        }
    }

    /// The text in column `col`: name, state, whose, version, size.
    fn cell(&self, col: usize, measured: bool) -> String {
        let program = self.item.program.as_ref();
        let version = || program.and_then(|p| p.version.clone());
        match (col, program) {
            (0, _) => self.item.name().to_owned(),
            (1, _) => self.item.state.label().to_owned(),
            (_, None) => String::new(),
            (2, Some(p)) => p.scope.label().to_owned(),
            (3, _) => version().unwrap_or_else(|| "Not known".into()),
            (_, Some(p)) => match p.size {
                Some(n) => size_text(n),
                None if !measured => "Measuring...".into(),
                None => "Not known".into(),
            },
        }
    }
}

const COLS: [Col; 5] = [
    Col {
        icon: true,
        fill: true,
        ..Col::new("Name", 260.0)
    },
    Col::new("State", 170.0),
    Col::new("For", 110.0),
    Col::new("Version", 130.0),
    Col {
        right: true,
        ..Col::new("Size", 90.0)
    },
];

impl View {
    fn row(&self, id: usize) -> Option<&Row> {
        self.rows.iter().find(|r| r.id == id)
    }
}

impl Rows for View {
    fn cell(&self, id: usize, col: usize) -> String {
        self.row(id)
            .map_or_else(String::new, |r| r.cell(col, self.measured))
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let Some(row) = self.row(id) else {
            return SortKey::Missing;
        };
        match (col, &row.item.program) {
            (1, _) => SortKey::Num(f64::from(row.item.state as u8)),
            (4, p) => match p.as_ref().and_then(|p| p.size) {
                Some(n) => SortKey::Num(n as f64),
                None => SortKey::Missing,
            },
            (2.., None) => SortKey::Missing,
            _ => SortKey::text(&row.cell(col, self.measured)),
        }
    }

    /// The whole row, as a screen reader says it.
    fn name(&self, id: usize) -> String {
        let Some(row) = self.row(id) else {
            return String::new();
        };
        let [name, state, scope, version, size] =
            std::array::from_fn(|col| row.cell(col, self.measured));
        if row.item.program.is_none() {
            return format!("{name}, {state}");
        }
        format!("{name}, {state}, for: {scope}, version: {version}, size: {size}")
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        self.row(id).map(|r| &r.icon)
    }

    fn dim(&self, id: usize) -> bool {
        self.row(id).is_some_and(|r| r.item.program.is_none())
    }

    /// What a size counts, where that isn't plain.
    fn note(&self, id: usize) -> Option<String> {
        let row = self.row(id)?;
        row.item.program.as_ref()?.size?;
        match row.item.which {
            Which::Edge | Which::WebView2 => Some(
                "Edge and WebView2 share files when their versions are the same: removing one \
                 then frees less."
                    .into(),
            ),
            Which::Office => {
                Some("The size is that of all Office apps installed this way together.".into())
            }
            _ => None,
        }
    }
}

/// The details of a row: each a line, and whether it stands out.
fn details(row: &Row) -> Vec<(String, bool)> {
    match &row.removal {
        Removal::Nothing(why) => vec![((*why).to_owned(), false)],
        Removal::Stays(why) => vec![
            ("Can't be removed here".to_owned(), true),
            ((*why).to_owned(), false),
        ],
        Removal::Offered(plan) => offered(plan),
    }
}

fn offered(plan: &Plan) -> Vec<(String, bool)> {
    let mut out = vec![(
        "Can be removed with its own uninstaller, after a question".to_owned(),
        true,
    )];
    out.extend(plan.warnings.iter().map(|w| (format!("- {w}"), false)));
    out.push((format!("What stays: {}", plan.stays), false));
    out.push((format!("The way back: {}", plan.back), plan.for_good));
    out
}

/// The line under the title.
fn summary(facts: &Programs) -> String {
    let rows = facts.rows();
    let count = |s: &[Stands]| rows.iter().filter(|r| s.contains(&r.state)).count();
    let found = count(&[Stands::Running, Stands::MayRun, Stands::Installed]);
    let mut said = if count(&[Stands::MayRun]) > 0 {
        format!("{found} installed. Which of them run isn't known: the log says why.")
    } else {
        format!(
            "{found} installed, {} running now.",
            count(&[Stands::Running])
        )
    };
    let unread = count(&[Stands::NotKnown]);
    if unread > 0 {
        said = format!("{said} {unread} couldn't be looked for: the log says why.");
    }
    said
}

const TABS: [&str; 2] = ["Store apps", "Edge, OneDrive and others"];
const TAB_H: f32 = 30.0;

/// Draws the Apps page's two tabs at the top of `r`: whether this one is in front, and the room
/// left below them.
pub fn tabs(ui: &mut Ui, r: Rect, st: &mut State) -> (bool, Rect) {
    let c = theme::get();
    let strip = Rect::from_min_size(r.min, vec2(r.width(), TAB_H));
    let mut x = r.min.x + 16.0;
    let mut spots = Vec::new();
    for (i, name) in TABS.into_iter().enumerate() {
        let width = table::measure(ui, name) + 32.0;
        let spot = Rect::from_min_size(pos2(x, r.min.y), vec2(width, TAB_H));
        x += width;
        let id = egui::Id::unique(("debloat-apps-tab", i));
        let resp = ui.interact(spot, id, Sense::click());
        if resp.clicked() {
            st.open = i == 1;
        }
        spots.push((spot, name, resp));
    }
    ui.painter().rect_filled(strip, 0.0, c.tab_off);
    for (i, (spot, name, resp)) in spots.iter().enumerate() {
        let on = st.open == (i == 1);
        resp.widget_info(|| WidgetInfo::selected(accesskit::Role::Tab, true, on, *name));
        let bg = if on { c.content_bg } else { c.tab_off };
        ui.painter().rect_filled(*spot, 0.0, bg);
        if on {
            let top = Rect::from_min_size(spot.min, vec2(spot.width(), 2.0));
            ui.painter().rect_filled(top, 0.0, c.tab_line);
        }
        let at = spot.min + vec2(16.0, 9.0);
        text::draw(ui, at, name, UI, c.tab_text, bg);
        if resp.has_focus() {
            crate::list::focus_mark(ui, spot.shrink(3.0), c.tab_text);
        }
    }
    let rest = Rect::from_min_max(pos2(r.min.x, r.min.y + TAB_H), r.max);
    (st.open, rest)
}

pub fn page(ui: &mut Ui, r: Rect, st: &mut State) {
    let t = theme::get();
    let now = st.facts.now(ui.ctx());
    heading(ui, r, "Edge, OneDrive and Others", "");
    let message = match &now {
        Now::Reading => Some("Looking for these programs..."),
        Now::TimedOut => {
            Some("Windows didn't answer in time. Come back to this page to try again.")
        }
        Now::Failed => {
            Some("Something went wrong inside Mister Cleaner. Come back to this page to try again.")
        }
        Now::Read(facts, measured) => {
            st.look(facts, *measured);
            line(ui, r.min + vec2(16.0, 38.0), &summary(facts), t.text_dim);
            None
        }
    };
    // Room for ten rows; the rest is the details'.
    let frame = Rect::from_min_max(
        r.min + vec2(16.0, 62.0),
        pos2(r.max.x - 16.0, r.min.y + 62.0 + 27.0 + 10.0 * 20.0),
    );
    w::frame(ui, frame);
    let none = View::default();
    let view = if message.is_some() { &none } else { &st.view };
    let table = Table {
        id: egui::Id::unique("debloat-programs"),
        label: "Edge, OneDrive and others",
        area: frame.shrink(1.0),
        head_h: 25.0,
        row_h: 20.0,
        cols: &COLS,
        ids: &view.ids,
        levels: &[],
        message,
        menu: &[Command::Copy],
        take_keys: false,
        dev: "debloat-programs",
    };
    table::show(ui, &table, view, &mut st.table);
    let picked = st.table.list.sel.focus().and_then(|id| view.row(id));
    if let Some(row) = picked {
        let top = pos2(r.min.x + 16.0, frame.max.y + 12.0);
        about(ui, Rect::from_min_max(top, r.max - vec2(16.0, 10.0)), row);
    }
}

/// The selected program: whether and how it can be removed here.
fn about(ui: &mut Ui, r: Rect, row: &Row) {
    let t = theme::get();
    let mut y = r.min.y;
    line(ui, pos2(r.min.x, y), row.item.name(), t.text);
    y += 20.0;
    let offered = matches!(row.removal, Removal::Offered(_));
    // The button's row stays free.
    let end = if offered { r.max.y - 38.0 } else { r.max.y };
    for (words, strong) in details(row) {
        let ink = if strong { t.text } else { t.text_dim };
        for part in table::wrap(ui, &words, r.width()) {
            if y + 14.0 > end {
                return button(ui, r, offered);
            }
            line(ui, pos2(r.min.x, y), &part, ink);
            y += 16.0;
        }
        y += 2.0;
    }
    button(ui, r, offered);
}

/// "Remove...", off, with the reason beside it.
fn button(ui: &mut Ui, r: Rect, offered: bool) {
    if !offered {
        return;
    }
    let spot = Rect::from_min_size(pos2(r.min.x, r.max.y - 30.0), vec2(110.0, 28.0));
    let resp = w::button(ui, spot, "Remove...", false, false);
    ui.ctx()
        .accesskit_node_builder(resp.id, |n| n.set_description(OFF));
    let at = pos2(spot.max.x + 12.0, spot.min.y + 8.0);
    line(ui, at, OFF, theme::get().text_dim);
}

#[cfg(test)]
mod tests;
