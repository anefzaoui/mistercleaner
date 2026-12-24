//! What counts as the same, what is left out, and the folders that are never searched.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use crate::disk::{Disk, Entry, Fail, Identity, Place};

/// What files have to share to be in one group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    /// The name, whatever its letter case.
    pub name: bool,
    pub size: bool,
    /// When it was last changed, to the second.
    pub date: bool,
    /// Every byte.
    pub content: bool,
}

impl Default for Match {
    fn default() -> Self {
        Match {
            name: true,
            size: true,
            date: false,
            content: true,
        }
    }
}

impl Match {
    pub fn nothing(self) -> bool {
        !(self.name || self.size || self.date || self.content)
    }
}

/// The files that are left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ignore {
    pub empty: bool,
    pub read_only: bool,
    pub hidden: bool,
    pub system: bool,
    /// Files of fewer bytes than this.
    pub under: Option<u64>,
    /// Files of more bytes than this.
    pub over: Option<u64>,
}

impl Default for Ignore {
    fn default() -> Self {
        Ignore {
            empty: true,
            read_only: false,
            hidden: true,
            system: true,
            under: None,
            over: None,
        }
    }
}

impl Ignore {
    /// Whether the file is left out.
    pub fn leaves_out(&self, e: &Entry) -> bool {
        (self.empty && e.size == 0)
            || (self.read_only && e.read_only)
            || (self.hidden && e.hidden)
            || (self.system && e.system)
            || self.under.is_some_and(|n| e.size < n)
            || self.over.is_some_and(|n| e.size > n)
    }
}

/// What the person asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub by: Match,
    pub ignore: Ignore,
    /// The folders to search, with what is in them.
    pub include: Vec<PathBuf>,
    /// The folders to leave out, with what is in them.
    pub exclude: Vec<PathBuf>,
}

/// Why a search can't start with these settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    NothingToMatch,
    NoFolder,
    /// Files both under and over the sizes are left out: none is left.
    NoSizeLeft,
}

impl Settings {
    pub fn problem(&self) -> Option<Problem> {
        if self.by.nothing() {
            return Some(Problem::NothingToMatch);
        }
        if self.include.is_empty() {
            return Some(Problem::NoFolder);
        }
        match (self.ignore.under, self.ignore.over) {
            (Some(under), Some(over)) if under > over => Some(Problem::NoSizeLeft),
            _ => None,
        }
    }
}

/// Folders of a drive's own, Windows' or programs', by their name in a drive's first folder.
const AT_ROOT: &[&str] = &[
    "$recycle.bin",
    "$sysreset",
    "$winreagent",
    "$windows.~bt",
    "$windows.~ws",
    "boot",
    "config.msi",
    "efi",
    "msocache",
    "perflogs",
    "program files",
    "program files (arm)",
    "program files (x86)",
    "programdata",
    "recovery",
    "system volume information",
    "windows",
    "windows.old",
    "windowsapps",
    "wpsystem",
    "xboxgames",
];

/// Folders a program keeps for itself, by their name wherever they are: a game library's, and
/// version control's, whose files belong together.
const ANYWHERE: &[&str] = &["steamapps", ".git", ".hg", ".svn"];

/// A path in one form, to compare it by its text: letter case, `/`, `\\?\`, and dots and spaces at
/// the end of a part, which Windows drops. Links and short names can't be seen in the text: those
/// are told by the folder's identity and by the path Windows gives for the open folder.
pub fn normal(path: &Path) -> String {
    let s = path.to_string_lossy().replace('/', "\\");
    let s = match s.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => s.strip_prefix(r"\\?\").unwrap_or(&s).to_string(),
    };
    let share = s.starts_with(r"\\");
    let parts: Vec<&str> = s
        .split('\\')
        .map(|p| p.trim_end_matches(['.', ' ']))
        .filter(|p| !p.is_empty())
        .collect();
    let joined = parts.join("\\").to_lowercase();
    if share {
        format!(r"\\{joined}")
    } else {
        joined
    }
}

/// Whether the normal path `a` is `b` or in it.
fn within(a: &str, b: &str) -> bool {
    !b.is_empty()
        && a.strip_prefix(b)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// Whether `path` can be searched as it is written: a full path on a drive, with no `.` or `..` in
/// it and no stream named.
pub fn is_plain(path: &Path) -> bool {
    let s = path.to_string_lossy().replace('/', "\\");
    let mut c = s.chars();
    let full = c.next().is_some_and(|l| l.is_ascii_alphabetic())
        && c.next() == Some(':')
        && c.next() == Some('\\');
    full && !s[2..].contains(':')
        && !s[3..]
            .split('\\')
            .any(|p| !p.is_empty() && p.trim_end_matches(['.', ' ']).is_empty())
}

/// Whether the folder at `path`, by its name and place alone, is one of Windows' or a program's
/// own, or in one.
pub fn is_programs(path: &Path) -> bool {
    let parts: Vec<String> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(n) => Some(normal(Path::new(n))),
            _ => None,
        })
        .collect();
    let first = parts.first().map(String::as_str).unwrap_or_default();
    AT_ROOT.contains(&first)
        || parts.iter().any(|p| ANYWHERE.contains(&p.as_str()))
        // Every account's, on whatever drive the accounts are.
        || (first == "users" && parts.get(2).is_some_and(|p| p == "appdata"))
}

/// The install folders programs registered, as far as they can be a program's own. An entry may name
/// anything: one that is a drive's first folder, or that is or holds one of `personal` (the account's
/// profile, Documents, ...), would leave out the person's own files and isn't taken.
pub fn install_folders(registered: &[String], personal: &[PathBuf]) -> Vec<PathBuf> {
    let personal: Vec<String> = personal.iter().map(|p| normal(p)).collect();
    let mut out: Vec<PathBuf> = Vec::new();
    for text in registered {
        let path = PathBuf::from(text.trim().trim_matches('"'));
        let is = normal(&path);
        let whole_drive = !is.contains('\\');
        let holds_personal = personal.iter().any(|p| within(p, &is));
        if is_plain(&path) && !whole_drive && !holds_personal && !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

/// Folders told by their text and by their identity.
#[derive(Clone, Debug, Default)]
struct Known {
    paths: HashSet<String>,
    ids: HashSet<Identity>,
}

impl Known {
    fn add(&mut self, path: &Path, place: Option<&Place>) {
        self.paths.insert(normal(path));
        if let Some(p) = place {
            self.paths.insert(normal(&p.real));
            self.ids.extend(p.identity);
        }
    }

    fn has(&self, place: &Place) -> bool {
        let is = normal(&place.real);
        place.identity.is_some_and(|i| self.ids.contains(&i))
            || self.paths.iter().any(|p| within(&is, p))
    }
}

/// The folders a search stays out of.
#[derive(Clone, Debug, Default)]
pub struct Fences {
    own: Known,
    excluded: Known,
    /// The person's folders to leave out that aren't there.
    pub(crate) not_there: u64,
}

/// What a folder is to a search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fence {
    Open,
    /// One of Windows', a program's or a browser's own.
    Own,
    Excluded,
}

impl Fences {
    /// The fences of a search: `own`, the folders of Windows and programs the app knows of, and
    /// `excluded`, the person's. One of the person's that is there but can't be opened stops the
    /// search before it starts: it couldn't be told from the others.
    pub fn new(disk: &dyn Disk, own: &[PathBuf], excluded: &[PathBuf]) -> Result<Fences, PathBuf> {
        let mut fences = Fences::default();
        for path in own {
            // One that can't be opened can't be listed either; its text stands.
            fences.own.add(path, disk.resolve(path).ok().as_ref());
        }
        for path in excluded {
            match disk.resolve(path) {
                Ok(place) => fences.excluded.add(path, Some(&place)),
                // Perhaps mistyped: the result says so.
                Err(Fail::Gone) => {
                    fences.excluded.add(path, None);
                    fences.not_there += 1;
                }
                // Left out by itself.
                Err(Fail::Cloud) => fences.excluded.add(path, None),
                Err(_) => return Err(path.clone()),
            }
        }
        Ok(fences)
    }

    /// What the open folder `place` is. The search asks this of every folder on its way down, and
    /// of the ones above the folder it starts in ([`Fences::above`]).
    pub fn judge(&self, place: &Place) -> Fence {
        if is_programs(&place.real) || self.own.has(place) {
            Fence::Own
        } else if self.excluded.has(place) {
            Fence::Excluded
        } else {
            Fence::Open
        }
    }

    /// What the folders above `real`, and itself, make of it: a search may start inside a folder
    /// that is left out.
    pub fn above(&self, disk: &dyn Disk, real: &Path) -> Fence {
        for path in real.ancestors() {
            let place = disk.folder(path).unwrap_or(Place {
                real: path.to_path_buf(),
                identity: None,
            });
            match self.judge(&place) {
                Fence::Open => {}
                closed => return closed,
            }
        }
        Fence::Open
    }
}
