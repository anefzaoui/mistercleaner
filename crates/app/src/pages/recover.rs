//! Recover (#60): looks for deleted files on a drive, says how much of each is left, and shows what
//! can be shown of it. It only reads. Copying files back to another drive is written
//! (`mcl_recover::restore`) and not started from here yet.
//!
//! The section follows Mister Cleaner's own design, as System Info does: no reference has it. Until
//! a step of it is released it is hidden (nav.rs `RECOVER`), and no real drive is opened.

use std::collections::HashMap;
use std::sync::Arc;

use egui::{Color32, Id, Pos2, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};
use mcl_recover::kinds::Group;
use mcl_recover::{Found, Origin, Step, When};

use super::custom::{count_text, size_text};
use super::heading;
use super::table::{self, Col, Rows, Table};
use crate::appicons::{self, Kind, Known, Stock};
use crate::list::{Command, SortKey};
use crate::navlist::NavList;
use crate::text::{self, UI, UI_BOLD};
use crate::theme;
use crate::widgets as w;

mod demo;
mod preview;
mod search;

use preview::{Preview, Shown};
use search::{Drive, Got, Now, Search, Source};

/// The button does nothing yet: what makes it work replaces this check, and the code that starts the
/// copying asks the constant itself (abilities.rs).
const _: () = assert!(
    !crate::abilities::RESTORE_FILES,
    "Recover copies nothing yet"
);

/// What to look for: everything, or one group.
const LOOK_FOR: [Option<Group>; 7] = [
    None,
    Some(Group::Pictures),
    Some(Group::Documents),
    Some(Group::Videos),
    Some(Group::Music),
    Some(Group::Archives),
    Some(Group::Other),
];

/// The section's state while the window is open.
pub struct State {
    source: Source,
    drives: Option<Vec<Drive>>,
    drive: usize,
    /// A place in [`LOOK_FOR`].
    kind: usize,
    deep: bool,
    search: Option<Search>,
    /// Asked for by a development switch: search as soon as the page shows.
    start: bool,
    find: String,
    view: View,
    table: table::State,
    preview: Option<Preview>,
}

impl Default for State {
    fn default() -> State {
        State::of(Source::default())
    }
}

impl State {
    fn of(source: Source) -> State {
        let wanted = |label: String| {
            let of = |g: &Option<Group>| g.is_some_and(|g| g.label().eq_ignore_ascii_case(&label));
            LOOK_FOR.iter().position(of)
        };
        State {
            source,
            drives: None,
            drive: 0,
            kind: demo::var("MCL_RECOVER_GROUP").and_then(wanted).unwrap_or(0),
            deep: demo::start().unwrap_or(false),
            search: None,
            start: demo::start().is_some(),
            find: demo::var("MCL_RECOVER_FIND").unwrap_or_default(),
            view: View::default(),
            table: table::State::default(),
            preview: None,
        }
    }

    fn begin(&mut self, ctx: &egui::Context) {
        let drive = self.drives.as_ref().and_then(|d| d.get(self.drive));
        if let Some(drive) = drive.cloned() {
            // The search before it stops: nobody waits for it any more.
            self.search = Some(Search::start(ctx, self.source, drive, self.deep));
            self.preview = None;
            self.table = table::State::default();
        }
    }
}

/// The rows as they are shown, and what they were worked out from.
#[derive(Default)]
struct View {
    of: Option<Arc<Got>>,
    from: (usize, String),
    /// Places in the search's own list.
    ids: Vec<usize>,
    bytes: u64,
    /// The dates' texts: working one out asks Windows, so each is kept.
    dates: HashMap<usize, [String; 2]>,
}

impl View {
    /// Works the rows out again when the search, the kind or the words changed.
    fn look(&mut self, got: &Arc<Got>, kind: usize, find: &str) -> bool {
        let same = self.of.as_ref().is_some_and(|g| Arc::ptr_eq(g, got));
        if same && self.from.0 == kind && self.from.1 == find {
            return false;
        }
        let words = find.trim().to_lowercase();
        let wanted = |f: &Found| {
            LOOK_FOR[kind].is_none_or(|g| Group::of(&f.name) == g)
                && (words.is_empty()
                    || f.name.to_lowercase().contains(&words)
                    || f.folder.to_lowercase().contains(&words))
        };
        let files = got.scan.files.iter().enumerate();
        self.ids = files.filter(|(_, f)| wanted(f)).map(|(i, _)| i).collect();
        self.bytes = (self.ids.iter())
            .map(|i| got.scan.files[*i].size)
            .fold(0, u64::saturating_add);
        if !same {
            let dates = |f: &Found| [f.changed, f.deleted].map(|w| w.map_or(String::new(), date));
            let files = got.scan.files.iter().enumerate();
            self.dates = files.map(|(i, f)| (i, dates(f))).collect();
        }
        self.of = Some(got.clone());
        self.from = (kind, find.to_owned());
        true
    }

    fn file(&self, id: usize) -> Option<&Found> {
        self.of.as_ref()?.scan.files.get(id)
    }
}

/// A date by this PC's clock: `2026-12-24 02:34`.
fn date(when: When) -> String {
    #[cfg(windows)]
    if when.utc {
        use mcl_sysinfo::os::OsSystem;
        if let Some(s) = crate::win32::OsWin.local(when.secs) {
            return format!(
                "{:04}-{:02}-{:02} {:02}:{:02}",
                s.year, s.month, s.day, s.hour, s.minute
            );
        }
    }
    when.text(0)
}

const COLS: [Col; 6] = [
    Col {
        icon: true,
        fill: true,
        ..Col::new("Name", 260.0)
    },
    Col::new("Folder", 130.0),
    Col {
        right: true,
        ..Col::new("Size", 70.0)
    },
    Col::new("Changed", 100.0),
    Col::new("Deleted", 100.0),
    Col::new("State", 60.0),
];

/// What stands for a folder that isn't known.
fn folder(f: &Found) -> String {
    match (f.origin, f.folder_known) {
        (Origin::Content, _) => "Not known".into(),
        (_, true) => f.folder.to_string(),
        // The rest of the way is gone.
        (_, false) => format!("?{}", f.folder),
    }
}

impl Rows for View {
    fn cell(&self, id: usize, col: usize) -> String {
        let Some(f) = self.file(id) else {
            return String::new();
        };
        let date = |n: usize| {
            let known = self.dates.get(&id).map(|d| d[n].clone());
            known.filter(|d| !d.is_empty())
        };
        match col {
            0 => f.name.clone(),
            1 => folder(f),
            2 => size_text(f.size),
            3 => date(0).unwrap_or_else(|| "Not known".into()),
            // Only the Recycle Bin writes it down.
            4 => date(1).unwrap_or_else(|| "Not known".into()),
            _ => f.state.label().into(),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let Some(f) = self.file(id) else {
            return SortKey::Missing;
        };
        let date = |w: Option<When>| w.map_or(SortKey::Missing, |w| SortKey::Num(w.secs as f64));
        match col {
            0 => SortKey::text(&f.name),
            1 if f.origin == Origin::Content => SortKey::Missing,
            1 => SortKey::text(&f.folder),
            2 => SortKey::Num(f.size as f64),
            3 => date(f.changed),
            4 => date(f.deleted),
            _ => SortKey::Num(f64::from(f.state as u8)),
        }
    }

    /// The whole row, as a screen reader says it.
    fn name(&self, id: usize) -> String {
        let [name, folder, size, changed, deleted, state] =
            std::array::from_fn(|col| self.cell(id, col));
        format!(
            "{name}, folder: {folder}, size: {size}, changed: {changed}, deleted: {deleted}, \
             state: {state}"
        )
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        self.file(id).map(|f| icon(Group::of(&f.name)))
    }

    fn dim(&self, id: usize) -> bool {
        self.file(id)
            .is_some_and(|f| f.state == mcl_recover::State::Lost)
    }

    fn note(&self, id: usize) -> Option<String> {
        self.file(id).map(|f| f.why.text())
    }
}

/// A file's icon is its kind's: the file itself is gone, so there is none to read (appicons.rs
/// `GENERIC_USES`).
fn icon(g: Group) -> &'static Known {
    static ALL: std::sync::LazyLock<Vec<Known>> = std::sync::LazyLock::new(|| {
        let known = |g: &Group| Known {
            name: g.label().into(),
            stock: match g {
                Group::Pictures => Some(Stock::ImageFiles),
                Group::Documents | Group::Other => Some(Stock::Document),
                _ => None,
            },
            kind: match g {
                Group::Videos | Group::Music => Kind::MediaPlayer,
                Group::Archives => Kind::Archiver,
                _ => Kind::App,
            },
            ..Known::default()
        };
        Group::ALL.iter().map(known).collect()
    });
    let place = Group::ALL.iter().position(|x| *x == g).unwrap_or(0);
    &ALL[place]
}

/// "17 files, 3.2 MB".
fn files_text(n: usize, bytes: u64) -> String {
    match n {
        0 => "No files".into(),
        1 => format!("1 file, {}", size_text(bytes)),
        n => format!("{} files, {}", count_text(n as u64), size_text(bytes)),
    }
}

/// The line under the title.
fn summary(st: &State, now: Option<&Now>) -> String {
    match now {
        None => "Finds deleted files and says how much of each is left. It only reads.".into(),
        Some(Now::Running(..)) => "Searching. Nothing on the drive is changed.".into(),
        Some(Now::Failed(_)) => "The search didn't work.".into(),
        Some(Now::Done(got)) => {
            let (v, scan) = (&st.view, &got.scan);
            let mut s = files_text(v.ids.len(), v.bytes);
            if v.ids.len() < scan.files.len() {
                s += &format!(" of {}", count_text(scan.files.len() as u64));
            }
            s += &format!(" on {} ({}:)", got.drive.name, got.drive.letter);
            // Whatever makes the list shorter than it could be is said.
            for (so, what) in [
                (scan.stopped, "stopped before its end"),
                (scan.full, "the list is full, there are more"),
                (scan.damaged > 0, "some records are damaged"),
                (scan.unreadable > 0, "parts of the drive can't be read"),
            ] {
                if so {
                    s += ", ";
                    s += what;
                }
            }
            s + "."
        }
    }
}

/// What the page says in place of the list, in lines.
fn message(st: &State, now: Option<&Now>) -> Option<Vec<String>> {
    let lines = |l: &[&str]| Some(l.iter().map(|s| (*s).to_owned()).collect());
    match now {
        None if st.drives.as_ref().is_some_and(Vec::is_empty) => lines(&[
            "There is no drive to search yet.",
            "Mister Cleaner opens drives here once that has been tried on test machines.",
        ]),
        None => lines(&[
            "Choose a drive on the left, then Search.",
            "Use the drive as little as you can until your files are back: anything written to it",
            "can take the place of what you are looking for.",
        ]),
        Some(Now::Running(..)) => lines(&["Searching..."]),
        Some(Now::Failed(why)) => Some(vec![why.clone()]),
        Some(Now::Done(got)) if got.scan.files.is_empty() && !got.deep => lines(&[
            "No deleted file was found.",
            "Deep scan looks through the free space too, for files nothing else tells of.",
        ]),
        Some(Now::Done(got)) if got.scan.files.is_empty() => lines(&["No deleted file was found."]),
        Some(Now::Done(_)) if st.view.ids.is_empty() => lines(&["No file matches."]),
        Some(Now::Done(_)) => None,
    }
}

/// The left column's width.
const LEFT_W: f32 = 196.0;
const DRIVE_H: f32 = 50.0;
const KIND_H: f32 = 26.0;
/// The height of what is known of the chosen file.
const PREVIEW_H: f32 = 140.0;

/// Draws the section.
pub fn recover(ui: &mut Ui, r: Rect, st: &mut State) {
    if st.drives.is_none() {
        let drives = (st.source.drives)();
        let wanted = demo::var("MCL_RECOVER_DRIVE");
        let wanted = |d: &Drive| wanted.as_deref() == Some(d.letter.to_string().as_str());
        st.drive = drives.iter().position(wanted).unwrap_or(0);
        st.drives = Some(drives);
    }
    if std::mem::take(&mut st.start) {
        st.begin(ui.ctx());
    }
    let left = Rect::from_min_size(r.min, vec2(LEFT_W, r.height()));
    left_column(ui, left, st);
    let body = Rect::from_min_max(pos2(left.max.x, r.min.y), r.max);
    results(ui, body, st);
}

fn left_column(ui: &mut Ui, r: Rect, st: &mut State) {
    let t = theme::get();
    w::fill_px(ui, r, t.left_bg);
    let now = st.search.as_ref().map(Search::now);
    let running = matches!(now, Some(Now::Running(..)));
    let x0 = r.min.x + 12.0;
    let mut y = r.min.y + 14.0;
    text::draw(ui, pos2(x0, y), "Where", UI_BOLD, t.text, t.left_bg);
    y += 22.0;

    let drives = st.drives.clone().unwrap_or_default();
    if drives.is_empty() {
        text::draw(ui, pos2(x0, y), "No drive yet", UI, t.item_off, t.left_bg);
        y += KIND_H;
    }
    let area = |y: f32, n: usize, h: f32| {
        Rect::from_min_size(pos2(r.min.x, y), vec2(LEFT_W, n as f32 * h))
    };
    let nav = NavList::new(ui, "Where", drives.len(), area(y, drives.len(), DRIVE_H));
    for (i, d) in drives.iter().enumerate() {
        let item = Rect::from_min_size(pos2(r.min.x, y), vec2(LEFT_W, DRIVE_H - 1.0));
        let resp = nav.place(Id::unique(("recover-drive", d.letter)), item);
        // A search goes on with the drive it was started on.
        if resp.clicked() && !running {
            st.drive = i;
        }
        let on = st.drive == i;
        let title = format!("{} ({}:)", d.name, d.letter);
        let room = format!("{} of {} used", size_text(d.used), size_text(d.size));
        nav.tell(&resp, i, &format!("{title}, {}, {room}", d.fs.label()), on);
        let bg = place_back(ui, item, on, resp.hovered());
        let known = Known {
            name: title.clone(),
            stock: Some(if d.removable {
                Stock::DriveRemovable
            } else {
                Stock::DriveFixed
            }),
            ..Known::default()
        };
        let at = item.min + vec2(12.0, 7.0);
        appicons::draw(ui, &known, Rect::from_min_size(at, vec2(16.0, 16.0)));
        let x = item.min.x + 36.0;
        let end = item.max.x - 8.0;
        let (shown, _) = table::fit(ui, &title, LEFT_W - 36.0 - 48.0);
        let style = if on { UI_BOLD } else { UI };
        text::draw(ui, pos2(x, y + 6.0), &shown, style, t.subnav_text, bg);
        text::draw_right(ui, end, y + 6.0, d.fs.label(), UI, t.item_off, bg);
        // How full it is.
        let track = Rect::from_min_size(pos2(x, y + 23.0), vec2(end - x, 5.0));
        w::fill_px(ui, track, t.border);
        let share = (d.used as f64 / d.size.max(1) as f64).clamp(0.0, 1.0) as f32;
        let full = Rect::from_min_size(track.min, vec2((track.width() * share).round(), 5.0));
        w::fill_px(ui, full, t.accent);
        text::draw(ui, pos2(x, y + 31.0), &room, UI, t.item_off, bg);
        nav.mark(&resp, item.shrink2(vec2(5.0, 3.0)), t.subnav_text);
        y += DRIVE_H;
    }

    y += 14.0;
    let title = "What to look for";
    text::draw(ui, pos2(x0, y), title, UI_BOLD, t.text, t.left_bg);
    y += 22.0;
    let n = LOOK_FOR.len();
    let nav = NavList::new(ui, title, n, area(y, n, KIND_H));
    for (i, group) in LOOK_FOR.into_iter().enumerate() {
        let item = Rect::from_min_size(pos2(r.min.x, y), vec2(LEFT_W, KIND_H - 1.0));
        let resp = nav.place(Id::unique(("recover-kind", i)), item);
        if resp.clicked() {
            st.kind = i;
        }
        let on = st.kind == i;
        let label = group.map_or("All files", Group::label);
        nav.tell(&resp, i, label, on);
        let bg = place_back(ui, item, on, resp.hovered());
        let at = Rect::from_min_size(item.min + vec2(12.0, 4.0), vec2(16.0, 16.0));
        appicons::draw(ui, icon(group.unwrap_or(Group::Other)), at);
        let style = if on { UI_BOLD } else { UI };
        let at = pos2(r.min.x + 36.0, y + 6.0);
        text::draw(ui, at, label, style, t.subnav_text, bg);
        nav.mark(&resp, item.shrink2(vec2(5.0, 3.0)), t.subnav_text);
        y += KIND_H;
    }

    y += 14.0;
    let row = Rect::from_min_size(pos2(r.min.x + 8.0, y), vec2(LEFT_W - 16.0, 20.0));
    let can = !running && !drives.is_empty();
    check_box(ui, row, "Deep scan", &mut st.deep, can);
    y += 22.0;
    let note = "Also looks for files by their content in the free space. Takes longer.";
    for line in table::wrap(ui, note, LEFT_W - 34.0 - 8.0) {
        text::draw(ui, pos2(r.min.x + 34.0, y), &line, UI, t.item_off, t.left_bg);
        y += 15.0;
    }

    let button = Rect::from_min_size(
        pos2(x0, r.max.y - 44.0),
        vec2(LEFT_W - 24.0, 30.0),
    );
    if let (Some(Now::Running(step, part)), Some(search)) = (&now, &st.search) {
        let what = match step {
            _ if search.stopping() => "Stopping...",
            Step::Records => "Reading the list of files",
            Step::Contents => "Comparing contents",
            Step::FreeSpace => "Looking through free space",
        };
        let at = pos2(button.min.x, button.min.y - 34.0);
        text::draw(ui, at, what, UI, t.text, t.left_bg);
        let pct = format!("{} %", (part * 100.0).floor() as u32);
        text::draw_right(ui, button.max.x, at.y, &pct, UI_BOLD, t.text, t.left_bg);
        let bar = Rect::from_min_size(at + vec2(0.0, 18.0), vec2(button.width(), 8.0));
        w::fill_px(ui, bar, t.border);
        let done = vec2((bar.width() * part).round(), bar.height());
        w::fill_px(ui, Rect::from_min_size(bar.min, done), t.progress);
        let resp = ui.interact(bar, Id::unique("recover-progress"), Sense::hover());
        resp.widget_info(|| {
            let said = format!("{what}, {pct}");
            WidgetInfo::labeled(accesskit::Role::ProgressIndicator, true, said)
        });
        if w::button(ui, button, "Stop", false, !search.stopping()).clicked() {
            search.stop();
        }
    } else if w::button(ui, button, "Search", true, !drives.is_empty()).clicked() {
        st.begin(ui.ctx());
    }
}

/// The background of a place of the left column, as a section's pages have it.
fn place_back(ui: &Ui, item: Rect, on: bool, hovered: bool) -> Color32 {
    let t = theme::get();
    let bg = if on {
        t.subnav_sel
    } else if hovered {
        t.subnav_hover
    } else {
        t.left_bg
    };
    w::fill_px(ui, item, bg);
    if on {
        let bar = Rect::from_min_size(item.min, vec2(3.0, item.height()));
        w::fill_px(ui, bar, t.accent);
    }
    bg
}

/// A check box with its label, ticked by a click on either.
fn check_box(ui: &Ui, r: Rect, label: &str, on: &mut bool, enabled: bool) {
    let t = theme::get();
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let resp = ui.interact(r, Id::unique(("recover-check", label)), sense);
    if resp.clicked() {
        *on = !*on;
    }
    resp.widget_info(|| WidgetInfo::selected(accesskit::Role::CheckBox, enabled, *on, label));
    let square = Rect::from_min_size(r.min + vec2(4.0, 3.0), vec2(13.0, 13.0));
    let edge = if resp.hovered() && enabled {
        t.accent
    } else {
        t.panel_dim
    };
    w::fill_px(ui, square, edge);
    w::fill_px(ui, square.shrink(1.0), t.box_fill);
    if *on {
        // A tick of small steps, sharp at every scale.
        for (x, y) in [(3, 5), (4, 6), (5, 7), (6, 6), (7, 5), (8, 4), (9, 3)] {
            let at = square.min + vec2(x as f32, y as f32);
            w::fill_px(ui, Rect::from_min_size(at, vec2(1.0, 2.0)), t.tick);
        }
    }
    let ink = if enabled { t.item_on } else { t.item_off };
    text::draw(ui, r.min + vec2(26.0, 3.0), label, UI, ink, t.left_bg);
    if resp.has_focus() && crate::list::keyboard_in_use(ui.ctx()) {
        crate::list::focus_mark(ui, r, t.text);
    }
}

const FIND_W: f32 = 200.0;
const FIND: &str = "Search by name or folder";

fn results(ui: &mut Ui, r: Rect, st: &mut State) {
    let t = theme::get();
    w::fill_px(ui, r, t.content_bg);
    let now = st.search.as_ref().map(Search::now);
    let some = matches!(&now, Some(Now::Done(got)) if !got.scan.files.is_empty());
    if some {
        let at = pos2(r.max.x - 16.0 - FIND_W, r.min.y + 10.0);
        find_box(ui, Rect::from_min_size(at, vec2(FIND_W, 24.0)), &mut st.find);
    }
    if let Some(Now::Done(got)) = &now
        && st.view.look(got, st.kind, &st.find)
    {
        st.table.changed();
    }
    heading(ui, r, "Recover", "");
    let said = summary(st, now.as_ref());
    line(ui, r.min + vec2(16.0, 38.0), &said, t.text_dim, t.content_bg);
    let frame = Rect::from_min_max(
        r.min + vec2(16.0, 62.0),
        pos2(r.max.x - 16.0, r.max.y - 52.0 - PREVIEW_H - 10.0),
    );
    w::frame(ui, frame);
    let message = message(st, now.as_ref());
    let none = View::default();
    let view = if message.is_some() { &none } else { &st.view };
    let table = Table {
        id: Id::unique("recover-files"),
        label: "Files found",
        area: frame.shrink(1.0),
        head_h: 25.0,
        row_h: 20.0,
        cols: &COLS,
        ids: &view.ids,
        levels: &[],
        message: message.as_ref().map(|m| m[0].as_str()),
        menu: &[Command::Copy],
        take_keys: false,
        dev: "recover",
    };
    table::show(ui, &table, view, &mut st.table);
    for (i, more) in message.iter().flat_map(|m| &m[1..]).enumerate() {
        let at = frame.min + vec2(13.0, 25.0 + 1.0 + 8.0 + 18.0 * (i + 1) as f32);
        line(ui, at, more, t.panel_dim, t.content_bg);
    }
    let panel = Rect::from_min_max(
        pos2(frame.min.x, frame.max.y + 10.0),
        pos2(frame.max.x, frame.max.y + 10.0 + PREVIEW_H),
    );
    let chosen = if message.is_none() {
        let sel = &st.table.list.sel;
        let focus = sel.focus();
        focus.filter(|id| sel.contains(*id) && st.view.file(*id).is_some())
    } else {
        None
    };
    details(ui, panel, st, chosen);

    let button = Rect::from_min_size(
        pos2(r.max.x - 16.0 - 110.0, r.max.y - 41.0),
        vec2(110.0, 30.0),
    );
    // Off: nothing starts the copying yet (abilities.rs).
    let on = crate::abilities::RESTORE_FILES;
    w::button(ui, button, "Restore...", true, on);
    let at = pos2(r.min.x + 16.0, button.min.y + 8.0);
    let why = "Copying files back, always to another drive, comes next. Nothing is written yet.";
    line(ui, at, why, t.text_dim, t.content_bg);
}

/// What there is to say of file `f` (row `id`), a sentence each.
fn facts(view: &View, id: usize, f: &Found, letter: char, pixels: Option<(u32, u32)>) -> Vec<String> {
    let mut said = vec![format!("{}. {}", f.state.label(), f.why.text())];
    // In the bin its content is its own, and one that is lost has none.
    if f.origin != Origin::Bin && f.state != mcl_recover::State::Lost && f.size > 0 {
        said.extend(f.content.text().map(str::to_owned));
    }
    if f.first_letter_gone {
        said.push("The first letter of its name is gone: _ stands for it.".into());
    }
    if f.origin == Origin::Content {
        said.push("Found by its content: its name, folder and dates are gone.".into());
    } else {
        said.push(if f.folder_known {
            format!("Was in {} on ({letter}:).", f.folder)
        } else {
            format!("Was in {}, in a folder that is gone.", folder(f))
        });
        let deleted = match f.deleted {
            Some(_) => format!(", deleted {}", view.cell(id, 4)),
            None => String::new(),
        };
        said.push(format!("Changed: {}{deleted}.", view.cell(id, 3)));
    }
    let pixels = pixels.map_or(String::new(), |(w, h)| format!(", {w} x {h} pixels"));
    said.push(format!("Size: {}{pixels}.", size_text(f.size)));
    said
}

/// What is known of the chosen file, and what can be shown of it.
fn details(ui: &mut Ui, r: Rect, st: &mut State, chosen: Option<usize>) {
    let t = theme::get();
    w::fill_px(ui, r, t.panel_border);
    let inside = r.shrink(1.0);
    let bg = t.page_bg;
    w::fill_px(ui, inside, bg);
    let (Some(id), Some(got)) = (chosen, st.view.of.clone()) else {
        st.preview = None;
        let at = inside.min + vec2(12.0, 10.0);
        let words = "Choose a file to see what is left of it.";
        line(ui, at, words, t.panel_dim, bg);
        return;
    };
    let f = &got.scan.files[id];
    if !st.preview.as_ref().is_some_and(|p| p.is_of(&got, id)) {
        st.preview = Some(Preview::start(ui.ctx(), &got, id));
    }
    let shot = Rect::from_min_size(inside.min + vec2(8.0, 8.0), vec2(232.0, r.height() - 18.0));
    let clip = ui.clip_rect();
    ui.set_clip_rect(shot.intersect(clip));
    let pixels = st.preview.as_mut().and_then(|p| show_preview(ui, shot, p));
    ui.set_clip_rect(clip);

    let x = shot.max.x + 14.0;
    let room = inside.max.x - 12.0 - x;
    let mut y = inside.min.y + 9.0;
    let (name, _) = table::fit(ui, &f.name, room - 20.0);
    text::draw(ui, pos2(x, y), &name, UI_BOLD, t.panel_text, bg);
    y += 19.0;
    for words in facts(&st.view, id, f, got.drive.letter, pixels) {
        for part in table::wrap(ui, &words, room) {
            if y + 15.0 > inside.max.y {
                return;
            }
            line(ui, pos2(x, y), &part, t.panel_text, bg);
            y += 15.0;
        }
    }
}

/// Draws the preview into `r`; a picture's own size.
fn show_preview(ui: &mut Ui, r: Rect, p: &mut Preview) -> Option<(u32, u32)> {
    let t = theme::get();
    let bg = t.content_bg;
    w::fill_px(ui, r, bg);
    let say = |ui: &Ui, s: &str| {
        let mut y = r.min.y + 8.0;
        for part in table::wrap(ui, s, r.width() - 16.0) {
            line(ui, pos2(r.min.x + 8.0, y), &part, t.panel_dim, bg);
            y += 15.0;
        }
    };
    let Some(now) = p.now() else {
        say(ui, "Reading...");
        return None;
    };
    match &*now {
        Shown::Picture { image, size } => {
            let texture = p.texture.get_or_insert_with(|| {
                let smooth = egui::TextureOptions::LINEAR;
                ui.ctx().load_texture("recover-preview", image.clone(), smooth)
            });
            let own = texture.size_vec2();
            let scale = (r.width() / own.x).min(r.height() / own.y).min(1.0);
            let at = Rect::from_center_size(r.center(), own * scale);
            let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(texture.id(), at, all, Color32::WHITE);
            let resp = ui.interact(at, Id::unique("recover-picture"), Sense::hover());
            resp.widget_info(|| {
                WidgetInfo::labeled(accesskit::Role::Image, true, "The picture found")
            });
            return Some(*size);
        }
        Shown::Text(lines) => {
            for (i, s) in lines.iter().enumerate() {
                let (s, _) = table::fit(ui, s, r.width() - 16.0);
                let at = r.min + vec2(8.0, 6.0 + 16.0 * i as f32);
                line(ui, at, &s, t.panel_text, bg);
            }
        }
        Shown::Bytes(rows) => {
            let mono = text::Style {
                face: "Consolas",
                ..UI
            };
            for (i, (numbers, letters)) in rows.iter().enumerate() {
                let y = r.min.y + 6.0 + 16.0 * i as f32;
                text::draw(ui, pos2(r.min.x + 8.0, y), numbers, mono, t.panel_text, bg);
                text::draw(ui, pos2(r.min.x + 164.0, y), letters, mono, t.panel_dim, bg);
            }
        }
        Shown::Nothing(why) => say(ui, why),
    }
    None
}

/// A line of text on the page, for screen readers too.
fn line(ui: &Ui, at: Pos2, words: &str, ink: Color32, bg: Color32) {
    let r = text::draw(ui, at, words, UI, ink, bg);
    let id = Id::unique(("recover-line", at.x as i32, at.y as i32));
    ui.interact(r, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, words));
}

/// The box that finds files by name or folder in the list.
fn find_box(ui: &mut Ui, r: Rect, words: &mut String) {
    let t = theme::get();
    ui.painter().rect_filled(r, 0.0, t.box_fill);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(6.0, 3.0))));
    let empty = words.is_empty();
    let edit = egui::TextEdit::singleline(words)
        .id(Id::unique("recover-find"))
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .font(w::font(crate::metrics::FONT_UI))
        .text_color(t.text)
        .desired_width(r.width() - 12.0)
        .char_limit(200);
    let got = inner.add(edit);
    ui.ctx()
        .accesskit_node_builder(got.id, |n| n.set_label(FIND));
    if empty {
        // Drawn here: egui's own hint is faded for its light look, unreadable in the dark theme.
        text::draw(ui, r.min + vec2(8.0, 5.0), FIND, UI, t.text_dim, t.box_fill);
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
mod tests;
