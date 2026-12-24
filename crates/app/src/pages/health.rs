//! Health Check: the guided check (#29). It looks at what the other sections already know, all at
//! once ([`check`]), and sums it up on four cards (`mcl_health::cards`), each with a page behind
//! it that lists every item. It only looks: cleaning from here is Custom Clean's Run Cleaner, which
//! is off, startup programs are switched on their own page, and a protection is changed on Windows'
//! own page, which this one opens.
//!
//! The start page's circle, title and button stay where they were. The other screens are our own
//! design (docs/spec/health-check.md).

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use egui::text::{LayoutJob, TextFormat};
use egui::{Align2, Color32, Id, Key, Rect, Sense, Stroke, Ui, WidgetInfo, accesskit, pos2, vec2};
use mcl_health::cards::{self as words, Card, Topic};
use mcl_health::protection::{self as judge, Kind, Protection, Standing};

use super::PageState;
use super::custom::{button, button_off, count_text, px, size_text};
use super::table::{self, Col, Rows, Table, px_rect};
use crate::appicons::{Known, Stock};
use crate::cleaning::Wake;
use crate::list::{Command, SortKey};
use crate::metrics::Place;
use crate::nav::Section;
use crate::text::{self, UI};
use crate::theme;
use crate::widgets::{self as w, bold, font};

mod check;
mod demo;

use check::{Checking, Found, Item, Progress};

// Cleaning from here is the same act as Custom Clean's: drawn off, and starts nothing.
const _: () = assert!(!crate::abilities::CLEAN, "Run Cleaner starts nothing yet");

const CLEAN_OFF: &str = "Run Cleaner isn't available yet: this page only shows.";

#[derive(Default)]
enum Stage {
    #[default]
    Start,
    Cancelled,
    Checking(Box<Checking>),
    /// A made-up check that stands still, for pictures.
    Still(Progress),
    Done(Box<Found>),
}

/// The page's state across frames.
#[derive(Default)]
pub struct State {
    stage: Stage,
    /// The card whose page is open.
    open: Option<Topic>,
    /// Each card's list: scroll, sort and selection.
    tables: [table::State; 4],
    /// The development switches were read (the first frame).
    started: bool,
    /// One of Windows' own pages being opened, and what is said when it wasn't.
    opening: Option<Receiver<bool>>,
    not_opened: bool,
}

/// What a click on the page asks for.
enum Asked {
    Start,
    Cancel,
    Open(Topic),
    Back,
    /// Tools > Startup.
    Startup,
    /// Windows' own page for a protection.
    Windows(Kind),
}

pub fn health(ui: &mut Ui, r: Rect, st: &mut PageState) {
    let wake: Wake = {
        let ctx = ui.ctx().clone();
        Arc::new(move || ctx.request_repaint())
    };
    if !st.health.started {
        st.health.started = true;
        dev_switches(ui, st, &wake);
    }
    step(ui, st, &wake);
    let asked = match &st.health.stage {
        Stage::Start => start_page(ui, r, false),
        Stage::Cancelled => start_page(ui, r, true),
        Stage::Checking(c) => checking_page(ui, r, &c.progress()),
        Stage::Still(p) => checking_page(ui, r, p),
        Stage::Done(_) => match st.health.open {
            None => summary_page(ui, r, st),
            Some(topic) => behind_page(ui, r, st, topic),
        },
    };
    if let Some(asked) = asked {
        act(ui, st, asked, &wake);
        ui.ctx().request_repaint();
    }
}

/// The states a test copy opens on (demo.rs).
fn dev_switches(ui: &Ui, st: &mut PageState, wake: &Wake) {
    // The app's own tests set their states themselves.
    if cfg!(test) {
        return;
    }
    if let Some(which) = demo::switch("MCL_HEALTH_DEMO") {
        made_up(st, &which);
        // The page behind the Speed card shows Startup's list, made up too.
        if demo::only_made_up() {
            st.startup.read_now(ui.ctx());
        }
    } else if demo::switch("MCL_HEALTH").is_some_and(|v| v == "1") {
        match crate::cleaning::account::switches_allowed() {
            Ok(_) => act(ui, st, Asked::Start, wake),
            Err(why) => {
                tracing::warn!(
                    "Health Check: MCL_HEALTH refused: {why}; it runs on a test profile"
                );
            }
        }
    }
}

fn made_up(st: &mut PageState, which: &str) {
    let h = &mut st.health;
    match which {
        "checking" => h.stage = Stage::Still(demo::progress()),
        "cancelled" => h.stage = Stage::Cancelled,
        _ => {
            if let Some((found, open)) = demo::found(which) {
                h.done(found);
                h.open = open;
            }
        }
    }
}

/// Takes in what the check's threads have told.
fn step(ui: &Ui, st: &mut PageState, wake: &Wake) {
    let ctx = ui.ctx();
    if let Some(answer) = &st.health.opening {
        match answer.try_recv() {
            Err(TryRecvError::Empty) => {}
            // No answer at all is a page that didn't open.
            answer => {
                st.health.not_opened = answer != Ok(true);
                st.health.opening = None;
            }
        }
    }
    if let Stage::Checking(checking) = &mut st.health.stage {
        st.custom.tick(wake);
        let now = Instant::now();
        match checking.step(&mut st.custom, &mut st.startup, wake, ctx, now) {
            Some(found) => st.health.done(found),
            None => ctx.request_repaint_after(Duration::from_millis(100)),
        }
    }
}

fn act(ui: &Ui, st: &mut PageState, asked: Asked, wake: &Wake) {
    let ctx = ui.ctx();
    match asked {
        Asked::Start => {
            // The ticks saved before are set first: what was unticked is left alone here too.
            st.custom.tick(wake);
            let checking = Checking::start(&mut st.custom, &mut st.startup, wake, ctx);
            st.health.open = None;
            st.health.stage = Stage::Checking(Box::new(checking));
        }
        Asked::Cancel => {
            if let Stage::Checking(checking) = &st.health.stage {
                checking.cancel();
            }
            st.health.stage = Stage::Cancelled;
        }
        Asked::Open(topic) => {
            st.health.open = Some(topic);
            crate::list::take_keys(ui, table_id(topic));
        }
        Asked::Back => {
            st.health.open = None;
            st.health.not_opened = false;
        }
        Asked::Startup => st.go = Some((Section::Tools, "startup")),
        Asked::Windows(kind) => {
            if let Stage::Done(found) = &st.health.stage {
                st.health.not_opened = false;
                st.health.opening = Some(open_page(judge::page(kind, found.build), ctx));
            }
        }
    }
}

/// Opens one of Windows' own pages as the desktop's own user, on a thread of its own; its answer
/// is whether the desktop took it. A test only asks.
fn open_page(page: judge::Page, ctx: &egui::Context) -> Receiver<bool> {
    let (answer, answered) = std::sync::mpsc::channel();
    let ctx = ctx.clone();
    let work = move || {
        let opened = !cfg!(test) && open_by_desktop(page);
        let _ = answer.send(opened);
        ctx.request_repaint();
    };
    let spawned = std::thread::Builder::new()
        .name("health check: open".into())
        .spawn(work);
    if let Err(e) = spawned {
        // Its sender is gone with it: the page reads that as not opened.
        tracing::warn!("Health Check: no thread to open {page:?} ({e})");
    }
    answered
}

#[cfg(windows)]
fn open_by_desktop(page: judge::Page) -> bool {
    use mcl_sysinfo::os::OsSystem;
    let target = match page {
        judge::Page::Address(address) => address.to_string(),
        // By its whole path: never a file of the same name found somewhere else.
        judge::Page::System32(file) => match crate::win32::OsWin.windows_dir() {
            Some(windows) => format!(r"{windows}\System32\{file}"),
            None => return false,
        },
    };
    match crate::win32::open_as_desktop(target.as_ref()) {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!("Health Check: {page:?} not opened ({e})");
            false
        }
    }
}

#[cfg(not(windows))]
fn open_by_desktop(_page: judge::Page) -> bool {
    false
}

impl State {
    fn done(&mut self, found: Found) {
        for t in &mut self.tables {
            t.list = t.list.renewed();
            t.changed();
        }
        // The first protection to look at is the one the page opens on.
        let first = |s| found.protections.iter().position(|p| p.standing == s);
        let at = first(Standing::Attention).or(first(Standing::Unknown));
        self.tables[Topic::Security as usize]
            .list
            .sel
            .set(at.unwrap_or(0));
        self.open = None;
        self.not_opened = false;
        self.stage = Stage::Done(Box::new(found));
    }
}

/// The circle, the title and a line under it, as the start page has them.
fn hero(ui: &Ui, r: Rect, title: &str, line: &str) {
    let t = theme::get();
    let c = pos2(r.center().x, r.min.y + 170.0);
    let p = ui.painter();
    p.circle_stroke(c, 78.0, Stroke::new(2.0, t.health_ring));
    crate::icons::draw(
        ui,
        &crate::icons::HERO_HEART,
        Rect::from_center_size(c, vec2(96.0, 96.0)),
        t.icons.hero,
    );
    let center = |y, s: &str, f, ink| {
        p.text(
            pos2(r.center().x, r.min.y + y),
            Align2::CENTER_TOP,
            s,
            f,
            ink,
        );
    };
    center(290.0, title, bold(22.0), t.text);
    center(322.0, line, font(13.0), t.text_dim);
}

const ONLY_LOOKS: &str = "It only looks. Nothing is cleaned or changed.";
const CANCELLED: &str = "The check was cancelled. Nothing was kept or changed.";

fn start_page(ui: &mut Ui, r: Rect, cancelled: bool) -> Option<Asked> {
    hero(
        ui,
        r,
        "Health Check",
        "Check your PC's privacy, space, speed and security in one go.",
    );
    let b = Rect::from_center_size(pos2(r.center().x, r.min.y + 390.0), vec2(160.0, 40.0));
    let start = w::button(ui, b, "Start", true, true).clicked();
    let line = if cancelled { CANCELLED } else { ONLY_LOOKS };
    line_at(ui, "health-line", r, 424.0, line);
    start.then_some(Asked::Start)
}

/// A centred line, for screen readers too.
fn line_at(ui: &Ui, id: &'static str, r: Rect, y: f32, s: &str) {
    let t = theme::get();
    let at = pos2(r.center().x, r.min.y + y);
    let drawn = ui
        .painter()
        .text(at, Align2::CENTER_TOP, s, font(12.0), t.text_dim);
    said(ui, Id::unique(id), drawn, s);
}

/// Text drawn at `at`, for screen readers.
fn said(ui: &Ui, id: Id, at: Rect, s: &str) {
    ui.interact(at, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, s));
}

fn checking_page(ui: &mut Ui, r: Rect, progress: &Progress) -> Option<Asked> {
    let t = theme::get();
    hero(ui, r, "Checking your PC", ONLY_LOOKS);
    let x = (r.center().x - 210.0).round();
    let bar = Rect::from_min_size(pos2(x, r.min.y + 354.0), vec2(420.0, 12.0));
    px_rect(ui, bar, t.progress_track);
    let done = (bar.width() * progress.fraction.clamp(0.0, 1.0)).round();
    px(ui, bar.left(), bar.top(), done, bar.height(), t.progress);
    let percent = (progress.fraction.clamp(0.0, 1.0) * 100.0).floor();
    ui.interact(bar, Id::unique("health-progress"), Sense::hover())
        .widget_info(|| {
            let name = format!("The check, {percent} percent done");
            WidgetInfo::labeled(accesskit::Role::ProgressIndicator, true, name)
        });
    for (i, (what, how)) in progress.steps.iter().enumerate() {
        let y = r.min.y + 382.0 + 20.0 * i as f32;
        text::draw(ui, pos2(x, y), what, UI, t.panel_text, t.content_bg);
        let (shown, _) = table::fit(ui, how, 220.0);
        text::draw(
            ui,
            pos2(x + 200.0, y),
            &shown,
            UI,
            t.panel_dim,
            t.content_bg,
        );
        let line = Rect::from_min_size(pos2(x, y), vec2(420.0, 16.0));
        said(
            ui,
            Id::unique(("health-step", i)),
            line,
            &format!("{what}: {how}"),
        );
    }
    let b = Rect::from_center_size(pos2(r.center().x, r.min.y + 476.0), vec2(160.0, 40.0));
    let cancel = w::button(ui, b, "Cancel", false, true).clicked();
    let escape = ui.input(|i| i.key_pressed(Key::Escape));
    (cancel || escape).then_some(Asked::Cancel)
}

fn card_of(found: &Found, topic: Topic) -> Card {
    match topic {
        Topic::Privacy | Topic::Space => words::files(topic, &found.of(topic), size_text),
        Topic::Speed => words::speed(&found.startup),
        Topic::Security => words::security(&found.protections),
    }
}

/// `s` in lines no wider than `width`, `rows` of them at most: the rest ends in "…".
fn lines(ui: &Ui, s: &str, px: f32, ink: Color32, width: f32, rows: usize) -> Arc<egui::Galley> {
    let mut job = LayoutJob::single_section(s.to_string(), TextFormat::simple(font(px), ink));
    job.wrap.max_width = width;
    job.wrap.max_rows = rows.max(1);
    ui.painter().layout_job(job)
}

/// The four cards, two by two, as large as the window lets them.
fn cards(p: Place) -> [Rect; 4] {
    let all = Rect::from_min_max(p.at(122.0, 124.0), pos2(p.right(992.0), p.bottom(570.0)));
    let gap = 14.0;
    let size = ((all.size() - vec2(gap, gap)) / 2.0).floor();
    [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].map(|(col, row)| {
        let at = all.min + vec2((size.x + gap) * col, (size.y + gap) * row);
        Rect::from_min_size(at, size)
    })
}

const SUMMARY: &str = "The check is done. Nothing was cleaned or changed.";

fn summary_page(ui: &mut Ui, r: Rect, st: &PageState) -> Option<Asked> {
    let Stage::Done(found) = &st.health.stage else {
        return None;
    };
    let p = Place::new(r);
    super::heading(ui, r, "Health Check", SUMMARY);
    let under = Rect::from_min_size(r.min + vec2(16.0, 14.0), vec2(500.0, 40.0));
    said(ui, Id::unique("health-summary"), under, SUMMARY);
    let mut asked = None;
    for (topic, at) in Topic::ALL.into_iter().zip(cards(p)) {
        if card(ui, at, &card_of(found, topic)) {
            asked = Some(Asked::Open(topic));
        }
    }
    if again(ui, p) {
        asked = Some(Asked::Start);
    }
    clean_off(ui, p);
    asked
}

fn again(ui: &mut Ui, p: Place) -> bool {
    let b = Rect::from_min_size(pos2(p.x(122.0), p.bottom(582.0)), vec2(121.0, 32.0));
    button(ui, b, "Check again")
}

/// Run Cleaner, off as on Custom Clean, and why.
fn clean_off(ui: &Ui, p: Place) {
    let t = theme::get();
    let b = Rect::from_min_max(
        pos2(p.right(877.0), p.bottom(582.0)),
        pos2(p.right(998.0), p.bottom(614.0)),
    );
    button_off(ui, b, "Run Cleaner");
    let id = Id::unique("health-clean");
    ui.interact(b, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(accesskit::Role::Button, false, "Run Cleaner"));
    ui.ctx()
        .accesskit_node_builder(id, |n| n.set_description(CLEAN_OFF));
    let at = (p.right(867.0), p.bottom(591.0));
    text::draw_right(ui, at.0, at.1, CLEAN_OFF, UI, t.panel_dim, t.content_bg);
}

fn topic_icon(topic: Topic) -> Option<&'static crate::icons::Icon> {
    match topic {
        Topic::Privacy => Some(&crate::icons::groups::BROWSER),
        Topic::Space => crate::icons::page(Section::Tools, "analyzer"),
        Topic::Speed => crate::icons::page(Section::Tools, "startup"),
        Topic::Security => crate::icons::page(Section::Debloat, "security"),
    }
}

/// The button that opens the page behind a card.
fn see(topic: Topic) -> &'static str {
    match topic {
        Topic::Privacy => "See browser files",
        Topic::Space => "See leftover files",
        Topic::Speed => "See the programs",
        Topic::Security => "See the protections",
    }
}

/// One card; whether its button was clicked.
fn card(ui: &mut Ui, r: Rect, c: &Card) -> bool {
    let t = theme::get();
    px_rect(ui, r, t.panel_border);
    px_rect(ui, r.shrink(1.0), t.page_bg);
    let (x, width) = (r.left() + 16.0, r.width() - 32.0);
    if let Some(icon) = topic_icon(c.topic) {
        let at = Rect::from_min_size(pos2(x, r.top() + 13.0), vec2(16.0, 16.0));
        crate::icons::draw(ui, icon, at, Color32::WHITE);
    }
    let p = ui.painter().clone();
    p.text(
        pos2(x + 24.0, r.top() + 12.0),
        Align2::LEFT_TOP,
        c.topic.label(),
        bold(13.0),
        t.text,
    );
    // The number, and what it counts on the same foot.
    let number = p.text(
        pos2(x, r.top() + 34.0),
        Align2::LEFT_TOP,
        &c.number,
        bold(24.0),
        t.text,
    );
    p.text(
        pos2(number.right() + 8.0, number.bottom() - 5.0),
        Align2::LEFT_BOTTOM,
        &c.counts,
        font(13.0),
        t.text,
    );
    // What was looked at, then what couldn't be: that one has the room it needs first.
    let foot = r.bottom() - 42.0;
    let top = number.bottom() + 4.0;
    let line = 16.0;
    let room = ((foot - top - 6.0) / line).floor().max(2.0) as usize;
    let note = c
        .note
        .as_ref()
        .map(|n| lines(ui, n, 12.0, t.text, width, room - 1));
    let left = room - note.as_ref().map_or(0, |n| n.rows.len());
    let looked = lines(ui, &c.looked, 12.0, t.text_dim, width, left);
    let mut y = top;
    if let Some(note) = note {
        let h = note.size().y;
        p.galley(pos2(x, y), note, t.text);
        y += h + 6.0;
    }
    p.galley(pos2(x, y), looked, t.text_dim);
    let mut words = format!("{}: {} {}. ", c.topic.label(), c.number, c.counts);
    for s in c.note.iter().chain([&c.looked]) {
        words += s;
        words += " ";
    }
    let body = Rect::from_min_max(r.min, pos2(r.right(), foot));
    said(
        ui,
        Id::unique(("health-card", c.topic.label())),
        body,
        words.trim(),
    );
    let b = Rect::from_min_size(pos2(x, r.bottom() - 40.0), vec2(136.0, 26.0));
    w::button(ui, b, see(c.topic), false, true).clicked()
}

fn table_id(topic: Topic) -> Id {
    Id::unique(("health-table", topic.label()))
}

/// The page behind a card: every item, before anything could happen to it.
fn behind_page(ui: &mut Ui, r: Rect, st: &mut PageState, topic: Topic) -> Option<Asked> {
    let t = theme::get();
    let p = Place::new(r);
    let Stage::Done(found) = &st.health.stage else {
        return None;
    };
    let c = card_of(found, topic);
    let line = match topic {
        Topic::Security => format!("{} {}, as Windows reports them.", c.number, c.counts),
        // Without a list, the note and the table say why.
        Topic::Speed if found.startup.is_ok() => {
            format!("{} {}. Read: {STARTUP_PLACES}.", c.number, c.counts)
        }
        _ => format!("{} {}", c.number, c.counts),
    };
    super::heading(ui, r, topic.label(), &line);
    let head = Rect::from_min_size(r.min + vec2(16.0, 14.0), vec2(500.0, 40.0));
    said(
        ui,
        Id::unique("health-behind"),
        head,
        &format!("{}: {line}", topic.label()),
    );
    // The security card's note is what its rows say; the others' is said here.
    let note = c.note.filter(|_| topic != Topic::Security);
    if let Some(note) = &note {
        let g = lines(ui, note, 12.0, t.text, p.right(992.0) - p.x(122.0), 2);
        let at = Rect::from_min_size(p.at(122.0, 118.0), g.size());
        ui.painter().galley(at.min, g, t.text);
        said(ui, Id::unique("health-note"), at, note);
    }

    let top = if note.is_some() { 156.0 } else { 126.0 };
    let frame = Rect::from_min_max(p.at(122.0, top), pos2(p.right(998.0), p.bottom(570.0)));
    px_rect(ui, frame, t.panel_border);
    let area = frame.shrink(1.0);
    let own = &mut st.health.tables[topic as usize];
    let mut asked = None;
    match topic {
        Topic::Privacy | Topic::Space => {
            let rows = Files::of(&found.items, topic);
            let ids = rows.largest_first();
            let message = match &found.files {
                Err(why) => Some(why.as_str()),
                Ok(_) => Some(c.looked.as_str()),
            };
            let label = ["Browser files", "Leftover files"][topic as usize];
            show(
                ui, topic, label, area, &FILE_COLS, &ids, message, &rows, own,
            );
        }
        Topic::Speed => {
            st.startup.look(ui.ctx());
            // Startup's own words offer F5, which this page doesn't have.
            let none = format!("No program was found in {STARTUP_PLACES}.");
            let instead = match &found.startup {
                Err(why) => Some(why.as_str()),
                Ok(s) if s.on + s.off + s.unknown > 0 => None,
                Ok(s) if !s.unread.is_empty() => Some("Windows didn't give the whole list."),
                Ok(_) => Some(none.as_str()),
            };
            let at = (table_id(topic), area);
            st.startup.show_table(ui, at, true, instead, own);
        }
        Topic::Security => {
            let rows = Protections::of(&found.protections);
            let ids: Vec<usize> = (0..=found.protections.len()).collect();
            show(
                ui,
                topic,
                "Protections",
                area,
                &PROTECTION_COLS,
                &ids,
                None,
                &rows,
                own,
            );
        }
    }

    let b = Rect::from_min_size(pos2(p.x(122.0), p.bottom(582.0)), vec2(121.0, 32.0));
    if button(ui, b, "Back") || (ui.input(|i| i.key_pressed(Key::Escape)) && !own.list.menu_open())
    {
        asked = Some(Asked::Back);
    }
    let action = Rect::from_min_max(
        pos2(p.right(838.0), p.bottom(582.0)),
        pos2(p.right(998.0), p.bottom(614.0)),
    );
    match topic {
        Topic::Privacy | Topic::Space => clean_off(ui, p),
        Topic::Speed => {
            if button(ui, action, "Open Tools > Startup") {
                asked = Some(Asked::Startup);
            }
        }
        Topic::Security => {
            let picked = own.list.sel.focus().and_then(|i| found.protections.get(i));
            let says = match picked {
                _ if st.health.not_opened => "Windows didn't open its page.".to_string(),
                Some(p) => format!("Windows' own page for: {}", p.kind.label()),
                None => String::new(),
            };
            match picked {
                Some(p) if button(ui, action, OPEN) => asked = Some(Asked::Windows(p.kind)),
                Some(_) => {}
                None => button_off(ui, action, OPEN),
            }
            let at = (p.right(828.0), p.bottom(591.0));
            let drawn = text::draw_right(ui, at.0, at.1, &says, UI, t.panel_dim, t.content_bg);
            if !says.is_empty() {
                said(ui, Id::unique("health-opens"), drawn, &says);
            }
        }
    }
    asked
}

/// The places the Speed card's list is read from: no others.
const STARTUP_PLACES: &str = "the registry's Run keys and the Startup folders";

const OPEN: &str = "Open in Windows";

#[expect(clippy::too_many_arguments, reason = "one table's parts, given once")]
fn show(
    ui: &mut Ui,
    topic: Topic,
    label: &str,
    area: Rect,
    cols: &[Col],
    ids: &[usize],
    message: Option<&str>,
    rows: &dyn Rows,
    own: &mut table::State,
) {
    let t = Table {
        id: table_id(topic),
        label,
        area,
        head_h: 34.0,
        row_h: 20.0,
        cols,
        ids,
        levels: &[],
        message: message.filter(|_| ids.is_empty()),
        menu: &[Command::Copy],
        take_keys: true,
        dev: "health",
    };
    table::show(ui, &t, rows, own);
}

const FILE_COLS: [Col; 6] = [
    Col {
        icon: true,
        ..Col::new("Item", 230.0)
    },
    Col::new("Program", 160.0),
    Col {
        right: true,
        bar: true,
        ..Col::new("Size", 100.0)
    },
    Col {
        right: true,
        ..Col::new("Files", 80.0)
    },
    Col {
        right: true,
        ..Col::new("Registry", 80.0)
    },
    Col {
        fill: true,
        ..Col::new("Not looked at", 200.0)
    },
];

/// The rows of a files page: the check's items of one card, by their place among all.
struct Files<'a> {
    items: Vec<(usize, &'a Item)>,
    most: u64,
}

impl<'a> Files<'a> {
    fn of(items: &'a [Item], topic: Topic) -> Files<'a> {
        let items: Vec<_> = items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.topic == topic)
            .collect();
        Files {
            most: items
                .iter()
                .map(|(_, i)| i.finding.bytes)
                .max()
                .unwrap_or(0),
            items,
        }
    }

    fn largest_first(&self) -> Vec<usize> {
        let mut all = self.items.clone();
        all.sort_by_key(|(_, i)| std::cmp::Reverse(i.finding.bytes));
        all.into_iter().map(|(id, _)| id).collect()
    }

    fn item(&self, id: usize) -> Option<&'a Item> {
        let at = self.items.binary_search_by_key(&id, |(i, _)| *i).ok()?;
        Some(self.items[at].1)
    }
}

/// What of an item wasn't looked at.
fn missing(i: &Item) -> String {
    let places = match i.finding.skipped {
        0 => String::new(),
        n => words::count(n, "place", "places"),
    };
    match (places.is_empty(), i.finding.cut_short) {
        (_, false) => places,
        (true, true) => "stopped before the end".into(),
        (false, true) => format!("{places}, stopped before the end"),
    }
}

impl Rows for Files<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        let Some(i) = self.item(id) else {
            return String::new();
        };
        match col {
            0 => i.finding.label.clone(),
            1 => i.program.clone(),
            2 => size_text(i.finding.bytes),
            3 => count_text(i.finding.files),
            4 => count_text(i.finding.registry),
            _ => missing(i),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let Some(i) = self.item(id) else {
            return SortKey::Missing;
        };
        match col {
            2 => SortKey::Num(i.finding.bytes as f64),
            3 => SortKey::Num(i.finding.files as f64),
            4 => SortKey::Num(i.finding.registry as f64),
            5 if i.finding.skipped == 0 && !i.finding.cut_short => SortKey::Missing,
            _ => SortKey::text(&self.cell(id, col)),
        }
    }

    fn name(&self, id: usize) -> String {
        let Some(i) = self.item(id) else {
            return String::new();
        };
        let f = &i.finding;
        let mut s = format!(
            "{}, {}, {} in {}",
            f.label,
            i.program,
            size_text(f.bytes),
            words::count(f.files, "file", "files")
        );
        if f.registry > 0 {
            s += &format!(
                ", {}",
                words::count(f.registry, "registry entry", "registry entries")
            );
        }
        let missing = missing(i);
        if !missing.is_empty() {
            s += &format!(", not looked at: {missing}");
        }
        s
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        self.item(id).map(|i| &i.icon)
    }

    fn share(&self, id: usize, _col: usize) -> Option<f32> {
        let bytes = self.item(id)?.finding.bytes;
        (self.most > 0).then(|| (bytes as f64 / self.most as f64) as f32)
    }
}

const PROTECTION_COLS: [Col; 3] = [
    Col {
        icon: true,
        ..Col::new("Protection", 200.0)
    },
    Col::new("State", 120.0),
    Col {
        fill: true,
        ..Col::new("What Windows says", 500.0)
    },
];

/// The protections, and after them the row for programs with updates.
struct Protections<'a> {
    all: &'a [Protection],
    /// Each row's program, for its icon.
    icons: Vec<Known>,
}

/// Where Software Updater's list goes once it is there (#24).
const PROGRAMS: &str = "Programs with updates";

impl<'a> Protections<'a> {
    fn of(all: &'a [Protection]) -> Protections<'a> {
        let icon = |exe: Option<String>, stock| Known {
            exe,
            stock: Some(stock),
            ..Known::default()
        };
        let mut icons: Vec<Known> = all
            .iter()
            .map(|p| {
                // The antivirus' or firewall's own program, else Windows' for the job.
                let windows = match p.kind {
                    Kind::Antivirus => "wscui.cpl",
                    Kind::Firewall => "FirewallControlPanel.dll",
                    Kind::Updates => "wusa.exe",
                    Kind::Uac => "UserAccountControlSettings.exe",
                };
                let own = p.program.clone();
                icon(
                    own.or_else(|| Some(format!(r"%SystemRoot%\System32\{windows}"))),
                    Stock::Shield,
                )
            })
            .collect();
        icons.push(icon(None, Stock::Application));
        Protections { all, icons }
    }
}

fn state_word(s: Standing) -> &'static str {
    match s {
        Standing::On => "On",
        Standing::Attention => "Needs a look",
        Standing::Unknown => "Not known",
    }
}

impl Rows for Protections<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        match (self.all.get(id), col) {
            (Some(p), 0) => p.kind.label().into(),
            (Some(p), 1) => state_word(p.standing).into(),
            (Some(p), _) => p.says.clone(),
            (None, 0) => PROGRAMS.into(),
            (None, 1) => "Not built yet".into(),
            (None, _) => "Mister Cleaner doesn't look for programs' updates yet".into(),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        SortKey::text(&self.cell(id, col))
    }

    fn name(&self, id: usize) -> String {
        [0, 1, 2].map(|col| self.cell(id, col)).join(", ")
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        self.icons.get(id)
    }

    fn dim(&self, id: usize) -> bool {
        self.all.get(id).is_none()
    }

    fn note(&self, id: usize) -> Option<String> {
        self.all.get(id).map(|p| p.kind.means().into())
    }
}

#[cfg(test)]
mod tests;
