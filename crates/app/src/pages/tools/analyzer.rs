//! Tools > Disk Analyzer (#26): what takes the space on a drive or in a folder, by kind of file, by
//! file and by folder. It only looks: the button that would delete files is off until that has its
//! way back.
//!
//! Three tabs in the frame Tools > Startup has: where to look, the kinds with the largest files, and
//! the folders as a tree. The search runs on threads of its own ([`crate::tools::disk`]).

mod chart;
mod parts;
mod views;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use egui::{Id, Key, Rect, Ui, pos2, vec2};
use mcl_disk::{Kind, Kinds, Largest, LeftOut, Report, tree};

use crate::appicons::Known;
use crate::list::{Command, ListState, Pick, Selection};
use crate::metrics::Place;
use crate::pages::custom::{count_text, px, size_text};
use crate::pages::table::{self, Table, px_rect};
use crate::theme;
use crate::tools::demo;
use crate::tools::disk::{self, Drive, End, NoRoot, SEARCHES, Search, without_prefix};
use crate::tools::plain::plain;
use crate::tools::reading::{News, Reading, Stands, THREADS};

use parts::{button, check, label, lines, off, tabs};
use views::{Files, Folders, KindRows, Places};

// Delete is drawn off, and starts nothing.
const _: () = assert!(
    !crate::abilities::DELETE_FOUND_FILES,
    "no button deletes a file yet"
);

/// Why Delete is off.
const OFF: &str = "Not available yet. This page only shows what takes the space: deleting from it \
                   comes once a file can be brought back.";

const TABS: [(&str, f32); 3] = [
    ("Where to look", 200.0),
    ("Kinds and files", 200.0),
    ("Folders", 200.0),
];

/// The tabs, by their place.
const WHERE: usize = 0;
const KINDS: usize = 1;
const FOLDERS: usize = 2;

/// How the last search stands.
#[derive(Debug, Default)]
enum Ended {
    /// None yet.
    #[default]
    Never,
    Done,
    Stopped,
    NoRoot(NoRoot),
    Failed,
    /// It couldn't start.
    TooMany,
}

/// The page's state across frames.
pub struct State {
    tab: usize,
    /// The last frame the page was drawn in.
    seen: Option<u64>,
    drives: Vec<Drive>,
    reading: Option<Reading<Vec<Drive>, ()>>,
    stands: Option<Stands>,
    /// The folders picked, in the order they were.
    added: Vec<PathBuf>,
    picking: Option<Receiver<std::io::Result<Option<PathBuf>>>>,
    saving: Option<Receiver<std::io::Result<PathBuf>>>,
    places: table::State,
    kinds: Kinds,

    search: Option<Search>,
    /// Where the running search looks, or the last one did.
    looked: PathBuf,
    /// The kinds it looks for.
    looked_for: Kinds,
    ended: Ended,
    found: Option<Box<Report>>,
    /// Files and folders left out of every search until Mister Cleaner closes.
    left_out: Vec<LeftOut>,

    kind_rows: table::State,
    files: table::State,
    /// The files listed, and the kinds they were taken for.
    listed: (Kinds, Largest),
    /// The icons of the listed files that hold one, by the same place.
    icons: HashMap<usize, Known>,
    folders: table::State,
    open: HashSet<u32>,
    /// The tree's rows, and the sort they were put in order for.
    rows: Vec<(tree::Row, usize)>,
    rows_for: Option<(usize, bool)>,
    /// What the last save or the window for a folder came to.
    said: Option<String>,
}

impl Default for State {
    fn default() -> State {
        State {
            tab: WHERE,
            seen: None,
            drives: Vec::new(),
            reading: None,
            stands: None,
            added: Vec::new(),
            picking: None,
            saving: None,
            places: table::State {
                list: ListState::first_selected(),
                ..table::State::default()
            },
            kinds: Kinds::EVERY,
            search: None,
            looked: PathBuf::new(),
            looked_for: Kinds::EVERY,
            ended: Ended::Never,
            found: None,
            left_out: Vec::new(),
            kind_rows: table::State::default(),
            files: table::State::default(),
            listed: (Kinds::NONE, Largest::default()),
            icons: HashMap::new(),
            folders: table::State::default(),
            open: HashSet::new(),
            rows: Vec::new(),
            rows_for: None,
            said: None,
        }
    }
}

impl State {
    /// Starts and takes in the drives' reading, the picked folder and the search.
    fn update(&mut self, ui: &Ui) {
        let frame = ui.ctx().cumulative_frame_nr();
        let opened = self.seen.is_none_or(|n| n + 1 < frame);
        self.seen = Some(frame);
        if opened || ui.input(|i| i.key_pressed(Key::F5)) {
            self.read_drives(ui.ctx());
        }
        if let Some(reading) = &mut self.reading {
            let (news, stands) = reading.look(Instant::now());
            for n in news {
                if let News::Rows(drives) = n {
                    self.drives = drives;
                    self.places.changed();
                }
            }
            self.stands = Some(stands);
            if stands == Stands::Reading {
                ui.ctx().request_repaint_after(Duration::from_secs(1));
            } else {
                self.reading = None;
            }
        }
        if let Some(picking) = &self.picking {
            match picking.try_recv() {
                Err(TryRecvError::Empty) => {}
                Ok(Ok(Some(folder))) => {
                    self.picking = None;
                    self.add(folder);
                }
                Ok(Ok(None)) => self.picking = None,
                Ok(Err(_)) | Err(TryRecvError::Disconnected) => {
                    self.picking = None;
                    self.said = Some("Windows couldn't show its window to choose a folder.".into());
                }
            }
        }
        if let Some(saving) = &self.saving {
            match saving.try_recv() {
                Err(TryRecvError::Empty) => {}
                Ok(saved) => self.saved(saved),
                Err(TryRecvError::Disconnected) => {
                    self.saved(Err(std::io::Error::other("the thread ended")));
                }
            }
        }
        if let Some(search) = &mut self.search {
            match search.look(Instant::now()) {
                Some(end) => self.end(end),
                // The numbers move without news to wake the window.
                None => ui.ctx().request_repaint_after(Duration::from_millis(200)),
            }
        }
    }

    fn read_drives(&mut self, ctx: &egui::Context) {
        if self.reading.is_some() {
            return;
        }
        if let Some(which) = demo::asked_for() {
            self.made_up(&which);
            return;
        }
        let ctx = ctx.clone();
        self.reading = Reading::start(
            &THREADS,
            Instant::now(),
            |tell| {
                tell(News::Rows(disk::drives()));
            },
            move || ctx.request_repaint(),
        );
        self.stands = Some(if self.reading.is_some() {
            Stands::Reading
        } else {
            Stands::Late
        });
    }

    /// The state `MCL_TOOLS_DEMO` asks for, once; every later reading only reads the drives again.
    fn made_up(&mut self, which: &str) {
        let first = self.stands.is_none();
        self.drives = disk::demo::drives();
        self.stands = Some(Stands::Done);
        self.places.changed();
        if !first || which == "1" {
            return;
        }
        self.looked = "C:\\".into();
        self.tab = if which == "folders" { FOLDERS } else { KINDS };
        match which {
            "searching" => {
                self.search = Search::start(
                    &SEARCHES,
                    |progress| {
                        let end =
                            disk::demo::found("C:\\".as_ref(), Kinds::EVERY, Vec::new(), progress);
                        while !progress.stopped() {
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        end
                    },
                    || {},
                );
            }
            "stopped" => self.ended = Ended::Stopped,
            "unread" => {
                self.ended = Ended::NoRoot(NoRoot::Unread("Access is denied. (os error 5)".into()));
            }
            _ => {
                let kinds = match which {
                    "empty" => Kinds::NONE,
                    _ => Kinds::EVERY,
                };
                let progress = mcl_disk::Progress::default();
                self.end(disk::demo::found(
                    "C:\\".as_ref(),
                    kinds,
                    Vec::new(),
                    &progress,
                ));
            }
        }
    }

    /// Adds a folder to the places and picks it.
    fn add(&mut self, folder: PathBuf) {
        let of_drive = self.drives.iter().position(|d| d.path == folder);
        let id = match of_drive {
            Some(i) => views::drive_id(&self.drives[i]),
            None => {
                let known = self.added.iter().position(|a| *a == folder);
                views::FIRST_FOLDER
                    + known.unwrap_or_else(|| {
                        self.added.push(folder);
                        self.added.len() - 1
                    })
            }
        };
        self.places.changed();
        self.places.list.sel = Selection::one(id);
        self.tab = WHERE;
    }

    /// The place picked in the table: the one with the focus of those selected.
    fn picked(&self) -> Option<PathBuf> {
        let view = Places {
            drives: &self.drives,
            added: &self.added,
        };
        let ids = view.ids();
        let sel = &self.places.list.sel;
        let focus = sel.focus_in(&ids).map(|at| ids[at]);
        let first = || sel.ids_in(&ids).first().copied();
        view.path(focus.filter(|f| sel.contains(*f)).or_else(first)?)
    }

    /// Why Search can't start now; none when it can.
    fn cant_search(&self) -> Option<&'static str> {
        if self.picked().is_none() {
            return Some("Pick a drive or a folder in the list first.");
        }
        self.kinds
            .is_empty()
            .then_some("Tick at least one kind of file.")
    }

    fn start(&mut self, ctx: &egui::Context) {
        let Some(folder) = self.picked().filter(|_| self.cant_search().is_none()) else {
            return;
        };
        self.start_at(folder, self.kinds, ctx);
    }

    /// The last search once more, without what was excluded since.
    fn start_again(&mut self, ctx: &egui::Context) {
        self.start_at(self.looked.clone(), self.looked_for, ctx);
    }

    fn start_at(&mut self, folder: PathBuf, kinds: Kinds, ctx: &egui::Context) {
        self.forget();
        self.looked.clone_from(&folder);
        self.looked_for = kinds;
        self.said = None;
        self.tab = if self.tab == WHERE { KINDS } else { self.tab };
        let (left_out, ctx) = (self.left_out.clone(), ctx.clone());
        let made_up = demo::asked_for().is_some();
        self.search = Search::start(
            &SEARCHES,
            move |progress| {
                if made_up {
                    disk::demo::found(&folder, kinds, left_out, progress)
                } else {
                    disk::search(&folder, kinds, left_out, progress)
                }
            },
            move || ctx.request_repaint(),
        );
        if self.search.is_none() {
            self.ended = Ended::TooMany;
        }
    }

    /// Drops what the last search found.
    fn forget(&mut self) {
        self.found = None;
        self.ended = Ended::Never;
        self.listed = (Kinds::NONE, Largest::default());
        self.rows.clear();
        self.open.clear();
        self.kind_rows.list.sel = Selection::default();
        self.files = table::State {
            list: self.files.list.renewed(),
            ..table::State::default()
        };
        self.folders = table::State {
            list: self.folders.list.renewed(),
            ..table::State::default()
        };
    }

    fn end(&mut self, end: End) {
        self.search = None;
        self.ended = match end {
            End::Done(report) => {
                self.found = Some(report);
                self.open = [0].into();
                self.lay();
                Ended::Done
            }
            End::Stopped => Ended::Stopped,
            End::NoRoot(why) => {
                let words = match &why {
                    NoRoot::NotHere => "not a folder on a drive of this PC",
                    NoRoot::Unread(words) => words,
                };
                tracing::warn!("Disk Analyzer: the place couldn't be looked through: {words}");
                Ended::NoRoot(why)
            }
            End::Failed => Ended::Failed,
        };
    }

    /// Works out the rows again: the numbers changed.
    fn lay(&mut self) {
        self.list_files();
        self.list_folders();
        self.kind_rows.changed();
        self.files.changed();
        self.folders.changed();
    }

    /// The kinds the files are listed for: those selected in the table of kinds, or all.
    fn shown_kinds(&self) -> Kinds {
        let selected: Kinds = Kind::ALL
            .into_iter()
            .filter(|k| self.kind_rows.list.sel.contains(*k as usize))
            .collect();
        if selected.is_empty() {
            Kinds::EVERY
        } else {
            selected
        }
    }

    fn list_files(&mut self) {
        let kinds = self.shown_kinds();
        self.listed = match &self.found {
            Some(r) => (kinds, r.largest(kinds)),
            None => (Kinds::NONE, Largest::default()),
        };
        self.icons = match &self.found {
            Some(r) => views::own_icons(r, &self.listed.1.ids),
            None => HashMap::new(),
        };
    }

    fn list_folders(&mut self) {
        let sort = self.folders.list.sort;
        self.rows_for = sort;
        self.rows = match &self.found {
            Some(r) => views::tree_rows(r, &self.open, sort),
            None => Vec::new(),
        };
    }

    /// Opens or closes these rows of the tree.
    fn turn(&mut self, ids: &[usize], open: Option<bool>) {
        let Some(r) = &self.found else { return };
        for id in ids {
            let row = tree::Row::from_id(*id);
            let tree::Row::Folder(i) = row else { continue };
            if !row.opens(r) {
                continue;
            }
            if open.unwrap_or(!self.open.contains(&i)) {
                self.open.insert(i);
            } else {
                self.open.remove(&i);
            }
        }
        self.list_folders();
        self.folders.changed();
    }

    /// Left and Right in the tree, as in Windows' own: Right opens a folder, then goes to the first
    /// thing in it; Left closes it, then goes to the folder it is in. `page`: how many rows fit.
    fn tree_keys(&mut self, ui: &Ui, id: Id, page: usize) {
        if !ui.memory(|m| m.has_focus(id)) {
            return;
        }
        let (left, right) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, Key::ArrowLeft),
                i.consume_key(egui::Modifiers::NONE, Key::ArrowRight),
            )
        });
        let ids: Vec<usize> = self.rows.iter().map(|(row, _)| row.id()).collect();
        let (Some(at), Some(r), true) = (
            self.folders.list.sel.focus_in(&ids),
            &self.found,
            left || right,
        ) else {
            return;
        };
        let row = self.rows[at].0;
        let is_open = matches!(row, tree::Row::Folder(i) if row.opens(r) && self.open.contains(&i));
        let to = if left && !is_open {
            row.parent(r)
                .and_then(|p| ids.iter().position(|i| *i == tree::Row::Folder(p).id()))
        } else if right && is_open {
            Some(at + 1)
        } else {
            self.turn(&[ids[at]], Some(right));
            None
        };
        if let Some(to) = to {
            self.folders.list.sel.apply(Pick::Only(to), &ids);
            let last = (to + 1).saturating_sub(page);
            self.folders.list.scroll = self.folders.list.scroll.min(to).max(last);
        }
    }

    /// Takes files and folders out of the numbers, and out of the next searches.
    fn leave_out(&mut self, files: &[usize], folders: &[usize]) {
        let Some(r) = &mut self.found else { return };
        let folders: Vec<u32> = folders
            .iter()
            .filter_map(|id| match tree::Row::from_id(*id) {
                tree::Row::Folder(i) => Some(i),
                _ => None,
            })
            .collect();
        let taken = r.leave_out(files, &folders);
        self.files.list.sel = Selection::default();
        self.said = taken
            .is_empty()
            .then(|| "Select files, or folders in the one looked through.".into());
        self.left_out.extend(taken);
        self.lay();
    }

    /// Forgets what was left out: the next search counts it again.
    fn bring_back(&mut self) {
        self.left_out.clear();
        self.said = Some("The next search counts everything again.".into());
    }

    /// Opens the folders these rows' files are in.
    fn open_folder(&mut self, command: &(Command, Vec<usize>)) {
        /// So a slip with everything selected doesn't fill the screen.
        const MOST: usize = 5;
        let Some(r) = &self.found else { return };
        let mut all: Vec<PathBuf> = Vec::new();
        for id in &command.1 {
            let folder = if self.tab == FOLDERS {
                let row = tree::Row::from_id(*id);
                r.folder_path(row.parent(r).unwrap_or(0))
            } else {
                r.folder_path(r.files[*id].folder)
            };
            // With a "\\" at its end: without one, Windows may take a program of the same name beside
            // it ("Game.exe" for "Game").
            let folder = without_prefix(&folder).join("");
            if !all.contains(&folder) {
                all.push(folder);
            }
        }
        if all.len() > MOST {
            self.said = Some(format!(
                "Select files in at most {MOST} folders to open them."
            ));
            return;
        }
        if demo::asked_for().is_some() {
            // Made-up folders aren't there.
            return;
        }
        #[cfg(windows)]
        for folder in all {
            // On a thread of its own: the window never waits for Explorer.
            let spawned = std::thread::Builder::new()
                .name("mcl-open-folder".into())
                .spawn(move || {
                    if let Err(e) = crate::win32::open_as_desktop(folder.as_os_str()) {
                        tracing::warn!("Disk Analyzer: a folder wasn't opened ({e})");
                    }
                });
            if let Err(e) = spawned {
                tracing::warn!("Disk Analyzer: no thread to open a folder ({e})");
            }
        }
    }

    /// Asks for a folder in Windows' own window.
    fn choose(&mut self, ctx: &egui::Context) {
        if self.picking.is_some() || demo::asked_for().is_some() {
            return;
        }
        let (tell, picking) = channel();
        let ctx = ctx.clone();
        #[cfg(windows)]
        let owner = crate::win32::disk::window_in_use();
        let spawned = std::thread::Builder::new()
            .name("mcl-choose-folder".into())
            .spawn(move || {
                #[cfg(windows)]
                let _ = tell.send(crate::win32::disk::pick_folder(owner));
                #[cfg(not(windows))]
                drop(tell);
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            tracing::error!("Disk Analyzer: no thread to choose a folder: {e}");
        }
        self.picking = Some(picking);
    }

    /// What the open tab lists, as text with tabs between the columns; none when it lists nothing.
    fn text(&self) -> Option<String> {
        let r = self.found.as_ref()?;
        let mut out = format!("Disk Analyzer: {}\r\n", self.summary());
        if let Some(aside) = views::aside(r) {
            out += &format!("{aside}\r\n");
        }
        if self.tab == FOLDERS {
            let view = Folders::new(r, &self.rows, &self.open);
            let ids: Vec<usize> = self.rows.iter().map(|(row, _)| row.id()).collect();
            out += &views::as_text(&view, &views::FOLDER_COLS, &ids);
        } else {
            let kinds: Vec<usize> = (0..Kind::COUNT).collect();
            out += &views::as_text(&KindRows(r), &views::KIND_COLS, &kinds);
            out += &views::as_text(
                &Files(r, &self.icons),
                &views::FILE_COLS,
                &self.listed.1.ids,
            );
        }
        Some(out)
    }

    /// Saves it on a thread of its own: Documents may be on a server that is slow to answer.
    fn save(&mut self, ctx: &egui::Context) {
        let Some(text) = self.text() else { return };
        let (tell, saving) = channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("mcl-save-list".into())
            .spawn(move || {
                let saved = disk::save_folder()
                    .ok_or_else(|| std::io::ErrorKind::NotFound.into())
                    .and_then(|folder| disk::save(&folder, &text));
                let _ = tell.send(saved);
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            tracing::error!("Disk Analyzer: no thread to save the list: {e}");
        }
        self.said = Some("Saving…".into());
        self.saving = Some(saving);
    }

    fn saved(&mut self, saved: std::io::Result<PathBuf>) {
        self.saving = None;
        self.said = Some(match saved {
            Ok(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                format!("Saved in Documents as {name}.")
            }
            Err(e) => {
                tracing::warn!("Disk Analyzer: the list wasn't saved: {e}");
                "The list couldn't be saved in Documents.".into()
            }
        });
    }

    /// The line above the tabs.
    fn summary(&self) -> String {
        let place = plain(&self.looked.to_string_lossy());
        if let Some(search) = &self.search {
            let (files, folders, on_disk) = search.counted();
            let slow = if search.quiet(Instant::now()) {
                " The drive hasn't answered for a while."
            } else {
                ""
            };
            return format!(
                "Looking through {place}: {} files in {} folders so far, {}.{slow}",
                count_text(files),
                count_text(folders),
                size_text(on_disk)
            );
        }
        match (&self.ended, &self.found) {
            (Ended::Done, Some(r)) => format!(
                "{place}: {} {}, {} on disk, {} in size",
                count_text(r.total.files),
                if r.total.files == 1 { "file" } else { "files" },
                size_text(r.total.on_disk),
                size_text(r.total.size)
            ),
            (Ended::Stopped, _) => format!("{place}: stopped before the end"),
            (Ended::NoRoot(_) | Ended::Failed | Ended::TooMany, _) => {
                format!("{place}: not looked through")
            }
            _ => "What takes the space, by kind of file, by file and by folder".into(),
        }
    }

    /// Said in place of what a search finds, while there is nothing; none when there is.
    fn message(&self) -> Option<&'static str> {
        if self.search.is_some() {
            return Some("Looking…");
        }
        match &self.ended {
            Ended::Never => {
                Some("Pick a drive or a folder under Where to look, then press Search.")
            }
            Ended::Stopped => Some("The search was stopped. Press Search to start it again."),
            Ended::NoRoot(NoRoot::NotHere) => {
                Some("This folder isn't there, can't be read, or isn't on a drive of this PC.")
            }
            Ended::NoRoot(NoRoot::Unread(_)) => Some("Windows didn't let this folder be read."),
            Ended::Failed => Some("The search failed. The reason is in Mister Cleaner's log."),
            Ended::TooMany => Some(
                "Earlier searches still wait for a drive that doesn't answer. Try again later.",
            ),
            Ended::Done => {
                let r = self.found.as_ref()?;
                match (r.total.files, r.aside.left_out) {
                    (0, 0) => Some("No file of the kinds ticked was found."),
                    (0, _) => Some("Everything found here is excluded."),
                    _ => None,
                }
            }
        }
    }
}

/// Draws the page in the section's content area `r` (the sub-page list is drawn already).
pub fn analyzer(ui: &mut Ui, r: Rect, st: &mut State) {
    st.update(ui);
    let c = theme::get();
    let p = Place::new(r);

    // The strip, the lines around it and the page under it, as Tools > Startup has them.
    let (left, right) = (p.x(256.0), r.right());
    px(ui, left, p.y(60.0), right - left, 35.0, c.content_bg);
    px_rect(ui, Rect::from_min_max(p.at(257.0, 95.0), r.max), c.page_bg);
    px(ui, left, p.y(94.0), right - left, 1.0, c.panel_border);
    px(ui, left, p.y(60.0), 1.0, r.height(), c.panel_border);
    let summary = st.summary();
    let at = p.at(269.0, 70.0);
    label(
        ui,
        "summary",
        at,
        right - 12.0 - at.x,
        &summary,
        parts::STRIP,
    );

    let frame = Rect::from_min_max(p.at(267.0, 103.0), pos2(p.right(869.0), p.bottom(617.0)));
    px_rect(ui, frame, c.panel_border);
    px_rect(ui, frame.shrink(1.0), c.content_bg);
    let changed = tabs(ui, p, frame, &TABS, &mut st.tab);
    let area = Rect::from_min_max(p.at(268.0, 141.0), frame.max - vec2(1.0, 1.0));
    match st.tab {
        WHERE => where_to_look(ui, area, st, changed),
        KINDS => kinds_and_files(ui, area, st, changed),
        _ => folders(ui, area, st, changed),
    }
    buttons(ui, p, st);
}

/// The buttons at the right.
fn buttons(ui: &mut Ui, p: Place, st: &mut State) {
    let x = p.right(879.0);
    let at = |y: f32| Rect::from_min_size(pos2(x, y), vec2(119.0, 33.0));
    if let Some(search) = &st.search {
        if button(ui, at(p.y(103.0)), "Cancel", None) {
            // It ends at its next entry; one that waits for a drive is left behind.
            drop(st.search.take());
            st.ended = Ended::Stopped;
        } else if search.quiet(Instant::now()) {
            ui.ctx().request_repaint_after(Duration::from_secs(1));
        }
    } else {
        let why = st.cant_search();
        if button(ui, at(p.y(103.0)), "Search", why) {
            st.start(ui.ctx());
        }
    }
    let busy = (st.search.is_some() || st.picking.is_some())
        .then_some("Available when the search has ended.");
    if button(ui, at(p.y(141.0)), "Choose folder...", busy) {
        st.choose(ui.ctx());
    }
    off(ui, at(p.y(179.0)), "Delete", OFF);
    let mut y = lines(ui, pos2(x + 1.0, p.y(222.0)), 117.0, OFF);
    if !st.left_out.is_empty() {
        let n = st.left_out.len();
        if button(ui, at(y + 12.0), "Bring back", busy) {
            st.bring_back();
        }
        let words = match n {
            1 => "1 file or folder is excluded until Mister Cleaner closes.".to_string(),
            n => format!("{n} files and folders are excluded until Mister Cleaner closes."),
        };
        y = lines(ui, pos2(x + 1.0, y + 55.0), 117.0, &words);
    }
    if st.listed.1.short && st.search.is_none() {
        if button(ui, at(y + 12.0), "Search again", None) {
            st.start_again(ui.ctx());
        }
        let words = "Finds the files that come next.";
        y = lines(ui, pos2(x + 1.0, y + 55.0), 117.0, words);
    }
    if let Some(said) = &st.said {
        lines(ui, pos2(x + 1.0, y + 12.0), 117.0, said);
    }
    let nothing = (st.tab == WHERE || st.message().is_some() || st.saving.is_some())
        .then_some("Saves what a search found, from the tab that shows it.");
    if button(ui, at(p.bottom(584.0)), "Save to text file...", nothing) {
        st.save(ui.ctx());
    }
}

/// The places and the kinds to look for.
fn where_to_look(ui: &mut Ui, area: Rect, st: &mut State, take_keys: bool) {
    const BELOW: f32 = 132.0;
    let c = theme::get();
    let line = area.bottom() - BELOW;
    let view = Places {
        drives: &st.drives,
        added: &st.added,
    };
    let ids = view.ids();
    let message = match st.stands {
        _ if !ids.is_empty() => None,
        None | Some(Stands::Reading) => Some("Reading this PC's drives…"),
        Some(Stands::Late) => Some("A drive didn't answer in time. Press F5 to try again."),
        Some(Stands::Failed) => Some("The drives couldn't be read. Press F5 to try again."),
        Some(Stands::Done) => Some("No drive was found."),
    };
    let table = Table {
        id: Id::unique("analyzer-places"),
        label: "Drives and folders",
        area: Rect::from_min_max(area.min, pos2(area.right(), line)),
        head_h: 34.0,
        row_h: 20.0,
        cols: &views::PLACE_COLS,
        ids: &ids,
        levels: &[],
        message,
        menu: &[Command::Copy],
        take_keys,
        dev: "analyzer-places",
    };
    table::show(ui, &table, &view, &mut st.places);

    px(ui, area.left(), line, area.width(), 1.0, c.panel_border);
    let at = pos2(area.left() + 12.0, line + 10.0);
    label(
        ui,
        "kinds",
        at,
        400.0,
        "Kinds of file to look for",
        parts::STRIP,
    );
    for (i, kind) in Kind::ALL.into_iter().enumerate() {
        let (col, row) = ((i / 4) as f32, (i % 4) as f32);
        let at = pos2(at.x + 200.0 * col, line + 34.0 + 23.0 * row);
        let on = st.kinds.has(kind);
        if check(ui, at, kind.label(), on) {
            st.kinds.set(kind, !on);
        }
    }
}

/// The chart, the kinds and the files.
fn kinds_and_files(ui: &mut Ui, area: Rect, st: &mut State, take_keys: bool) {
    let c = theme::get();
    let message = st.message();
    let (Some(r), None) = (&st.found, message) else {
        let at = area.min + vec2(12.0, 12.0);
        label(
            ui,
            "message",
            at,
            area.width() - 24.0,
            message.unwrap_or(""),
            parts::QUIET,
        );
        return;
    };
    const CHART_W: f32 = 150.0;
    // The titles and a row for each kind.
    let split = area.top() + 34.0 + 20.0 * Kind::COUNT as f32;
    let ids: Vec<usize> = (0..Kind::COUNT).collect();
    let chart = Rect::from_min_max(area.min, pos2(area.left() + CHART_W, split));
    if let Some(kind) = chart::show(ui, chart, r) {
        st.kind_rows.list.sel = Selection::one(kind as usize);
    }
    let kinds = Table {
        id: Id::unique("analyzer-kinds"),
        label: "Kinds of file",
        area: Rect::from_min_max(pos2(chart.right(), area.top()), pos2(area.right(), split)),
        head_h: 34.0,
        row_h: 20.0,
        cols: &views::KIND_COLS,
        ids: &ids,
        levels: &[],
        message: None,
        menu: &[Command::Copy],
        take_keys,
        dev: "analyzer-kinds",
    };
    table::show(ui, &kinds, &KindRows(r), &mut st.kind_rows);
    px(ui, area.left(), split, area.width(), 1.0, c.panel_border);

    if st.listed.0 != st.shown_kinds() {
        st.list_files();
        st.files.list.sel = Selection::default();
        st.files.list.scroll = 0;
        st.files.changed();
    }
    let Some(r) = &st.found else { return };
    let bottom = below(
        ui,
        area,
        r,
        &views::listed_text(r, st.listed.0, &st.listed.1),
    );
    let files = Table {
        id: Id::unique("analyzer-files"),
        label: "Largest files",
        area: Rect::from_min_max(pos2(area.left(), split + 1.0), pos2(area.right(), bottom)),
        head_h: 34.0,
        row_h: 20.0,
        cols: &views::FILE_COLS,
        ids: &st.listed.1.ids,
        levels: &[],
        message: match &st.listed.1 {
            list if !list.ids.is_empty() => None,
            list if list.short => {
                Some("The files listed are excluded. Press Search again for the next.")
            }
            _ => Some("No file of this kind."),
        },
        menu: &[Command::OpenFolder, Command::LeaveOut, Command::Copy],
        take_keys: false,
        dev: "analyzer-files",
    };
    let out = table::show(ui, &files, &Files(r, &st.icons), &mut st.files);
    match out.command {
        Some((Command::LeaveOut, ids)) => st.leave_out(&ids, &[]),
        Some(c @ (Command::OpenFolder, _)) => st.open_folder(&c),
        _ => {}
    }
}

/// The folders as a tree.
fn folders(ui: &mut Ui, area: Rect, st: &mut State, take_keys: bool) {
    let message = st.message();
    if st.found.is_none() || message.is_some() {
        let at = area.min + vec2(12.0, 12.0);
        label(
            ui,
            "message",
            at,
            area.width() - 24.0,
            message.unwrap_or(""),
            parts::QUIET,
        );
        return;
    }
    let id = Id::unique("analyzer-folders");
    // Without the titles, the line below and a bar across, whether they are there or not.
    let page = ((area.height() - 34.0 - 22.0 - 17.0) / 20.0) as usize;
    st.tree_keys(ui, id, page);
    if st.rows_for != st.folders.list.sort {
        st.list_folders();
    }
    let Some(r) = &st.found else { return };
    let bottom = below(ui, area, r, "");
    let ids: Vec<usize> = st.rows.iter().map(|(row, _)| row.id()).collect();
    let table = Table {
        id,
        label: "Folders by size",
        area: Rect::from_min_max(area.min, pos2(area.right(), bottom)),
        head_h: 34.0,
        row_h: 20.0,
        cols: &views::FOLDER_COLS,
        ids: &ids,
        levels: &[],
        message: None,
        menu: &[Command::OpenFolder, Command::LeaveOut, Command::Copy],
        take_keys,
        dev: "analyzer-folders",
    };
    let out = table::show(
        ui,
        &table,
        &Folders::new(r, &st.rows, &st.open),
        &mut st.folders,
    );
    if let Some(id) = out.box_clicked {
        st.turn(&[id], None);
    } else if let Some(ids) = &out.space {
        st.turn(ids, None);
    }
    match out.command {
        Some((Command::LeaveOut, ids)) => st.leave_out(&[], &ids),
        Some(c @ (Command::OpenFolder, _)) => st.open_folder(&c),
        _ => {}
    }
}

/// The lines at the bottom of `area`: `first`, then what wasn't counted. Gives their top.
fn below(ui: &mut Ui, area: Rect, r: &Report, first: &str) -> f32 {
    let c = theme::get();
    let aside = views::aside(r);
    let all: Vec<&str> = [first, aside.as_deref().unwrap_or("")]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
    if all.is_empty() {
        return area.bottom();
    }
    let top = area.bottom() - 6.0 - 16.0 * all.len() as f32;
    px(ui, area.left(), top, area.width(), 1.0, c.panel_border);
    for (i, words) in all.iter().enumerate() {
        let at = pos2(area.left() + 12.0, top + 4.0 + 16.0 * i as f32);
        label(
            ui,
            ["listed", "aside"][i],
            at,
            area.width() - 24.0,
            words,
            parts::QUIET,
        );
    }
    top
}

#[cfg(test)]
mod tests;
