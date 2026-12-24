//! Tools > Duplicate Finder (#27): files that are there more than once, in groups. In Mister
//! Cleaner's own design. It only reads: "Delete Selected..." is off until the change engine is in
//! use. Nothing is ticked by itself, and one file of each group can't be ticked
//! ([`mcl_duplicates::Choice`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use egui::{Id, Key, Pos2, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};

use mcl_duplicates::choice::{At, Ticked};
use mcl_duplicates::list::plain;
use mcl_duplicates::rules::{Ignore, Problem, is_plain, normal};
use mcl_duplicates::search::folder_of;
use mcl_duplicates::{Choice, Found, Group, Match, Plan, Progress, Settings, Step, Stop, Twin};

use crate::abilities::DELETE_DUPLICATES;
use crate::appicons::{Known, Stock};
use crate::list::{Command, SortKey};
use crate::pages::custom::{count_text, size_text};
use crate::pages::dialog::{self, Dialog, Plain, Pressed};
use crate::pages::table::{self, BOX, Col, Rows, Table, fit, px_rect, tick_box, wrap};
use crate::pages::{bottom_bar, heading};
use crate::text::{self, UI};
use crate::theme;
use crate::tools::demo::asked_for;
use crate::tools::duplicates::{self as tool, Ended, Running, Saving};
use crate::widgets as w;

// "Delete Selected..." is drawn off, and what the question's button does is only to say so.
const _: () = assert!(!DELETE_DUPLICATES, "no button deletes duplicates yet");

const OFF: &str = "Deleting isn't available yet: Mister Cleaner only finds duplicates for now.";

const FOLDER_COLS: [Col; 2] = [
    Col {
        icon: true,
        fill: true,
        ..Col::new("Folder", 700.0)
    },
    Col::new("Search", 120.0),
];

const COLS: [Col; 5] = [
    Col::new("", 42.0),
    Col {
        icon: true,
        ..Col::new("Name", 230.0)
    },
    Col {
        fill: true,
        ..Col::new("Folder", 700.0)
    },
    Col {
        right: true,
        ..Col::new("Size", 80.0)
    },
    Col::new("Date changed", 130.0),
];

/// The most rows the list shows; the text file has them all.
const MOST_ROWS: usize = 20_000;

struct Folder {
    id: usize,
    path: PathBuf,
    /// Searched; else left out, with everything in it.
    include: bool,
}

/// A row of the results, by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Heading(usize),
    File(At),
}

/// The page's state across frames.
pub struct State {
    started: bool,
    by: Match,
    ignore: Ignore,
    /// The limits as typed, in MB.
    under: String,
    over: String,
    folders: Vec<Folder>,
    next: usize,
    /// The path as typed.
    typed: String,
    tab: usize,
    folder_table: table::State,
    table: table::State,
    running: Option<Running>,
    /// Progress shown without a search, for pictures.
    pretend: Option<Progress>,
    ended: Option<Result<(), String>>,
    found: Arc<Found>,
    /// The room all groups together would free, worked out once.
    free: u64,
    /// The room the ticked files take.
    ticked: u64,
    saving: Option<Saving>,
    rows: Vec<Row>,
    icons: HashMap<At, Known>,
    choice: Choice,
    /// What the last act came to.
    note: Option<String>,
    asking: Option<Plan>,
    scroll: f32,
    folder_icon: Known,
}

impl Default for State {
    fn default() -> State {
        State {
            started: false,
            by: Match::default(),
            ignore: Ignore::default(),
            under: String::new(),
            over: String::new(),
            folders: Vec::new(),
            next: 0,
            typed: String::new(),
            tab: 0,
            folder_table: table::State::default(),
            table: table::State::default(),
            running: None,
            pretend: None,
            ended: None,
            found: Arc::default(),
            free: 0,
            ticked: 0,
            saving: None,
            rows: Vec::new(),
            icons: HashMap::new(),
            choice: Choice::default(),
            note: None,
            asking: None,
            scroll: 0.0,
            folder_icon: Known {
                stock: Some(Stock::Folder),
                ..Known::default()
            },
        }
    }
}

/// A limit as typed, in MB: none when empty; else the number of bytes, or an error.
fn limit(typed: &str) -> Result<Option<u64>, ()> {
    let typed = typed.trim().replace(',', ".");
    if typed.is_empty() {
        return Ok(None);
    }
    let mb: f64 = typed.parse().map_err(|_| ())?;
    if !(0.0..=1e9).contains(&mb) {
        return Err(());
    }
    Ok(Some((mb * 1024.0 * 1024.0).round() as u64))
}

/// A file's icon: a program's own, else the shell's for a document or for pictures (GENERIC_USES).
fn icon_of(path: &Path) -> Known {
    let ext = path.extension().unwrap_or_default().to_ascii_lowercase();
    let ext = ext.to_string_lossy();
    let pictures = [
        "jpg", "jpeg", "png", "gif", "bmp", "webp", "tif", "tiff", "heic",
    ];
    Known {
        files: if ext == "exe" {
            vec![(path.to_path_buf(), 0)]
        } else {
            Vec::new()
        },
        stock: Some(if pictures.contains(&&*ext) {
            Stock::ImageFiles
        } else {
            Stock::Document
        }),
        ..Known::default()
    }
}

fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", count_text(n), if n == 1 { one } else { many })
}

/// The line over a group.
fn title(group: &Group) -> String {
    let n = group.files().len() as u64;
    if !group.compared() {
        return format!(
            "{} possible duplicates: content not compared",
            count_text(n)
        );
    }
    let size = group.files().first().map_or(0, |t| t.facts.size);
    let free = match group.extra() {
        0 => String::from("no room to free"),
        b => format!("{} to free", size_text(b)),
    };
    let mut s = format!(
        "{} equal files, {} each, {free}",
        count_text(n),
        size_text(size)
    );
    if !group.removable() {
        s += " (on a FAT or exFAT drive: can't be removed here)";
    }
    s
}

impl State {
    fn add(&mut self, path: PathBuf, include: bool) {
        self.folders.push(Folder {
            id: self.next,
            path,
            include,
        });
        self.next += 1;
    }

    fn begin(&mut self) {
        if std::mem::replace(&mut self.started, true) {
            return;
        }
        for folder in tool::first_folders() {
            self.add(folder, true);
        }
        if let Some(which) = asked_for() {
            self.made_up(&which);
        }
    }

    /// The state `MCL_TOOLS_DEMO` asks for.
    fn made_up(&mut self, which: &str) {
        self.tab = 1;
        let mut found = self
            .settings()
            .and_then(|s| {
                let disk = tool::demo::disk();
                mcl_duplicates::search(&disk, &s, &[], &mut |_| true).map_err(|s| stopped(&s))
            })
            .unwrap_or_default();
        match which {
            "folders" => {
                self.tab = 0;
                self.add(PathBuf::from(r"C:\Users\someone\Documents\Old"), false);
                return;
            }
            "new" => {
                self.tab = 0;
                return;
            }
            "reading" => {
                self.pretend = Some(Progress {
                    step: Step::Comparing,
                    files: 1234,
                    done: 43,
                    total: 100,
                });
                return;
            }
            "failed" => return self.take(Ended::Failed),
            "none" => found.groups.clear(),
            "cancelled" => {
                found.cancelled = true;
                found.groups.truncate(1);
            }
            _ => {}
        }
        self.take(Ended::Found(found));
        self.tick(&[(0, 1)]);
        if which == "question" {
            self.asking = self.choice.plan(&self.found.groups).ok();
        }
    }

    /// What to search, or what is wrong with it in words.
    fn settings(&self) -> Result<Settings, String> {
        let of = |include| {
            let those = self.folders.iter().filter(move |f| f.include == include);
            those.map(|f| f.path.clone()).collect()
        };
        let (Ok(under), Ok(over)) = (limit(&self.under), limit(&self.over)) else {
            return Err("A size has to be a number of MB, such as 2 or 0.5.".into());
        };
        let settings = Settings {
            by: self.by,
            ignore: Ignore {
                under,
                over,
                ..self.ignore
            },
            include: of(true),
            exclude: of(false),
        };
        match settings.problem() {
            Some(p) => Err(problem(p).into()),
            None => Ok(settings),
        }
    }

    fn search(&mut self, ctx: &egui::Context) {
        let settings = match self.settings() {
            Ok(s) => s,
            Err(why) => {
                self.note = Some(why);
                return;
            }
        };
        self.clear();
        self.tab = 1;
        let ctx = ctx.clone();
        let made_up = asked_for().is_some();
        self.running = Running::start(
            move |tell| {
                if made_up {
                    mcl_duplicates::search(&tool::demo::disk(), &settings, &[], tell)
                } else {
                    tool::on_this_pc(&settings, tell)
                }
            },
            move || ctx.request_repaint(),
        );
        if self.running.is_none() {
            self.take(Ended::Failed);
        }
    }

    fn clear(&mut self) {
        self.found = Arc::default();
        (self.free, self.ticked) = (0, 0);
        self.choice = Choice::default();
        self.rows.clear();
        self.icons.clear();
        self.table = table::State::default();
        (self.ended, self.note, self.pretend, self.asking) = (None, None, None, None);
    }

    /// Takes in how a search ended.
    fn take(&mut self, ended: Ended) {
        self.clear();
        self.ended = Some(match ended {
            Ended::Found(found) => {
                self.free = found.groups.iter().map(Group::extra).sum();
                self.found = Arc::new(found);
                Ok(())
            }
            Ended::Stop(stop) => Err(stopped(&stop)),
            Ended::Failed => Err("The search broke off. Search again.".into()),
        });
        for (g, group) in self.found.groups.iter().enumerate() {
            // A group is shown whole or not at all.
            if self.rows.len() + 1 + group.files().len() > MOST_ROWS && !self.rows.is_empty() {
                break;
            }
            self.rows.push(Row::Heading(g));
            for (f, twin) in group.files().iter().enumerate() {
                self.rows.push(Row::File((g, f)));
                self.icons.insert((g, f), icon_of(&twin.path));
            }
        }
    }

    fn update(&mut self, ui: &Ui) {
        self.begin();
        if let Some(saved) = self.saving.as_ref().and_then(Saving::ended) {
            self.saving = None;
            self.saved(saved);
        }
        if let Some(running) = &self.running {
            if let Some(ended) = running.ended() {
                self.running = None;
                self.take(ended);
            } else {
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
        }
    }

    fn twin(&self, (g, f): At) -> Option<&Twin> {
        self.found.groups.get(g)?.files().get(f)
    }

    /// The files among rows `ids`; a heading stands for none.
    fn files(&self, ids: &[usize]) -> Vec<At> {
        ids.iter()
            .filter_map(|id| match self.rows.get(*id)? {
                Row::File(at) => Some(*at),
                Row::Heading(_) => None,
            })
            .collect()
    }

    fn tick(&mut self, files: &[At]) {
        let Ticked {
            last,
            possible,
            fixed,
            ..
        } = self.choice.tick(&self.found.groups, files);
        self.ticked = self.choice.bytes(&self.found.groups);
        self.note = if last > 0 {
            Some("One file of each group has to stay: untick another one first.".into())
        } else if possible > 0 {
            Some("Only files whose content was compared can be ticked.".into())
        } else if fixed > 0 {
            Some("Files on a FAT or exFAT drive can't be removed here.".into())
        } else {
            None
        };
    }

    fn untick(&mut self, files: &[At]) {
        self.choice.untick(files);
        self.ticked = self.choice.bytes(&self.found.groups);
        self.note = None;
    }

    /// Unticks `files` when all of them are ticked, else ticks them.
    fn turn(&mut self, files: &[At]) {
        if files.iter().all(|at| self.choice.is_ticked(*at)) {
            self.untick(files);
        } else {
            self.tick(files);
        }
    }

    /// Puts the typed path on the list, to search or to leave out.
    fn put(&mut self, include: bool) {
        let path = PathBuf::from(self.typed.trim().trim_matches('"'));
        if !is_plain(&path) {
            self.note = Some(r"Type a folder with its drive, such as D:\Photos.".into());
            return;
        }
        let is = normal(&path);
        self.folders.retain(|f| normal(&f.path) != is);
        self.add(path, include);
        self.typed.clear();
        self.note = None;
    }

    fn save(&mut self, ctx: &egui::Context) {
        let (found, choice, ctx) = (self.found.clone(), self.choice.clone(), ctx.clone());
        let text = move || {
            mcl_duplicates::list::text(&found.groups, &choice, &title, &size_text, &tool::date)
        };
        self.saving = tool::save_folder()
            .and_then(|folder| Saving::start(folder, text, move || ctx.request_repaint()));
        if self.saving.is_some() {
            self.note = Some("Saving the list…".into());
        } else {
            self.saved(None);
        }
    }

    fn saved(&mut self, saved: Option<PathBuf>) {
        self.note = Some(match saved {
            Some(path) => format!("Saved: {}", path.display()),
            None => "The list couldn't be saved to your Documents folder.".into(),
        });
    }

    fn progress(&self) -> Option<(Progress, bool)> {
        let run = self.running.as_ref();
        run.map(|r| (r.progress(), r.is_stopping()))
            .or(self.pretend.map(|p| (p, false)))
    }

    /// The line under the list.
    fn status(&self) -> String {
        if let Some((p, stopping)) = self.progress() {
            return match (stopping, p.share()) {
                (true, _) => "Stopping…".into(),
                (_, Some(share)) => format!(
                    "Comparing the content: {} %. {} looked at.",
                    (share * 100.0).floor(),
                    plural(p.files, "file", "files")
                ),
                _ => format!(
                    "Looking through the folders: {}",
                    plural(p.files, "file", "files")
                ),
            };
        }
        if let Some(note) = &self.note {
            return note.clone();
        }
        match &self.ended {
            None => "Choose the folders, then Search. Nothing is changed.".into(),
            Some(Err(why)) => why.clone(),
            Some(Ok(())) => self.summary(),
        }
    }

    fn summary(&self) -> String {
        let f = &self.found;
        let mut s = String::new();
        if f.cancelled {
            s += "Stopped before the end. ";
        }
        if f.cut {
            s += "There are more files than one search takes: choose fewer folders. ";
        }
        let l = f.left_out;
        if l.not_there > 0 {
            let folders = plural(l.not_there, "folder", "folders");
            s += &format!("{folders} to leave out not found: check the path. ");
        }
        if l.cloud > 0 {
            s +=
                "Cloud folders weren't searched: Windows didn't tell which files are online only. ";
        }
        let groups = plural(f.groups.len() as u64, "group", "groups");
        s += &format!("{groups}, {} to free", size_text(self.free));
        s += &format!(", in {}.", plural(f.files, "file", "files"));
        let shown = self.rows.iter().filter(|r| matches!(r, Row::Heading(_)));
        let shown = shown.count();
        if shown < f.groups.len() {
            s += &format!(
                " The first {} are listed; the text file has all.",
                count_text(shown as u64)
            );
        }
        if !self.choice.is_empty() {
            let ticked = plural(self.choice.len() as u64, "file", "files");
            let size = size_text(self.ticked);
            s += &format!(" Ticked: {ticked}, {size}.");
        }
        let out: Vec<String> = [
            (l.links, "links"),
            (l.online, "kept online"),
            (l.names, "other names of one file"),
            (l.own, "folders of Windows and programs"),
            (l.unread, "not readable"),
            (l.changed, "changed, or not as listed"),
            (
                l.twice,
                "folders seen before by another path or on a copy of a drive",
            ),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{} {what}", count_text(n)))
        .collect();
        if !out.is_empty() {
            s += &format!(" Left out: {}.", out.join(", "));
        }
        s
    }

    /// Said in place of the results.
    fn message(&self) -> Option<&str> {
        if !self.rows.is_empty() {
            return None;
        }
        if self.progress().is_some() {
            return Some("Searching…");
        }
        Some(match &self.ended {
            None => "Nothing searched yet.",
            Some(Err(why)) => why,
            Some(Ok(())) if self.found.whole() => "No duplicates found.",
            Some(Ok(())) if self.found.cancelled => {
                "Stopped before the end. No duplicates found up to there."
            }
            Some(Ok(())) => "No duplicates found, but not everything could be searched.",
        })
    }
}

fn problem(p: Problem) -> &'static str {
    match p {
        Problem::NothingToMatch => "Choose what to match by: name, size, date or content.",
        Problem::NoFolder => "Add a folder to search.",
        Problem::NoSizeLeft => "No file fits both sizes: the smaller limit is over the larger one.",
    }
}

fn stopped(stop: &Stop) -> String {
    match stop {
        Stop::Problem(p) => problem(*p).into(),
        Stop::Excluded(path) => format!(
            "Nothing was searched: the folder to leave out can't be opened: {}",
            path.display()
        ),
    }
}

struct Folders<'a>(&'a State);

impl Folders<'_> {
    fn get(&self, id: usize) -> Option<&Folder> {
        self.0.folders.iter().find(|f| f.id == id)
    }
}

impl Rows for Folders<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        match (self.get(id), col) {
            (Some(f), 0) => plain(&f.path.to_string_lossy()),
            (Some(f), _) => if f.include { "Searched" } else { "Left out" }.into(),
            _ => String::new(),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        SortKey::text(&self.cell(id, col))
    }

    fn name(&self, id: usize) -> String {
        format!("{}, {}", self.cell(id, 0), self.cell(id, 1))
    }

    fn icon(&self, _id: usize) -> Option<&Known> {
        Some(&self.0.folder_icon)
    }

    fn dim(&self, id: usize) -> bool {
        self.get(id).is_some_and(|f| !f.include)
    }
}

struct Results<'a>(&'a State);

impl Results<'_> {
    fn at(&self, id: usize) -> Option<(At, &Twin)> {
        match self.0.rows.get(id)? {
            Row::File(at) => Some((*at, self.0.twin(*at)?)),
            Row::Heading(_) => None,
        }
    }
}

impl Rows for Results<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        if let Some(Row::Heading(g)) = self.0.rows.get(id) {
            return self.0.found.groups.get(*g).map(title).unwrap_or_default();
        }
        let Some((_, twin)) = self.at(id) else {
            return String::new();
        };
        match col {
            0 => String::new(),
            1 => plain(&twin.path.file_name().unwrap_or_default().to_string_lossy()),
            2 => plain(&folder_of(&twin.path)),
            3 => size_text(twin.facts.size),
            _ => tool::date(twin.facts.modified),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        match (self.at(id), col) {
            (Some((_, t)), 3) => SortKey::Num(t.facts.size as f64),
            (Some((_, t)), 4) => SortKey::Num(t.facts.modified as f64),
            (Some(_), _) => SortKey::text(&self.cell(id, col)),
            (None, _) => SortKey::Missing,
        }
    }

    fn name(&self, id: usize) -> String {
        if self.at(id).is_none() {
            return self.cell(id, 0);
        }
        let cells: Vec<String> = (1..COLS.len()).map(|c| self.cell(id, c)).collect();
        cells.join(", ")
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        self.0.icons.get(&self.at(id)?.0)
    }

    fn boxes(&self) -> Option<bool> {
        Some(false)
    }

    // Ticking all is what never happens here.
    fn box_for_all(&self) -> bool {
        false
    }

    fn has_box(&self, id: usize) -> bool {
        self.at(id).is_some_and(|((g, _), _)| {
            let group = self.0.found.groups.get(g);
            group.is_some_and(|g| g.compared() && g.removable())
        })
    }

    fn ticked(&self, id: usize) -> bool {
        self.at(id)
            .is_some_and(|(at, _)| self.0.choice.is_ticked(at))
    }

    fn note(&self, id: usize) -> Option<String> {
        let (_, twin) = self.at(id)?;
        (twin.facts.links > 1)
            .then(|| "This file has another name elsewhere: deleting this one frees no room".into())
    }
}

/// Draws the page in `r`, right of the list of tools.
pub fn duplicates(ui: &mut Ui, r: Rect, st: &mut State) {
    st.update(ui);
    let t = theme::get();
    px_rect(ui, r, t.content_bg);
    heading(ui, r, "Duplicate Finder", "");
    options(ui, r, st);

    let left = r.left() + 16.0;
    let right = r.right() - 16.0;
    let picked = tabs(ui, pos2(left, r.top() + 116.0), &mut st.tab);
    let top = r.top() + 144.0;
    let foot = if st.tab == 0 { 136.0 } else { 102.0 };
    let frame = Rect::from_min_max(pos2(left, top), pos2(right, r.bottom() - foot));
    w::frame(ui, frame);
    if st.tab == 0 {
        folders(ui, frame.shrink(1.0), picked, st);
        let row = Rect::from_min_max(
            pos2(left, frame.bottom() + 6.0),
            pos2(right, frame.bottom() + 32.0),
        );
        path_row(ui, row, st);
    } else {
        results(ui, frame.shrink(1.0), picked, st);
    }

    let status = plain(&st.status());
    let mut lines = wrap(ui, &status, right - left);
    if lines.len() > 2 {
        let rest = lines.split_off(1).join(" ");
        lines.push(fit(ui, &rest, right - left).0);
    }
    for (i, line) in lines.iter().enumerate() {
        let at = pos2(left, r.bottom() - 95.0 + 15.0 * i as f32);
        text::draw(ui, at, line, UI, t.text, t.content_bg);
    }
    let said = Rect::from_min_max(
        pos2(left, r.bottom() - 95.0),
        pos2(right, r.bottom() - 66.0),
    );
    ui.interact(said, Id::unique("duplicates-status"), Sense::hover())
        .widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, &status));

    let under = pos2(left, r.bottom() - 62.0);
    if let Some((progress, _)) = st.progress() {
        bar(
            ui,
            Rect::from_min_size(under, vec2(right - left, 8.0)),
            progress.share(),
        );
    } else {
        text::draw(ui, under, OFF, UI, t.text_dim, t.content_bg);
    }
    buttons(ui, r, st);
    question(ui, st);
}

fn options(ui: &mut Ui, r: Rect, st: &mut State) {
    let t = theme::get();
    let (x, y) = (r.left() + 16.0, r.top() + 46.0);
    let label = |ui: &Ui, at: Pos2, s: &str| {
        text::draw(ui, at, s, UI, t.text, t.content_bg);
    };
    label(ui, pos2(x, y), "Match by:");
    let by = &mut st.by;
    for (n, (name, on)) in [
        ("Name", &mut by.name),
        ("Size", &mut by.size),
        ("Date changed", &mut by.date),
        ("Content", &mut by.content),
    ]
    .into_iter()
    .enumerate()
    {
        check(ui, pos2(x + 80.0 + 110.0 * n as f32, y), name, on);
    }
    let y = y + 22.0;
    label(ui, pos2(x, y), "Leave out:");
    let ignore = &mut st.ignore;
    for (n, (name, on)) in [
        ("Empty files", &mut ignore.empty),
        ("Read-only", &mut ignore.read_only),
        ("Hidden", &mut ignore.hidden),
        ("System", &mut ignore.system),
    ]
    .into_iter()
    .enumerate()
    {
        check(ui, pos2(x + 80.0 + 110.0 * n as f32, y), name, on);
    }
    let y = y + 24.0;
    for (at, name, typed) in [
        (x + 80.0, "Smaller than", &mut st.under),
        (x + 300.0, "Larger than", &mut st.over),
    ] {
        label(ui, pos2(at, y), name);
        let field = Rect::from_min_size(pos2(at + 76.0, y - 4.0), vec2(70.0, 21.0));
        entry(ui, field, &format!("{name}, in MB"), typed, 12);
        label(ui, pos2(at + 152.0, y), "MB");
    }
}

/// A check box with its label, its top-left at `at`.
fn check(ui: &mut Ui, at: Pos2, name: &str, on: &mut bool) {
    let t = theme::get();
    let wide = text::width(ui, name, UI);
    let r = Rect::from_min_size(at - vec2(2.0, 3.0), vec2(BOX + 10.0 + wide, 20.0));
    let resp = ui.interact(r, Id::unique(("duplicates-check", name)), Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let now = *on;
    resp.widget_info(|| WidgetInfo::selected(accesskit::Role::CheckBox, true, now, name));
    tick_box(ui, at, now);
    let words = pos2(at.x + BOX + 6.0, at.y);
    text::draw(ui, words, name, UI, t.text, t.content_bg);
    if resp.has_focus() {
        crate::list::focus_mark(ui, r, t.text);
    }
}

/// A line to type in. True when Enter ended it.
fn entry(ui: &mut Ui, r: Rect, name: &str, typed: &mut String, most: usize) -> bool {
    let t = theme::get();
    px_rect(ui, r, t.box_fill);
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(6.0, 3.0))));
    let edit = egui::TextEdit::singleline(typed)
        .id(Id::unique(("duplicates-entry", name)))
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .font(w::font(crate::metrics::FONT_UI))
        .text_color(t.text)
        .desired_width(r.width() - 12.0)
        .char_limit(most);
    let got = inner.add(edit);
    ui.ctx()
        .accesskit_node_builder(got.id, |n| n.set_label(name));
    let edge = if got.has_focus() {
        t.accent
    } else {
        t.box_border
    };
    ui.painter().rect_stroke(
        r,
        0.0,
        egui::Stroke::new(1.0, edge),
        egui::StrokeKind::Inside,
    );
    got.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}

/// The two tabs; true when one was picked.
fn tabs(ui: &mut Ui, at: Pos2, tab: &mut usize) -> bool {
    let t = theme::get();
    let before = *tab;
    let all = ["Folders", "Results"];
    let place = |i: usize| Rect::from_min_size(at + vec2(120.0 * i as f32, 0.0), vec2(120.0, 28.0));
    let resps: Vec<_> = (0..all.len())
        .map(|i| ui.interact(place(i), Id::unique(("duplicates-tab", i)), Sense::click()))
        .collect();
    if let Some(i) = resps.iter().position(|r| r.clicked()) {
        *tab = i;
    }
    for (i, (name, resp)) in all.iter().zip(&resps).enumerate() {
        let (r, on) = (place(i), *tab == i);
        resp.widget_info(|| WidgetInfo::selected(accesskit::Role::Tab, true, on, *name));
        let bg = if on { t.content_bg } else { t.tab_off };
        px_rect(ui, r, bg);
        if on {
            let line = Rect::from_min_size(r.min, vec2(r.width(), 2.0));
            px_rect(ui, line, t.tab_line);
        }
        let middle = r.center().x;
        text::draw_centered(ui, middle, r.top() + 8.0, name, UI, t.tab_text, bg);
        if resp.has_focus() {
            crate::list::focus_mark(ui, r.shrink(3.0), t.tab_text);
        }
    }
    *tab != before
}

fn folders(ui: &mut Ui, area: Rect, take_keys: bool, st: &mut State) {
    let ids: Vec<usize> = st.folders.iter().map(|f| f.id).collect();
    let table = Table {
        id: Id::unique("duplicates-folders"),
        label: "Folders",
        area,
        head_h: 26.0,
        row_h: 20.0,
        cols: &FOLDER_COLS,
        ids: &ids,
        levels: &[],
        message: ids
            .is_empty()
            .then_some("No folder yet. Type one below, then Include."),
        menu: &[Command::Copy],
        take_keys,
        dev: "duplicates-folders",
    };
    let mut own = std::mem::take(&mut st.folder_table);
    table::show(ui, &table, &Folders(st), &mut own);
    st.folder_table = own;
}

/// The path box and what is done with it, under the folders.
fn path_row(ui: &mut Ui, r: Rect, st: &mut State) {
    let button = |n: f32| {
        let x = r.right() - 90.0 * n + 6.0;
        Rect::from_min_size(pos2(x, r.top()), vec2(84.0, r.height()))
    };
    let field = Rect::from_min_max(r.min, pos2(button(3.0).left() - 8.0, r.bottom()));
    if entry(
        ui,
        field,
        "Folder to include or exclude",
        &mut st.typed,
        2000,
    ) {
        st.put(true);
    }
    if w::button(ui, button(3.0), "Include", false, true).clicked() {
        st.put(true);
    }
    if w::button(ui, button(2.0), "Exclude", false, true).clicked() {
        st.put(false);
    }
    let ids: Vec<usize> = st.folders.iter().map(|f| f.id).collect();
    let picked = st.folder_table.list.sel.ids_in(&ids);
    if w::button(ui, button(1.0), "Remove", false, !picked.is_empty()).clicked() {
        // Only from this list.
        st.folders.retain(|f| !picked.contains(&f.id));
    }
}

fn results(ui: &mut Ui, area: Rect, take_keys: bool, st: &mut State) {
    let ids: Vec<usize> = (0..st.rows.len()).collect();
    let levels: Vec<u8> = st
        .rows
        .iter()
        .map(|r| u8::from(matches!(r, Row::File(_))))
        .collect();
    let mut own = std::mem::take(&mut st.table);
    let table = Table {
        id: Id::unique("duplicates-results"),
        label: "Duplicate files",
        area,
        head_h: 26.0,
        row_h: 20.0,
        cols: &COLS,
        ids: &ids,
        levels: &levels,
        message: st.message(),
        menu: &[Command::Check, Command::Uncheck, Command::Copy],
        take_keys,
        dev: "duplicates",
    };
    let out = table::show(ui, &table, &Results(st), &mut own);
    st.table = own;
    if let Some(id) = out.box_clicked {
        let files = st.files(&[id]);
        st.turn(&files);
    }
    if let Some(ids) = out.space {
        let files = st.files(&ids);
        if !files.is_empty() {
            st.turn(&files);
        }
    }
    if let Some((command, ids)) = out.command {
        let files = st.files(&ids);
        match command {
            Command::Check => st.tick(&files),
            Command::Uncheck => st.untick(&files),
            _ => {}
        }
    }
}

fn bar(ui: &mut Ui, r: Rect, share: Option<f32>) {
    let t = theme::get();
    px_rect(ui, r, t.progress_track);
    let done = share.unwrap_or(0.0).clamp(0.0, 1.0);
    let full = Rect::from_min_size(r.min, vec2((r.width() * done).round(), r.height()));
    px_rect(ui, full, t.progress);
    let id = Id::unique("duplicates-progress");
    ui.interact(r, id, Sense::hover());
    ui.ctx().accesskit_node_builder(id, |n| {
        n.set_role(accesskit::Role::ProgressIndicator);
        n.set_label("Search");
        if share.is_some() {
            n.set_numeric_value(f64::from(done * 100.0).floor());
        }
    });
}

fn buttons(ui: &mut Ui, r: Rect, st: &mut State) {
    let bb = bottom_bar(ui, r);
    let place = |from_right: f32, wide: f32| {
        Rect::from_min_size(
            pos2(bb.max.x - from_right, bb.min.y + 6.0),
            vec2(wide, 30.0),
        )
    };
    let there = !st.found.groups.is_empty() && st.saving.is_none();
    if w::button(
        ui,
        place(452.0, 150.0),
        "Save to text file...",
        false,
        there,
    )
    .clicked()
    {
        st.save(&ui.ctx().clone());
    }
    let on = DELETE_DUPLICATES && !st.choice.is_empty();
    let delete = w::button(ui, place(294.0, 150.0), "Delete Selected...", false, on);
    ui.ctx()
        .accesskit_node_builder(delete.id, |n| n.set_description(OFF));
    if delete.clicked() {
        st.asking = st.choice.plan(&st.found.groups).ok();
    }
    if let Some(running) = &st.running {
        if w::button(
            ui,
            place(136.0, 120.0),
            "Cancel",
            true,
            !running.is_stopping(),
        )
        .clicked()
        {
            running.cancel();
        }
    } else if w::button(
        ui,
        place(136.0, 120.0),
        "Search",
        true,
        st.pretend.is_none(),
    )
    .clicked()
    {
        st.search(&ui.ctx().clone());
    }
}

/// The question before deleting. Its button does nothing while the ability is off, however the
/// question was opened.
fn question(ui: &Ui, st: &mut State) {
    let Some(plan) = &st.asking else { return };
    let (title, words, button) = tool::question(plan, size_text);
    let asked = Dialog {
        id: Id::unique("duplicates-question"),
        title: &title,
        description: &words.join("\n"),
        button: &button,
        on: DELETE_DUPLICATES,
    };
    match dialog::show(ui, &asked, &mut st.scroll, &mut Plain(&words)) {
        Some(Pressed::Do) => st.note = Some(OFF.into()),
        Some(Pressed::Cancel) => {}
        None => return,
    }
    (st.asking, st.scroll) = (None, 0.0);
}

#[cfg(test)]
mod tests;
