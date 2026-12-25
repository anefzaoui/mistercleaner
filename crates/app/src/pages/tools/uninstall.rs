//! Tools > Uninstall (#21): the installed programs, in the reference's layout
//! (docs/spec/uninstall.md). Uninstall starts the selected program's own uninstaller, after a
//! question ([`asking`]); it is off outside test machines until that is proven. The other buttons
//! that would change something are off until each has its own way back.

use std::collections::HashMap;
use std::time::Instant;

use egui::{Id, Key, Rect, Ui, pos2, vec2};

use self::asking::Asking;
use super::parts::{self, Due};
use crate::appicons::Known;
use crate::list::{Command, SortKey};
use crate::metrics::Place;
use crate::pages::custom::size_text;
use crate::pages::table::{self, Col, Rows, Table, px_rect};
use crate::text;
use crate::theme;
use crate::tools::demo;
use crate::tools::reading::{News, Reading, Stands, THREADS};
use crate::tools::uninstall::{Day, Listed, Program};

mod asking;

const COLS: [Col; 5] = [
    Col {
        icon: true,
        ..Col::new("Programs to Remove", 278.0)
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

/// The same once Uninstall works.
const OTHERS_OFF: &str = "Repair, Rename, Delete and saving the list aren't available yet.";

/// Beside an uninstaller that is open, for one that never closes.
const DONT_WAIT: &str = "Don't wait for it";
const DONT_WAIT_SAYS: &str =
    "Another program can be uninstalled then. The uninstaller that is open isn't touched.";

/// What this list leaves out.
const STORE: &str = "Store apps aren't listed here. They are in Debloat > Apps.";

/// Whether this Windows has Store apps, which came with Windows 8.
fn has_store(windows: Option<(u32, u32)>) -> bool {
    windows.is_none_or(|w| w >= (6, 2))
}

struct Item {
    id: usize,
    program: Program,
    /// Where its icon is read from, once its files were looked at.
    icon: Option<Known>,
    /// Shown when the reading ended before it came to them (GENERIC_USES).
    unknown: Known,
}

/// The page's state across frames.
#[derive(Default)]
pub struct State {
    table: table::State,
    items: Vec<Item>,
    /// Where each item stands in `items`, by its number: the table asks for every cell by it.
    places: HashMap<usize, usize>,
    /// The programs the search box lets through and the line above them, worked out again when
    /// the list or the search changes, not in every frame.
    shown: Vec<usize>,
    summary: String,
    /// What couldn't be read, and the places that hold more than is read.
    unread: Vec<String>,
    cut: Vec<&'static str>,
    /// Each program's number for the list, by its own id: it keeps it from one reading to the next.
    numbers: HashMap<String, usize>,
    reading: Option<Reading<Listed, Known>>,
    /// How the last reading stands; none before the first.
    stands: Option<Stands>,
    /// Whether the last reading gave its list; when it ended without, the rows are older.
    told: bool,
    due: Due,
    /// What the search box holds, and what `shown` was worked out for.
    search: String,
    searched: String,
    /// This PC's Windows, asked once.
    windows: Option<(u32, u32)>,
    /// The uninstaller that is asked about, or open.
    asking: Asking,
}

impl State {
    /// Takes in a list of programs: the icon of one that hasn't changed stays with it until its
    /// files are looked at again.
    fn rows(&mut self, listed: Listed) {
        let mut known: HashMap<String, Item> = self
            .items
            .drain(..)
            .map(|i| (i.program.id.clone(), i))
            .collect();
        for program in listed.programs {
            let next = self.numbers.len();
            let id = *self.numbers.entry(program.id.clone()).or_insert(next);
            let icon = known
                .remove(&program.id)
                .filter(|old| old.program.icon == program.icon && old.program.name == program.name)
                .and_then(|old| old.icon);
            let unknown = Known {
                name: program.name.clone(),
                ..Known::default()
            };
            self.items.push(Item {
                id,
                program,
                icon,
                unknown,
            });
        }
        self.places = self
            .items
            .iter()
            .enumerate()
            .map(|(place, i)| (i.id, place))
            .collect();
        self.told = true;
        self.unread = listed.unread;
        self.cut = listed.cut;
        self.narrow();
    }

    fn news(&mut self, news: News<Listed, Known>) {
        match news {
            News::Rows(listed) => self.rows(listed),
            News::Detail(i, icon) => {
                if let Some(item) = self.items.get_mut(i) {
                    item.icon = Some(icon);
                }
            }
        }
    }

    /// Works out what is shown, and the line above it.
    fn narrow(&mut self) {
        self.searched = self.search.clone();
        self.shown = self.found();
        self.summary = self.count();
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
            self.news(n);
        }
        self.stands = Some(stands);
        if stands == Stands::Reading {
            // The limit passes without news to wake the window.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        } else {
            self.reading = None;
            self.summary = self.count();
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        if let Some(made_up) = demo::asked_for() {
            self.made_up(&made_up);
            return;
        }
        let ctx = ctx.clone();
        self.told = false;
        self.reading = Reading::start(&THREADS, Instant::now(), read, move || {
            ctx.request_repaint();
        });
        self.stands = Some(if self.reading.is_some() {
            Stands::Reading
        } else {
            Stands::Late
        });
        self.summary = self.count();
    }

    /// The state `MCL_TOOLS_DEMO` asks for.
    fn made_up(&mut self, which: &str) {
        let (mut listed, mut icons) = demo::uninstall();
        let mut stands = Stands::Done;
        match which {
            "search" => self.search = "example".into(),
            "nomatch" => self.search = "no such program".into(),
            "twice" => {
                let programs = &mut listed.programs;
                if let Some(at) = programs.iter().position(|p| p.name == "Example Chat") {
                    programs[at].whose = Some("for everyone");
                    let mine = Program {
                        id: "mine".into(),
                        whose: Some("for this account"),
                        ..programs[at].clone()
                    };
                    programs.insert(at + 1, mine);
                    icons.insert(at + 1, icons[at].clone());
                }
            }
            "none" => listed.programs.clear(),
            "unread" => {
                listed.programs.clear();
                listed.unread = vec!["HKLM".into(), "HKCU".into()];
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
        for (i, icon) in icons.into_iter().enumerate() {
            self.news(News::Detail(i, icon));
        }
        self.stands = Some(stands);
        if which == "old" {
            (self.told, self.stands) = (false, Some(Stands::Late));
            self.summary = self.count();
        }
        if demo::STARTS.contains(&which)
            && let Some(item) = self.items.get(1)
        {
            self.table.list.sel.set(item.id);
            let program = item.program.clone();
            self.asking.made_up(which, &program);
        }
    }

    /// What is said beside the list of the uninstallers that were started.
    fn says(&self) -> Option<String> {
        self.asking.says(&|gone| {
            let mut programs = self.items.iter().map(|i| &i.program);
            programs.any(|p| p.name == gone.name && p.at != gone.at)
        })
    }

    fn program(&self, id: usize) -> Option<&Program> {
        self.item(id).map(|i| &i.program)
    }

    fn item(&self, id: usize) -> Option<&Item> {
        self.items.get(*self.places.get(&id)?)
    }

    /// The programs the search box lets through: every word of it in the name or the publisher.
    fn found(&self) -> Vec<usize> {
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
    fn message(&self) -> Option<&'static str> {
        if !self.shown.is_empty() {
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
    fn count(&self) -> String {
        let mut s = self.programs();
        let ended = matches!(self.stands, Some(Stands::Late | Stands::Failed));
        if ended && !self.told && !self.items.is_empty() {
            s += ". An older list: it couldn't be read again. Press F5 to try again";
        }
        if !self.unread.is_empty() {
            s += &format!(". Not read: {}", self.unread.join(", "));
        }
        if !self.cut.is_empty() {
            s += &format!(". Only the first 5,000 of: {}", self.cut.join(", "));
        }
        s
    }

    fn programs(&self) -> String {
        if self.items.is_empty() {
            return "Installed programs".into();
        }
        let shown = &self.shown;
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
        s
    }
}

/// The reading itself, on its own thread.
fn read(tell: &dyn Fn(News<Listed, Known>) -> bool) {
    #[cfg(windows)]
    {
        use crate::tools::uninstall;
        let pc = crate::win32::programs::ThisPc;
        let listed = uninstall::programs(&pc);
        for place in &listed.unread {
            tracing::warn!("Uninstall: {place} couldn't be read");
        }
        let programs = listed.programs.clone();
        if !tell(News::Rows(listed)) {
            return;
        }
        for (i, p) in programs.iter().enumerate() {
            if !tell(News::Detail(i, uninstall::icon(p, &pc))) {
                return;
            }
        }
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
            0 => match p.whose {
                Some(whose) => format!("{} ({whose})", p.name),
                None => p.name.clone(),
            },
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
        let item = self.item(id)?;
        match &item.icon {
            Some(icon) => Some(icon),
            // Its own icon comes in a moment.
            None if self.stands == Some(Stands::Reading) => None,
            None => Some(&item.unknown),
        }
    }
}

/// Draws the page in the section's content area `r` (the sub-page list is drawn already).
pub fn uninstall(ui: &mut Ui, r: Rect, st: &mut State) {
    st.update(ui);
    if st.asking.update(ui) {
        st.due.ask();
        ui.ctx().request_repaint();
    }
    let p = Place::new(r);
    let frame = parts::page(ui, r, "uninstall", &st.summary);
    let message = st.message();
    let shown = std::mem::take(&mut st.shown);
    let table = Table {
        id: Id::unique("tools-uninstall"),
        label: "Installed programs",
        area: frame.shrink(1.0),
        head_h: 34.0,
        row_h: 21.0,
        cols: &COLS,
        ids: &shown,
        levels: &[],
        message,
        menu: &[Command::Copy],
        take_keys: false,
        dev: "uninstall",
    };
    // The table borrows the page's rows while it has its own state.
    let mut own = std::mem::take(&mut st.table);
    table::show(ui, &table, st, &mut own);
    st.table = own;
    st.shown = shown;

    // The button and the start behind it are there, and open in a test machine only. This goes, and
    // the constant is set, once the start is proven there.
    const _: () = assert!(
        !crate::abilities::UNINSTALL,
        "the start of an uninstaller isn't proven yet"
    );
    let open = st.asking.is_open();
    let mut offs = vec![("Repair", 141.0), ("Rename", 179.0), ("Delete", 217.0)];
    if open {
        let chosen = st.table.list.sel.ids_in(&st.shown);
        let why = st.asking.off(chosen.len());
        if parts::button(ui, r, "Uninstall", 103.0, why)
            && let Some(program) = chosen.first().and_then(|id| st.program(*id))
        {
            let program = program.clone();
            st.asking.press(ui.ctx(), program);
        }
    } else {
        // Closed, it takes no click at all.
        offs.insert(0, ("Uninstall", 103.0));
    }
    parts::off(ui, r, &offs, if open { OTHERS_OFF } else { OFF });
    let field = Rect::from_min_size(pos2(p.right(879.0), p.y(278.0)), vec2(116.0, 23.0));
    search(ui, field, &mut st.search);
    if st.search != st.searched {
        st.narrow();
        ui.ctx().request_repaint();
    }
    let mut store = 370.0f32;
    let id = Id::unique("tools-news");
    match (open, st.says()) {
        // What just happened may take more lines.
        (true, Some(says)) => {
            let mut end = parts::news(ui, id, r, 314.0, &says);
            if st.asking.waits() {
                end += 7.0;
                if parts::link(ui, r, DONT_WAIT, end, DONT_WAIT_SAYS) {
                    st.asking.dont_wait();
                    st.due.ask();
                    ui.ctx().request_repaint();
                }
                end += 14.0;
            }
            store = store.max(end + 14.0);
        }
        (true, None) => parts::aside(ui, r, 314.0, OTHERS_OFF),
        (false, _) => parts::aside(ui, r, 314.0, OFF),
    }
    #[cfg(windows)]
    if st.windows.is_none() {
        st.windows = crate::win32::windows_numbers();
    }
    if has_store(st.windows) && parts::has_room(ui, r, store, STORE) {
        parts::aside(ui, r, store, STORE);
    }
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
        .text_color(c.panel_text)
        .background_color(c.content_bg)
        .char_limit(200)
        .desired_width(field.width());
    let resp = ui.put(field, edit);
    if s.is_empty() {
        // Drawn here: egui's own hint is too faint to read in the dark theme.
        let at = field.min + vec2(0.0, 1.0);
        text::draw(ui, at, "Search", text::UI, c.panel_dim, c.content_bg);
    }
    let ours = resp.has_focus() || resp.lost_focus();
    if ours && ui.input(|i| i.key_pressed(Key::Escape)) {
        s.clear();
    }
    ui.ctx()
        .accesskit_node_builder(resp.id, |b| b.set_label("Search the installed programs"));
}

#[cfg(test)]
mod tests;
