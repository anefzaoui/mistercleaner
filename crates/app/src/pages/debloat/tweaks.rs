//! The page every area's tweaks share (#31 to #37, laid out on #143): the page's tweaks by group,
//! each with its state on this PC, a search and a filter; below them the chosen one, with what it
//! does, what one loses, its warning, each value it changes, and its one switch.
//!
//! A page has no way to switch several at once. Its switch is an act
//! ([`crate::abilities::SWITCH_TWEAKS`]) and is off: the page only reads.

use std::collections::HashMap;
use std::time::Duration;

use egui::{Rect, Ui, pos2, vec2};
use mcl_sysinfo::summary::Got;
use mcl_tweaks::{After, Catalog, Detail, Facts, Kind, Level, PAGES, State as Now, Tweak, Want};

use super::super::heading;
use super::super::sysinfo::{Once, Slot};
use super::super::table::{self, Col, Rows, Table};
use super::{line, search_box};
use crate::appicons::{self, Known};
use crate::list::{Command, Selection, SortKey};
use crate::nav::Page;
use crate::text::{self, UI, UI_BOLD};
use crate::theme;
use crate::widgets as w;

mod demo;
#[cfg(test)]
mod tests;

// The page's switch is drawn off, and starts nothing. Whoever turns the act on puts the button to
// `mcl_tweaks::act::make`, after its question, and asks the constant there too.
const _: () = assert!(
    !crate::abilities::SWITCH_TWEAKS,
    "no button switches a tweak yet"
);

/// How long Windows may take to answer before the page says it didn't.
const LIMIT: Duration = Duration::from_secs(30);

/// Where a page's facts come from: this PC, or made-up ones.
type Read = fn(&[Tweak]) -> Facts;

fn this_pc() -> Read {
    // A test never reads the PC it runs on: it gives its own.
    #[cfg(all(windows, not(test)))]
    {
        crate::win32::tweaks::facts
    }
    #[cfg(any(not(windows), test))]
    {
        |_| Facts::default()
    }
}

/// The tweak pages' state while the window is open.
pub struct State {
    catalog: Catalog,
    read: Read,
    pages: HashMap<&'static str, View>,
}

impl Default for State {
    fn default() -> Self {
        if let Some((catalog, read)) = demo::source() {
            return State::of(catalog, read);
        }
        let catalog = Catalog::shipped().unwrap_or_else(|problems| {
            // A test reads the files on every build, so this is for a build nobody tested.
            for p in &problems {
                tracing::error!("Debloat: a tweak can't be read: {p}");
            }
            Catalog::default()
        });
        State::of(catalog, this_pc())
    }
}

impl State {
    fn of(catalog: Catalog, read: Read) -> State {
        State {
            catalog,
            read,
            pages: HashMap::new(),
        }
    }

    /// Whether page `id` has a tweak to show.
    pub fn has(&self, id: &str) -> bool {
        !self.catalog.page(id).is_empty()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Filter {
    /// What this Windows can have. Those still being read are shown: nobody knows yet.
    ThisPc,
    On,
    All,
}

impl Filter {
    const ALL: [Filter; 3] = [Filter::ThisPc, Filter::On, Filter::All];

    fn label(self) -> &'static str {
        match self {
            Filter::ThisPc => "For this PC",
            Filter::On => "On",
            Filter::All => "All",
        }
    }

    fn takes(self, now: Option<&Now>) -> bool {
        match self {
            Filter::ThisPc => !matches!(now, Some(Now::NotForThis(_))),
            Filter::On => matches!(now, Some(Now::On)),
            Filter::All => true,
        }
    }
}

/// The numbers under this are the groups' headings.
const FIRST_TWEAK: usize = 100;

/// One page: its tweaks and what is known of them.
struct View {
    tweaks: Vec<Tweak>,
    groups: &'static [&'static str],
    icon: Known,
    facts: Once<Facts>,
    /// The window's frame the page was last in: a later one without it, and the next is a new
    /// visit, which reads again.
    drawn: Option<u64>,
    search: String,
    filter: Filter,
    /// Each tweak's state, once read.
    now: Vec<Option<Now>>,
    /// What `now` and the rows were worked out from.
    from: Option<(usize, String, Filter)>,
    ids: Vec<usize>,
    levels: Vec<u8>,
    table: table::State,
    /// The chosen tweak's values, and which tweak and facts they are of.
    details: Vec<Detail>,
    details_of: Option<(usize, usize)>,
    details_table: table::State,
}

impl View {
    fn new(page: Page, catalog: &Catalog) -> View {
        let tweaks: Vec<Tweak> = catalog.page(page.id).into_iter().cloned().collect();
        let groups = PAGES.iter().find(|p| p.id == page.id);
        View {
            now: vec![None; tweaks.len()],
            tweaks,
            groups: groups.map_or(&[], |p| p.groups),
            icon: icon(page.id),
            facts: Once::default(),
            drawn: None,
            search: demo::search(),
            filter: demo::filter(),
            from: None,
            ids: Vec::new(),
            levels: Vec::new(),
            table: table::State::default(),
            details: Vec::new(),
            details_of: None,
            details_table: table::State::default(),
        }
    }

    fn tweak(&self, id: usize) -> Option<(&Tweak, Option<&Now>)> {
        let i = id.checked_sub(FIRST_TWEAK)?;
        Some((self.tweaks.get(i)?, self.now.get(i)?.as_ref()))
    }

    /// Works out the states and the rows again when the facts, the search or the filter changed.
    /// `facts` has its number: 0 while they are read, 1 when that went wrong, with why.
    fn look(&mut self, facts: Result<&Facts, Option<&str>>, number: usize) {
        let from = (number, self.search.clone(), self.filter);
        if self.from.as_ref() == Some(&from) {
            return;
        }
        if self.from.as_ref().map(|f| f.0) != Some(number) {
            let state = |t| match facts {
                Ok(facts) => Some(mcl_tweaks::state(t, facts)),
                Err(why) => why.map(|why| Now::Unread(why.to_owned())),
            };
            self.now = self.tweaks.iter().map(state).collect();
        }
        self.from = Some(from);
        (self.ids, self.levels) = (Vec::new(), Vec::new());
        let mut last = None;
        for (i, t) in self.tweaks.iter().enumerate() {
            if !self.filter.takes(self.now[i].as_ref()) || !t.found(&self.search) {
                continue;
            }
            let group = self.groups.iter().position(|g| *g == t.group);
            if last != group {
                last = group;
                self.ids.push(group.unwrap_or_default());
                self.levels.push(0);
            }
            self.ids.push(FIRST_TWEAK + i);
            self.levels.push(1);
        }
        // The page opens on its first tweak, so what the part below is for shows at once.
        let sel = &mut self.table.list.sel;
        if sel.is_empty()
            && let Some(first) = self.ids.iter().find(|id| **id >= FIRST_TWEAK)
        {
            *sel = Selection::one(*first);
        }
        self.table.changed();
    }

    /// The tweak the part below is about: the focused row, when the list shows it.
    fn chosen(&self) -> Option<usize> {
        let at = self.table.list.sel.focus_in(&self.ids)?;
        let id = self.ids[at];
        (id >= FIRST_TWEAK).then_some(id)
    }

    /// The line under the title: "12 tweaks for this PC, 3 of them on. 4 more aren't for this PC."
    fn summary(&self) -> String {
        if self.now.iter().any(Option::is_none) {
            return count(self.tweaks.len(), "tweak", "tweaks") + ".";
        }
        let of = |f: fn(&Now) -> bool| self.now.iter().flatten().filter(|n| f(n)).count();
        let other = of(|n| matches!(n, Now::NotForThis(_)));
        let on = of(|n| *n == Now::On);
        let here = count(self.tweaks.len() - other, "tweak", "tweaks");
        let on = match on {
            0 => "none of them on".to_owned(),
            n => format!("{n} of them on"),
        };
        let on = match of(|n| matches!(n, Now::Unread(_))) {
            0 => on,
            n => format!("{on}, {n} couldn't be read"),
        };
        let other = match other {
            0 => String::new(),
            1 => " 1 more isn't for this PC.".to_owned(),
            n => format!(" {n} more aren't for this PC."),
        };
        format!("{here} for this PC, {on}.{other}")
    }
}

fn count(n: usize, one: &str, more: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { more })
}

/// The icon of the part of Windows a page is about: Windows' own, from its file; our drawing where
/// this Windows has no such file.
fn icon(page: &str) -> Known {
    let file = match page {
        "performance" => r"System32\perfmon.exe",
        "services" => r"System32\filemgmt.dll",
        "network" => r"System32\ncpa.cpl",
        "security" => r"System32\wscui.cpl",
        "taskbar" | "explorer" => "explorer.exe",
        "desktop" => r"System32\desk.cpl",
        _ => r"ImmersiveControlPanel\SystemSettings.exe",
    };
    let windows = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_owned());
    Known {
        name: format!("Windows, {page}"),
        kind: appicons::Kind::SystemTool,
        display_icon: Some(format!(r"{windows}\{file}")),
        ..Known::default()
    }
}

/// The state in the list's own words.
fn state_text(now: Option<&Now>) -> &'static str {
    match now {
        None => "Reading...",
        Some(Now::On) => "On",
        Some(Now::Off) => "Off",
        Some(Now::Partly) => "Partly on",
        Some(Now::Changed) => "Changed elsewhere",
        Some(Now::Organisation) => "Set by a policy",
        Some(Now::NotForThis(_)) => "Not for this PC",
        Some(Now::Unread(_)) => "Couldn't be read",
    }
}

/// More on a state that needs it, where the reason beside the switch doesn't say it ([`why_not`]).
fn state_note(now: &Now) -> Option<String> {
    Some(match now {
        Now::On | Now::Off | Now::NotForThis(_) | Now::Unread(_) => return None,
        Now::Partly => "Some of what it changes is set, some isn't.".to_owned(),
        Now::Changed => {
            "Something else set this to a value that is neither the tweak's nor Windows' own."
                .to_owned()
        }
        Now::Organisation => {
            "A policy decides this, set by an organisation or by another program.".to_owned()
        }
    })
}

fn level_text(level: Level) -> &'static str {
    match level {
        Level::Safe => "Safe",
        Level::Careful => "Careful",
        Level::Expert => "Expert",
    }
}

fn after_text(after: After) -> &'static str {
    match after {
        After::Nothing => "At once",
        After::Explorer => "Explorer restart",
        After::SignOut => "Sign-out",
        After::Restart => "Restart",
    }
}

/// What a change takes, in a line: its level, its rights, and when it shows.
fn needs(t: &Tweak) -> String {
    let level = match t.level {
        Level::Safe => "Safe: nothing stops working.",
        Level::Careful => "Careful: read what you lose first.",
        Level::Expert => "Expert: only if you know this setting.",
    };
    let admin = if t.admin {
        " Needs an administrator's rights."
    } else {
        ""
    };
    let after = match t.after {
        After::Nothing => " Takes effect at once.",
        After::Explorer => " Takes effect when Windows Explorer starts again.",
        After::SignOut => " Takes effect at the next sign-in.",
        After::Restart => " Takes effect after a restart.",
    };
    format!("{level}{admin}{after}")
}

const COLS: [Col; 4] = [
    Col {
        icon: true,
        fill: true,
        ..Col::new("Tweak", 300.0)
    },
    Col::new("State", 130.0),
    Col::new("Level", 80.0),
    Col::new("Takes effect", 120.0),
];

impl Rows for View {
    fn cell(&self, id: usize, col: usize) -> String {
        let Some((t, now)) = self.tweak(id) else {
            return self.groups.get(id).map_or(String::new(), |g| g.to_string());
        };
        match col {
            0 => t.name.clone(),
            1 => state_text(now).to_owned(),
            2 => level_text(t.level).to_owned(),
            _ => after_text(t.after).to_owned(),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let Some((t, now)) = self.tweak(id) else {
            return SortKey::Missing;
        };
        match col {
            0 => SortKey::text(&t.name),
            1 => SortKey::text(state_text(now)),
            2 => SortKey::Num(f64::from(t.level as u8)),
            _ => SortKey::Num(f64::from(t.after as u8)),
        }
    }

    fn name(&self, id: usize) -> String {
        let Some((t, now)) = self.tweak(id) else {
            return self.cell(id, 0);
        };
        format!(
            "{}, state: {}, level: {}, takes effect: {}",
            t.name,
            state_text(now),
            level_text(t.level),
            after_text(t.after)
        )
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        (id >= FIRST_TWEAK).then_some(&self.icon)
    }

    fn dim(&self, id: usize) -> bool {
        let now = self.tweak(id).and_then(|(_, now)| now);
        matches!(now, Some(Now::NotForThis(_) | Now::Organisation))
    }
}

/// The table of what exactly changes.
struct Details<'a>(&'a [Detail]);

const DETAIL_COLS: [Col; 4] = [
    Col {
        fill: true,
        ..Col::new("What", 300.0)
    },
    Col::new("Now", 140.0),
    Col::new("On", 120.0),
    Col::new("Off (Windows' default)", 150.0),
];

impl Rows for Details<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        let Some(d) = self.0.get(id) else {
            return String::new();
        };
        match col {
            0 if d.policy => format!("{} (a policy)", d.place),
            0 => d.place.clone(),
            1 => d.now.clone(),
            2 => d.on.clone(),
            _ => d.off.clone(),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        SortKey::text(&self.cell(id, col))
    }

    fn name(&self, id: usize) -> String {
        let [what, now, on, off] = std::array::from_fn(|col| self.cell(id, col));
        format!("{what}, now: {now}, on: {on}, off: {off}")
    }
}

/// Draws page `page` in `r`.
pub fn page(ui: &mut Ui, r: Rect, page: Page, st: &mut State) {
    let read = st.read;
    let catalog = &st.catalog;
    let v = st
        .pages
        .entry(page.id)
        .or_insert_with(|| View::new(page, catalog));

    let frame = ui.ctx().cumulative_pass_nr();
    if v.drawn.is_some_and(|last| frame > last + 1) {
        v.facts.forget(LIMIT);
    }
    v.drawn = Some(frame);
    let tweaks = v.tweaks.clone();
    v.facts.start(ui.ctx(), "tweaks", move || read(&tweaks));
    let slot = v.facts.now();
    // What the page says of it, and what each state does.
    let trouble = match slot.got(LIMIT) {
        Got::Reading => {
            // The limit passes without anything else to wake the window.
            ui.ctx().request_repaint_after(Duration::from_secs(1));
            None
        }
        Got::Read(_) => None,
        Got::TimedOut => Some((
            "Windows didn't answer in time. Go to another page for a moment and come back to ask again.",
            "Windows didn't answer in time",
        )),
        Got::Failed => Some((
            "The states couldn't be read: something went wrong inside Mister Cleaner. The log says more.",
            "something went wrong inside Mister Cleaner",
        )),
    };
    let facts = match &slot {
        Slot::Read(facts) => Some(facts.clone()),
        _ => None,
    };
    let number = match &facts {
        Some(facts) => std::sync::Arc::as_ptr(facts) as usize,
        None => usize::from(trouble.is_some()),
    };
    let known = facts.as_deref().ok_or(trouble.map(|(_, why)| why));

    let t = theme::get();
    heading(ui, r, page.label, "");
    let search = Rect::from_min_size(pos2(r.max.x - 216.0, r.min.y + 10.0), vec2(200.0, 24.0));
    search_box(ui, search, "Search this page", &mut v.search);
    let mut x = r.min.x + 16.0;
    for f in Filter::ALL {
        let wide = table::measure(ui, f.label()) + 24.0;
        let at = Rect::from_min_size(pos2(x, r.min.y + 60.0), vec2(wide, 22.0));
        let button = w::button(ui, at, f.label(), v.filter == f, true);
        ui.ctx().accesskit_node_builder(button.id, |n| {
            n.set_toggled((v.filter == f).into());
        });
        if button.clicked() {
            v.filter = f;
        }
        x += wide + 6.0;
    }
    v.look(known, number);
    match trouble {
        Some((words, _)) => line(ui, r.min + vec2(16.0, 38.0), words, t.text),
        None => line(ui, r.min + vec2(16.0, 38.0), &v.summary(), t.text_dim),
    }

    // The list above, the chosen tweak below; a larger window gives the list the more.
    let top = r.min.y + 90.0;
    let bottom = r.max.y - 12.0;
    let below = 300.0_f32.min((bottom - top) * 0.62);
    let upper = Rect::from_min_max(
        pos2(r.min.x + 16.0, top),
        pos2(r.max.x - 16.0, (bottom - below - 8.0).round()),
    );
    let lower = Rect::from_min_max(
        pos2(upper.min.x, upper.max.y + 8.0),
        pos2(upper.max.x, bottom),
    );
    w::frame(ui, upper);
    let message = v.ids.is_empty().then_some(if !v.search.trim().is_empty() {
        "No tweak matches the search."
    } else if v.filter == Filter::On {
        "None of these tweaks is on."
    } else {
        "None of these tweaks is for this PC."
    });
    let mut list = std::mem::take(&mut v.table);
    let shown = Table {
        id: egui::Id::unique(("tweaks", page.id)),
        label: page.label,
        area: upper.shrink(1.0),
        head_h: 25.0,
        row_h: 20.0,
        cols: &COLS,
        ids: &v.ids,
        levels: &v.levels,
        message,
        menu: &[Command::Copy],
        take_keys: false,
        dev: "tweaks",
    };
    table::show(ui, &shown, &*v, &mut list);
    v.table = list;
    w::frame(ui, lower);
    chosen(ui, lower.shrink2(vec2(12.0, 8.0)), v, known, number);
}

/// The chosen tweak, from top to bottom: what it is, what it takes away, its warning, what it
/// changes; the switch comes last, so everything there is to read stands before it.
fn chosen(ui: &mut Ui, r: Rect, v: &mut View, facts: Result<&Facts, Option<&str>>, number: usize) {
    let c = theme::get();
    let Some(id) = v.chosen() else {
        line(
            ui,
            r.min,
            "Pick a tweak to see what it changes.",
            c.text_dim,
        );
        return;
    };
    let Some((t, now)) = v.tweak(id).map(|(t, now)| (t.clone(), now.cloned())) else {
        return;
    };
    let (t, now) = (&t, now.as_ref());
    let mut y = r.min.y;
    let name = text::draw(ui, pos2(r.min.x, y), &t.name, UI_BOLD, c.text, c.content_bg);
    say(ui, name, &t.name);
    y += 20.0;
    let mut part = |ui: &Ui, words: &str, ink| {
        for l in table::wrap(ui, words, r.width()) {
            line(ui, pos2(r.min.x, y), &l, ink);
            y += 16.0;
        }
        y += 2.0;
    };
    part(ui, &t.does, c.text);
    part(ui, &format!("What you lose: {}", t.loses), c.text);
    if let Some(warning) = &t.warning {
        part(ui, &format!("Warning: {warning}"), c.accent);
    }
    part(ui, &needs(t), c.text_dim);
    if let Some(note) = now.and_then(state_note) {
        part(ui, &note, c.text);
    }

    // The switch, at the bottom.
    let (label, want) = match (t.kind, now) {
        (Kind::Protection, _) => ("Turn back on", Want::On),
        (_, Some(Now::On)) => ("Turn off", Want::Off),
        _ => ("Turn on", Want::On),
    };
    let why = why_not(t, facts, want);
    let button = Rect::from_min_size(pos2(r.max.x - 120.0, r.max.y - 28.0), vec2(120.0, 28.0));
    w::button(ui, button, label, true, false);
    let room = r.width() - 120.0 - 16.0;
    let lines = table::wrap(ui, &why, room);
    let first = r.max.y - 14.0 - 8.0 * lines.len() as f32;
    for (i, l) in lines.iter().enumerate() {
        line(ui, pos2(r.min.x, first + 16.0 * i as f32), l, c.text_dim);
    }

    // What is left between is the values' table.
    let area = Rect::from_min_max(pos2(r.min.x, y + 4.0), pos2(r.max.x, r.max.y - 36.0));
    if area.height() < 44.0 {
        return;
    }
    if v.details_of != Some((id, number)) {
        v.details_of = Some((id, number));
        // Without facts, the values are named all the same: only "now" isn't known.
        let none = Facts::default();
        v.details = mcl_tweaks::details(t, facts.unwrap_or(&none));
        if let Err(trouble) = facts {
            let now = trouble.map_or("Reading...", |_| "couldn't be read");
            v.details.iter_mut().for_each(|d| d.now = now.to_owned());
        }
        v.details_table = table::State::default();
    }
    w::frame(ui, area);
    let ids: Vec<usize> = (0..v.details.len()).collect();
    let shown = Table {
        id: egui::Id::unique("tweak-details"),
        label: "What exactly changes",
        area: area.shrink(1.0),
        head_h: 22.0,
        row_h: 18.0,
        cols: &DETAIL_COLS,
        ids: &ids,
        levels: &[],
        message: ids.is_empty().then_some("Nothing on this Windows."),
        menu: &[Command::Copy],
        take_keys: false,
        dev: "tweak-details",
    };
    table::show(ui, &shown, &Details(&v.details), &mut v.details_table);
}

/// What stands beside the switch: why it can't be used.
fn why_not(t: &Tweak, facts: Result<&Facts, Option<&str>>, want: Want) -> String {
    let facts = match facts {
        Ok(facts) => facts,
        Err(None) => return "Its state isn't known yet.".to_owned(),
        Err(Some(why)) => return format!("It couldn't be read: {why}."),
    };
    match mcl_tweaks::plan(t, facts, want) {
        Err(mcl_tweaks::NoPlan::Already) if t.kind == Kind::Protection => {
            "This protection is on. Mister Cleaner never turns one off.".to_owned()
        }
        Err(why) => why.to_string(),
        Ok(_) => {
            "Not switched on yet: this version only shows the state. Switching, with an exact \
                  way back, comes next."
                .to_owned()
        }
    }
}

/// For screen readers: what was drawn at `r`.
fn say(ui: &Ui, r: Rect, words: &str) {
    ui.interact(r, egui::Id::unique(("tweak", words)), egui::Sense::hover())
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words));
}
