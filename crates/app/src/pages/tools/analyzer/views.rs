//! What the page's four tables say of their rows.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::LazyLock;

use egui::Color32;
use mcl_disk::{Kind, Kinds, Largest, Report, Tally, tree};

use super::chart::color;
use crate::appicons::{self, Known, Stock};
use crate::list::{ListState, Selection, SortKey};
use crate::pages::custom::{count_text, size_text};
use crate::pages::table::{Col, Rows};
use crate::theme;
use crate::tools::disk::{Drive, time_text, without_prefix};
use crate::tools::plain::plain;

/// A column of numbers.
const fn number(title: &'static str) -> Col {
    Col {
        right: true,
        ..Col::new(title, 90.0)
    }
}

/// A part of a whole: "45.2%".
pub fn share_text(part: &Tally, whole: &Tally) -> String {
    percent(part.share(whole))
}

fn percent(share: f32) -> String {
    match share * 100.0 {
        0.0 => "0%".into(),
        p if p < 0.1 => "<0.1%".into(),
        p => format!("{p:.1}%"),
    }
}

/// `n` with its word: "1 file", "1,200 files".
fn count(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", count_text(n), if n == 1 { one } else { many })
}

/// The rows as text: the titles, then a line for each row.
pub fn as_text(rows: &dyn Rows, cols: &[Col], ids: &[usize]) -> String {
    let titles: Vec<&str> = cols.iter().map(|c| c.title).collect();
    let mut out = format!("\r\n{}\r\n", titles.join("\t"));
    for id in ids {
        let cells: Vec<String> = (0..cols.len()).map(|n| rows.cell(*id, n)).collect();
        out += &cells.join("\t");
        out += "\r\n";
    }
    out
}

/// What wasn't counted, and why, in a line; none when everything was.
pub fn aside(r: &Report) -> Option<String> {
    let a = &r.aside;
    let mut said = Vec::new();
    if a.unread > 0 {
        let folders = count(a.unread, "folder", "folders");
        said.push(format!("{folders} that couldn't be read"));
    }
    if a.online.files > 0 {
        let files = count(a.online.files, "file", "files");
        let size = size_text(a.online.size);
        said.push(format!("{files} kept online only ({size})"));
    }
    if a.online_folders > 0 {
        let folders = count(a.online_folders, "folder", "folders");
        said.push(format!("{folders} kept online only"));
    }
    if a.links > 0 {
        let (one, many) = ("link to another place", "links to other places");
        said.push(count(a.links, one, many));
    }
    if a.more_names > 0 {
        let (one, many) = (
            "further name of a counted file",
            "further names of counted files",
        );
        said.push(count(a.more_names, one, many));
    }
    if a.left_out > 0 {
        said.push(format!("{} excluded", count_text(a.left_out)));
    }
    (!said.is_empty()).then(|| format!("Not counted: {}.", said.join(", ")))
}

/// Which files the list of the largest shows.
pub fn listed_text(r: &Report, kinds: Kinds, list: &Largest) -> String {
    let picked: Vec<Kind> = Kind::ALL.into_iter().filter(|k| kinds.has(*k)).collect();
    let all: u64 = picked.iter().map(|k| r.kinds[*k as usize].files).sum();
    let of = if picked.len() == Kind::COUNT {
        String::new()
    } else {
        let names: Vec<&str> = picked.iter().map(|k| k.label()).collect();
        format!(" of these kinds: {}", names.join(", "))
    };
    let files = count(all, "file", "files");
    let shown = list.ids.len() as u64;
    let said = match shown {
        _ if shown == all => format!("{files}{of}."),
        0 => format!("None listed of {files}{of}."),
        n => format!("The {} largest of {files}{of}.", count_text(n)),
    };
    if list.short {
        format!("{said} Search again to list those that come next.")
    } else {
        said
    }
}

// ---- Icons. ----

fn stock(s: Stock) -> Known {
    Known {
        stock: Some(s),
        ..Known::default()
    }
}

/// An icon for each kind of file (appicons.rs's GENERIC_USES says why not the file's own).
static KINDS: LazyLock<[Known; Kind::COUNT]> = LazyLock::new(|| {
    let drawn = |kind| Known {
        kind,
        ..Known::default()
    };
    Kind::ALL.map(|k| match k {
        Kind::Pictures => stock(Stock::ImageFiles),
        Kind::Music | Kind::Videos => drawn(appicons::Kind::MediaPlayer),
        Kind::Documents => drawn(appicons::Kind::Office),
        Kind::Archives => drawn(appicons::Kind::Archiver),
        Kind::Email => stock(Stock::World),
        Kind::Programs => stock(Stock::Application),
        Kind::Other => stock(Stock::Document),
    })
});

static FOLDER: LazyLock<Known> = LazyLock::new(|| stock(Stock::Folder));

/// The kinds of drive there are.
static DRIVES: LazyLock<[Known; 4]> = LazyLock::new(|| {
    [
        Stock::DriveFixed,
        Stock::DriveRemovable,
        Stock::DriveCd,
        Stock::DriveRam,
    ]
    .map(stock)
});

/// The icons of those of the files `ids` that hold one themselves: programs and icon files.
pub fn own_icons(r: &Report, ids: &[usize]) -> HashMap<usize, Known> {
    let holds = |name: &std::ffi::OsStr| {
        let end = std::path::Path::new(name).extension();
        end.is_some_and(|e| e.eq_ignore_ascii_case("exe") || e.eq_ignore_ascii_case("ico"))
    };
    ids.iter()
        .filter(|i| holds(&r.files[**i].name))
        .map(|i| {
            let f = &r.files[*i];
            let known = Known {
                files: vec![(without_prefix(&r.file_path(f)), 0)],
                ..KINDS[f.kind as usize].clone()
            };
            (*i, known)
        })
        .collect()
}

// ---- Drives and folders. ----

/// The added folders' ids start here; a drive's is its letter's place in the alphabet.
pub const FIRST_FOLDER: usize = 100;

pub fn drive_id(d: &Drive) -> usize {
    let letter = d.path.to_string_lossy().bytes().next().unwrap_or(b'A');
    usize::from(letter.to_ascii_uppercase().saturating_sub(b'A'))
}

pub const PLACE_COLS: [Col; 5] = [
    Col {
        icon: true,
        fill: true,
        ..Col::new("Drive or folder", 300.0)
    },
    number("Size"),
    number("Used"),
    number("Free"),
    number("Used part"),
];

pub struct Places<'a> {
    pub drives: &'a [Drive],
    pub added: &'a [PathBuf],
}

impl Places<'_> {
    pub fn ids(&self) -> Vec<usize> {
        let folders = FIRST_FOLDER..FIRST_FOLDER + self.added.len();
        self.drives.iter().map(drive_id).chain(folders).collect()
    }

    fn drive(&self, id: usize) -> Option<&Drive> {
        self.drives.iter().find(|d| drive_id(d) == id)
    }

    fn folder(&self, id: usize) -> Option<&PathBuf> {
        self.added.get(id.checked_sub(FIRST_FOLDER)?)
    }

    pub fn path(&self, id: usize) -> Option<PathBuf> {
        let drive = self.drive(id).map(|d| &d.path);
        drive.or_else(|| self.folder(id)).cloned()
    }

    /// Size, used and free.
    fn space(&self, id: usize) -> Option<(u64, u64, u64)> {
        let (size, free) = self.drive(id)?.space?;
        Some((size, size.saturating_sub(free), free))
    }

    fn used(&self, id: usize) -> Option<f32> {
        let (size, used, _) = self.space(id)?;
        (size > 0).then(|| (used as f64 / size as f64) as f32)
    }
}

impl Rows for Places<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        if col == 0 {
            return match (self.drive(id), self.folder(id)) {
                (Some(d), _) if d.label.is_empty() => d.path.to_string_lossy().into(),
                (Some(d), _) => format!("{} ({})", plain(&d.label), d.path.to_string_lossy()),
                (None, Some(f)) => plain(&f.to_string_lossy()),
                _ => String::new(),
            };
        }
        let Some((size, used, free)) = self.space(id) else {
            // A folder's is what the search finds; a drive without an answer says so.
            let unknown = col == 1 && self.drive(id).is_some();
            return if unknown { "Not known" } else { "" }.into();
        };
        match col {
            1 => size_text(size),
            2 => size_text(used),
            3 => size_text(free),
            _ => self.used(id).map(percent).unwrap_or_default(),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        if col == 0 {
            return SortKey::text(&self.cell(id, 0));
        }
        let Some((size, used, free)) = self.space(id) else {
            return SortKey::Missing;
        };
        SortKey::Num(match col {
            1 => size as f64,
            2 => used as f64,
            3 => free as f64,
            _ => self.used(id).unwrap_or(0.0).into(),
        })
    }

    fn name(&self, id: usize) -> String {
        let name = self.cell(id, 0);
        match self.space(id) {
            Some(_) => {
                let [size, used, free] = [1, 2, 3].map(|n| self.cell(id, n));
                format!("{name}, size {size}, {used} used, {free} free")
            }
            None => name,
        }
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        let Some(d) = self.drive(id) else {
            return Some(&FOLDER);
        };
        let of_kind = DRIVES.iter().find(|k| k.stock == Some(d.stock));
        of_kind.or(DRIVES.first())
    }

    fn bar(&self, id: usize, col: usize) -> Option<(f32, Color32)> {
        let used = if col == 4 { self.used(id) } else { None };
        used.map(|u| (u, theme::get().progress))
    }
}

// ---- The numbers of some files together. ----

fn number_cell(t: &Tally, whole: &Tally, col: usize) -> String {
    match col {
        1 => size_text(t.on_disk),
        2 => share_text(t, whole),
        3 => size_text(t.size),
        _ => count_text(t.files),
    }
}

fn number_key(t: &Tally, col: usize) -> SortKey {
    SortKey::Num(match col {
        // Parts of the same whole go as the numbers themselves.
        1 | 2 => t.on_disk,
        3 => t.size,
        _ => t.files,
    } as f64)
}

fn number_words(t: &Tally, whole: &Tally) -> String {
    let [on_disk, share, size] = [1, 2, 3].map(|n| number_cell(t, whole, n));
    let files = count(t.files, "file", "files");
    format!("{on_disk} on disk, {share}, {size} in size, {files}")
}

// ---- The kinds. ----

pub const KIND_COLS: [Col; 5] = [
    Col {
        icon: true,
        ..Col::new("Kind", 130.0)
    },
    number("On disk"),
    number("Share"),
    number("Size"),
    number("Files"),
];

/// A row's id is its kind's place in [`Kind::ALL`].
pub struct KindRows<'a>(pub &'a Report);

impl Rows for KindRows<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        match col {
            0 => Kind::ALL[id].label().into(),
            _ => number_cell(&self.0.kinds[id], &self.0.total, col),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        match col {
            0 => SortKey::text(Kind::ALL[id].label()),
            _ => number_key(&self.0.kinds[id], col),
        }
    }

    fn name(&self, id: usize) -> String {
        let words = number_words(&self.0.kinds[id], &self.0.total);
        format!("{}, {words}", Kind::ALL[id].label())
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        Some(&KINDS[id])
    }

    fn dim(&self, id: usize) -> bool {
        self.0.kinds[id].files == 0
    }

    fn bar(&self, id: usize, col: usize) -> Option<(f32, Color32)> {
        let share = self.0.kinds[id].share(&self.0.total);
        (col == 2).then(|| (share, color(Kind::ALL[id])))
    }
}

// ---- The files. ----

pub const FILE_COLS: [Col; 5] = [
    Col {
        icon: true,
        ..Col::new("Name", 220.0)
    },
    number("On disk"),
    number("Size"),
    Col::new("Changed", 120.0),
    Col::new("Folder", 900.0),
];

/// A row's id is its file's place in [`Report::files`]; with the icons of [`own_icons`].
pub struct Files<'a>(pub &'a Report, pub &'a HashMap<usize, Known>);

impl Rows for Files<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        let f = &self.0.files[id];
        match col {
            0 => plain(&f.name.to_string_lossy()),
            1 => size_text(f.on_disk),
            2 => size_text(f.size),
            3 => time_text(f.modified),
            _ => {
                let folder = without_prefix(&self.0.folder_path(f.folder));
                plain(&folder.to_string_lossy())
            }
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let f = &self.0.files[id];
        match col {
            1 => SortKey::Num(f.on_disk as f64),
            2 => SortKey::Num(f.size as f64),
            3 if f.modified == 0 => SortKey::Missing,
            3 => SortKey::Num(f.modified as f64),
            _ => SortKey::text(&self.cell(id, col)),
        }
    }

    fn name(&self, id: usize) -> String {
        let [name, on_disk, size, changed, folder] = std::array::from_fn(|n| self.cell(id, n));
        format!("{name}, {on_disk} on disk, {size} in size, changed {changed}, in {folder}")
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        let of_kind = &KINDS[self.0.files[id].kind as usize];
        Some(self.1.get(&id).unwrap_or(of_kind))
    }
}

// ---- The folders. ----

pub const FOLDER_COLS: [Col; 5] = [
    Col {
        icon: true,
        ..Col::new("Folder", 330.0)
    },
    number("On disk"),
    number("Share"),
    number("Size"),
    number("Files"),
];

/// The tree's rows, by [`tree::Row::id`].
pub struct Folders<'a> {
    report: &'a Report,
    depths: HashMap<usize, usize>,
    open: &'a HashSet<u32>,
}

impl<'a> Folders<'a> {
    pub fn new(
        report: &'a Report,
        rows: &[(tree::Row, usize)],
        open: &'a HashSet<u32>,
    ) -> Folders<'a> {
        let depths = rows.iter().map(|(row, depth)| (row.id(), *depth)).collect();
        Folders {
            report,
            depths,
            open,
        }
    }

    /// What it is a part of: the folder it is in.
    fn whole(&self, row: tree::Row) -> Tally {
        row.parent(self.report)
            .map_or(self.report.total, |p| self.report.folders[p as usize].total)
    }
}

/// What a row of the tree is called.
fn folder_name(r: &Report, row: tree::Row) -> String {
    match row {
        tree::Row::Folder(0) => plain(&without_prefix(&r.root).to_string_lossy()),
        tree::Row::Folder(i) => plain(&r.folders[i as usize].name.to_string_lossy()),
        tree::Row::Files(_) => "Files directly in it".into(),
        tree::Row::Rest(i) => {
            let all = r.folders[i as usize].children.len();
            let rest = all.saturating_sub(tree::MOST_IN_ONE);
            count(rest as u64, "smaller folder", "smaller folders")
        }
    }
}

fn folder_key(r: &Report, row: tree::Row, col: usize) -> SortKey {
    match col {
        0 => SortKey::text(&folder_name(r, row)),
        _ => number_key(&row.tally(r), col),
    }
}

/// The rows with the folders in `open` open, those in one folder in the order of `sort`.
pub fn tree_rows(
    r: &Report,
    open: &HashSet<u32>,
    sort: Option<(usize, bool)>,
) -> Vec<(tree::Row, usize)> {
    let by = |inside: &mut Vec<tree::Row>| {
        let mut list = ListState::with(Selection::default());
        list.sort = sort;
        let ids: Vec<usize> = inside.iter().map(|row| row.id()).collect();
        let key = |id, col| folder_key(r, tree::Row::from_id(id), col);
        let sorted = list.sorted(&ids, key);
        *inside = sorted.into_iter().map(tree::Row::from_id).collect();
    };
    tree::rows(r, open, sort.is_some().then_some(&by as tree::Sort))
}

impl Rows for Folders<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        let row = tree::Row::from_id(id);
        match col {
            0 => folder_name(self.report, row),
            _ => number_cell(&row.tally(self.report), &self.whole(row), col),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        folder_key(self.report, tree::Row::from_id(id), col)
    }

    fn name(&self, id: usize) -> String {
        let row = tree::Row::from_id(id);
        let state = match self.fold(id).1 {
            Some(true) => ", open",
            Some(false) => ", closed",
            None => "",
        };
        let words = number_words(&row.tally(self.report), &self.whole(row));
        format!("{}{state}, {words}", folder_name(self.report, row))
    }

    fn icon(&self, id: usize) -> Option<&Known> {
        Some(match tree::Row::from_id(id) {
            tree::Row::Files(_) => &KINDS[Kind::Other as usize],
            _ => &FOLDER,
        })
    }

    fn bar(&self, id: usize, col: usize) -> Option<(f32, Color32)> {
        let row = tree::Row::from_id(id);
        let share = || row.tally(self.report).share(&self.whole(row));
        (col == 2).then(|| (share(), theme::get().progress))
    }

    fn tree(&self) -> bool {
        true
    }

    fn fold(&self, id: usize) -> (usize, Option<bool>) {
        let row = tree::Row::from_id(id);
        let depth = self.depths.get(&id).copied().unwrap_or(0);
        let open = matches!(row, tree::Row::Folder(i) if self.open.contains(&i));
        (depth, row.opens(self.report).then_some(open))
    }

    /// A folder that couldn't be read says so: its number is too small.
    fn note(&self, id: usize) -> Option<String> {
        let tree::Row::Folder(i) = tree::Row::from_id(id) else {
            return None;
        };
        let unread = self.report.folders[i as usize].unread;
        unread.then(|| "This folder couldn't be read, or not whole.".into())
    }
}
