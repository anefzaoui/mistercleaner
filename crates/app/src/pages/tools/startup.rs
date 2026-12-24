//! Tools > Startup (#22): what starts with Windows, in the reference's layout (docs/spec/startup.md).
//! It only reads: the buttons that would change an entry are off until each has its exact undo.
//!
//! The list is read when the page opens, when the window is used again, and with F5, on a thread
//! of its own ([`crate::tools::reading`]); what was listed stays until the new reading has it.

use std::collections::HashMap;
use std::time::Instant;

use egui::{Id, Key, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};

use crate::appicons::Known;
use crate::list::{Command, SortKey};
use crate::metrics::Place;
use crate::pages::custom::px;
use crate::pages::table::{self, Col, Rows, Table, px_rect, wrap};
use crate::text::{self, Style, UI, UI_BOLD};
use crate::theme;
use crate::tools::demo;
use crate::tools::reading::{News, Reading, Stands, THREADS};
use crate::tools::startup::{Details, Entry, Listed};

// Enable, Disable and Delete are drawn off, and start nothing.
const _: () = assert!(
    !crate::abilities::SWITCH_STARTUP,
    "no button switches an entry yet"
);

const COLS: [Col; 5] = [
    Col::new("Enabled", 60.0),
    Col::new("Key", 120.0),
    Col {
        icon: true,
        ..Col::new("Program", 240.0)
    },
    Col::new("Publisher", 180.0),
    Col::new("File", 700.0),
];

/// The tabs, their x and width, and what the ones without a list yet say.
const TABS: [(&str, f32, f32, &str); 4] = [
    ("Windows", 268.0, 150.0, ""),
    (
        "Scheduled Tasks",
        418.0,
        148.0,
        "Scheduled tasks aren't listed yet. They come in a later version.",
    ),
    (
        "Context Menu",
        566.0,
        148.0,
        "What programs add to the right-click menu isn't listed yet. It comes in a later version.",
    ),
    (
        "Windows Services",
        714.0,
        154.0,
        "Services aren't listed yet. They come in a later version.",
    ),
];

/// Why the buttons beside the list are off.
const OFF: &str = "Not available yet. Mister Cleaner only shows this list for now: changing an \
                   entry comes once it can be undone exactly.";

/// The line above the list.
const STRIP: Style = Style { px: 12, ..UI };

struct Item {
    id: usize,
    entry: Entry,
    details: Option<Details>,
    /// Shown when the reading ended before it came to the entry's file (GENERIC_USES).
    unknown: Known,
}

/// The page's state across frames.
#[derive(Default)]
pub struct State {
    tab: usize,
    table: table::State,
    items: Vec<Item>,
    /// Where each item stands in `items`, by its number: the table asks for every cell by it.
    places: HashMap<usize, usize>,
    /// The places that couldn't be read, and the ones that hold more than is read.
    unread: Vec<&'static str>,
    cut: Vec<&'static str>,
    /// Whose entries these are.
    account: Option<String>,
    /// Each entry's number for the list, by its own id: it keeps it from one reading to the next.
    numbers: HashMap<String, usize>,
    reading: Option<Reading<Listed, Details>>,
    /// How the last reading stands; none before the first.
    stands: Option<Stands>,
    /// The last reading has told its list: the entries shown aren't an earlier one's.
    fresh: bool,
    /// The last frame the page was drawn in, and whether the window had the focus in it.
    seen: Option<u64>,
    focused: bool,
}

impl State {
    /// Takes in a list of entries: what is known of one that hasn't changed stays with it until
    /// its file is read again.
    fn rows(&mut self, listed: Listed) {
        let mut known: HashMap<String, Item> = self
            .items
            .drain(..)
            .map(|i| (i.entry.id.clone(), i))
            .collect();
        for entry in listed.entries {
            let next = self.numbers.len();
            let id = *self.numbers.entry(entry.id.clone()).or_insert(next);
            let details = known
                .remove(&entry.id)
                .filter(|old| old.entry.same_source(&entry))
                .and_then(|old| old.details);
            let unknown = Known {
                name: entry.name.clone(),
                ..Known::default()
            };
            self.items.push(Item {
                id,
                entry,
                details,
                unknown,
            });
        }
        self.places = self
            .items
            .iter()
            .enumerate()
            .map(|(place, i)| (i.id, place))
            .collect();
        self.unread = listed.unread;
        self.cut = listed.cut;
        self.account = listed.account;
        self.fresh = true;
        self.table.changed();
    }

    fn news(&mut self, news: News<Listed, Details>) {
        match news {
            News::Rows(listed) => self.rows(listed),
            News::Detail(i, details) => {
                if let Some(item) = self.items.get_mut(i)
                    && item.details.as_ref() != Some(&details)
                {
                    item.details = Some(details);
                    self.table.changed();
                }
            }
        }
    }

    /// Starts a reading when one is due, and takes in what the running one has told.
    fn update(&mut self, ui: &Ui) {
        let frame = ui.ctx().cumulative_frame_nr();
        let (focused, asked) = ui.input(|i| (i.focused, i.key_pressed(Key::F5)));
        let opened = self.seen.is_none_or(|n| n + 1 < frame);
        let back = focused && !self.focused;
        (self.seen, self.focused) = (Some(frame), focused);
        if (opened || back || asked) && self.reading.is_none() {
            self.start(ui.ctx());
        }
        self.look(ui.ctx());
    }

    /// Reads the list anew, for Health Check (#29). A reading still held may have been started
    /// long ago (a check that was cancelled): nobody listens to it any more.
    pub(in crate::pages) fn read_now(&mut self, ctx: &egui::Context) {
        self.start(ctx);
    }

    /// Takes in what the running reading has told; whether it goes on.
    pub(in crate::pages) fn look(&mut self, ctx: &egui::Context) -> bool {
        let Some(reading) = &mut self.reading else {
            return false;
        };
        let (news, stands) = reading.look(Instant::now());
        for n in news {
            self.news(n);
        }
        self.stands = Some(stands);
        if stands == Stands::Reading {
            // The limit passes without news to wake the window.
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        } else {
            self.reading = None;
        }
        stands == Stands::Reading
    }

    /// What the last reading told, for Health Check: how many are on, or why that isn't known.
    pub(in crate::pages) fn told(&self) -> Result<mcl_health::cards::Startup, String> {
        let told = matches!(
            self.stands,
            Some(Stands::Done | Stands::Late | Stands::Failed)
        );
        // One that failed before it had anything has nothing to tell either.
        let nothing = self.stands == Some(Stands::Failed) && self.items.is_empty();
        if !self.fresh || !told || nothing {
            return Err(match self.stands {
                Some(Stands::Late) => "Windows didn't answer in time.",
                _ => "The list of what starts with Windows couldn't be read.",
            }
            .into());
        }
        let count = |on| self.items.iter().filter(|i| i.entry.on == on).count();
        Ok(mcl_health::cards::Startup {
            on: count(Some(true)),
            off: count(Some(false)),
            unknown: count(None),
            unread: (self.unread.iter().chain(&self.cut).map(|p| p.to_string())).collect(),
            account: self.account.clone(),
        })
    }

    /// The table of the entries in `area`, `own` its state there: this page's, or Health Check's,
    /// which says `instead` in place of the rows where its check has no list.
    pub(in crate::pages) fn show_table(
        &self,
        ui: &mut Ui,
        (id, area): (Id, Rect),
        take_keys: bool,
        instead: Option<&str>,
        own: &mut table::State,
    ) {
        let ids: Vec<usize> = match instead {
            Some(_) => Vec::new(),
            None => self.items.iter().map(|i| i.id).collect(),
        };
        let table = Table {
            id,
            label: "Startup programs",
            area,
            head_h: 34.0,
            row_h: 20.0,
            cols: &COLS,
            ids: &ids,
            levels: &[],
            message: instead.or(self.message()),
            menu: &[Command::Copy],
            take_keys,
            dev: "startup",
        };
        table::show(ui, &table, self, own);
    }

    fn start(&mut self, ctx: &egui::Context) {
        self.fresh = false;
        self.reading = None;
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
        let (mut listed, details) = demo::startup();
        let mut stands = Stands::Done;
        match which {
            "none" => listed.entries.clear(),
            "unread" => {
                listed.entries.clear();
                listed.unread = vec!["HKCU:Run", "HKLM:Run"];
            }
            "reading" => {
                listed.entries.clear();
                stands = Stands::Reading;
            }
            "late" => stands = Stands::Late,
            "failed" => {
                listed.entries.clear();
                stands = Stands::Failed;
            }
            "tasks" => self.tab = 1,
            "menu" => self.tab = 2,
            "services" => self.tab = 3,
            _ => {}
        }
        // With no answer in time, some entries' files haven't been looked at.
        let known = if stands == Stands::Late {
            4
        } else {
            usize::MAX
        };
        self.rows(listed);
        for (i, d) in details.into_iter().enumerate().take(known) {
            self.news(News::Detail(i, d));
        }
        self.stands = Some(stands);
    }

    fn item(&self, id: usize) -> Option<&Item> {
        self.items.get(*self.places.get(&id)?)
    }

    /// Said in place of the rows when there are none.
    fn message(&self) -> Option<&'static str> {
        if !self.items.is_empty() {
            return None;
        }
        Some(match self.stands {
            None | Some(Stands::Reading) => "Reading what starts with Windows…",
            Some(Stands::Late) => "Windows didn't answer in time. Press F5 to try again.",
            Some(Stands::Failed) => "The list couldn't be read. Press F5 to try again.",
            Some(Stands::Done) if !self.unread.is_empty() => "Windows didn't give this list.",
            Some(Stands::Done) => "Nothing starts with Windows.",
        })
    }

    /// The line above the list: how many there are, whose they are (Mister Cleaner started with
    /// another administrator's password shows that account's), and what couldn't be read.
    fn summary(&self) -> String {
        let n = self.items.len();
        let count = |on| self.items.iter().filter(|i| i.entry.on == on).count();
        let (off, unknown) = (count(Some(false)), count(None));
        let mut s = match n {
            0 => String::from("Programs that start with Windows"),
            1 => String::from("1 entry"),
            _ => format!("{n} entries"),
        };
        if off > 0 {
            s += &format!(", {off} switched off");
        }
        if unknown > 0 {
            s += &format!(", {unknown} not known to be on or off");
        }
        if let Some(account) = &self.account {
            s += &format!(". Account: {account}");
        }
        if !self.unread.is_empty() {
            s += &format!(". Not read: {}", self.unread.join(", "));
        }
        if !self.cut.is_empty() {
            s += &format!(". Only the first 5,000 of: {}", self.cut.join(", "));
        }
        s
    }
}

/// The reading itself, on its own thread.
fn read(tell: &dyn Fn(News<Listed, Details>) -> bool) {
    #[cfg(windows)]
    {
        use crate::tools::startup;
        let pc = crate::win32::programs::ThisPc;
        let listed = startup::entries(&pc);
        for place in &listed.unread {
            tracing::warn!("Startup: {place} couldn't be read");
        }
        let entries = listed.entries.clone();
        if !tell(News::Rows(listed)) {
            return;
        }
        for (i, e) in entries.iter().enumerate() {
            if !tell(News::Detail(i, startup::details(e, &pc))) {
                return;
            }
        }
    }
    // Only Windows has these places.
    #[cfg(not(windows))]
    tell(News::Rows(Listed::default()));
}

/// `s` with its first letter as a sentence starts.
fn sentence(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

impl State {
    /// The File column: the command or file, after why there is nothing to tell about it.
    fn file(&self, item: &Item) -> String {
        let (file, why) = match &item.details {
            Some(d) => (d.file.as_str(), d.why),
            None => (
                item.entry.command.as_str(),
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
            None => file.to_string(),
        }
    }
}

impl Rows for State {
    fn cell(&self, id: usize, col: usize) -> String {
        let Some(item) = self.item(id) else {
            return String::new();
        };
        match col {
            0 => match item.entry.on {
                Some(true) => "Yes",
                Some(false) => "No",
                None => "Unknown",
            }
            .into(),
            1 => item.entry.place.label().into(),
            2 => item.entry.name.clone(),
            3 => item
                .details
                .as_ref()
                .and_then(|d| d.publisher.clone())
                .unwrap_or_default(),
            _ => self.file(item),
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
            "{}, {}, {}",
            item.entry.name,
            match item.entry.on {
                Some(true) => "on",
                Some(false) => "off",
                None => "not known to be on or off",
            },
            item.entry.place.means()
        );
        for part in [self.cell(id, 3), self.cell(id, 4)] {
            if !part.is_empty() {
                s += &format!(", {part}");
            }
        }
        s
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        let item = self.item(id)?;
        match &item.details {
            Some(d) => Some(&d.icon),
            // Its own icon comes in a moment.
            None if self.stands == Some(Stands::Reading) => None,
            None => Some(&item.unknown),
        }
    }

    fn dim(&self, id: usize) -> bool {
        self.item(id).is_some_and(|i| i.entry.on == Some(false))
    }

    fn note(&self, id: usize) -> Option<String> {
        let entry = &self.item(id)?.entry;
        let means = entry.place.means();
        Some(match entry.on {
            Some(true) => means.into(),
            Some(false) => format!("{means}, but is switched off"),
            None => format!("{means}. Windows' record of whether it is on couldn't be read"),
        })
    }
}

/// Draws the page in the section's content area `r` (the sub-page list is drawn already).
pub fn startup(ui: &mut Ui, r: Rect, st: &mut State) {
    st.update(ui);
    let c = theme::get();
    let p = Place::new(r);

    // The strip with the count, the lines around it, and the page under it.
    let right = r.right();
    px(
        ui,
        p.x(256.0),
        p.y(60.0),
        right - p.x(256.0),
        35.0,
        c.content_bg,
    );
    let page = Rect::from_min_max(p.at(257.0, 95.0), r.max);
    px_rect(ui, page, c.page_bg);
    px(
        ui,
        p.x(256.0),
        p.y(94.0),
        right - p.x(256.0),
        1.0,
        c.panel_border,
    );
    px(ui, p.x(256.0), p.y(60.0), 1.0, r.height(), c.panel_border);
    let summary = st.summary();
    label(
        ui,
        Id::unique("startup-summary"),
        pos2(p.x(269.0), p.y(70.0)),
        &summary,
        STRIP,
    );

    // The frame, the tabs in it and the table under them.
    let frame = Rect::from_min_max(p.at(267.0, 103.0), pos2(p.right(869.0), p.bottom(617.0)));
    px_rect(ui, frame, c.panel_border);
    px_rect(ui, frame.shrink(1.0), c.content_bg);
    let picked = tabs(ui, p, frame, &mut st.tab);
    let area = Rect::from_min_max(p.at(268.0, 141.0), frame.max - vec2(1.0, 1.0));
    let id = Id::unique("tools-startup");
    if st.tab == 0 {
        // The table borrows the page's rows while it has its own state.
        let mut own = std::mem::take(&mut st.table);
        st.show_table(ui, (id, area), picked, None, &mut own);
        st.table = own;
    } else {
        let at = area.min + vec2(12.0, 10.0);
        label(ui, id.with("later"), at, TABS[st.tab].3, UI);
    }

    // The buttons, all off, and why.
    let x = p.right(879.0);
    for (name, y) in [("Enable", 103.0), ("Disable", 141.0), ("Delete", 179.0)] {
        off(
            ui,
            Rect::from_min_size(pos2(x, p.y(y)), vec2(119.0, 33.0)),
            name,
        );
    }
    for (i, line) in wrap(ui, OFF, 117.0).iter().enumerate() {
        let at = pos2(x + 1.0, p.y(222.0 + 14.0 * i as f32));
        text::draw(ui, at, line, UI, c.panel_dim, c.page_bg);
    }
    let save = Rect::from_min_size(pos2(x, p.bottom(584.0)), vec2(119.0, 33.0));
    off(ui, save, "Save to text file...");
}

/// A line of text, for screen readers too.
fn label(ui: &mut Ui, id: Id, at: egui::Pos2, s: &str, style: Style) {
    let c = theme::get();
    let r = text::draw(ui, at, s, style, c.panel_text, c.content_bg);
    ui.interact(r, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, s));
}

/// A button that is off; screen readers are told it is, and why.
fn off(ui: &mut Ui, r: Rect, name: &str) {
    let c = theme::get();
    px_rect(ui, r, c.action_off_bg);
    let ty = r.top() + 10.0;
    text::draw_centered(
        ui,
        r.center().x,
        ty,
        name,
        UI_BOLD,
        c.action_off_text,
        c.action_off_bg,
    );
    let id = Id::unique(("startup-off", name));
    ui.interact(r, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, false, name));
    ui.ctx()
        .accesskit_node_builder(id, |b| b.set_description(OFF));
}

/// The tabs over the table; true when one was picked.
fn tabs(ui: &mut Ui, p: Place, frame: Rect, tab: &mut usize) -> bool {
    let c = theme::get();
    let before = *tab;
    let rect = |i: usize| {
        let (_, x, w, _) = TABS[i];
        Rect::from_min_size(p.at(x, 104.0), vec2(w, 36.0))
    };
    let mut rings = Vec::new();
    for (i, (name, ..)) in TABS.iter().enumerate() {
        let resp = ui.interact(rect(i), Id::unique(("startup-tab", i)), Sense::click());
        if resp.clicked() {
            *tab = i;
        }
        let on = *tab == i;
        resp.widget_info(|| WidgetInfo::selected(accesskit::Role::Tab, true, on, *name));
        rings.push(resp.has_focus());
    }
    for (i, (name, ..)) in TABS.iter().enumerate() {
        let r = rect(i);
        let on = *tab == i;
        let bg = if on { c.content_bg } else { c.tab_off };
        px_rect(ui, r, bg);
        if on {
            px(ui, r.left(), r.top(), r.width(), 2.0, c.tab_line);
        } else if i + 1 < TABS.len() && *tab != i + 1 {
            // Between two tabs that are both behind.
            px(ui, r.right() - 1.0, r.top(), 1.0, r.height(), c.content_bg);
        }
        let ty = r.top() + 11.0;
        // The labels are 148 px apart, whatever their tab's own width.
        let middle = p.x(344.0 + 148.0 * i as f32);
        text::draw_centered(ui, middle, ty, name, UI, c.tab_text, bg);
        if rings[i] {
            crate::list::focus_mark(ui, r.shrink(3.0), c.tab_text);
        }
    }
    // Right of the tabs in a wider window, and the line under them all.
    let end = rect(TABS.len() - 1).right();
    px(
        ui,
        end,
        p.y(104.0),
        frame.right() - 1.0 - end,
        36.0,
        c.tab_off,
    );
    px(
        ui,
        frame.left(),
        p.y(140.0),
        frame.width(),
        1.0,
        c.panel_border,
    );
    *tab != before
}

#[cfg(test)]
mod tests;
