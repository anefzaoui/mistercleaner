//! Mister Cleaner's own folders, which no item may ever match (#48): its data folder (settings
//! and their copies, logs, crash reports, updates), the change engine's journal and holding area,
//! and its program's folder. The exclusion is the engine's, not each definition's: without an
//! [`OwnFolders`] there is no Analyze, and without Analyze no list of [`crate::Target`]s.
//!
//! How a place is known to be Mister Cleaner's:
//! - every path the walk builds is a real one (long names, no link, no other drive letter), and
//!   each own folder is made real before it is compared; as it was given, it counts too;
//! - a name Windows opens as another (`MisterCleaner.` made through `\\?\`) is left out by the walk;
//! - a file elsewhere can be a hard link to an own file, with nothing in its path to show it: then
//!   the file's identity is compared ([`HardLinks`]).
//!
//! A registry text is only read for the usual ways to write a path ([`Settled::is_named_in`]): one
//! written otherwise is not seen to name an own folder.
//!
//! A file that can't be told from an own one is left out; an own folder whose path can't be, as it
//! goes through a link leading nowhere, refuses the whole analysis ([`NotProtected`]).

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::analyze::{Disk, Kind, fold_path, kind_of, under};
use crate::env::Env;

/// How many names a file has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Links {
    /// The one it was found by.
    One,
    /// Several (hard links): the file's identity, the same for each of its names.
    Several { volume: u64, id: u128 },
    /// It couldn't be read, or the file has several names and no identity to compare.
    Unknown,
}

/// Reads a file's [`Links`]. This crate can't (stable Rust has no safe way): the app gives it.
pub trait HardLinks: Send + Sync {
    /// Of the file at `path` itself, a link not followed.
    fn of(&self, path: &Path) -> Links;
}

/// Why nothing may be analyzed or cleaned: Mister Cleaner's own folders can't be made sure of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotProtected(pub String);

impl fmt::Display for NotProtected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Mister Cleaner's own folders aren't protected: {}",
            self.0
        )
    }
}

impl std::error::Error for NotProtected {}

/// Mister Cleaner's own folders, as the app hands them over.
#[derive(Clone)]
pub struct OwnFolders {
    folders: Vec<PathBuf>,
    /// The change engine's holding area ([`OwnFolders::with_holding`]).
    holding: Option<PathBuf>,
    links: Arc<dyn HardLinks>,
}

impl fmt::Debug for OwnFolders {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("OwnFolders").field(&self.folders).finish()
    }
}

impl OwnFolders {
    /// `program`: the folder the program runs from. `data`: the data folder; `None` only for a run
    /// that has none. `others`: every other folder Mister Cleaner keeps something in (the change
    /// engine's, the places used when the data folder can't be written). One that isn't there
    /// counts all the same. Refused when one isn't a full path.
    pub fn new(
        program: &Path,
        data: Option<&Path>,
        others: impl IntoIterator<Item = PathBuf>,
        links: Arc<dyn HardLinks>,
    ) -> Result<OwnFolders, NotProtected> {
        let folders: Vec<PathBuf> = [program]
            .into_iter()
            .chain(data)
            .map(Path::to_path_buf)
            .chain(others)
            .collect();
        match folders.iter().find(|f| !f.is_absolute()) {
            Some(f) => Err(NotProtected(format!("{} is not a full path", f.display()))),
            None => Ok(OwnFolders {
                folders,
                holding: None,
                links,
            }),
        }
    }

    /// With `dir`, inside one of the folders, as the change engine's holding area. Nothing in it is
    /// ever matched, as in the rest; but the files there are the person's, moved, not Mister
    /// Cleaner's: they aren't searched for other names, and however many they are, they don't
    /// count towards [`MOST_OWN_ENTRIES`].
    pub fn with_holding(mut self, dir: PathBuf) -> OwnFolders {
        self.holding = Some(dir);
        self
    }

    /// The change engine's holding area ([`OwnFolders::with_holding`]).
    pub fn holding(&self) -> Option<&Path> {
        self.holding.as_deref()
    }

    /// The folders as they were given: the change engine protects the same ones.
    pub fn paths(&self) -> &[PathBuf] {
        &self.folders
    }

    /// The folders as they are on the disk now, ready to compare with.
    pub(crate) fn settle(&self, disk: &mut Disk) -> Result<Settled, NotProtected> {
        let mut real = Vec::new();
        let mut folded: Vec<String> = Vec::new();
        for folder in &self.folders {
            let given = full(folder);
            let at = real_of(&given, disk)?;
            for form in [&plain(&given), &at] {
                let form = fold_path(form).trim_end_matches('\\').to_string();
                if !folded.contains(&form) {
                    folded.push(form);
                }
            }
            real.push(at);
        }
        let holding = match &self.holding {
            Some(dir) => Some(fold_path(&real_of(&full(dir), disk)?)),
            None => None,
        };
        Ok(Settled {
            folded,
            real,
            holding,
            links: self.links.clone(),
            linked: None,
        })
    }
}

fn full(folder: &Path) -> PathBuf {
    std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf())
}

/// An own folder's [`nearest_real`]; without one, nothing may be analyzed.
fn real_of(folder: &Path, disk: &mut Disk) -> Result<PathBuf, NotProtected> {
    nearest_real(folder, disk).map_err(|e| {
        // Rebuilt from its parts: no `\` at its end when it is shown.
        let folder: PathBuf = folder.components().collect();
        NotProtected(format!("{} {e}", folder.display()))
    })
}

/// `path` without a `\\?\` prefix.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(share) = text.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{share}"))
    } else {
        PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
    }
}

/// The real path of `path`, or where it would be: the real path of the nearest folder above it
/// that can say its own, and the names after it. `Err` when a link on the way can't be followed:
/// it may lead anywhere later.
fn nearest_real(path: &Path, disk: &mut Disk) -> Result<PathBuf, String> {
    nearest_real_by(path, &mut |at| match disk.canonical(at) {
        Ok(real) => Asked::Real(real),
        Err(e) => match disk.kind_at(at) {
            Some(Kind::Reparse) => Asked::LostLink(e),
            _ => Asked::Name,
        },
    })
}

/// What a place answers when it is asked for its real path.
enum Asked {
    Real(PathBuf),
    /// It can't say: it isn't there, this account may not open it (the change engine's folder is
    /// the administrators' only), or its drive can't tell (some RAM disks). It isn't a link as far
    /// as can be seen, so its name is its own, and only the folder above it is asked.
    Name,
    /// A link that can't be followed.
    LostLink(io::Error),
}

/// [`nearest_real`], each place asked with `ask`.
fn nearest_real_by(path: &Path, ask: &mut dyn FnMut(&Path) -> Asked) -> Result<PathBuf, String> {
    let mut names = Vec::new();
    let mut at = path;
    loop {
        match ask(at) {
            Asked::Real(real) => {
                let mut real = plain(&real);
                real.extend(names.iter().rev());
                return Ok(real);
            }
            Asked::LostLink(e) if e.kind() == ErrorKind::NotFound => {
                return Err("passes through a link that leads nowhere".into());
            }
            Asked::LostLink(e) => {
                return Err(format!(
                    "passes through a link that can't be followed ({e})"
                ));
            }
            Asked::Name => {}
        }
        match (at.parent(), at.file_name()) {
            (Some(parent), Some(name)) => {
                names.push(name);
                at = parent;
            }
            // Its drive isn't there or can't tell: known by the path it was given.
            _ => return Ok(plain(path)),
        }
    }
}

/// How many entries of the own folders are looked at for hard links. A program that sits in a
/// full folder (Downloads) stops there; then every file with several names is left out.
const MOST_OWN_ENTRIES: u64 = 5_000;

/// Which own files have names elsewhere.
struct Linked {
    files: HashSet<(u64, u128)>,
    /// Every own file was seen.
    complete: bool,
}

/// The own folders made real, for one analysis.
pub(crate) struct Settled {
    folded: Vec<String>,
    real: Vec<PathBuf>,
    /// The holding area, real and folded.
    holding: Option<String>,
    links: Arc<dyn HardLinks>,
    /// Looked for once the first file is about to be listed.
    linked: Option<Linked>,
}

impl Settled {
    /// Whether `path` (a real one) is an own folder or in one; with `or_above`, also whether one
    /// is in it.
    pub(crate) fn holds(&self, path: &Path, or_above: bool) -> bool {
        let p = fold_path(path);
        self.folded
            .iter()
            .any(|q| under(&p, q) || (or_above && under(q, &p)))
    }

    /// Whether the file at `path` is another name of an own file, or may be one. Costs a look at
    /// the own folders once, and at the file itself only when an own file has other names.
    pub(crate) fn is_other_name(&mut self, path: &Path, disk: &mut Disk) -> bool {
        let linked = self.linked.get_or_insert_with(|| {
            let holding = self.holding.as_deref();
            look_for_links(&self.real, holding, &*self.links, disk)
        });
        if linked.complete && linked.files.is_empty() {
            return false;
        }
        match disk.links(&*self.links, path) {
            Links::One => false,
            Links::Several { volume, id } => {
                !linked.complete || linked.files.contains(&(volume, id))
            }
            Links::Unknown => true,
        }
    }

    /// Whether a registry text (a value's name or what it holds) names a place in an own folder,
    /// as far as the usual ways to write one go: any case, `/` for `\`, a variable with its first
    /// value, a short name or a link on an own folder's drive. Not seen: characters written as
    /// codes (`%20`), a variable's second value (`%ProgramFiles%` as the 32-bit folder), and a
    /// closing bracket or other mark after the name that a file's name could have too.
    pub(crate) fn is_named_in(&self, text: &str, env: &Env, disk: &mut Disk) -> bool {
        let text = squeeze(&with_values(text, env).to_lowercase());
        if self.folded.iter().any(|own| names(&text, &squeeze(own))) {
            return true;
        }
        // A short (8.3) name or a link says nothing by itself: its real path does. Only on a
        // drive an own folder is on, so no text makes Analyze reach for another drive or a share.
        let drives = text.match_indices(":\\").filter_map(|(n, _)| {
            let at = n.checked_sub(1)?;
            let drive = text.get(at..=n)?;
            let own = self.folded.iter().any(|own| own.starts_with(drive));
            (own && drive.as_bytes()[0].is_ascii_alphabetic()).then_some(at)
        });
        drives.take(MOST_PATHS_IN_A_TEXT).any(|at| {
            let path = text[at..]
                .split(['"', '\n', '\0'])
                .next()
                .unwrap_or_default();
            nearest_real(Path::new(path), disk).map_or(true, |real| self.holds(&real, false))
        })
    }
}

/// How many paths of one registry text are asked about: a command line has two or three.
const MOST_PATHS_IN_A_TEXT: usize = 8;

/// `text` with one `\` for each run of `\` and `/`.
fn squeeze(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let c = if c == '/' { '\\' } else { c };
        if c != '\\' || !out.ends_with('\\') {
            out.push(c);
        }
    }
    out
}

/// `text` with each `%Name%` the map has replaced by its first value.
fn with_values(text: &str, env: &Env) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find('%') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let value = after
            .find('%')
            .and_then(|end| Some((end, env.get(&after[..end])?.first()?)));
        match value {
            Some((end, value)) => {
                out.push_str(value);
                rest = &after[end + 1..];
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out + rest
}

/// Whether `text` names the folder `own` or something in it, not a neighbour whose name only
/// starts the same (both folded and squeezed).
fn names(text: &str, own: &str) -> bool {
    text.match_indices(own).any(|(at, _)| {
        let after = &text[at + own.len()..];
        let bare = after.trim_start_matches(['.', ' ']);
        after.starts_with(' ')
            || bare.is_empty()
            || bare.starts_with(['\\', '"', '\'', ',', ';', '|', '<', '>', '\n', '\0'])
    })
}

fn look_for_links(
    folders: &[PathBuf],
    holding: Option<&str>,
    links: &dyn HardLinks,
    disk: &mut Disk,
) -> Linked {
    let mut found = Linked {
        files: HashSet::new(),
        complete: true,
    };
    let mut seen = 0;
    let mut done: HashSet<String> = HashSet::new();
    let mut waiting: Vec<PathBuf> = folders.to_vec();
    while let Some(dir) = waiting.pop() {
        // An own folder can be inside another.
        let folded = fold_path(&dir);
        if Some(folded.as_str()) == holding || !done.insert(folded) {
            continue;
        }
        let read = match disk.read_dir(&dir) {
            Ok(read) => read,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(_) => {
                found.complete = false;
                continue;
            }
        };
        for entry in read {
            seen += 1;
            if seen > MOST_OWN_ENTRIES {
                found.complete = false;
                return found;
            }
            let entry = entry.and_then(|e| Ok((e.path(), kind_of(&e.metadata()?))));
            match entry {
                Ok((path, Kind::File(_))) => match disk.links(links, &path) {
                    Links::One => {}
                    Links::Several { volume, id } => {
                        found.files.insert((volume, id));
                    }
                    Links::Unknown => found.complete = false,
                },
                Ok((path, Kind::Folder)) => waiting.push(path),
                // What is behind a link isn't in the folder.
                Ok((_, Kind::Reparse)) => {}
                Err(_) => found.complete = false,
            }
        }
    }
    found
}

/// Whether Windows opens this name as another one: it drops dots and spaces at the end. Such a
/// name exists only when it was made through `\\?\`.
pub(crate) fn opens_as_another(name: &str) -> bool {
    name.ends_with(['.', ' '])
}

/// A file's or folder's path when it is still the same place: its real path is its own, so no
/// link came on the way.
pub(crate) fn is_still_real(path: &Path, disk: &mut Disk) -> bool {
    disk.real_path(path)
        .is_some_and(|real| fold_path(&real) == fold_path(path))
}

impl Disk {
    fn canonical(&mut self, path: &Path) -> std::io::Result<PathBuf> {
        self.questions += 1;
        #[cfg(test)]
        self.refused(path)?;
        fs::canonicalize(path)
    }

    fn links(&mut self, links: &dyn HardLinks, path: &Path) -> Links {
        self.questions += 1;
        links.of(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_names_a_folder_and_not_its_neighbour() {
        let own = r"c:\apps\mister cleaner";
        for yes in [
            r"c:\apps\mister cleaner",
            r"c:\apps\mister cleaner\",
            r#""c:\apps\mister cleaner\mistercleaner.exe" --x"#,
            r"c:\apps\mister cleaner. ",
            r"file:\c:\apps\mister cleaner\a",
        ] {
            assert!(names(yes, own), "{yes}");
        }
        for no in [
            r"c:\apps\mister cleaner2",
            r"c:\apps\mister cleaner.old\a",
            r"c:\apps\mister",
            "",
        ] {
            assert!(!names(no, own), "{no}");
        }
        assert_eq!(squeeze(r"C:\\a//b\/c"), r"C:\a\b\c");
    }

    /// A place that can't say its real path keeps its name, whatever the reason; only a link that
    /// can't be followed refuses.
    #[test]
    fn a_folder_that_cannot_say_its_real_path_keeps_its_name() {
        let at = Path::new(r"R:\Link\Temp\MisterCleaner");
        // A RAM disk whose driver has no real paths to give: not one place on it answers.
        let ask = &mut |_: &Path| Asked::Name;
        assert_eq!(nearest_real_by(at, ask), Ok(at.to_path_buf()));
        // The folder above answers.
        let ask = &mut |p: &Path| match p.ends_with("Link") {
            true => Asked::Real(PathBuf::from(r"\\?\C:\Real")),
            false => Asked::Name,
        };
        let real = PathBuf::from(r"C:\Real\Temp\MisterCleaner");
        assert_eq!(nearest_real_by(at, ask), Ok(real));
        for (kind, why) in [
            (ErrorKind::NotFound, "leads nowhere"),
            (ErrorKind::PermissionDenied, "can't be followed"),
        ] {
            let ask = &mut |p: &Path| match p.ends_with("Link") {
                true => Asked::LostLink(kind.into()),
                false => Asked::Name,
            };
            let refused = nearest_real_by(at, ask).unwrap_err();
            assert!(refused.contains(why), "{refused}");
        }
    }

    /// A folder that can't be opened is known by its name, and as its files can't be looked at, a
    /// file with several names may be one of them. Whatever rights the tests run with; with a real
    /// access rule: `tests/own.rs`.
    #[test]
    fn a_folder_that_refuses_to_be_opened_is_still_ours() {
        struct Two;
        impl HardLinks for Two {
            fn of(&self, path: &Path) -> Links {
                match path.ends_with("two") {
                    true => Links::Several { volume: 1, id: 2 },
                    false => Links::One,
                }
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let root = plain(&fs::canonicalize(tmp.path()).unwrap());
        let (program, data) = (root.join("Program"), root.join("Data"));
        for dir in [&program, &data] {
            fs::create_dir(dir).unwrap();
        }
        for refuses in [false, true] {
            let mut disk = Disk {
                refuses: refuses.then(|| data.clone()),
                ..Disk::default()
            };
            let own = OwnFolders::new(&program, Some(&data), [], Arc::new(Two)).unwrap();
            let mut own = own.settle(&mut disk).unwrap();
            assert_eq!(own.real, [program.clone(), data.clone()]);
            assert!(own.holds(&data.join("settings.json"), false));
            assert!(own.holds(&root, true));
            assert!(!own.holds(&root.join("Data2"), false));
            assert!(!own.is_other_name(&root.join("one"), &mut disk));
            assert_eq!(own.is_other_name(&root.join("two"), &mut disk), refuses);
        }
    }

    #[test]
    fn a_text_s_variables_are_read_from_the_map() {
        let env = Env::new().with("AppData", r"C:\R");
        assert_eq!(with_values(r"%appdata%\M", &env), r"C:\R\M");
        assert_eq!(with_values(r"50% of %Nope%\M%", &env), r"50% of %Nope%\M%");
    }
}
