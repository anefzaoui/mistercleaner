//! Debloat (#143, docs/debloat.md): 13 pages. Apps lists this account's Store apps (#30) and
//! can remove the ticked ones, after a question, where that is open yet (work.rs). The other pages
//! say what they will hold until each is built.
//!
//! The section follows Mister Cleaner's own design, as System Info does: no reference has it.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use egui::{Color32, Pos2, Rect, Ui, pos2, vec2};
use mcl_debloat::apps::{App, Apps, Group, NoList, Size, Total, totals};

use super::custom::{count_text, size_text};
use super::table::{self, Col, Rows, Table};
use super::{heading, subnav};
use crate::appicons::{Kind, Known};
use crate::list::{Command, SortKey};
use crate::nav::{DEBLOAT, Section};
use crate::text::{self, UI};
use crate::theme;
use crate::widgets as w;

mod demo;
mod question;
mod read;
mod removed;
mod removing;
mod words;
mod work;

use read::{Facts, Now};
use removing::{Removing, Way};

/// The section's state while the window is open.
pub struct State {
    facts: Facts,
    /// Each app's number in the list, by its package's full name: the same after a new reading,
    /// so what is selected stays selected.
    numbers: HashMap<String, usize>,
    search: String,
    view: View,
    table: table::State,
    /// Made when the page is first shown: it asks what this computer is.
    removing: Option<Removing>,
}

impl Default for State {
    fn default() -> Self {
        State::from(Facts::default())
    }
}

/// The numbers under this are the groups' headings.
const FIRST_APP: usize = 100;

impl State {
    fn from(facts: Facts) -> State {
        State {
            facts,
            numbers: HashMap::new(),
            search: demo::search(),
            view: View::default(),
            table: table::State::default(),
            removing: None,
        }
    }

    fn number(&mut self, full_name: &str) -> usize {
        let next = FIRST_APP + self.numbers.len();
        *self.numbers.entry(full_name.to_owned()).or_insert(next)
    }

    /// Works out the rows again when the list, a size or the search changed since.
    fn look(&mut self, apps: &Arc<Result<Apps, NoList>>) {
        let from = (self.facts.sizes_changed(), self.search.clone());
        let same = self.view.of.as_ref().is_some_and(|a| Arc::ptr_eq(a, apps));
        if same && self.view.from == from {
            return;
        }
        let Ok(list) = apps.as_ref() else {
            self.view = View::default();
            return;
        };
        let mut rows = Vec::new();
        let mut all = Total::default();
        for app in &list.apps {
            let size = self.facts.size(&app.package.full_name);
            all.add(size);
            if app.found(&self.search) {
                rows.push(Row::new(
                    self.number(&app.package.full_name),
                    app,
                    size,
                    demo::icon(app.name()),
                ));
            }
        }
        let shown = rows.iter().map(|r| (&r.app, r.size));
        let groups = totals(shown);
        self.view = View {
            of: Some(apps.clone()),
            from,
            rows,
            groups,
            all,
            parts: list.parts,
            unread: list.unread,
            boxes: self.view.boxes,
            ..View::default()
        };
        self.view.lay();
        self.table.changed();
    }
}

/// The rows as they are shown, and what they were worked out from.
#[derive(Default)]
struct View {
    of: Option<Arc<Result<Apps, NoList>>>,
    from: (u64, String),
    /// By group, then by name; only what the search finds.
    rows: Vec<Row>,
    /// The totals of the apps shown.
    groups: HashMap<Group, Total>,
    /// The total of every app.
    all: Total,
    parts: usize,
    unread: usize,
    /// What the table is given: headings and rows by number, their levels, and each row's place.
    ids: Vec<usize>,
    levels: Vec<u8>,
    places: HashMap<usize, usize>,
    /// The rows have boxes; the full names of the ticked apps.
    boxes: bool,
    ticked: BTreeSet<String>,
}

impl View {
    /// Puts each group's heading before its rows.
    fn lay(&mut self) {
        let mut last = None;
        for (i, row) in self.rows.iter().enumerate() {
            if last != Some(row.app.group) {
                last = Some(row.app.group);
                self.ids.push(row.app.group as usize);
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

    /// The fact in the table's column `col`; none for the boxes'.
    fn fact(&self, col: usize) -> Option<usize> {
        col.checked_sub(usize::from(self.boxes))
    }

    /// Why a row has no box among rows with boxes.
    fn stays(&self, row: &Row) -> Option<&'static str> {
        let why = row.app.removable().err().filter(|_| self.boxes)?;
        Some(why.why())
    }

    /// A heading's words: "Games: 3 apps, 604 MB".
    fn heading(&self, id: usize) -> String {
        let Some(group) = Group::ALL.into_iter().find(|g| *g as usize == id) else {
            return String::new();
        };
        let total = self.groups.get(&group).copied().unwrap_or_default();
        format!("{}: {}", group.label(), total_text(&total))
    }
}

/// The first is the boxes', left out where nothing can be ticked.
const COLS: [Col; 6] = [
    Col::new("", table::BOX_COL),
    Col {
        icon: true,
        fill: true,
        ..Col::new("Name", 260.0)
    },
    Col::new("Publisher", 130.0),
    Col::new("Version", 105.0),
    Col::new("Installed", 80.0),
    Col {
        right: true,
        ..Col::new("Size", 80.0)
    },
];

impl Rows for View {
    fn cell(&self, id: usize, col: usize) -> String {
        match (self.row(id), self.fact(col)) {
            (Some(row), Some(col)) => row.cell(col),
            (Some(_), None) => String::new(),
            (None, _) => self.heading(id),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        match (self.row(id), self.fact(col)) {
            (Some(row), Some(col)) => row.key(col),
            _ => SortKey::Missing,
        }
    }

    fn boxes(&self) -> Option<bool> {
        self.boxes.then_some(false)
    }

    /// Nobody wants all their apps gone: there is no box for that.
    fn all_box(&self) -> bool {
        false
    }

    fn has_box(&self, id: usize) -> bool {
        self.row(id).is_some_and(|r| r.app.removable().is_ok())
    }

    fn ticked(&self, id: usize) -> bool {
        self.row(id)
            .is_some_and(|r| self.ticked.contains(&r.app.package.full_name))
    }

    /// The whole row, as a screen reader says it.
    fn name(&self, id: usize) -> String {
        let Some(row) = self.row(id) else {
            return self.heading(id);
        };
        let [name, publisher, version, installed, size] = std::array::from_fn(|col| row.cell(col));
        let size = match row.size {
            Size::Entry(n) => format!("{}, {ELSEWHERE}", size_text(n)),
            _ => size,
        };
        let stays = match self.stays(row) {
            Some(why) => format!(". Can't be removed here. {why}"),
            None => String::new(),
        };
        format!(
            "{name}, publisher: {publisher}, version: {version}, installed: {installed}, size: {size}{stays}"
        )
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        self.row(id).map(|row| &row.icon)
    }

    fn dim(&self, id: usize) -> bool {
        self.row(id).is_some_and(|r| r.app.group == Group::Needed)
    }

    /// The package's name: what other debloaters and Windows' own commands call the app.
    fn note(&self, id: usize) -> Option<String> {
        self.row(id).map(|row| {
            let package = format!("Package: {}", row.app.package.name);
            let package = match row.size {
                Size::Entry(n) => format!("{package}. {}, {ELSEWHERE}.", size_text(n)),
                _ => package,
            };
            match self.stays(row) {
                Some(why) => format!("Can't be removed here. {why} {package}"),
                None => package,
            }
        })
    }
}

/// Said after the size of what is there of an app like that ([`Size::Entry`]).
const ELSEWHERE: &str = "only its entry in Windows; the program is installed elsewhere";

struct Row {
    id: usize,
    app: App,
    size: Size,
    icon: Known,
}

impl Row {
    fn new(id: usize, app: &App, size: Size, made_up: Option<String>) -> Row {
        let icon = Known {
            name: app.name().to_owned(),
            // Only where the package has no icon of its own.
            kind: match app.group {
                Group::Games => Kind::GameLauncher,
                Group::Codecs => Kind::MediaPlayer,
                Group::Needed => Kind::SystemTool,
                _ => Kind::App,
            },
            package: made_up.is_none().then(|| app.package.full_name.clone()),
            display_icon: made_up,
            ..Known::default()
        };
        Row {
            id,
            app: app.clone(),
            size,
            icon,
        }
    }

    /// What column `col` sorts by; a fact that isn't known comes last.
    fn key(&self, col: usize) -> SortKey {
        let p = &self.app.package;
        match col {
            0 => SortKey::text(self.app.name()),
            1 => self.app.publisher().map_or(SortKey::Missing, SortKey::text),
            2 => {
                // Each part at one length, so 1.9 comes before 1.10; a number can't hold all four.
                let parts = p.version.map(|n| format!("{n:05}"));
                SortKey::text(&parts.join("."))
            }
            3 => match &p.installed {
                Some((when, _)) => SortKey::Num(*when as f64),
                None => SortKey::Missing,
            },
            _ => match self.size.bytes() {
                Some(n) => SortKey::Num(n as f64),
                None => SortKey::Missing,
            },
        }
    }

    /// The text in column `col`: name, publisher, version, date, size.
    fn cell(&self, col: usize) -> String {
        let date = self.app.package.installed.as_ref();
        match col {
            0 => self.app.name().to_owned(),
            1 => self.app.publisher().unwrap_or("Not given").to_owned(),
            2 => self.app.version(),
            3 => date.map_or("Not given", |(_, day)| day).to_owned(),
            _ => match self.size {
                Size::Measuring => "Measuring...".to_owned(),
                Size::Bytes(n) => size_text(n),
                Size::Entry(_) => "Elsewhere".to_owned(),
                Size::Unknown => "Not known".to_owned(),
            },
        }
    }
}

/// "17 apps", "1 app".
fn apps_text(n: usize) -> String {
    match n {
        1 => "1 app".to_owned(),
        n => format!("{} apps", count_text(n as u64)),
    }
}

/// A total with its size: "4 apps, 230 MB"; while some aren't measured, "at least".
fn total_text(t: &Total) -> String {
    let apps = apps_text(t.apps);
    if t.apps == 0 || t.measuring + t.unknown == t.apps {
        let why = if t.measuring > 0 {
            ", measuring their sizes"
        } else {
            ""
        };
        return format!("{apps}{why}");
    }
    let at_least = if t.measuring + t.unknown > 0 {
        "at least "
    } else {
        ""
    };
    format!("{apps}, {at_least}{}", size_text(t.bytes))
}

/// The line under the title.
fn summary(v: &View) -> String {
    let parts = match v.parts {
        0 => String::new(),
        1 => ". Not listed: 1 library or language part that apps use".to_owned(),
        n => format!(
            ". Not listed: {} libraries and language parts that apps use",
            count_text(n as u64)
        ),
    };
    let unread = match v.unread {
        0 => String::new(),
        1 => ". 1 more couldn't be read".to_owned(),
        n => format!(". {} more couldn't be read", count_text(n as u64)),
    };
    format!("{}{parts}{unread}.", total_text(&v.all))
}

/// What the page says in place of a list, in lines; none when there is a list to show.
fn message(now: &Now, view: &View) -> Option<[&'static str; 2]> {
    Some(match now {
        Now::Reading => ["Reading the list of apps...", ""],
        Now::TimedOut => [
            "Windows didn't give the list of apps in time.",
            "Go to another page for a moment and come back to ask again.",
        ],
        Now::Failed => [
            "The list of apps couldn't be read: something went wrong inside Mister Cleaner.",
            "Go to another page for a moment and come back to try again.",
        ],
        Now::Apps(list) => match list.as_ref() {
            Err(NoList::NoStore) => [
                "This Windows has no Store apps, so there is nothing to list here.",
                "They came with Windows 8. Installed programs are in Tools > Uninstall.",
            ],
            Err(NoList::Failed(_)) => [
                "Windows refused to give the list of apps, or couldn't.",
                "The reason it gave is in Mister Cleaner's log.",
            ],
            Ok(apps) if apps.apps.is_empty() && apps.unread > 0 => [
                "Windows has apps for this account, but none could be read.",
                "The reason it gave is in Mister Cleaner's log.",
            ],
            Ok(apps) if apps.apps.is_empty() => ["No Store app is installed for this account.", ""],
            Ok(_) if view.rows.is_empty() => ["No app matches the search.", ""],
            Ok(_) => return None,
        },
    })
}

/// Whose apps these are, when they aren't those of the person signed in.
fn other_account(now: &Now) -> Option<String> {
    let Now::Apps(list) = now else { return None };
    let (ours, desktop) = list.as_ref().as_ref().ok()?.account.as_ref()?;
    Some(format!(
        "Mister Cleaner runs as {ours}, so these are the apps of {ours}, not of {desktop}, who is \
         signed in. Start it as {desktop} to remove apps."
    ))
}

/// Draws the section; returns a newly picked page.
pub fn debloat(ui: &mut Ui, r: Rect, page: usize, st: &mut State) -> Option<usize> {
    let (picked, body) = subnav(ui, r, Section::Debloat, page);
    let pg = DEBLOAT[picked.unwrap_or(page)];
    match soon(pg.id) {
        None => apps_page(ui, body, st),
        Some(lines) => {
            let t = theme::get();
            heading(ui, body, pg.label, "");
            line(
                ui,
                body.min + vec2(16.0, 38.0),
                "Not built yet.",
                t.text_dim,
            );
            for (i, words) in lines.iter().enumerate() {
                let at = body.min + vec2(16.0, 72.0 + 20.0 * i as f32);
                line(ui, at, words, t.text);
            }
        }
    }
    picked
}

/// A line of text on the page, for screen readers too.
fn line(ui: &Ui, at: Pos2, words: &str, ink: Color32) {
    let r = text::draw(ui, at, words, UI, ink, theme::get().content_bg);
    let id = egui::Id::unique(("debloat-line", words));
    ui.interact(r, id, egui::Sense::hover())
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words));
}

/// What a page that isn't built yet will hold (docs/debloat.md); none for one that is.
fn soon(id: &str) -> Option<&'static [&'static str]> {
    Some(match id {
        "components" => &[
            "Here you will turn parts of Windows on and off:",
            "optional features, old components, printing and scanning,",
            "server tools, virtual machines and Linux.",
        ],
        "privacy" => &[
            "Here you will choose what Windows collects and shows:",
            "diagnostic data, ads and tips, activity history, web search,",
            "location, speech and typing, and what apps may use.",
        ],
        "ai" => &[
            "Here you will turn off the AI features you don't want:",
            "Copilot, Recall and Click to Do, the AI parts of Windows,",
            "and AI inside apps.",
        ],
        "programs" => &[
            "Here you will find the settings of Microsoft Edge, other browsers,",
            "Office, developer tools and graphics drivers.",
        ],
        "updates" => &[
            "Here you will pause updates for a while, and choose restarts, notices,",
            "drivers and how updates are shared.",
        ],
        "performance" => &[
            "Here you will find power and start-up, visual effects, games and graphics,",
            "background work and storage.",
        ],
        "services" => &[
            "Here you will find Windows' services and scheduled tasks",
            "that belong to no other page.",
        ],
        "network" => &[
            "Here you will find DNS, block lists, sharing and discovery,",
            "and IP settings.",
        ],
        "security" => &[
            "Here you will harden Windows, and check that its protections are on",
            "and turn them back on. Mister Cleaner never turns one off.",
        ],
        "taskbar" => &[
            "Here you will set the taskbar, the clock and tray, the Start menu",
            "and notifications.",
        ],
        "explorer" => &[
            "Here you will set how files and folders show, the navigation pane,",
            "the right-click menu, default apps and file types.",
        ],
        "desktop" => &[
            "Here you will set icons and wallpaper, window snapping, the mouse,",
            "the keyboard, the lock screen, sounds and messages.",
        ],
        _ => return None,
    })
}

const SEARCH_W: f32 = 200.0;
const HINT: &str = "Search apps";

fn apps_page(ui: &mut Ui, r: Rect, st: &mut State) {
    let t = theme::get();
    let mut removing = (st.removing.take()).unwrap_or_else(|| Removing::new(Way::now()));
    // What an order brought first: after a removal the list is read again before it is shown.
    let known = st.view.of.clone();
    let other = |now: Option<&Arc<Result<Apps, NoList>>>| {
        now.is_some_and(|l| l.as_ref().as_ref().is_ok_and(|a| a.account.is_some()))
    };
    let icon = |app: &App| Row::new(0, app, Size::Unknown, demo::icon(app.name())).icon;
    if known.is_some() && removing.poll(ui.ctx(), other(known.as_ref()), &icon) {
        st.facts.again();
    }
    let now = st.facts.now(ui.ctx());
    if let Now::Apps(list) = &now {
        st.look(list);
        if let Ok(apps) = list.as_ref() {
            let can = |a: &&App| a.removable().is_ok();
            let names: BTreeSet<&str> = (apps.apps.iter().filter(can))
                .map(|a| a.package.full_name.as_str())
                .collect();
            removing.keep(|name| names.contains(name));
            demo::play(&mut removing, ui.ctx(), &apps.apps);
        }
    }
    if removing.shows_results() {
        let there = |family: &str| match &now {
            Now::Apps(list) => list.as_ref().as_ref().is_ok_and(|a| {
                (a.apps.iter()).any(|a| work::family(a).eq_ignore_ascii_case(family))
            }),
            _ => false,
        };
        removing.results(ui, r, &there);
    } else {
        list_page(ui, r, st, &now, &mut removing, t);
    }
    removing.question(ui);
    st.removing = Some(removing);
}

/// The list of apps, and the button under it.
fn list_page(
    ui: &mut Ui,
    r: Rect,
    st: &mut State,
    now: &Now,
    removing: &mut Removing,
    t: &theme::Theme,
) {
    let search = Rect::from_min_size(
        pos2(r.max.x - 16.0 - SEARCH_W, r.min.y + 10.0),
        vec2(SEARCH_W, 24.0),
    );
    // Without an app there is nothing to search, nor to remove.
    let apps = match now {
        Now::Apps(l) => l.as_ref().as_ref().ok().filter(|a| !a.apps.is_empty()),
        _ => None,
    };
    if apps.is_some() {
        search_box(ui, search, &mut st.search);
    }
    if let Now::Apps(list) = now {
        st.look(list);
    }
    let other = other_account(now);
    let boxes = removing.boxes(other.is_some());
    if st.view.boxes != boxes {
        st.view.boxes = boxes;
        st.table.changed();
    }
    st.view.ticked.clone_from(removing.ticked());
    heading(ui, r, "Apps", "");
    if apps.is_some() {
        let at = r.min + vec2(16.0, 38.0);
        line(ui, at, &summary(&st.view), t.text_dim);
    }
    let frame = Rect::from_min_max(
        r.min + vec2(16.0, 62.0),
        pos2(r.max.x - 16.0, r.max.y - removing::UNDER),
    );
    w::frame(ui, frame);
    let message = message(now, &st.view);
    // With the same columns: the one the list is sorted by is known by its number.
    let none = View {
        boxes,
        ..View::default()
    };
    let view = if message.is_some() { &none } else { &st.view };
    let table = Table {
        id: egui::Id::unique("debloat-apps"),
        label: "Apps",
        area: frame.shrink(1.0),
        head_h: 25.0,
        row_h: 20.0,
        cols: &COLS[usize::from(!view.boxes)..],
        ids: &view.ids,
        levels: &view.levels,
        message: message.map(|m| m[0]),
        menu: if view.boxes { &MENU } else { &MENU[4..] },
        take_keys: false,
        dev: "debloat-apps",
    };
    let out = table::show(ui, &table, view, &mut st.table);
    if let Some([_, more]) = message.filter(|m| !m[1].is_empty()) {
        let at = frame.min + vec2(13.0, 25.0 + 1.0 + 8.0 + 18.0);
        line(ui, at, more, t.panel_dim);
    }
    if boxes {
        removing.list_said(&st.view, &out);
    }
    if let Some(apps) = apps {
        let size = |a: &App| st.facts.size(&a.package.full_name);
        removing.below(ui, r, &st.view, &apps.apps, &size, other);
    } else if let Some(other) = other {
        line(ui, pos2(r.min.x + 16.0, r.max.y - 28.0), &other, t.text_dim);
    }
}

const MENU: [Command; 5] = [
    Command::Check,
    Command::Uncheck,
    Command::CheckGroup,
    Command::UncheckGroup,
    Command::Copy,
];

/// The search box: finds apps by name, publisher or package name.
fn search_box(ui: &mut Ui, r: Rect, words: &mut String) {
    let t = theme::get();
    let id = egui::Id::unique("debloat-search");
    ui.painter().rect_filled(r, 0.0, t.box_fill);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(6.0, 3.0))));
    let empty = words.is_empty();
    let edit = egui::TextEdit::singleline(words)
        .id(id)
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .font(w::font(crate::metrics::FONT_UI))
        .text_color(t.text)
        .desired_width(r.width() - 12.0)
        .char_limit(200);
    let got = inner.add(edit);
    // Its name for screen readers, beside the text in it, which egui gives.
    ui.ctx()
        .accesskit_node_builder(got.id, |n| n.set_label(HINT));
    if empty {
        // Drawn here: egui's own hint is faded for its light look, unreadable in the dark theme.
        let at = r.min + vec2(8.0, 5.0);
        text::draw(ui, at, HINT, UI, t.text_dim, t.box_fill);
    }
    let edge = if got.has_focus() {
        t.accent
    } else {
        t.box_border
    };
    let stroke = egui::Stroke::new(1.0, edge);
    ui.painter()
        .rect_stroke(r, 0.0, stroke, egui::StrokeKind::Inside);
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcl_debloat::apps::{Found, Package};

    fn app(name: &str, publisher: &str) -> Package {
        Package {
            name: format!("Made.{name}"),
            full_name: format!("Made.{name}_1"),
            display_name: Some(name.into()),
            publisher: Some(publisher.into()),
            ..Package::default()
        }
    }

    fn list(packages: Vec<Package>) -> Arc<Result<Apps, NoList>> {
        Arc::new(Ok(Apps::new(packages)))
    }

    fn names(st: &State) -> Vec<&str> {
        st.view.rows.iter().map(|r| r.app.name()).collect()
    }

    #[test]
    fn every_page_is_built_or_says_what_it_will_hold() {
        for p in DEBLOAT {
            assert_eq!(soon(p.id).is_none(), p.id == "apps", "{}", p.id);
        }
    }

    #[test]
    fn an_app_keeps_its_number_in_a_new_reading() {
        let mut st = State::default();
        st.look(&list(vec![app("Boat", "Works"), app("Lamp", "Lane")]));
        let id = |st: &State, name: &str| {
            let row = st.view.rows.iter().find(|r| r.app.name() == name);
            row.expect("listed").id
        };
        let lamp = id(&st, "Lamp");
        // Another reading: one app gone, one new before it.
        st.look(&list(vec![app("Anvil", "Works"), app("Lamp", "Lane")]));
        assert_eq!(id(&st, "Lamp"), lamp);
        assert_ne!(id(&st, "Anvil"), lamp);
        assert!(st.view.rows.iter().all(|r| r.id >= FIRST_APP));
    }

    #[test]
    fn the_search_narrows_the_rows_not_the_total() {
        let mut st = State::default();
        let apps = list(vec![app("Boat", "Works"), app("Lamp", "Lane")]);
        st.look(&apps);
        assert_eq!(names(&st), ["Boat", "Lamp"]);
        st.search = "lane".into();
        st.look(&apps);
        assert_eq!(names(&st), ["Lamp"]);
        assert_eq!(st.view.all.apps, 2);
        assert_eq!(st.view.groups[&Group::Other].apps, 1);
        st.search = "nothing like it".into();
        st.look(&apps);
        let now = Now::Apps(apps);
        assert_eq!(
            message(&now, &st.view).unwrap()[0],
            "No app matches the search."
        );
    }

    #[test]
    fn totals_say_what_is_not_known_yet() {
        let t = |apps, bytes, measuring, unknown| Total {
            apps,
            bytes,
            measuring,
            unknown,
        };
        assert_eq!(total_text(&t(1, 2048, 0, 0)), "1 app, 2.0 KB");
        assert_eq!(total_text(&t(1200, 5 << 20, 0, 0)), "1,200 apps, 5.0 MB");
        assert_eq!(total_text(&t(3, 2048, 1, 0)), "3 apps, at least 2.0 KB");
        assert_eq!(total_text(&t(3, 2048, 0, 1)), "3 apps, at least 2.0 KB");
        assert_eq!(total_text(&t(3, 0, 3, 0)), "3 apps, measuring their sizes");
        assert_eq!(total_text(&t(3, 0, 0, 3)), "3 apps");
        assert_eq!(total_text(&t(0, 0, 0, 0)), "0 apps");
    }

    #[test]
    fn a_fact_windows_doesnt_give_is_said() {
        let p = Package {
            name: "Made.Lamp".into(),
            version: [1, 2, 3, 4],
            ..Package::default()
        };
        let apps = Apps::new(vec![p]);
        let row = Row::new(FIRST_APP, &apps.apps[0], Size::Unknown, None);
        let wanted = [
            "Made.Lamp",
            "Not given",
            "1.2.3.4",
            "Not given",
            "Not known",
        ];
        assert_eq!(std::array::from_fn(|col| row.cell(col)), wanted);
    }

    /// Edge's package holds 57 KB, Edge itself hundreds of MB: the page never gives the one for
    /// the other.
    #[test]
    fn an_app_installed_elsewhere_has_no_size_of_its_own() {
        let mut st = State::default();
        st.look(&list(vec![app("Browser", "Works")]));
        st.view.rows[0].size = Size::Entry(57 << 10);
        let (row, id) = (&st.view.rows[0], st.view.rows[0].id);
        assert_eq!(row.cell(4), "Elsewhere");
        assert_eq!(row.key(4), SortKey::Missing);
        let note = st.view.note(id).unwrap();
        assert!(note.contains("57 KB, only its entry in Windows"), "{note}");
        assert!(st.view.name(id).contains("installed elsewhere"));
    }

    #[test]
    fn what_couldnt_be_read_and_whose_apps_they_are_is_said() {
        let found = |packages, unread, account| {
            Arc::new(Ok(Apps::new(Found {
                packages,
                unread,
                account,
            })))
        };
        let mut st = State::default();
        let some = found(vec![app("Lamp", "Lane")], 2, None);
        st.look(&some);
        assert!(summary(&st.view).ends_with(". 2 more couldn't be read."));
        assert_eq!(other_account(&Now::Apps(some)), None);
        // None could be read: not the same as none installed.
        let none = Now::Apps(found(vec![], 3, None));
        assert!(message(&none, &st.view).unwrap()[0].contains("none could be read"));
        let two = Some(("Office Admin".to_owned(), "Sam".to_owned()));
        let theirs = other_account(&Now::Apps(found(vec![], 0, two))).unwrap();
        assert!(
            theirs.contains("the apps of Office Admin, not of Sam"),
            "{theirs}"
        );
    }

    #[test]
    fn each_state_without_a_list_says_why() {
        let v = View::default();
        let said = |now: Now| message(&now, &v).map(|m| m[0]);
        let none = Now::Apps(Arc::new(Err(NoList::NoStore)));
        assert!(
            said(none)
                .unwrap()
                .starts_with("This Windows has no Store apps")
        );
        let refused = Now::Apps(Arc::new(Err(NoList::Failed("code".into()))));
        assert!(said(refused).unwrap().starts_with("Windows refused"));
        assert!(
            said(Now::Apps(list(vec![])))
                .unwrap()
                .starts_with("No Store app")
        );
        assert!(said(Now::Reading).unwrap().starts_with("Reading"));
        assert!(said(Now::TimedOut).unwrap().ends_with("in time."));
        assert!(said(Now::Failed).unwrap().contains("inside Mister Cleaner"));
    }

    // The page run headless, with made-up apps.

    use crate::text::Seen;
    use egui::{Context, Event, Key, Modifiers, RawInput};
    use std::time::{Duration, Instant};

    fn made_up() -> Result<Found, NoList> {
        let games = |name: &str, publisher: &str, minor: u16| Package {
            name: format!("king.com.{name}"),
            full_name: format!("king.com.{name}_1"),
            version: [1, minor, 0, 0],
            ..app(name, publisher)
        };
        Ok(vec![
            app("Tea Timer", "Kettle"),
            games("Zebra Run", "Works", 9),
            app("Boat", "Harbour"),
            games("Ant Hill", "Works", 10),
        ]
        .into())
    }

    fn bytes(p: &Package, _: Instant) -> Size {
        match p.display_name.as_deref() {
            Some("Boat") => Size::Bytes(3 << 20),
            Some("Ant Hill") => Size::Bytes(5 << 20),
            Some("Zebra Run") => Size::Bytes(40 << 20),
            _ => Size::Unknown,
        }
    }

    mod removing;

    /// A node as screen readers get it.
    struct Node {
        name: String,
        place: Rect,
        /// A box's state; none for what has no box.
        toggled: Option<bool>,
        on: bool,
    }

    struct Page {
        nodes: Vec<Node>,
        ctx: Context,
        st: State,
        drawn: Vec<Seen>,
        copied: Vec<String>,
        /// The names of the rows and controls, as screen readers get them.
        said: Vec<String>,
        /// The search box's name and text, as screen readers get them.
        typed: (Option<String>, Option<String>),
    }

    impl Page {
        fn of(list: read::ReadList) -> Page {
            let ctx = Context::default();
            ctx.enable_accesskit();
            let size: read::ReadSize = bytes;
            Page {
                nodes: Vec::new(),
                ctx,
                st: State::from(Facts::from(read::Source { list, size })),
                drawn: Vec::new(),
                copied: Vec::new(),
                said: Vec::new(),
                typed: (None, None),
            }
        }

        /// The page once its apps are listed and measured.
        fn ready() -> Page {
            let mut page = Page::of(made_up);
            page.until("measured", |p| p.st.facts.sizes_changed() == 4);
            page.frame(vec![]);
            page
        }

        fn frame(&mut self, events: Vec<Event>) {
            let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(1008.0, 709.0));
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1008.0, 751.0))),
                events,
                ..RawInput::default()
            };
            let st = &mut self.st;
            let mut out = self.ctx.run_ui(input, |ui| {
                debloat(ui, area, 0, st);
            });
            out.textures_delta.clear();
            self.drawn = text::take_drawn();
            self.copied = (out.platform_output.commands.iter())
                .filter_map(|c| match c {
                    egui::OutputCommand::CopyText(t) => Some(t.clone()),
                    _ => None,
                })
                .collect();
            if let Some(update) = out.platform_output.accesskit_update.take() {
                let boxes = update.nodes.iter().map(|(_, n)| n);
                let mut boxes = boxes.filter(|n| n.role() == egui::accesskit::Role::TextInput);
                if let Some(n) = boxes.next() {
                    self.typed = (n.label().map(str::to_owned), n.value().map(str::to_owned));
                }
                let nodes = update.nodes.iter().map(|(_, n)| {
                    let b = n.bounds().unwrap_or_default();
                    Node {
                        name: n
                            .label()
                            .or_else(|| n.value())
                            .unwrap_or_default()
                            .to_owned(),
                        place: Rect::from_min_max(
                            pos2(b.x0 as f32, b.y0 as f32),
                            pos2(b.x1 as f32, b.y1 as f32),
                        ),
                        toggled: n.toggled().map(|t| t == egui::accesskit::Toggled::True),
                        on: !n.is_disabled(),
                    }
                });
                self.nodes = nodes.collect();
                let names = update.nodes.iter();
                self.said = names
                    .filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_owned))
                    .collect();
            }
        }

        fn until(&mut self, what: &str, done: impl Fn(&Page) -> bool) {
            let end = Instant::now() + Duration::from_secs(60);
            loop {
                self.frame(vec![]);
                if done(self) {
                    return;
                }
                assert!(Instant::now() < end, "never {what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }

        fn shows(&self, words: &str) -> bool {
            self.drawn.iter().any(|s| s.text.contains(words))
        }

        /// The texts among `of` from the top of the page down.
        fn order(&self, of: &[&str]) -> Vec<String> {
            let mut found: Vec<&Seen> = (self.drawn.iter())
                .filter(|s| of.contains(&s.text.as_str()))
                .collect();
            found.sort_by(|a, b| a.pos.y.total_cmp(&b.pos.y));
            found.iter().map(|s| s.text.clone()).collect()
        }

        fn click(&mut self, at: egui::Pos2) {
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)]);
        }

        fn at(&self, words: &str) -> egui::Pos2 {
            let seen = self.drawn.iter().find(|s| s.text == words);
            seen.unwrap_or_else(|| panic!("{words} isn't shown")).pos + vec2(3.0, 5.0)
        }
    }

    const NAMES: [&str; 4] = ["Zebra Run", "Ant Hill", "Boat", "Tea Timer"];

    #[test]
    fn the_page_shows_each_app_under_its_group_with_its_values() {
        let p = Page::ready();
        assert_eq!(
            p.order(&NAMES),
            ["Ant Hill", "Zebra Run", "Boat", "Tea Timer"]
        );
        assert!(p.said.iter().any(|s| s == HINT), "{:?}", p.said);
        for words in [
            "Games: 2 apps, 45 MB",
            "Other apps: 2 apps, at least 3.0 MB",
            "1.10.0.0",
            "Harbour",
            "40 MB",
            "Not known",
            "4 apps, at least 48 MB.",
        ] {
            assert!(p.shows(words), "{words}: {:?}", p.drawn);
        }
        let row =
            "Ant Hill, publisher: Works, version: 1.10.0.0, installed: Not given, size: 5.0 MB";
        assert!(p.said.iter().any(|s| s == row), "{:?}", p.said);
    }

    #[test]
    fn a_sort_stays_inside_the_groups() {
        let mut p = Page::ready();
        p.click(p.at("Size"));
        assert_eq!(
            p.order(&NAMES),
            ["Ant Hill", "Zebra Run", "Boat", "Tea Timer"]
        );
        p.click(p.at("Size"));
        p.frame(vec![]);
        // Largest first; the app without a size stays last.
        assert_eq!(
            p.order(&NAMES),
            ["Zebra Run", "Ant Hill", "Boat", "Tea Timer"]
        );
        // By version, 1.9 is before 1.10.
        p.click(p.at("Version"));
        p.frame(vec![]);
        assert_eq!(p.order(&NAMES)[..2], ["Zebra Run", "Ant Hill"]);
    }

    #[test]
    fn the_selection_survives_a_search_and_copies_the_row() {
        let mut p = Page::ready();
        p.click(p.at("Boat"));
        p.st.search = "harbour".into();
        p.frame(vec![]);
        p.frame(vec![]);
        assert_eq!(p.order(&NAMES), ["Boat"]);
        p.frame(vec![Event::Copy]);
        assert_eq!(p.copied.len(), 1, "{:?}", p.copied);
        for cell in ["Boat", "Harbour", "3.0 MB"] {
            assert!(p.copied[0].contains(cell), "{:?}", p.copied);
        }
    }

    #[test]
    fn typing_in_the_search_box_narrows_the_list() {
        let mut p = Page::ready();
        p.click(p.at("Boat"));
        // The box is at the page's top right.
        p.click(pos2(1008.0 - 100.0, 60.0 + 22.0));
        p.frame(vec![Event::Text("a".into())]);
        p.frame(vec![Event::Text("nt".into())]);
        p.frame(vec![]);
        assert_eq!(p.st.search, "ant");
        assert_eq!(p.order(&NAMES), ["Ant Hill"]);
        assert_eq!(p.typed, (Some(HINT.into()), Some("ant".into())));
        // A row the search hides isn't selected any more: nothing is done to what isn't seen.
        assert_eq!(p.st.table.list.sel.focus(), None);
    }

    #[test]
    fn keys_typed_in_the_search_box_dont_move_the_selection() {
        let mut p = Page::ready();
        p.click(p.at("Boat"));
        let selected = p.st.table.list.sel.focus();
        assert!(selected.is_some());
        p.click(pos2(1008.0 - 100.0, 60.0 + 22.0));
        // Every row has an "r" somewhere, so all of them stay.
        p.frame(vec![Event::Text("r".into())]);
        p.frame(vec![]);
        assert_eq!((p.st.search.as_str(), p.order(&NAMES).len()), ("r", 4));
        let home = Event::Key {
            key: Key::Home,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        p.frame(vec![home]);
        p.frame(vec![]);
        assert_eq!(p.st.table.list.sel.focus(), selected);
    }

    #[test]
    fn without_a_store_the_page_says_so_and_lists_nothing() {
        let mut p = Page::of(|| Err(NoList::NoStore));
        p.until("read", |p| !p.shows("Reading the list"));
        assert!(p.shows("This Windows has no Store apps"));
        assert!(p.shows("Windows 8"));
        // Nothing to search, and no word about removing.
        assert!(!p.shows(HINT) && !p.shows("This page only shows") && !p.shows(words::REMOVE));
        assert!(!p.shows("0 apps"));
        assert!(!p.said.iter().any(|s| s.starts_with("0 apps")));
        let said = |words: &str| p.said.iter().any(|s| s.starts_with(words));
        assert!(said("This Windows has no Store apps") && said("They came with"));
    }

    #[test]
    fn the_other_pages_say_what_they_will_hold_and_read_nothing() {
        static READS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let list: read::ReadList = || {
            READS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(Found::default())
        };
        let mut st = State::from(Facts::from(read::Source {
            list,
            size: |_, _| Size::Unknown,
        }));
        let ctx = Context::default();
        let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(1008.0, 709.0));
        for (i, pg) in DEBLOAT.iter().enumerate().filter(|(_, p)| p.id != "apps") {
            let mut out = ctx.run_ui(RawInput::default(), |ui| {
                debloat(ui, area, i, &mut st);
            });
            out.textures_delta.clear();
            let drawn = text::take_drawn();
            assert!(
                drawn.iter().any(|s| s.text.starts_with("Here you will")),
                "{}",
                pg.id
            );
        }
        assert_eq!(READS.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    /// In a test machine only (its own apps are printed): the page with the real list, its sizes
    /// measured, and for each row whether its icon is the package's own or our drawing.
    #[cfg(windows)]
    #[test]
    #[ignore = "reads the machine's real apps: run in a test machine"]
    fn vm_the_real_page() {
        use crate::appicons::{Live, Source, load, resolve};
        let mut p = Page::of(crate::win32::apps::packages);
        p.st.facts = Facts::from(read::Source {
            list: crate::win32::apps::packages,
            size: read::folder_size,
        });
        p.until("measured", |p| {
            let v = &p.st.view;
            !v.rows.is_empty() && v.all.measuring == 0
        });
        let (mut own, mut sized) = (0, 0);
        for row in &p.st.view.rows {
            // As the loader does: the first of its sources that gives a picture.
            let found = resolve(&row.icon, &Live)
                .into_iter()
                .find(|s| matches!(s, Source::Bundled(_)) || load(s, 16).is_some());
            let real = matches!(found, Some(Source::Package(_)));
            own += usize::from(real);
            sized += usize::from(matches!(row.size, Size::Bytes(_) | Size::Entry(_)));
            println!(
                "ROW\t{}\t{}\t{:?}\t{:?}\t{}",
                row.app.package.full_name,
                row.app.name(),
                row.app.group,
                row.size,
                if real { "own icon" } else { "our drawing" },
            );
        }
        let rows = p.st.view.rows.len();
        println!("ROWS\t{rows}\town icon {own}\tsize {sized}");
        println!("SAYS\t{}", summary(&p.st.view));
        assert_eq!(sized, rows, "an app without a size");
    }
}
