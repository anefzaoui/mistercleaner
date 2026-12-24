//! Tools > Browser Plugins (#23): the extensions of each browser on this PC, a tab for each
//! browser, in Startup's layout (docs/spec/browser-plugins.md). It only reads. No program outside
//! can switch or remove an extension of a Chromium browser or of Firefox safely, so the page says
//! so and opens the browser's own page for it.
//!
//! The browsers are read when the page opens, when the window is used again, and with F5, on a
//! thread of its own; what was listed stays until the new reading has ended.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::Instant;

use egui::{Id, Key, Pos2, Rect, Response, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};
use mcl_plugins::Family;

use crate::appicons::{self, Known};
use crate::list::{Command, SortKey};
use crate::metrics::Place;
use crate::pages::custom::px;
use crate::pages::table::{self, Col, Rows, Table, measure, px_rect, wrap};
use crate::text::{self, Style, UI, UI_BOLD};
use crate::theme;
use crate::tools::plugins::{Listed, Row, Tab, demo};
use crate::tools::reading::{News, Reading, Stands, THREADS};

// Internet Explorer's Enable, Disable and Delete are drawn off, and start nothing.
const _: () = assert!(
    !crate::abilities::SWITCH_PLUGINS,
    "no button switches an add-on yet"
);

const COLS: [Col; 7] = [
    Col::new("Enabled", 60.0),
    Col {
        icon: true,
        ..Col::new("Name", 240.0)
    },
    Col::new("Version", 90.0),
    Col::new("Publisher", 160.0),
    Col::new("Profile", 120.0),
    Col::new("Added by", 90.0),
    Col::new("File", 700.0),
];

const OFF: &str = "Not available yet. Mister Cleaner only shows this list for now: changing an \
                   add-on comes once it can be undone exactly.";
/// Chrome and its relatives refuse a page of their own as an argument, so its address is copied.
const CHROMIUM: &str = "This browser guards its list of extensions: a change from outside isn't \
                        accepted. Switch or remove one on the browser's own page.";
const FIREFOX: &str = "This browser keeps its list of extensions for itself: a change from outside \
                       can break it. Switch or remove one on the browser's own page.";

/// The line above the list.
const STRIP: Style = Style { px: 12, ..UI };

/// All that a reading has found so far.
#[derive(Clone, Debug, Default, PartialEq)]
struct Found {
    listed: Listed,
    /// Whose browsers these are.
    account: Option<String>,
}

/// A browser's tab, and its list's state across frames.
struct Shown {
    tab: Tab,
    /// The rows' numbers for the list, and where each stands in `tab.rows`.
    ids: Vec<usize>,
    places: HashMap<usize, usize>,
    table: table::State,
}

/// Starts a program with an argument, as the desktop's own user.
type Start = fn(&Path, &str) -> std::io::Result<()>;

/// What came of the last click on the button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said {
    Starting,
    Started,
    Failed,
}

/// The page's state across frames.
#[derive(Default)]
pub struct State {
    shown: Vec<Shown>,
    /// The tab in front, by its key: two browsers may have one name.
    front: String,
    /// Places where a browser may be that couldn't be looked at.
    unread: Vec<String>,
    account: Option<String>,
    /// Each row's number, by its browser's key and its own id: it keeps it from one reading to the next.
    numbers: HashMap<(String, String), usize>,
    reading: Option<Reading<Found, ()>>,
    /// The running reading's news, held back while an earlier list is shown.
    held: Option<Found>,
    /// Whether a reading ended: until then its news shows as it comes.
    read_once: bool,
    stands: Option<Stands>,
    seen: Option<u64>,
    focused: bool,
    /// What starts a browser; none in tests and made-up states, where nothing is started.
    start: Option<Start>,
    starting: Option<Receiver<bool>>,
    /// The key of the browser it is about, and what came of it.
    said: Option<(String, Said)>,
}

impl Shown {
    fn row(&self, id: usize) -> Option<&Row> {
        self.tab.rows.get(*self.places.get(&id)?)
    }
}

impl State {
    /// Takes in what a reading found: a tab keeps its list's selection, sort and place.
    fn take(&mut self, found: Found) {
        let old = self.shown.drain(..).map(|s| (s.tab.key.clone(), s));
        let mut old: HashMap<String, Shown> = old.collect();
        for tab in found.listed.tabs {
            let mut ids = Vec::with_capacity(tab.rows.len());
            let mut places = HashMap::new();
            for (place, row) in tab.rows.iter().enumerate() {
                let next = self.numbers.len();
                let key = (tab.key.clone(), row.id.clone());
                let id = *self.numbers.entry(key).or_insert(next);
                // The same extension twice in one file: once in the list.
                if let std::collections::hash_map::Entry::Vacant(e) = places.entry(id) {
                    e.insert(place);
                    ids.push(id);
                }
            }
            let mut table = old.remove(&tab.key).map(|o| o.table).unwrap_or_default();
            table.changed();
            self.shown.push(Shown {
                tab,
                ids,
                places,
                table,
            });
        }
        self.unread = found.listed.unread;
        self.account = found.account;
    }

    /// Which tab is in front: the one picked, else the first.
    fn at(&self) -> usize {
        let picked = self.shown.iter().position(|s| s.tab.key == self.front);
        picked.unwrap_or(0)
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
        self.started();
        let Some(reading) = &mut self.reading else {
            return;
        };
        let (news, stands) = reading.look(Instant::now());
        self.news(news, stands);
        if stands == Stands::Reading {
            // The limit passes without news to wake the window.
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        } else {
            self.reading = None;
        }
    }

    /// Each piece of news is all that is known so far. The first reading shows as it comes; a later
    /// one takes the list's place once it has ended well, so that no row goes and comes back.
    fn news(&mut self, news: Vec<News<Found, ()>>, stands: Stands) {
        let last = news.into_iter().rev().find_map(|n| match n {
            News::Rows(found) => Some(found),
            News::Detail(..) => None,
        });
        if last.is_some() {
            self.held = last;
        }
        if (!self.read_once || stands == Stands::Done)
            && let Some(found) = self.held.take()
        {
            self.take(found);
        }
        if stands != Stands::Reading {
            self.held = None;
        }
        self.read_once |= stands == Stands::Done;
        self.stands = Some(stands);
    }

    fn start(&mut self, ctx: &egui::Context) {
        if let Some(made_up) = demo::asked_for() {
            self.made_up(&made_up);
            return;
        }
        #[cfg(windows)]
        {
            self.start = Some(crate::win32::plugins::start);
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
        self.take(Found {
            listed: Listed {
                tabs: demo::tabs(which),
                unread: demo::unread(which),
            },
            account: Some("someone".into()),
        });
        self.stands = Some(match which {
            "reading" => Stands::Reading,
            "late" => Stands::Late,
            "failed" => Stands::Failed,
            _ => Stands::Done,
        });
    }

    /// Said in place of the rows when there are none.
    fn message(&self) -> Option<&'static str> {
        let front = self.shown.get(self.at());
        if front.is_some_and(|s| !s.tab.rows.is_empty()) {
            return None;
        }
        Some(match (self.stands, front) {
            (None | Some(Stands::Reading), _) => "Reading the browsers' extensions…",
            (Some(Stands::Late), _) => "The files didn't answer in time. Press F5 to try again.",
            (Some(Stands::Failed), _) => "The list couldn't be read. Press F5 to try again.",
            (_, None) if !self.unread.is_empty() => "The browsers' folders couldn't be read.",
            (_, None) => "No browser was found for this account.",
            (_, Some(s)) if !s.tab.unread.is_empty() => {
                "The extensions of this browser couldn't be read."
            }
            _ => "This browser has no extensions.",
        })
    }

    /// The line above the list: how many there are, whose they are, and what couldn't be read.
    fn summary(&self) -> String {
        let front = self.shown.get(self.at());
        let mut s = match front {
            None => String::from("Browser extensions"),
            Some(b) => {
                let n = b.ids.len();
                let mut s = match n {
                    1 => String::from("1 extension"),
                    _ => format!("{n} extensions"),
                };
                if b.tab.profiles > 1 {
                    s += &format!(" in {} profiles", b.tab.profiles);
                }
                let count = |on| {
                    b.ids
                        .iter()
                        .filter(move |i| b.row(**i).is_some_and(|r| r.on == on))
                };
                let (off, unknown) = (count(Some(false)).count(), count(None).count());
                if off > 0 {
                    s += &format!(", {off} switched off");
                }
                if unknown > 0 {
                    s += &format!(", {unknown} not known to be on or off");
                }
                s
            }
        };
        if let Some(account) = &self.account {
            s += &format!(". Account: {account}");
        }
        match self.stands {
            Some(Stands::Late) => s += ". Not everything was read in time: F5 tries again",
            Some(Stands::Failed) => s += ". The reading failed: F5 tries again",
            _ => {}
        }
        if let Some(b) = front {
            if b.tab.cut {
                s += ". There are more than are listed here";
            }
            for u in &b.tab.unread {
                s += &format!(". {u}");
            }
        }
        for u in &self.unread {
            s += &format!(". {u}");
        }
        s
    }

    /// Opens the browser in front, on a thread of its own: Windows' shell may take its time.
    fn open(&mut self, ctx: &egui::Context) {
        let Some(tab) = self.shown.get(self.at()).map(|s| &s.tab) else {
            return;
        };
        let (Some(start), Some(program)) = (self.start, tab.program.clone()) else {
            return;
        };
        if self.starting.is_some() {
            return;
        }
        // Firefox opens its page itself. The others are only started, the address to paste.
        let argument = if tab.family == Family::Firefox {
            tab.address
        } else {
            ctx.copy_text(tab.address.to_string());
            ""
        };
        let key = tab.key.clone();
        let (tell, told) = mpsc::channel();
        let ctx = ctx.clone();
        let thread = std::thread::Builder::new()
            .name("mcl-open-browser".into())
            .spawn(move || {
                let done = start(&program, argument);
                if let Err(e) = &done {
                    tracing::warn!("Browser Plugins: the browser couldn't be started: {e}");
                }
                drop(tell.send(done.is_ok()));
                ctx.request_repaint();
            });
        let said = if thread.is_ok() {
            self.starting = Some(told);
            Said::Starting
        } else {
            Said::Failed
        };
        self.said = Some((key, said));
    }

    /// Takes in what came of a start.
    fn started(&mut self) {
        let Some(told) = &self.starting else { return };
        let ok = match told.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(ok) => ok,
            Err(TryRecvError::Disconnected) => false,
        };
        self.starting = None;
        if let Some(said) = &mut self.said {
            said.1 = if ok { Said::Started } else { Said::Failed };
        }
    }
}

/// The reading itself, on its own thread.
fn read(tell: &dyn Fn(News<Found, ()>) -> bool) {
    #[cfg(windows)]
    let account = {
        use crate::tools::Pc;
        let own = crate::cleaning::account::Account::current().own;
        own.then(|| crate::win32::programs::ThisPc.account())
            .flatten()
            .map(|a| crate::tools::plain::plain(&a))
            .filter(|a| !a.is_empty())
    };
    #[cfg(not(windows))]
    let account = None;
    crate::tools::plugins::read(&|listed| {
        tell(News::Rows(Found {
            listed,
            account: account.clone(),
        }))
    });
}

impl Rows for Shown {
    fn cell(&self, id: usize, col: usize) -> String {
        let Some(r) = self.row(id) else {
            return String::new();
        };
        match col {
            0 => match r.on {
                Some(true) => "Yes",
                Some(false) => "No",
                None => "Unknown",
            }
            .into(),
            1 => r.name.clone(),
            2 => r.version.clone(),
            3 => r.publisher.clone(),
            4 => r.profile.clone(),
            5 => r.added().into(),
            _ => r.file.clone(),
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
        let Some(r) = self.row(id) else {
            return String::new();
        };
        let on = match r.on {
            Some(true) => "on",
            Some(false) => "off",
            None => "not known to be on or off",
        };
        let mut s = format!("{}, {on}, {}", r.name, r.added_means());
        for (what, part) in [
            ("version ", &r.version),
            ("", &r.publisher),
            ("profile ", &r.profile),
            ("", &r.file),
        ] {
            if !part.is_empty() {
                s += &format!(", {what}{part}");
            }
        }
        s
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        self.row(id).map(|r| &r.icon)
    }

    fn dim(&self, id: usize) -> bool {
        self.row(id).is_some_and(|r| r.on == Some(false))
    }

    fn note(&self, id: usize) -> Option<String> {
        let r = self.row(id)?;
        let means = r.added_means();
        Some(match (r.on, r.off) {
            (Some(true), _) => means.into(),
            (Some(false), Some(why)) => format!("{means}. Off: {why}"),
            (Some(false), None) => format!("{means}. It is switched off"),
            (None, _) => format!("{means}. Whether it is on couldn't be read"),
        })
    }
}

/// The height of a line of tabs.
const TAB_H: f32 = 36.0;

/// Where each tab stands in `width`, from the top left: as wide as its icon and name need, on
/// another line when they don't fit. And how many lines there are.
fn places(widths: &[f32], width: f32) -> (Vec<Rect>, usize) {
    let (mut out, mut x, mut line) = (Vec::new(), 0.0, 0);
    for w in widths {
        let w = w.min(width);
        if x > 0.0 && x + w > width {
            (x, line) = (0.0, line + 1);
        }
        let at = pos2(x, line as f32 * TAB_H);
        out.push(Rect::from_min_size(at, vec2(w, TAB_H)));
        x += w;
    }
    (out, line + 1)
}

/// Draws the page in the section's content area `r` (the sub-page list is drawn already).
pub fn plugins(ui: &mut Ui, r: Rect, st: &mut State) {
    st.update(ui);
    let c = theme::get();
    let p = Place::new(r);

    // The strip with the count, the lines around it, and the page under it: Startup's.
    let (left, right) = (p.x(256.0), r.right());
    px(ui, left, p.y(60.0), right - left, 35.0, c.content_bg);
    let page = Rect::from_min_max(p.at(257.0, 95.0), r.max);
    px_rect(ui, page, c.page_bg);
    px(ui, left, p.y(94.0), right - left, 1.0, c.panel_border);
    px(ui, left, p.y(60.0), 1.0, r.height(), c.panel_border);

    let frame = Rect::from_min_max(p.at(267.0, 103.0), pos2(p.right(869.0), p.bottom(617.0)));
    px_rect(ui, frame, c.panel_border);
    px_rect(ui, frame.shrink(1.0), c.content_bg);
    let (picked, below) = tabs(ui, frame.shrink(1.0), st);
    // After the tabs: it is about the one in front.
    let summary = st.summary();
    summary_line(ui, pos2(p.x(269.0), p.y(70.0)), right - 8.0, &summary);

    let front = st.at();
    let message = st.message();
    let area = Rect::from_min_max(pos2(frame.left() + 1.0, below), frame.max - vec2(1.0, 1.0));
    let id = Id::unique("tools-plugins");
    let nothing = Shown {
        tab: demo::nothing(),
        ids: Vec::new(),
        places: HashMap::new(),
        table: table::State::default(),
    };
    let mut own = st
        .shown
        .get_mut(front)
        .map(|s| std::mem::take(&mut s.table))
        .unwrap_or_default();
    let shown = st.shown.get(front).unwrap_or(&nothing);
    let table = Table {
        id: id.with(&shown.tab.key),
        label: "Browser extensions",
        area,
        head_h: 34.0,
        row_h: 20.0,
        cols: &COLS,
        ids: &shown.ids,
        levels: &[],
        message,
        menu: &[Command::Copy],
        take_keys: picked,
        dev: "plugins",
    };
    // The table borrows the browser's rows while it has its own state.
    table::show(ui, &table, shown, &mut own);
    if let Some(s) = st.shown.get_mut(front) {
        s.table = own;
    }

    beside(ui, p, st);
}

/// The buttons beside the list, and what there is to say about them.
fn beside(ui: &mut Ui, p: Place, st: &mut State) {
    let c = theme::get();
    let x = p.right(879.0);
    let button = |y: f32| Rect::from_min_size(pos2(x, y), vec2(119.0, 33.0));
    let mut y = p.y(103.0);
    let mut lines: Vec<String> = Vec::new();
    let front = st.shown.get(st.at()).map(|s| &s.tab);
    match front {
        None => {}
        Some(t) if t.family == Family::InternetExplorer => {
            for name in ["Enable", "Disable", "Delete"] {
                off(ui, button(y), name, OFF);
                y += 38.0;
            }
            lines.push(OFF.into());
        }
        Some(t) => {
            let firefox = t.family == Family::Firefox;
            let (label, why) = if firefox {
                ("Open its page", FIREFOX)
            } else {
                ("Open browser", CHROMIUM)
            };
            lines.push(why.into());
            let clicked = if t.program.is_some() {
                lines.push(if firefox {
                    format!("The page is {}.", t.address)
                } else {
                    format!(
                        "The button opens the browser and copies {} for you to paste in its \
                         address bar.",
                        t.address
                    )
                });
                on(ui, button(y), label).clicked()
            } else {
                let why = if t.program_known {
                    "The browser's program wasn't found."
                } else {
                    "Mister Cleaner doesn't know this browser's program, so it can't open it."
                };
                lines.push(format!("{why} Its page is {}.", t.address));
                off(ui, button(y), label, why);
                false
            };
            let said = st.said.as_ref().filter(|(key, _)| *key == t.key);
            match said.map(|s| s.1) {
                None => {}
                Some(Said::Starting) => lines.push("Opening the browser…".into()),
                Some(Said::Started) => lines.push("Windows was asked to open the browser.".into()),
                Some(Said::Failed) => lines.push("The browser couldn't be opened.".into()),
            }
            y += 38.0;
            if clicked {
                st.open(ui.ctx());
            }
        }
    }
    y += 5.0;
    for (i, text) in lines.iter().enumerate() {
        let top = y;
        for line in wrap(ui, text, 117.0) {
            text::draw(ui, pos2(x + 1.0, y), &line, UI, c.panel_dim, c.page_bg);
            y += 14.0;
        }
        let r = Rect::from_min_max(pos2(x, top), pos2(x + 119.0, y));
        ui.interact(r, Id::unique(("plugins-why", i)), Sense::hover())
            .widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, text));
        y += 8.0;
    }
    let save = button(p.bottom(584.0));
    off(ui, save, "Save to text file...", "Not available yet.");
}

/// The line above the list, cut to the window; whole in its tip and for screen readers.
fn summary_line(ui: &mut Ui, at: Pos2, right: f32, s: &str) {
    let c = theme::get();
    // `fit` measures the list's text, which is larger than this line's by none or a pixel.
    let (cut, short) = table::fit(ui, s, right - at.x);
    let r = text::draw(ui, at, &cut, STRIP, c.panel_text, c.content_bg);
    let resp = ui.interact(r, Id::unique("plugins-summary"), Sense::hover());
    resp.widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, s));
    if short {
        resp.on_hover_text(s);
    }
}

/// A button that can be clicked.
fn on(ui: &mut Ui, r: Rect, name: &str) -> Response {
    let c = theme::get();
    let resp = ui.interact(r, Id::unique(("plugins-on", name)), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, true, name));
    let bg = if resp.hovered() {
        c.action_hover
    } else {
        c.action
    };
    px_rect(ui, r, bg);
    let ty = r.top() + 10.0;
    text::draw_centered(ui, r.center().x, ty, name, UI_BOLD, c.action_text, bg);
    if resp.has_focus() {
        crate::list::focus_mark(ui, r.shrink(3.0), c.action_text);
    }
    resp
}

/// A button that is off; screen readers are told it is, and why.
fn off(ui: &mut Ui, r: Rect, name: &str, why: &str) {
    let c = theme::get();
    let (fg, bg) = (c.action_off_text, c.action_off_bg);
    px_rect(ui, r, bg);
    let ty = r.top() + 10.0;
    text::draw_centered(ui, r.center().x, ty, name, UI_BOLD, fg, bg);
    let id = Id::unique(("plugins-off", name));
    ui.interact(r, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, false, name));
    ui.ctx()
        .accesskit_node_builder(id, |b| b.set_description(why));
}

/// The browsers' tabs at the top of `frame`; whether one was picked, and where the list starts.
fn tabs(ui: &mut Ui, frame: Rect, st: &mut State) -> (bool, f32) {
    let c = theme::get();
    let before = st.at();
    let names: Vec<String> = st.shown.iter().map(|s| s.tab.name.clone()).collect();
    // 14 px, the icon's 16, 7 px, the name, 14 px.
    let widths: Vec<f32> = names.iter().map(|n| measure(ui, n).ceil() + 51.0).collect();
    let (rects, lines) = places(&widths, frame.width());
    let below = frame.top() + lines as f32 * TAB_H + 1.0;
    let band = Rect::from_min_max(frame.min, pos2(frame.right(), below - 1.0));
    px_rect(ui, band, c.tab_off);
    let mut at = before;
    let mut rings = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let r = rects[i].translate(frame.min.to_vec2());
        let resp = ui.interact(
            r,
            Id::unique(("plugins-tab", &st.shown[i].tab.key)),
            Sense::click(),
        );
        if resp.clicked() {
            at = i;
            st.front = st.shown[i].tab.key.clone();
        }
        resp.widget_info(|| WidgetInfo::selected(accesskit::Role::Tab, true, at == i, name));
        rings.push(resp.has_focus());
    }
    for (i, name) in names.iter().enumerate() {
        let r = rects[i].translate(frame.min.to_vec2());
        let on = at == i;
        let bg = if on { c.content_bg } else { c.tab_off };
        px_rect(ui, r, bg);
        if on {
            px(ui, r.left(), r.top(), r.width(), 2.0, c.tab_line);
        } else if at != i + 1 {
            // Between two tabs that are both behind.
            px(ui, r.right() - 1.0, r.top(), 1.0, r.height(), c.content_bg);
        }
        let icon = Rect::from_min_size(r.min + vec2(14.0, 10.0), vec2(16.0, 16.0));
        appicons::draw(ui, &st.shown[i].tab.icon, icon);
        text::draw(ui, r.min + vec2(37.0, 11.0), name, UI, c.tab_text, bg);
        if rings[i] {
            crate::list::focus_mark(ui, r.shrink(3.0), c.tab_text);
        }
    }
    let line = c.panel_border;
    px(ui, frame.left(), below - 1.0, frame.width(), 1.0, line);
    (at != before, below)
}

#[cfg(test)]
mod tests;
