//! Tools > Uninstall (#21): the installed programs, in the reference's layout
//! (docs/spec/uninstall.md). It only reads: the buttons that would change something are off until
//! each has its own way back.

use std::collections::HashMap;
use std::time::Instant;

use egui::{Id, Key, Rect, Ui, pos2, vec2};

use super::parts::{self, Due};
use crate::appicons::Known;
use crate::list::{Command, SortKey};
use crate::metrics::Place;
use crate::pages::custom::size_text;
use crate::pages::table::{self, Col, Rows, Table, px_rect};
use crate::theme;
use crate::tools::demo;
use crate::tools::reading::{News, Reading, Stands, THREADS};
use crate::tools::uninstall::{Day, Listed, Program};

const COLS: [Col; 5] = [
    Col {
        icon: true,
        ..Col::new("Programs to Remove", 400.0)
    },
    Col::new("Publisher", 200.0),
    Col::new("Install Date", 80.0),
    Col {
        right: true,
        ..Col::new("Size", 80.0)
    },
    Col::new("Version", 160.0),
];

/// Why the buttons beside the list are off.
const OFF: &str = "Not available yet. Mister Cleaner only shows this list for now.";

/// Where the programs are that this list leaves out.
const STORE: &str = "Store apps aren't listed here. They get a page of their own, Debloat > Apps, \
                     in a later version.";

struct Item {
    id: usize,
    program: Program,
}

/// The page's state across frames.
#[derive(Default)]
pub struct State {
    table: table::State,
    items: Vec<Item>,
    unread: Vec<&'static str>,
    /// Each program's number for the list, by its own id: it keeps it from one reading to the next.
    numbers: HashMap<String, usize>,
    reading: Option<Reading<Listed, ()>>,
    /// How the last reading stands; none before the first.
    stands: Option<Stands>,
    due: Due,
    /// What the search box holds.
    search: String,
}

impl State {
    fn rows(&mut self, listed: Listed) {
        self.items.clear();
        for program in listed.programs {
            let next = self.numbers.len();
            let id = *self.numbers.entry(program.id.clone()).or_insert(next);
            self.items.push(Item { id, program });
        }
        self.unread = listed.unread;
        self.table.changed();
    }

    /// Starts a reading when one is due, and takes in what the running one has told.
    fn update(&mut self, ui: &Ui) {
        if self.due.now(ui) && self.reading.is_none() {
            self.start(ui.ctx());
        }
        let Some(reading) = &mut self.reading else {
            return;
        };
        let (news, stands) = reading.look(Instant::now());
        for n in news {
            if let News::Rows(listed) = n {
                self.rows(listed);
            }
        }
        self.stands = Some(stands);
        if stands == Stands::Reading {
            // The limit passes without news to wake the window.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        } else {
            self.reading = None;
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        if let Some(made_up) = demo::asked_for() {
            self.made_up(&made_up);
            return;
        }
        let ctx = ctx.clone();
        self.reading = Reading::start(&THREADS, Instant::now(), read, move || {
            ctx.request_repaint();
        });
        self.stands = Some(if self.reading.is_some() {
            Stands::Reading
        } else {
            Stands::Late
        });
    }

    /// The state `MCL_TOOLS_DEMO` asks for.
    fn made_up(&mut self, which: &str) {
        let mut listed = demo::uninstall();
        let mut stands = Stands::Done;
        match which {
            "search" => self.search = "example".into(),
            "nomatch" => self.search = "no such program".into(),
            "none" => listed.programs.clear(),
            "unread" => {
                listed.programs.clear();
                listed.unread = vec!["HKLM", "HKCU"];
            }
            "reading" => {
                listed.programs.clear();
                stands = Stands::Reading;
            }
            "late" => {
                listed.programs.clear();
                stands = Stands::Late;
            }
            "failed" => {
                listed.programs.clear();
                stands = Stands::Failed;
            }
            _ => {}
        }
        self.rows(listed);
        self.stands = Some(stands);
    }

    fn program(&self, id: usize) -> Option<&Program> {
        self.items.iter().find(|i| i.id == id).map(|i| &i.program)
    }

    /// The programs the search box lets through: every word of it in the name or the publisher.
    fn shown(&self) -> Vec<usize> {
        let search = self.search.to_lowercase();
        let words: Vec<&str> = search.split_whitespace().collect();
        self.items
            .iter()
            .filter(|i| {
                let publisher = i.program.publisher.as_deref().unwrap_or_default();
                let text = format!("{}\n{publisher}", i.program.name).to_lowercase();
                words.iter().all(|w| text.contains(w))
            })
            .map(|i| i.id)
            .collect()
    }

    /// Said in place of the rows when there are none.
    fn message(&self, shown: usize) -> Option<&'static str> {
        if shown > 0 {
            return None;
        }
        if !self.items.is_empty() {
            return Some("No program matches the search.");
        }
        Some(match self.stands {
            None | Some(Stands::Reading) => "Reading the installed programs…",
            Some(Stands::Late) => "Windows didn't answer in time. Press F5 to try again.",
            Some(Stands::Failed) => "The list couldn't be read. Press F5 to try again.",
            Some(Stands::Done) if !self.unread.is_empty() => "Windows didn't give this list.",
            Some(Stands::Done) => "No installed programs found.",
        })
    }

    /// The line above the list: how many programs are shown and what they take together, with how
    /// many of them say it.
    fn summary(&self, shown: &[usize]) -> String {
        if self.items.is_empty() {
            let mut s = String::from("Installed programs");
            if !self.unread.is_empty() {
                s += &format!(". Not read: {}", self.unread.join(", "));
            }
            return s;
        }
        let programs = |n: usize| match n {
            1 => "1 program".to_string(),
            n => format!("{n} programs"),
        };
        let mut s = programs(shown.len());
        if shown.len() < self.items.len() {
            s = format!("{} of {}", shown.len(), programs(self.items.len()));
        }
        let sizes: Vec<u64> = shown
            .iter()
            .filter_map(|id| self.program(*id)?.size)
            .collect();
        if !sizes.is_empty() {
            let total = sizes.iter().fold(0u64, |a, b| a.saturating_add(*b));
            s += &format!(", {}", size_text(total));
            if sizes.len() < shown.len() {
                s += &format!(" in the {} that give a size", sizes.len());
            }
        }
        if !self.unread.is_empty() {
            s += &format!(". Not read: {}", self.unread.join(", "));
        }
        s
    }
}

/// The reading itself, on its own thread.
fn read(tell: &dyn Fn(News<Listed, ()>) -> bool) {
    #[cfg(windows)]
    {
        let listed = crate::tools::uninstall::programs(&crate::win32::programs::ThisPc);
        for place in &listed.unread {
            tracing::warn!("Uninstall: {place} couldn't be read");
        }
        tell(News::Rows(listed));
    }
    // Only Windows has these places.
    #[cfg(not(windows))]
    tell(News::Rows(Listed::default()));
}

/// A version to sort by: each number in it padded, so that 9 comes before 10.
fn version_key(v: &str) -> SortKey {
    let mut padded = String::new();
    let mut digits = String::new();
    for c in v.chars().chain([' ']) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            padded += &format!("{:0>12}", digits.trim_start_matches('0'));
            digits.clear();
        }
        padded.push(c);
    }
    SortKey::text(&padded)
}

fn day_key(d: Day) -> SortKey {
    SortKey::Num(f64::from(d.year) * 10_000.0 + f64::from(d.month) * 100.0 + f64::from(d.day))
}

impl Rows for State {
    fn cell(&self, id: usize, col: usize) -> String {
        let Some(p) = self.program(id) else {
            return String::new();
        };
        match col {
            0 => p.name.clone(),
            1 => p.publisher.clone().unwrap_or_default(),
            2 => p.installed.map(|d| d.to_string()).unwrap_or_default(),
            3 => p.size.map(size_text).unwrap_or_default(),
            _ => p.version.clone().unwrap_or_default(),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let Some(p) = self.program(id) else {
            return SortKey::Missing;
        };
        match col {
            0 => Some(SortKey::text(&p.name)),
            1 => p.publisher.as_deref().map(SortKey::text),
            2 => p.installed.map(day_key),
            3 => p.size.map(|s| SortKey::Num(s as f64)),
            _ => p.version.as_deref().map(version_key),
        }
        .unwrap_or(SortKey::Missing)
    }

    fn name(&self, id: usize) -> String {
        let said = [
            ("", 0),
            ("", 1),
            ("version ", 4),
            ("installed ", 2),
            ("", 3),
        ];
        let parts: Vec<String> = said
            .into_iter()
            .map(|(before, col)| (before, self.cell(id, col)))
            .filter(|(_, cell)| !cell.is_empty())
            .map(|(before, cell)| format!("{before}{cell}"))
            .collect();
        parts.join(", ")
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        self.program(id).map(|p| &p.icon)
    }
}

/// Draws the page in the section's content area `r` (the sub-page list is drawn already).
pub fn uninstall(ui: &mut Ui, r: Rect, st: &mut State) {
    st.update(ui);
    let p = Place::new(r);
    let shown = st.shown();
    let frame = parts::page(ui, r, "uninstall", &st.summary(&shown));
    let table = Table {
        id: Id::unique("tools-uninstall"),
        label: "Installed programs",
        area: frame.shrink(1.0),
        head_h: 34.0,
        row_h: 21.0,
        cols: &COLS,
        ids: &shown,
        levels: &[],
        message: st.message(shown.len()),
        menu: &[Command::Copy],
        take_keys: false,
        dev: "uninstall",
    };
    // The table borrows the page's rows while it has its own state.
    let mut own = std::mem::take(&mut st.table);
    table::show(ui, &table, st, &mut own);
    st.table = own;

    let buttons = [
        ("Uninstall", 103.0),
        ("Repair", 141.0),
        ("Rename", 179.0),
        ("Delete", 217.0),
    ];
    parts::off(ui, r, &buttons, OFF);
    let field = Rect::from_min_size(pos2(p.right(879.0), p.y(278.0)), vec2(116.0, 23.0));
    search(ui, field, &mut st.search);
    parts::aside(ui, r, 314.0, OFF);
    parts::aside(ui, r, 370.0, STORE);
}

/// The search box: the list narrows as one types; Escape empties it.
fn search(ui: &mut Ui, r: Rect, s: &mut String) {
    let c = theme::get();
    px_rect(ui, r, c.panel_border);
    px_rect(ui, r.shrink(1.0), c.content_bg);
    // The lens, drawn: a ring and its handle.
    let ink = egui::Stroke::new(1.5, c.panel_dim);
    let middle = r.left_center() + vec2(10.0, -1.0);
    ui.painter().circle_stroke(middle, 4.0, ink);
    ui.painter()
        .line_segment([middle + vec2(3.0, 3.0), middle + vec2(6.0, 6.0)], ink);
    let field = Rect::from_min_max(r.min + vec2(20.0, 3.0), r.max - vec2(3.0, 2.0));
    let edit = egui::TextEdit::singleline(s)
        .id(Id::unique("uninstall-search"))
        .font(crate::widgets::font(12.0))
        .frame(egui::Frame::NONE)
        .hint_text("Search")
        .text_color(c.panel_text)
        .background_color(c.content_bg)
        .char_limit(200)
        .desired_width(field.width());
    let resp = ui.put(field, edit);
    if resp.has_focus() || resp.lost_focus() {
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            s.clear();
        }
    }
    ui.ctx()
        .accesskit_node_builder(resp.id, |b| b.set_label("Search the installed programs"));
}

#[cfg(test)]
mod tests;
