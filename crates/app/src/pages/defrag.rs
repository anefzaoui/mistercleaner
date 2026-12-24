//! Defrag (#59, docs/defrag.md): the drives with their fragmentation, the chosen one's map, its
//! fragmented files, and what a defragmentation would do. It reads and plans; it moves nothing.
//!
//! The section follows Mister Cleaner's own design, as System Info does. It is in the window only
//! with the `defrag` build switch (nav.rs), and shows made-up drives (`drives.rs`).

use egui::{Id, Pos2, Rect, Sense, Ui, WidgetInfo, accesskit, pos2, vec2};
use mcl_defrag::{Cell, Kind, cells, fragmented_in};

use super::custom::size_text;
use super::heading;
use super::table::{self, Col, Rows, Table};
use crate::appicons::{Known, Stock};
use crate::list::{Command, ListState, Selection, SortKey};
use crate::text::{self, UI, UI_BOLD};
use crate::theme;
use crate::widgets as w;

mod drives;
mod map;
mod words;

use drives::{Done, Drives, Look};

// Defrag and Optimize are drawn off, and start nothing.
const _: () = assert!(!crate::abilities::DEFRAG, "nothing moves a file yet");
const _: () = assert!(!crate::abilities::RETRIM, "nothing starts a retrim yet");

/// The section's state while the window is open.
pub struct State {
    drives: Drives,
    icons: Vec<Known>,
    table: table::State,
    /// The drive chosen last: it stays when no row is selected.
    chosen: usize,
    files: table::State,
    /// The block of the map whose files are listed.
    block: Option<usize>,
    /// The blocks last worked out, and the drive and the number they are for.
    blocks: Option<(usize, usize, Vec<Cell>)>,
    /// On Windows 7, which has no retrim. The made-up PC has Windows 11 unless a picture asks.
    seven: bool,
    /// What the pictures' switch still has to do.
    demo: Vec<String>,
}

impl Default for State {
    fn default() -> Self {
        let mut table = table::State::default();
        table.list = ListState::first_selected();
        State {
            drives: Drives::default(),
            icons: Vec::new(),
            table,
            chosen: 0,
            files: table::State::default(),
            block: None,
            blocks: None,
            seven: false,
            demo: demo(),
        }
    }
}

/// `MCL_DEFRAG_DEMO` (debug and `dev` builds), for pictures: a drive's letter to choose, then what to
/// show of it, apart by commas: `read` (analysed), `reading`, `stopped`, `failed`, `win7`, or the
/// number of the block to pick on the map.
fn demo() -> Vec<String> {
    if cfg!(test) || !cfg!(any(debug_assertions, feature = "dev")) {
        return Vec::new();
    }
    let all = std::env::var("MCL_DEFRAG_DEMO").unwrap_or_default();
    all.split(',')
        .filter(|p| !p.is_empty())
        .map(str::to_owned)
        .collect()
}

impl State {
    fn update(&mut self, ctx: &egui::Context) {
        if self.drives.update(ctx) {
            self.news();
        }
        if !self.drives.list.is_empty() {
            for word in std::mem::take(&mut self.demo) {
                // A block is there to pick once the drive is read.
                if word.parse::<usize>().is_ok() && !matches!(self.look(), Look::Done(_)) {
                    self.demo.push(word);
                } else {
                    self.show(&word, ctx);
                }
            }
        }
        // A row's id is its place.
        let ids: Vec<usize> = (0..self.drives.list.len()).collect();
        let focus = self.table.list.sel.focus_in(&ids);
        if let Some(n) = focus.filter(|n| *n != self.chosen) {
            self.chosen = n;
            self.block = None;
            // Another drive's files have the same numbers: its table starts anew.
            self.files = table::State::default();
        }
    }

    /// Something was read: the rows' values changed.
    fn news(&mut self) {
        self.table.changed();
        self.icons = self
            .drives
            .list
            .iter()
            .map(|d| drive_icon(d.kind))
            .collect();
        // Every step of a reading comes here; a drive read again has other blocks and files.
        if !matches!(self.look(), Look::Done(_)) {
            self.blocks = None;
            self.block = None;
            self.files = table::State::default();
        }
    }

    fn look(&self) -> Look {
        self.drives
            .looks
            .get(self.chosen)
            .cloned()
            .unwrap_or_default()
    }

    /// One word of [`demo`].
    fn show(&mut self, word: &str, ctx: &egui::Context) {
        let look = match word {
            "read" => {
                self.drives.read(self.chosen, ctx);
                None
            }
            "win7" => {
                self.seven = true;
                None
            }
            "reading" => Some(Look::Reading(mcl_defrag::Progress {
                files: 1_204,
                clusters: 45,
                of: 100,
            })),
            "stopped" => Some(Look::Stopped),
            "failed" => Some(Look::Failed(drives::Why::Stop(mcl_defrag::Stop::Windows(
                5,
            )))),
            _ => {
                let named = |d: &mcl_defrag::Drive| d.name.trim_end_matches(':') == word;
                if let Some(i) = self.drives.list.iter().position(named) {
                    self.chosen = i;
                    self.table.list = ListState::with(Selection::one(i));
                } else {
                    self.block = word.parse().ok();
                }
                None
            }
        };
        if let Some(look) = look {
            self.drives.looks[self.chosen] = look;
            self.table.changed();
        }
    }

    /// The chosen drive's blocks, `n` of them.
    fn blocks(&mut self, done: &Done, n: usize) -> &[Cell] {
        let same = |b: &(usize, usize, Vec<Cell>)| b.0 == self.chosen && b.1 == n;
        if !self.blocks.as_ref().is_some_and(same) {
            if self.blocks.as_ref().is_some_and(|b| b.0 == self.chosen) {
                // The window changed its size: the block picked is another one now.
                self.block = None;
            }
            self.blocks = Some((self.chosen, n, cells(&done.analysis, n)));
        }
        self.blocks.as_ref().map_or(&[], |b| &b.2)
    }
}

/// The shell's own icon for the kind of drive, as System Info's drive letters have it
/// (`GENERIC_USES` in appicons.rs says why it isn't the drive's own).
fn drive_icon(kind: Kind) -> Known {
    let stock = match kind {
        Kind::Unknown => Stock::DriveRemovable,
        Kind::HardDisk | Kind::Ssd => Stock::DriveFixed,
    };
    Known {
        stock: Some(stock),
        ..Known::default()
    }
}

const DRIVE_COLS: [Col; 6] = [
    Col {
        icon: true,
        fill: true,
        ..Col::new("Drive", 260.0)
    },
    Col::new("Kind", 90.0),
    Col::new("File system", 90.0),
    Col {
        right: true,
        ..Col::new("Size", 80.0)
    },
    Col::new("Free", 190.0),
    Col::new("Fragmentation", 190.0),
];

/// The drives as rows; a row's id is its place.
impl Rows for State {
    fn cell(&self, id: usize, col: usize) -> String {
        let Some(d) = self.drives.list.get(id) else {
            return String::new();
        };
        match col {
            0 if d.label.is_empty() => d.name.clone(),
            0 => format!("{} ({})", d.label, d.name),
            1 => words::kind(d.kind).into(),
            2 => d.file_system.clone(),
            3 => size_text(d.size),
            4 => {
                let share = mcl_defrag::Share {
                    part: d.free,
                    whole: d.size,
                };
                format!("{} ({})", size_text(d.free), share.text())
            }
            _ => match (&self.drives.looks[id], d.kind) {
                (_, Kind::Ssd) => "Not needed on an SSD".into(),
                (Look::Done(done), _) => done.analysis.figures.fragmentation().text(),
                (Look::Reading(_), _) => "Reading...".into(),
                _ => "Not analyzed".into(),
            },
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let Some(d) = self.drives.list.get(id) else {
            return SortKey::Missing;
        };
        match col {
            0 => SortKey::text(&d.name),
            3 => SortKey::Num(d.size as f64),
            4 => SortKey::Num(d.free as f64),
            5 => match &self.drives.looks[id] {
                Look::Done(done) => {
                    SortKey::Num(f64::from(done.analysis.figures.fragmentation().fraction()))
                }
                _ => SortKey::Missing,
            },
            _ => SortKey::text(&self.cell(id, col)),
        }
    }

    fn name(&self, id: usize) -> String {
        let c: [String; 6] = std::array::from_fn(|col| self.cell(id, col));
        let [name, kind, fs, size, free, fragmentation] = c;
        format!(
            "{name}, kind: {kind}, file system: {fs}, size: {size}, free: {free}, fragmentation: \
             {fragmentation}"
        )
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        self.icons.get(id)
    }

    /// How full the drive is, as Explorer shows it, and how fragmented.
    fn bar(&self, id: usize, col: usize) -> Option<(f32, egui::Color32)> {
        let d = self.drives.list.get(id)?;
        let m = &theme::get().map;
        match (col, &self.drives.looks[id]) {
            (4, _) if d.size > 0 => {
                let used = 1.0 - d.free as f32 / d.size as f32;
                // Too little is free for a whole defragmentation.
                Some((used, if used > 0.85 { m.fragmented } else { m.whole }))
            }
            (5, Look::Done(done)) => Some((
                done.analysis.figures.fragmentation().fraction(),
                m.fragmented,
            )),
            _ => None,
        }
    }
}

const FILE_COLS: [Col; 5] = [
    Col {
        icon: true,
        fill: true,
        ..Col::new("File", 260.0)
    },
    Col::new("Folder", 200.0),
    Col {
        right: true,
        ..Col::new("Size", 140.0)
    },
    Col {
        right: true,
        ..Col::new("Pieces", 60.0)
    },
    Col::new("A defragmentation", 230.0),
];

/// The fragmented files as rows; a row's id is its place in the analysis.
struct Files<'a>(&'a Done);

impl Rows for Files<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        let f = &self.0.analysis.fragmented[id];
        let (folder, name) = f.path.rsplit_once('\\').unwrap_or(("", &f.path));
        match col {
            0 => name.into(),
            1 if folder.is_empty() => "\\".into(),
            1 => folder.into(),
            2 => size_text(f.size),
            3 => super::custom::count_text(f.fragments as u64),
            _ => words::fate(self.0, id).into(),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let f = &self.0.analysis.fragmented[id];
        match col {
            2 => SortKey::Num(f.size as f64),
            3 => SortKey::Num(f.fragments as f64),
            _ => SortKey::text(&self.cell(id, col)),
        }
    }

    fn name(&self, id: usize) -> String {
        let c: [String; 5] = std::array::from_fn(|col| self.cell(id, col));
        let [name, folder, size, pieces, fate] = c;
        format!(
            "{name}, {pieces} pieces, size: {size}, folder: {folder}, a defragmentation: {fate}"
        )
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        self.0.icons.get(id)
    }

    fn dim(&self, id: usize) -> bool {
        self.0.analysis.fragmented[id].still.is_some()
    }

    fn bar(&self, id: usize, col: usize) -> Option<(f32, egui::Color32)> {
        let f = &self.0.analysis.fragmented[id];
        (col == 2 && self.0.largest > 0).then(|| {
            let part = f.size as f64 / self.0.largest as f64;
            (part as f32, theme::get().map.whole)
        })
    }
}

/// Where the parts of the page stand, from the content area's top.
const DRIVES_Y: f32 = 62.0;
const TITLE_Y: f32 = 222.0;
const MAP_Y: f32 = 254.0;
/// Around the page.
const SIDE: f32 = 16.0;
const BUTTON: egui::Vec2 = vec2(110.0, 28.0);

/// Draws the section in the content area `r`.
pub fn defrag(ui: &mut Ui, r: Rect, st: &mut State) {
    st.update(ui.ctx());
    let t = theme::get();
    heading(ui, r, "Defrag", "");
    line(ui, r.min + vec2(SIDE, 38.0), words::MADE_UP, t.text_dim);

    let frame = Rect::from_min_max(
        r.min + vec2(SIDE, DRIVES_Y),
        pos2(r.max.x - SIDE, r.min.y + DRIVES_Y + 147.0),
    );
    w::frame(ui, frame);
    let ids: Vec<usize> = (0..st.drives.list.len()).collect();
    let message = match (ids.is_empty(), st.drives.waiting()) {
        (false, _) => None,
        (true, true) => Some("Looking for drives..."),
        (true, false) => Some("No drive was found."),
    };
    let drives = Table {
        id: Id::unique("defrag-drives"),
        label: "Drives",
        area: frame.shrink(1.0),
        head_h: 25.0,
        row_h: 20.0,
        cols: &DRIVE_COLS,
        ids: &ids,
        levels: &[],
        message,
        menu: &[Command::Copy],
        take_keys: false,
        dev: "defrag-drives",
    };
    // The table borrows the page's rows while it has its own state.
    let mut own = std::mem::take(&mut st.table);
    table::show(ui, &drives, st, &mut own);
    st.table = own;

    let Some(drive) = st.drives.list.get(st.chosen).cloned() else {
        return;
    };
    let look = st.look();
    let title = st.cell(st.chosen, 0);
    let at = r.min + vec2(SIDE, TITLE_Y);
    let shown = text::draw(ui, at, &title, UI_BOLD, t.text, t.content_bg);
    named(ui, shown, &title);

    let ssd = drive.kind == Kind::Ssd;
    buttons(ui, r, st, ssd, &look);

    let body = r.min + vec2(SIDE, MAP_Y);
    let below = pos2(r.min.x + SIDE, r.max.y - 26.0);
    if ssd {
        lines(ui, body, words::ssd(&drive, st.seven));
        if !st.seven {
            line(ui, below, words::OPTIMIZE_OFF, t.text_dim);
        }
        return;
    }
    match look {
        Look::NotYet => lines(ui, body, words::NOT_YET.map(String::from)),
        Look::Stopped => line(ui, body, words::STOPPED, t.text),
        Look::Failed(why) => line(ui, body, &words::failed(why), t.text),
        Look::Reading(p) => {
            line(ui, body, &words::progress(&drive, p), t.text);
            let bar =
                Rect::from_min_size(body + vec2(0.0, 24.0), vec2(r.width() - 2.0 * SIDE, 8.0));
            w::fill_px(ui, bar, t.map.free);
            let part = if p.of == 0 {
                0.0
            } else {
                (p.clusters as f32 / p.of as f32).min(1.0)
            };
            let done = Rect::from_min_size(bar.min, vec2((bar.width() * part).round(), 8.0));
            w::fill_px(ui, done, t.progress);
        }
        Look::Done(done) => analysed(ui, r, st, &drive.name, &done),
    }
    line(ui, below, words::DEFRAG_OFF, t.text_dim);
}

/// The buttons beside the drive's name: Analyze or Cancel, and the act that is off.
fn buttons(ui: &mut Ui, r: Rect, st: &mut State, ssd: bool, look: &Look) {
    let place = |n: f32| {
        let right = r.max.x - SIDE - n * (BUTTON.x + 8.0);
        Rect::from_min_size(pos2(right - BUTTON.x, r.min.y + TITLE_Y - 7.0), BUTTON)
    };
    let (act, why) = if ssd {
        ("Optimize", words::OPTIMIZE_OFF)
    } else {
        ("Defrag", words::DEFRAG_OFF)
    };
    // Windows 7 has no retrim to offer.
    if !(ssd && st.seven) {
        let off = w::button(ui, place(0.0), act, false, false);
        ui.ctx()
            .accesskit_node_builder(off.id, |b| b.set_description(why));
    }
    if ssd {
        return;
    }
    if matches!(look, Look::Reading(_)) {
        if w::button(ui, place(1.0), "Cancel", false, true).clicked() {
            st.drives.cancel();
            st.news();
        }
    } else {
        // One drive at a time.
        let ready = st.drives.busy().is_none();
        if w::button(ui, place(1.0), "Analyze", true, ready).clicked() {
            st.drives.read(st.chosen, ui.ctx());
            st.news();
        }
    }
}

/// The map, its legend, the plan and the files of a drive that was read.
fn analysed(ui: &mut Ui, r: Rect, st: &mut State, name: &str, done: &Done) {
    let t = theme::get();
    let left = r.min.x + SIDE;
    // Taller in a taller window: a third of what it has more than the smallest one.
    let more = (r.height() - crate::metrics::REF_CONTENT_H).max(0.0) / 3.0;
    let room = Rect::from_min_size(
        r.min + vec2(SIDE, MAP_Y),
        vec2(r.width() - 2.0 * SIDE, (76.0 + more).min(230.0)),
    );
    let (across, down) = map::grid(room);
    let room = Rect::from_min_size(room.min, vec2(room.width(), down as f32 * 11.0 - 1.0));
    let cluster = done.analysis.cluster;
    let blocks = st.blocks(done, across * down).to_vec();
    st.block = st.block.filter(|b| *b < blocks.len());
    map::show(ui, room, name, &blocks, cluster, &mut st.block);

    let mut y = room.bottom() + 9.0;
    map::legend(ui, pos2(left, y), &blocks, cluster);
    y += 23.0;
    let [found, plan] = words::plan(done);
    line(ui, pos2(left, y), &found, t.text);
    line(ui, pos2(left, y + 17.0), &plan, t.text);
    y += 40.0;

    let ids: Vec<usize> = match st.block {
        Some(b) => fragmented_in(&done.analysis, &blocks[b].at),
        None => (0..done.analysis.fragmented.len()).collect(),
    };
    if done.analysis.fragmented.is_empty() {
        return;
    }
    let title = match st.block {
        Some(b) => format!(
            "In pieces, with a part in block {}: {}. Esc on the map shows all.",
            b + 1,
            ids.len()
        ),
        None => "Files in pieces. A click on the map shows only those in that block.".into(),
    };
    line(ui, pos2(left, y), &title, t.text_dim);
    y += 19.0;
    let frame = Rect::from_min_max(pos2(left, y), pos2(r.max.x - SIDE, r.max.y - 34.0));
    w::frame(ui, frame);
    let files = Table {
        id: Id::unique("defrag-files"),
        label: "Files in pieces",
        area: frame.shrink(1.0),
        head_h: 25.0,
        row_h: 20.0,
        cols: &FILE_COLS,
        ids: &ids,
        levels: &[],
        message: ids
            .is_empty()
            .then_some("No file in pieces lies in this block."),
        menu: &[Command::Copy],
        take_keys: false,
        dev: "defrag-files",
    };
    table::show(ui, &files, &Files(done), &mut st.files);
}

/// A line of text on the page, for screen readers too.
fn line(ui: &Ui, at: Pos2, words: &str, ink: egui::Color32) {
    let r = text::draw(ui, at, words, UI, ink, theme::get().content_bg);
    named(ui, r, words);
}

fn lines<const N: usize>(ui: &Ui, at: Pos2, all: [String; N]) {
    for (i, words) in all.iter().enumerate() {
        line(
            ui,
            at + vec2(0.0, 20.0 * i as f32),
            words,
            theme::get().text,
        );
    }
}

fn named(ui: &Ui, r: Rect, words: &str) {
    let id = Id::unique(("defrag-line", r.min.y as i32));
    ui.interact(r, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(accesskit::Role::Label, true, words));
}

#[cfg(test)]
mod tests;
