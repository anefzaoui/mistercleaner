//! Startup's other tabs (#22): scheduled tasks, right-click entries and services, each a list of its
//! own that only reads. Windows' own entries are hidden behind a tick, and the line above the list
//! says how many. Each list is read when its tab opens, when the window is used again, and with F5.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use egui::{Id, Key, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};
use mcl_startup::own::may_be_own;
use mcl_startup::{Listed, Row, order};

use super::sentence;
use crate::appicons::Known;
use crate::list::{Command, SortKey};
use crate::metrics::Place;
use crate::pages::custom::{TICK, px};
use crate::pages::table::{self, Col, Rows, Table, px_rect, wrap};
use crate::text::{self, UI};
use crate::theme;
use crate::tools::demo::asked_for;
use crate::tools::reading::{News, Reading, Stands, THREADS};
use crate::tools::startup::more::{List, Looked, demo, first_file};

/// What a column shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    On,
    Running,
    Starts,
    Name,
    Publisher,
    File,
}

const ON: Col = Col::new("Enabled", 60.0);
const STARTS: Col = Col::new("Starts", 190.0);
const PUBLISHER: Col = Col::new("Publisher", 180.0);
const FILE: Col = Col::new("File", 700.0);

const fn named(title: &'static str) -> Col {
    Col {
        icon: true,
        ..Col::new(title, 240.0)
    }
}

/// What differs from one list to the next.
struct Words {
    /// Its name in the made-up states and in `MCL_LIST`.
    id: &'static str,
    label: &'static str,
    cols: &'static [Col],
    parts: &'static [Part],
    /// One of them, and many.
    count: (&'static str, &'static str),
    /// Whose entries the tick shows, and the tick's own words.
    own: (&'static str, &'static str),
    reading: &'static str,
    none: &'static str,
    only_own: &'static str,
}

const TASKS: Words = Words {
    id: "tasks",
    label: "Scheduled tasks",
    cols: &[ON, named("Task"), STARTS, PUBLISHER, FILE],
    parts: &[
        Part::On,
        Part::Name,
        Part::Starts,
        Part::Publisher,
        Part::File,
    ],
    count: ("task", "tasks"),
    own: ("Windows' own", "Show Windows' own"),
    reading: "Reading the scheduled tasks…",
    none: "There are no scheduled tasks.",
    only_own: "All tasks here are Windows' own. The tick on the right shows them.",
};

const MENUS: Words = Words {
    id: "menu",
    label: "Context menu entries",
    cols: &[ON, Col::new("For", 120.0), named("Entry"), PUBLISHER, FILE],
    parts: &[
        Part::On,
        Part::Starts,
        Part::Name,
        Part::Publisher,
        Part::File,
    ],
    count: ("entry", "entries"),
    own: ("Windows' own", "Show Windows' own"),
    reading: "Reading the context menu's entries…",
    none: "Nothing is added to the context menu.",
    only_own: "All entries here are Windows' own. The tick on the right shows them.",
};

const SERVICES: Words = Words {
    id: "services",
    label: "Windows services",
    cols: &[
        ON,
        Col::new("Running", 60.0),
        named("Service"),
        STARTS,
        PUBLISHER,
        FILE,
    ],
    parts: &[
        Part::On,
        Part::Running,
        Part::Name,
        Part::Starts,
        Part::Publisher,
        Part::File,
    ],
    count: ("service", "services"),
    own: ("Microsoft's", "Show Microsoft's"),
    reading: "Reading the services…",
    none: "There are no services.",
    only_own: "All services here are Microsoft's. The tick on the right shows them.",
};

fn words(which: List) -> &'static Words {
    match which {
        List::Tasks => &TASKS,
        List::Menus => &MENUS,
        List::Services => &SERVICES,
    }
}

/// The lists, in the order of their tabs.
const LISTS: [List; 3] = [List::Tasks, List::Menus, List::Services];

/// The tab a made-up state is for (`tasks`, `menu,own`); none for the first tab's.
pub(super) fn tab_of(state: &str) -> Option<usize> {
    let of = state.split(',').next()?;
    let at = LISTS.iter().position(|l| words(*l).id == of)?;
    Some(at + 1)
}

struct Item {
    id: usize,
    row: Row,
    looked: Option<Looked>,
    /// Shown when the reading ended before it came to the entry's file (GENERIC_USES).
    unknown: Known,
}

type Told = Result<Listed, String>;

/// One list across frames.
struct Shown {
    which: List,
    table: table::State,
    items: Vec<Item>,
    /// Where each item stands in `items`, by its number.
    places: HashMap<usize, usize>,
    /// Each entry's number, by its own id: it keeps it from one reading to the next.
    numbers: HashMap<String, usize>,
    /// Windows' own are shown too.
    all: bool,
    unread: Vec<String>,
    cut: bool,
    notes: Vec<String>,
    /// Windows gave no list at all.
    refused: bool,
    reading: Option<Reading<Told, Looked>>,
    stands: Option<Stands>,
    /// What was known, and where readings were left behind and how often, when this reading began.
    before: Before,
    /// The places of `items` in the order in which this reading looks at their files, and how many
    /// it has looked at.
    order: Vec<usize>,
    heard: usize,
    /// The entries at which readings were left behind, and how often in a row.
    stuck: HashMap<String, u32>,
    /// The last frame the list was in front, and whether the window had the focus in it.
    seen: Option<u64>,
    focused: bool,
}

/// What decides the order in which a reading looks at the entries' files.
#[derive(Clone, Default)]
struct Before {
    known: HashSet<String>,
    stuck: HashMap<String, u32>,
}

pub struct Lists([Shown; 3]);

impl Default for Lists {
    fn default() -> Self {
        Lists(LISTS.map(Shown::new))
    }
}

impl Lists {
    /// The list behind a tab; none for the first tab.
    fn of(&mut self, tab: usize) -> Option<&mut Shown> {
        self.0.get_mut(tab.checked_sub(1)?)
    }

    /// Starts the reading of the list in front when one is due, and takes in every list's news.
    pub(super) fn update(&mut self, ui: &Ui, tab: usize) {
        if let Some(list) = self.of(tab) {
            list.due(ui);
        }
        for list in &mut self.0 {
            list.hear(ui);
        }
    }

    pub(super) fn summary(&mut self, tab: usize) -> String {
        self.of(tab).map(|l| l.summary()).unwrap_or_default()
    }

    /// Draws the list in `area`, and beside it the tick and what there is to say of the list.
    pub(super) fn show(&mut self, ui: &mut Ui, p: Place, area: Rect, tab: usize, picked: bool) {
        if let Some(list) = self.of(tab) {
            list.show(ui, p, area, picked);
            if picked {
                // Its reading starts with the next frame.
                ui.ctx().request_repaint();
            }
        }
    }
}

impl Shown {
    fn new(which: List) -> Shown {
        Shown {
            which,
            table: table::State::default(),
            items: Vec::new(),
            places: HashMap::new(),
            numbers: HashMap::new(),
            all: false,
            unread: Vec::new(),
            cut: false,
            notes: Vec::new(),
            refused: false,
            reading: None,
            stands: None,
            before: Before::default(),
            order: Vec::new(),
            heard: 0,
            stuck: HashMap::new(),
            seen: None,
            focused: false,
        }
    }

    fn due(&mut self, ui: &Ui) {
        let frame = ui.ctx().cumulative_frame_nr();
        let (focused, asked) = ui.input(|i| (i.focused, i.key_pressed(Key::F5)));
        let opened = self.seen.is_none_or(|n| n + 1 < frame);
        let back = focused && !self.focused;
        (self.seen, self.focused) = (Some(frame), focused);
        if (opened || back || asked) && self.reading.is_none() {
            self.start(ui.ctx());
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        if let Some(made_up) = asked_for() {
            self.made_up(&made_up);
            return;
        }
        let ctx = ctx.clone();
        let which = self.which;
        let before = self.begin();
        self.reading = Reading::start(
            &THREADS,
            Instant::now(),
            move |tell| read(which, &before, tell),
            move || ctx.request_repaint(),
        );
        self.stands = Some(if self.reading.is_some() {
            Stands::Reading
        } else {
            Stands::Late
        });
    }

    /// A new reading begins: what it goes by.
    fn begin(&mut self) -> Before {
        let known = self.items.iter().filter(|i| i.looked.is_some());
        self.before = Before {
            known: known.map(|i| i.row.id.clone()).collect(),
            stuck: self.stuck.clone(),
        };
        (self.order, self.heard) = (Vec::new(), 0);
        self.before.clone()
    }

    /// The reading was left behind: the entry it was at doesn't come first in the next one.
    fn left_behind(&mut self) {
        let at = self.order.get(self.heard).and_then(|i| self.items.get(*i));
        if let Some(item) = at {
            *self.stuck.entry(item.row.id.clone()).or_default() += 1;
        }
    }

    fn hear(&mut self, ui: &Ui) {
        let Some(reading) = &mut self.reading else {
            return;
        };
        let (news, stands) = reading.look(Instant::now());
        for n in news {
            self.news(n);
        }
        if self.stands != Some(stands) {
            self.table.changed();
        }
        self.stands = Some(stands);
        if stands == Stands::Late {
            self.left_behind();
        }
        if stands == Stands::Reading {
            // The limit passes without news to wake the window.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        } else {
            self.reading = None;
        }
    }

    fn news(&mut self, news: News<Told, Looked>) {
        match news {
            News::Rows(Ok(listed)) => self.rows(listed),
            // What was listed before stays, as after any reading that failed.
            News::Rows(Err(_)) => self.refused = true,
            News::Detail(i, looked) => {
                self.heard += 1;
                let Some(item) = self.items.get_mut(i) else {
                    return;
                };
                self.stuck.remove(&item.row.id);
                if item.looked.as_ref() != Some(&looked) {
                    item.looked = Some(looked);
                    self.table.changed();
                }
            }
        }
    }

    /// Takes in a list: what is known of an entry that hasn't changed stays with it until its
    /// files are looked at again.
    fn rows(&mut self, listed: Listed) {
        self.order = order(&listed.rows, &self.before.known, &self.before.stuck);
        let mut known: HashMap<String, Item> = self
            .items
            .drain(..)
            .map(|i| (i.row.id.clone(), i))
            .collect();
        for row in listed.rows {
            let next = self.numbers.len();
            let id = *self.numbers.entry(row.id.clone()).or_insert(next);
            let looked = known
                .remove(&row.id)
                .filter(|old| old.row.same_files(&row))
                .and_then(|old| old.looked);
            let unknown = Known {
                name: row.name.clone(),
                ..Known::default()
            };
            self.items.push(Item {
                id,
                row,
                looked,
                unknown,
            });
        }
        self.places = self
            .items
            .iter()
            .enumerate()
            .map(|(place, i)| (i.id, place))
            .collect();
        (self.unread, self.cut, self.notes) = (listed.unread, listed.cut, listed.notes);
        self.refused = false;
        self.table.changed();
    }

    /// The made-up state asked for, when it is this list's; else its made-up entries.
    fn made_up(&mut self, asked: &str) {
        let mut parts = asked.split(',');
        let state = match parts.next() {
            Some(of) if of == words(self.which).id => parts.next().unwrap_or_default(),
            _ => "",
        };
        let (mut listed, looked) = demo::rows(self.which);
        let mut stands = Stands::Done;
        let mut known = usize::MAX;
        match state {
            "none" => listed.rows.clear(),
            "own" => self.all = true,
            "reading" => {
                listed.rows.clear();
                stands = Stands::Reading;
            }
            "late" => (stands, known) = (Stands::Late, 3),
            "failed" => {
                listed.rows.clear();
                stands = Stands::Failed;
            }
            "unread" => listed.unread = vec![r"\Example\Locked".into(), "Drives".into()],
            _ => {}
        }
        // As a reading tells them: the rows first, then how it ended.
        self.rows(listed);
        for (i, l) in looked.into_iter().enumerate().take(known) {
            self.news(News::Detail(i, l));
        }
        self.stands = Some(stands);
    }

    fn item(&self, id: usize) -> Option<&Item> {
        self.items.get(*self.places.get(&id)?)
    }

    fn words(&self) -> &'static Words {
        words(self.which)
    }

    fn is_own(item: &Item) -> bool {
        item.looked.as_ref().is_some_and(|l| l.own)
    }

    /// Whether an item is in the list now. One that may turn out to be Windows' own waits until it
    /// is known, but not longer than the reading runs.
    fn shows(&self, item: &Item) -> bool {
        self.all
            || match &item.looked {
                Some(l) => !l.own,
                None => self.stands != Some(Stands::Reading) || !may_be_own(item.row.rule),
            }
    }

    fn summary(&self) -> String {
        let w = self.words();
        let shown: Vec<&Item> = self.items.iter().filter(|i| self.shows(i)).collect();
        let count = |on| shown.iter().filter(|i| i.row.on == on).count();
        let (off, unknown) = (count(Some(false)), count(None));
        let mut s = match shown.len() {
            0 => w.label.to_string(),
            1 => format!("1 {}", w.count.0),
            n => format!("{n} {}", w.count.1),
        };
        if off > 0 {
            s += &format!(", {off} switched off");
        }
        if unknown > 0 {
            s += &format!(", {unknown} not known to be on or off");
        }
        let own = self.items.iter().filter(|i| Self::is_own(i)).count();
        if own > 0 && !self.all {
            s += &format!(". Not shown: {own} of {}", w.own.0);
        }
        s
    }

    /// Said in place of the rows when there are none.
    fn message(&self) -> &'static str {
        let w = self.words();
        match self.stands {
            None | Some(Stands::Reading) => w.reading,
            Some(Stands::Late) => "Windows didn't answer in time. Press F5 to try again.",
            Some(Stands::Failed) => "The list couldn't be read. Press F5 to try again.",
            Some(Stands::Done) if self.refused => {
                "Windows didn't give this list. Press F5 to try again."
            }
            Some(Stands::Done) if !self.items.is_empty() => w.only_own,
            Some(Stands::Done) if !self.unread.is_empty() => "Windows didn't give this list.",
            Some(Stands::Done) => w.none,
        }
    }

    /// What there is to say of the whole list, under the buttons.
    fn said(&self) -> String {
        let mut out = self.notes.clone();
        if self.refused && !self.items.is_empty() {
            out.push("Windows didn't give the list again: this is the one from before.".into());
        }
        if !self.unread.is_empty() {
            let mut names = self.unread[..self.unread.len().min(3)].join(", ");
            if self.unread.len() > 3 {
                names += &format!(" and {} more", self.unread.len() - 3);
            }
            out.push(format!("Not read: {names}."));
        }
        if self.cut {
            out.push("There are more than are listed.".into());
        }
        out.join(" ")
    }

    fn show(&mut self, ui: &mut Ui, p: Place, area: Rect, picked: bool) {
        let w = self.words();
        let id = Id::unique(("tools-startup", w.id));
        let x = p.right(879.0);
        let box_top = p.bottom(556.0);
        self.tick(ui, id.with("own"), pos2(x, box_top));

        let ids: Vec<usize> = self
            .items
            .iter()
            .filter(|i| self.shows(i))
            .map(|i| i.id)
            .collect();
        let table = Table {
            id,
            label: w.label,
            area,
            head_h: 34.0,
            row_h: 20.0,
            cols: w.cols,
            ids: &ids,
            levels: &[],
            message: ids.is_empty().then(|| self.message()),
            menu: &[Command::Copy],
            take_keys: picked,
            dev: w.id,
        };
        // The table borrows the page's rows while it has its own state.
        let mut own = std::mem::take(&mut self.table);
        table::show(ui, &table, self, &mut own);
        self.table = own;

        let said = self.said();
        if !said.is_empty() {
            self.say(
                ui,
                id.with("said"),
                pos2(x + 1.0, p.y(346.0)),
                box_top - 8.0,
                &said,
            );
        }
    }

    /// `said` in the column beside the list, down to `bottom`; whole for screen readers and under
    /// the pointer.
    fn say(&self, ui: &mut Ui, id: Id, at: egui::Pos2, bottom: f32, said: &str) {
        const LINE: f32 = 14.0;
        let c = theme::get();
        let mut lines = wrap(ui, said, 117.0);
        let room = ((bottom - at.y) / LINE).floor().max(1.0) as usize;
        let cut = lines.len() > room;
        if cut {
            lines.truncate(room);
            lines[room - 1] = "…".into();
        }
        for (i, line) in lines.iter().enumerate() {
            let at = at + vec2(0.0, LINE * i as f32);
            text::draw(ui, at, line, UI, c.panel_dim, c.page_bg);
        }
        let r = Rect::from_min_size(at, vec2(117.0, LINE * lines.len() as f32));
        let seen = ui.interact(r, id, Sense::hover());
        seen.widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, said));
        if cut {
            seen.on_hover_text(said);
        }
    }

    /// The tick that shows Windows' own too.
    fn tick(&mut self, ui: &mut Ui, id: Id, at: egui::Pos2) {
        let c = theme::get();
        let label = self.words().own.1;
        let r = Rect::from_min_size(at, vec2(119.0, 18.0));
        let resp = ui.interact(r, id, Sense::click());
        if resp.clicked() {
            self.all = !self.all;
            self.table.changed();
        }
        let on = self.all;
        resp.widget_info(|| WidgetInfo::selected(accesskit::Role::CheckBox, true, on, label));
        px_rect(
            ui,
            Rect::from_min_size(at + vec2(0.0, 3.0), vec2(12.0, 12.0)),
            c.box_border,
        );
        px_rect(
            ui,
            Rect::from_min_size(at + vec2(1.0, 4.0), vec2(10.0, 10.0)),
            c.box_fill,
        );
        if on {
            for &(dx, dy, len) in TICK {
                px(ui, at.x + 3.0 + dx, at.y + 6.0 + dy, len, 1.0, c.tick);
            }
        }
        let ink = at + vec2(17.0, 2.0);
        text::draw(ui, ink, label, UI, c.panel_text, c.page_bg);
        if resp.has_focus() {
            crate::list::focus_mark(ui, r.expand2(vec2(1.0, 0.0)), c.panel_text);
        }
    }
}

/// The reading itself, on its own thread.
fn read(which: List, before: &Before, tell: &dyn Fn(News<Told, Looked>) -> bool) {
    #[cfg(windows)]
    {
        use crate::tools::startup::more;
        let listed = more::here(which);
        match &listed {
            Err(e) => tracing::warn!("Startup, {}: no list: {e}", words(which).id),
            Ok(l) if !l.unread.is_empty() => {
                // Their names may be the person's own: only how many.
                tracing::warn!(
                    "Startup, {}: {} places couldn't be read",
                    words(which).id,
                    l.unread.len()
                );
            }
            Ok(_) => {}
        }
        let rows = listed.as_ref().map(|l| l.rows.clone()).unwrap_or_default();
        if !tell(News::Rows(listed)) {
            return;
        }
        for i in order(&rows, &before.known, &before.stuck) {
            let looked = more::look(&rows[i], &crate::win32::programs::ThisPc);
            if !tell(News::Detail(i, looked)) {
                return;
            }
        }
    }
    // Only Windows has these lists.
    #[cfg(not(windows))]
    {
        let _ = (which, before);
        tell(News::Rows(Ok(Listed::default())));
    }
}

fn yes(on: Option<bool>) -> &'static str {
    match on {
        Some(true) => "Yes",
        Some(false) => "No",
        None => "Unknown",
    }
}

impl Shown {
    /// The File column: what it starts, after why there is nothing to tell about it.
    fn file(&self, item: &Item) -> String {
        let (file, why) = match &item.looked {
            Some(l) => (l.details.file.clone(), l.details.why),
            None => (
                first_file(&item.row),
                match self.stands {
                    Some(Stands::Late) => Some("not read in time"),
                    Some(Stands::Failed) => Some("couldn't be read"),
                    _ => None,
                },
            ),
        };
        match why {
            Some(why) if file.is_empty() => sentence(why),
            Some(why) => format!("{}: {file}", sentence(why)),
            None => file,
        }
    }

    fn part(&self, item: &Item, part: Part) -> String {
        match part {
            Part::On => yes(item.row.on).into(),
            Part::Running => yes(item.row.running).into(),
            Part::Starts => item.row.starts.clone(),
            Part::Name => item.row.name.clone(),
            Part::Publisher => item
                .looked
                .as_ref()
                .and_then(|l| l.details.publisher.clone())
                .unwrap_or_default(),
            Part::File => self.file(item),
        }
    }
}

impl Rows for Shown {
    fn cell(&self, id: usize, col: usize) -> String {
        match (self.item(id), self.words().parts.get(col)) {
            (Some(item), Some(part)) => self.part(item, *part),
            _ => String::new(),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let text = self.cell(id, col);
        if text.is_empty() {
            SortKey::Missing
        } else {
            SortKey::text(&text)
        }
    }

    fn name(&self, id: usize) -> String {
        let Some(item) = self.item(id) else {
            return String::new();
        };
        let mut s = format!(
            "{}, {}",
            item.row.name,
            match item.row.on {
                Some(true) => "on",
                Some(false) => "off",
                None => "not known to be on or off",
            }
        );
        if item.row.running == Some(true) {
            s += ", running";
        }
        for part in [Part::Starts, Part::Publisher, Part::File] {
            let text = self.part(item, part);
            if !text.is_empty() {
                s += &format!(", {text}");
            }
        }
        s
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        let item = self.item(id)?;
        match &item.looked {
            Some(l) => Some(&l.details.icon),
            // Its own icon comes in a moment.
            None if self.stands == Some(Stands::Reading) => None,
            None => Some(&item.unknown),
        }
    }

    fn dim(&self, id: usize) -> bool {
        self.item(id).is_some_and(|i| i.row.on == Some(false))
    }

    fn note(&self, id: usize) -> Option<String> {
        let notes = &self.item(id)?.row.notes;
        (!notes.is_empty()).then(|| notes.join(" "))
    }
}

#[cfg(test)]
mod tests;
