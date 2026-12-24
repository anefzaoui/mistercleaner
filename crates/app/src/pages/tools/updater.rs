//! Tools > Software Updater (#24): the installed programs that have a newer version, as Windows'
//! package manager (winget) says (docs/spec/software-updater.md). The rules are in `mcl-updater`,
//! winget is asked in `win32/winget.rs`.
//!
//! Nothing is asked until the person clicks "Check now": it goes online, and the page says before
//! what is asked and what is sent. Updating is written, and switched off
//! ([`crate::abilities::UPDATE_PROGRAMS`]).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use egui::{Id, Pos2, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};
use mcl_updater::act::{Done, Plan, summary};
use mcl_updater::list::{Found, NoList, Update};

use crate::abilities::UPDATE_PROGRAMS;
use crate::appicons::Known;
use crate::list::{Command, SortKey};
use crate::metrics::Place;
use crate::pages::custom::px;
use crate::pages::dialog::{self, Dialog, Plain, Pressed};
use crate::pages::table::{self, Col, Rows, Table, px_rect, wrap};
use crate::text::{self, Style, UI, UI_BOLD};
use crate::theme;
use crate::tools::demo;
use crate::tools::reading::{News, Reading, Stands, THREADS};

// The two update buttons are off. The act has no way back, so the constant is set only once a
// restore point comes before it and it has run in a test machine (#24); this check goes with it.
const _: () = assert!(!UPDATE_PROGRAMS, "no program is updated yet");

const COLS: [Col; 7] = [
    Col::new("", 42.0),
    Col {
        icon: true,
        ..Col::new("Software Name", 160.0)
    },
    Col::new("Installed Version", 110.0),
    Col::new("Latest Version", 110.0),
    // Before the publisher: what became of an update stands here, in view.
    Col::new("Note", 500.0),
    Col::new("Publisher", 150.0),
    Col::new("Source", 60.0),
];

/// Said before anything is asked.
const ASK: [&str; 4] = [
    "Mister Cleaner can ask winget, Windows' package manager, which of your programs have a newer \
     version. Nothing has been asked yet.",
    "This goes online. winget downloads the list of its source, Microsoft's community collection, \
     and compares it with your programs on this PC. Then it downloads the details of those that \
     have a newer version. So Microsoft's server sees your internet address and which details were \
     downloaded. The list of your programs isn't sent. winget may also send Microsoft usage data, \
     as its own settings say.",
    "Only that source is asked, not the Microsoft Store. A program it doesn't know isn't listed.",
    "Checking changes no program.",
];

/// Why the update buttons are off.
const OFF: &str = "Not available yet. An update can't be undone, so updating comes once a \
                   restore point is made before it.";

/// Nothing to update.
const NONE_TICKED: &str = "Tick a program first.";
const NONE_SELECTED: &str = "Select a program first.";

const LOST: &str = "winget stopped answering. What became of the update isn't known. Check again.";

/// The line above the list.
const STRIP: Style = Style { px: 12, ..UI };

struct Item {
    update: Update,
    icon: Known,
    ticked: bool,
    /// What became of its update.
    done: Option<String>,
}

/// What the page shows.
#[derive(Default)]
enum Shown {
    /// Nothing asked yet.
    #[default]
    Ask,
    /// Asking: how many programs of how many (0: not known yet).
    Asking(usize, usize),
    /// The items: how many programs winget knows, and how many couldn't be read.
    List {
        known: usize,
        unread: usize,
    },
    No(NoList),
    /// A failure of ours; the log has it.
    Failed,
}

/// The updates being made.
struct Act {
    work: Reading<Vec<Done>, Option<Done>>,
    stop: Arc<AtomicBool>,
    /// The name of the one at work.
    at: String,
    plan: Plan,
}

/// The page's state across frames.
#[derive(Default)]
pub struct State {
    /// Whether it was looked whether winget can be asked at all.
    opened: bool,
    shown: Shown,
    items: Vec<Item>,
    table: table::State,
    asking: Option<Reading<Result<Found, NoList>, usize>>,
    /// The question before the updates, and how far it is scrolled.
    question: Option<(Plan, f32)>,
    act: Option<Act>,
    /// How the last updates went.
    went: Option<String>,
}

impl State {
    fn open(&mut self) {
        if std::mem::replace(&mut self.opened, true) {
            return;
        }
        if let Some(made_up) = demo::asked_for() {
            self.made_up(&made_up);
            return;
        }
        #[cfg(windows)]
        if let Some(no) = crate::win32::winget::before() {
            self.shown = Shown::No(no);
        }
    }

    /// "Check now": asks winget.
    fn check(&mut self, ctx: &egui::Context) {
        self.items.clear();
        self.table = table::State::default();
        self.went = None;
        if let Some(made_up) = demo::asked_for() {
            self.made_up(&made_up);
            return;
        }
        let ctx = ctx.clone();
        self.asking = Reading::start(&THREADS, Instant::now(), ask, move || ctx.request_repaint());
        self.shown = if self.asking.is_some() {
            Shown::Asking(0, 0)
        } else {
            Shown::Failed
        };
    }

    /// "Cancel": what winget still does ends by itself, and nobody hears of it.
    fn cancel(&mut self) {
        self.asking = None;
        self.shown = Shown::Ask;
    }

    fn answer(&mut self, answer: Result<Found, NoList>) {
        match answer {
            Ok(found) => {
                self.shown = Shown::List {
                    known: found.known,
                    unread: found.unread,
                };
                self.items = found.updates.into_iter().map(Item::new).collect();
                self.table.changed();
            }
            Err(no) => {
                tracing::warn!("Software Updater: no list: {no:?}");
                self.shown = Shown::No(no);
            }
        }
    }

    /// Takes in what the threads have told.
    fn update(&mut self, ctx: &egui::Context) {
        if let Some(asking) = &mut self.asking {
            let (news, stands) = asking.look(Instant::now());
            for n in news {
                match n {
                    News::Rows(answer) => self.answer(answer),
                    News::Detail(done, of) => self.shown = Shown::Asking(done, of),
                }
            }
            if stands != Stands::Reading {
                self.asking = None;
                if matches!(self.shown, Shown::Asking(..)) {
                    self.shown = match stands {
                        Stands::Late => Shown::No(NoList::Slow),
                        _ => Shown::Failed,
                    };
                }
            }
        }
        if let Some(act) = &mut self.act {
            let (news, stands) = act.work.look(Instant::now());
            for n in news {
                match n {
                    News::Rows(all) => {
                        self.went = Some(summary(&all));
                        all.iter().for_each(|d| done(&mut self.items, d));
                    }
                    News::Detail(_, Some(d)) => done(&mut self.items, &d),
                    News::Detail(n, None) => {
                        if let Some(w) = act.plan.wanted.get(n) {
                            act.at.clone_from(&w.name);
                        }
                    }
                }
                self.table.changed();
            }
            if stands != Stands::Reading {
                self.act = None;
                self.went.get_or_insert_with(|| LOST.into());
            }
        }
        if self.asking.is_some() || self.act.is_some() {
            // The limit passes without news to wake the window.
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }

    /// The question said yes: makes the updates of `plan`, on a thread of its own.
    fn begin(&mut self, ctx: &egui::Context, plan: Plan) {
        // Asked here too, not only where the button is drawn.
        if !UPDATE_PROGRAMS || plan.wanted.is_empty() || self.act.is_some() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let (stopped, wanted, ctx) = (stop.clone(), plan.clone(), ctx.clone());
        let work = Reading::start(
            &THREADS,
            Instant::now(),
            move |tell| make(&wanted, &stopped, tell),
            move || ctx.request_repaint(),
        );
        self.went = work
            .is_none()
            .then(|| "Nothing was updated: it couldn't start.".into());
        self.act = work.map(|work| Act {
            work,
            stop,
            at: String::new(),
            plan,
        });
    }

    /// The updates of the rows `ids`, in the page's order.
    fn plan(&self, ids: impl Fn(usize) -> bool) -> Plan {
        let rows = self.items.iter().enumerate();
        Plan::new(rows.filter(|(i, _)| ids(*i)).map(|(_, item)| &item.update))
    }

    fn tick(&mut self, ids: &[usize], on: bool) {
        for id in ids {
            if let Some(item) = self.items.get_mut(*id) {
                item.ticked = on && item.update.can();
            }
        }
    }

    /// Whether every row of `ids` that can be ticked is.
    fn all_ticked(&self, ids: impl IntoIterator<Item = usize>) -> bool {
        let mut can = ids
            .into_iter()
            .filter_map(|id| self.items.get(id))
            .filter(|i| i.update.can())
            .peekable();
        can.peek().is_some() && can.all(|i| i.ticked)
    }

    /// The state `MCL_TOOLS_DEMO` asks for.
    fn made_up(&mut self, which: &str) {
        self.opened = true;
        match which {
            "ask" => self.shown = Shown::Ask,
            "reading" => self.shown = Shown::Asking(34, 87),
            "failed" => self.shown = Shown::Failed,
            _ => self.answer(demo::updater(which)),
        }
        match which {
            "question" => self.question = Some((self.plan(|i| self.items[i].ticked), 0.0)),
            "results" => {
                let all = demo::updated(&self.plan(|i| self.items[i].ticked).wanted);
                all.iter().for_each(|d| done(&mut self.items, d));
                self.went = Some(summary(&all));
                self.table.changed();
            }
            _ => {}
        }
    }

    /// The line above the list.
    fn summary(&self) -> String {
        if let Some(act) = &self.act {
            return if act.stop.load(Ordering::Relaxed) {
                format!("Stopping after {}…", act.at)
            } else {
                format!("Updating {}…", act.at)
            };
        }
        if let Some(went) = &self.went {
            return went.clone();
        }
        match self.shown {
            Shown::Asking(_, 0) => "Asking winget…".into(),
            Shown::Asking(done, of) => format!("Looking for newer versions: {done} of {of}"),
            Shown::List { known, unread } => {
                let held = self.items.iter().filter(|i| !i.update.can()).count();
                let mut s = match self.items.len() {
                    0 => format!("Programs winget knows: {known}"),
                    1 => "1 program has a newer version".into(),
                    n => format!("{n} programs have a newer version"),
                };
                if held > 0 {
                    s += &format!(", {held} held back");
                }
                if unread > 0 {
                    s += &format!(". Not read: {unread}");
                }
                s
            }
            Shown::Ask | Shown::No(_) | Shown::Failed => "Programs with a newer version".into(),
        }
    }

    /// Said in place of the rows when there are none: nothing newer, as far as winget could read.
    fn nothing(&self) -> String {
        match self.shown {
            Shown::List { unread: 1, .. } => {
                "No newer version found, but 1 program couldn't be read.".into()
            }
            Shown::List { unread, .. } if unread > 0 => {
                format!("No newer version found, but {unread} programs couldn't be read.")
            }
            _ => "winget has no newer version of the programs it knows.".into(),
        }
    }

    /// What the page says in place of the list; empty: the list is shown.
    fn words(&self) -> Vec<String> {
        match &self.shown {
            Shown::Ask => ASK.map(str::to_owned).into(),
            Shown::Asking(..) => vec![
                "Asking winget… This can take a minute or more.".into(),
                "Checking changes no program.".into(),
            ],
            Shown::No(no) => {
                let mut all: Vec<String> = no.words().into();
                if let NoList::Terms(terms) = no {
                    all.extend(
                        terms
                            .iter()
                            .filter(|t| !t.url.is_empty())
                            .map(|t| format!("{}: {}", t.label, t.url)),
                    );
                }
                all
            }
            Shown::Failed => vec![
                "Mister Cleaner couldn't ask winget. Its log says more.".into(),
                "Nothing was changed. Try again.".into(),
            ],
            Shown::List { .. } => Vec::new(),
        }
    }
}

impl Item {
    fn new(update: Update) -> Item {
        let p = &update.program;
        Item {
            icon: Known {
                name: p.name.clone(),
                package: p.icon.package.clone(),
                display_icon: p.icon.display_icon.clone(),
                install_location: p.icon.folder.clone(),
                ..Known::default()
            },
            ticked: update.at_first(),
            done: None,
            update,
        }
    }

    fn note(&self) -> String {
        match &self.done {
            Some(done) => done.clone(),
            None => self.update.short().into(),
        }
    }
}

/// Puts `d`'s result on its row. What was updated isn't ticked any more.
fn done(items: &mut [Item], d: &Done) {
    for item in items {
        if item.update.program.id == d.wanted.id {
            item.done = Some(d.words());
            item.ticked &= !d.outcome.good();
        }
    }
}

/// Asks winget, on its own thread.
fn ask(tell: &dyn Fn(News<Result<Found, NoList>, usize>) -> bool) {
    #[cfg(windows)]
    let answer = crate::win32::winget::updates(&|done, of| tell(News::Detail(done, of)));
    // Only Windows has winget.
    #[cfg(not(windows))]
    let answer = Err(NoList::OldWindows);
    tell(News::Rows(answer));
}

/// Makes the updates of `plan`, on their own thread. When nobody listens any more, the one at work
/// is finished and no other is begun.
fn make(plan: &Plan, stop: &AtomicBool, tell: &dyn Fn(News<Vec<Done>, Option<Done>>) -> bool) {
    #[cfg(windows)]
    {
        use std::cell::Cell;
        let (at, heard) = (Cell::new(0), Cell::new(true));
        let say = |done: Option<Done>| {
            if !tell(News::Detail(at.get(), done)) {
                heard.set(false);
            }
        };
        let updater = crate::win32::winget::Updater {
            beat: &|| say(None),
        };
        let go_on = || heard.get() && !stop.load(Ordering::Relaxed);
        let all = mcl_updater::act::run(plan, &updater, &go_on, &mut |n, done| {
            at.set(n);
            say(done.cloned());
        });
        for d in &all {
            tracing::info!("Software Updater: {}: {}", d.wanted.id, d.words());
        }
        tell(News::Rows(all));
    }
    #[cfg(not(windows))]
    {
        let _ = (plan, stop);
        tell(News::Rows(Vec::new()));
    }
}

impl Rows for State {
    fn cell(&self, id: usize, col: usize) -> String {
        let Some(item) = self.items.get(id) else {
            return String::new();
        };
        let (u, p) = (&item.update, &item.update.program);
        match col {
            1 => p.name.clone(),
            2 => u.installed().into(),
            3 => u.new.clone(),
            4 => item.note(),
            5 => p.publisher.clone().unwrap_or_default(),
            6 => p.source.clone(),
            _ => String::new(),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let text = self.cell(id, col);
        if text.is_empty() {
            SortKey::Missing
        } else {
            // Numbers in it sort by value, so a version does too.
            SortKey::text(&text)
        }
    }

    fn name(&self, id: usize) -> String {
        let Some(item) = self.items.get(id) else {
            return String::new();
        };
        let u = &item.update;
        let mut s = format!(
            "{}, installed version: {}, latest version: {}",
            u.program.name,
            u.installed(),
            u.new
        );
        for part in [self.cell(id, 5), self.cell(id, 6), item.note()] {
            if !part.is_empty() {
                s += &format!(", {part}");
            }
        }
        s
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        self.items.get(id).map(|i| &i.icon)
    }

    fn boxes(&self) -> Option<bool> {
        Some(self.all_ticked(0..self.items.len()))
    }

    fn ticked(&self, id: usize) -> bool {
        self.items.get(id).is_some_and(|i| i.ticked)
    }

    fn dim(&self, id: usize) -> bool {
        self.items.get(id).is_some_and(|i| !i.update.can())
    }

    fn note(&self, id: usize) -> Option<String> {
        self.items.get(id)?.update.long().map(str::to_owned)
    }
}

/// Draws the page in the section's content area `r` (the sub-page list is drawn already).
pub fn updater(ui: &mut Ui, r: Rect, st: &mut State) {
    st.open();
    st.update(ui.ctx());
    let c = theme::get();
    let p = Place::new(r);

    // The strip with the count, the lines around it, and the page under it, as Startup's.
    let right = r.right();
    let across = right - p.x(256.0);
    px(ui, p.x(256.0), p.y(60.0), across, 35.0, c.content_bg);
    px_rect(ui, Rect::from_min_max(p.at(257.0, 95.0), r.max), c.page_bg);
    px(ui, p.x(256.0), p.y(94.0), across, 1.0, c.panel_border);
    px(ui, p.x(256.0), p.y(60.0), 1.0, r.height(), c.panel_border);
    let id = Id::unique("tools-updater");
    let line = [st.summary()];
    say(
        ui,
        id.with("summary"),
        p.at(269.0, 70.0),
        f32::MAX,
        &line,
        STRIP,
    );

    let frame = Rect::from_min_max(p.at(267.0, 103.0), pos2(p.right(869.0), p.bottom(617.0)));
    px_rect(ui, frame, c.panel_border);
    let area = frame.shrink(1.0);
    px_rect(ui, area, c.content_bg);
    let words = st.words();
    if words.is_empty() {
        list(ui, id, area, st);
    } else {
        let at = area.min + vec2(12.0, 12.0);
        say(ui, id.with("words"), at, area.width() - 24.0, &words, UI);
    }
    buttons(ui, p, st);

    if let Some((plan, mut scroll)) = st.question.take() {
        let (title, says, button) = plan.question();
        let d = Dialog {
            id: id.with("question"),
            title: &title,
            description: &says.join("\n"),
            button: &button,
            on: UPDATE_PROGRAMS,
        };
        match dialog::show(ui, &d, &mut scroll, &mut Plain(&says)) {
            Some(Pressed::Do) => st.begin(ui.ctx(), plan),
            Some(Pressed::Cancel) => {}
            None => st.question = Some((plan, scroll)),
        }
    }
}

/// The programs, and what is done with their boxes.
fn list(ui: &mut Ui, id: Id, area: Rect, st: &mut State) {
    let ids: Vec<usize> = (0..st.items.len()).collect();
    let message = ids.is_empty().then(|| st.nothing());
    let table = Table {
        id,
        label: "Programs with a newer version",
        area,
        head_h: 34.0,
        row_h: 20.0,
        cols: &COLS,
        ids: &ids,
        levels: &[],
        message: message.as_deref(),
        menu: &[Command::Check, Command::Uncheck, Command::Copy],
        take_keys: false,
        dev: "updater",
    };
    // The table borrows the page's rows while it has its own state.
    let mut own = std::mem::take(&mut st.table);
    let out = table::show(ui, &table, st, &mut own);
    st.table = own;
    // What is being updated stays as it is.
    if st.act.is_some() {
        return;
    }
    if st.table.all_clicked {
        let on = !st.all_ticked(ids.iter().copied());
        st.tick(&ids, on);
    }
    if let Some(one) = out.box_clicked {
        st.tick(&[one], !st.ticked(one));
    }
    if let Some(some) = &out.space {
        let on = !st.all_ticked(some.iter().copied());
        st.tick(some, on);
    }
    match &out.command {
        Some((Command::Check, some)) => st.tick(some, true),
        Some((Command::Uncheck, some)) => st.tick(some, false),
        _ => {}
    }
}

/// The buttons beside the list, and why the ones that are off are.
fn buttons(ui: &mut Ui, p: Place, st: &mut State) {
    let c = theme::get();
    let x = p.right(879.0);
    let at = |y: f32| Rect::from_min_size(pos2(x, p.y(y)), vec2(119.0, 33.0));
    if let Some(act) = &st.act {
        let stopping = act.stop.load(Ordering::Relaxed);
        let why = stopping.then_some("It stops once the program at work is done.");
        if button(ui, at(103.0), "Stop", why) {
            act.stop.store(true, Ordering::Relaxed);
        }
    } else if matches!(st.shown, Shown::Asking(..)) {
        if button(ui, at(103.0), "Cancel", None) {
            st.cancel();
        }
    } else {
        // Where winget can't be there, asking again tells nothing new.
        let why = match &st.shown {
            Shown::No(
                no @ (NoList::OldWindows
                | NoList::Administrator
                | NoList::RightsUnknown
                | NoList::NoInterface),
            ) => Some(no.words()[0].clone()),
            _ => None,
        };
        if button(ui, at(103.0), "Check now", why.as_deref()) {
            st.check(ui.ctx());
        }
    }

    let ticked = st.plan(|i| st.items[i].ticked);
    let selected = st.plan(|i| st.table.list.sel.contains(i));
    let busy = st.act.is_some();
    for (y, name, plan, none) in [
        (141.0, "Update ticked", ticked, NONE_TICKED),
        (179.0, "Update selected", selected, NONE_SELECTED),
    ] {
        let why = if !UPDATE_PROGRAMS {
            Some(OFF)
        } else if busy {
            Some("Programs are being updated.")
        } else {
            plan.wanted.is_empty().then_some(none)
        };
        if button(ui, at(y), name, why) {
            st.question = Some((plan, 0.0));
        }
    }
    if !UPDATE_PROGRAMS {
        for (i, line) in wrap(ui, OFF, 117.0).iter().enumerate() {
            let at = pos2(x + 1.0, p.y(222.0 + 14.0 * i as f32));
            text::draw(ui, at, line, UI, c.panel_dim, c.page_bg);
        }
    }
}

/// Paragraphs from `at`, `width` wide, each a text of its own for screen readers.
fn say(ui: &mut Ui, id: Id, at: Pos2, width: f32, all: &[String], style: Style) {
    let c = theme::get();
    let mut y = at.y;
    for (n, paragraph) in all.iter().enumerate() {
        let lines = if width == f32::MAX {
            vec![paragraph.clone()]
        } else {
            wrap(ui, paragraph, width)
        };
        let mut whole = Rect::NOTHING;
        for line in &lines {
            let at = pos2(at.x, y);
            whole = whole.union(text::draw(ui, at, line, style, c.panel_text, c.content_bg));
            y += 16.0;
        }
        y += 8.0;
        ui.interact(whole, id.with(n), Sense::hover())
            .widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, paragraph));
    }
}

/// A button beside the list; with `why` it is off, and screen readers are told why. True when it
/// was pressed.
fn button(ui: &mut Ui, r: Rect, name: &str, why: Option<&str>) -> bool {
    let c = theme::get();
    let on = why.is_none();
    let sense = if on { Sense::click() } else { Sense::hover() };
    let id = Id::unique(("updater-button", name));
    let resp = ui.interact(r, id, sense);
    resp.widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, on, name));
    if let Some(why) = why {
        ui.ctx()
            .accesskit_node_builder(id, |b| b.set_description(why));
    }
    let (bg, fg) = match (on, resp.hovered()) {
        (false, _) => (c.action_off_bg, c.action_off_text),
        (true, true) => (c.action_hover, c.action_text),
        (true, false) => (c.action, c.action_text),
    };
    px_rect(ui, r, bg);
    text::draw_centered(ui, r.center().x, r.top() + 10.0, name, UI_BOLD, fg, bg);
    if resp.has_focus() {
        crate::list::focus_mark(ui, r.shrink(3.0), fg);
    }
    on && resp.clicked()
}

#[cfg(test)]
mod tests;
