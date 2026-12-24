//! Which of the listed files are one database, and so go together or stay together.
//!
//! A database is often more than one file: the newest changes of an SQLite database are in a
//! `-wal` beside it, those of a LevelDB folder in a numbered log. Taking a part breaks the rest.
//! [`group`] sorts the files that all ticked items list into sets, single files, and files that
//! stay, with why. It only reads. docs/ARCHITECTURE.md has the rules ("A database goes through the
//! change engine like everything else, as one set").
//!
//! What makes a set, and where that is written:
//! - **SQLite**: the file starts with `SQLite format 3` and a zero byte; `-journal`, `-wal`, `-shm`
//!   and `-mj*` beside it are its own (sqlite.org: fileformat2, tempfiles, howtocorrupt).
//! - **LevelDB**: a folder with `CURRENT` or a `MANIFEST-*` (LevelDB's doc/impl.md).
//! - **IndexedDB of Chromium**: `<site>.indexeddb.leveldb` and `<site>.indexeddb.blob`
//!   (content/browser/indexed_db/file_path_util.cc).
//! - **A website's folder in Firefox**: the folder with a `.metadata-v2`, or one in the profile's
//!   `storage\default` and its like, everything in it (dom/quota/ActorsParent.cpp, Constants.h).
//! - **A registry hive**: the file starts with `regf`, its logs have its name and more after it.
//! - **ESE, Windows' own database**: `0x89abcdef` at byte 4 (daedef.hxx in Microsoft's published
//!   source), its logs named as in "Extensible Storage Engine Files". It always stays for now.
//!
//! `Service Worker` anywhere, and `File System` of a Chromium browser, count as one set each out of caution:
//! how their parts depend on each other isn't documented.
//!
//! A browser opens some databases only when a website needs them, so a file nobody has open proves
//! nothing: a set in a browser's profile names the profile's lock file and stays while it is held
//! (Firefox: `parent.lock`, nsProfileLock.cpp; Chromium: `lockfile`, process_singleton_win.cc).
//! So does every other file there: in a cache one file tells where the others are (Chromium's
//! `index` and `data_*`, net/disk_cache/blockfile/disk_format.h), and a cache nobody has open now
//! may be opened next. A `lockfile` counts only where a Chromium browser keeps its profiles.
//! Where that can't tell, the set stays: a program built on Chromium may never make a `lockfile`,
//! so that none is there counts as closed only in a `User Data` folder, where Chrome's code does.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf, Prefix};
use std::rc::Rc;

use crate::analyze::{self, fold_path, kind_of, under};

/// Reads what this crate can't: the app gives it. A link is never followed.
pub trait Contents: Send + Sync {
    /// The first bytes of a file, at most `len`. A file that is only in the cloud isn't opened.
    fn head(&self, path: &Path, len: usize) -> Head;
    /// Whether a program holds this lock file. It has to be opened **without sharing**: Chromium
    /// lets others read its own while it runs. Only "not found" is [`Lock::NotThere`], a sharing
    /// violation is [`Lock::Held`], and any other answer, "access denied" too, [`Lock::Unknown`].
    fn lock(&self, path: &Path) -> Lock;
}

/// The first bytes of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Head {
    Bytes(Vec<u8>),
    NotThere,
    CloudOnly,
    Unreadable,
}

/// A browser's lock file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    Free,
    /// As good as free in the folders whose `locks` a [`Set`] names: Chrome deletes its own when
    /// it closes.
    NotThere,
    Held,
    /// It can't be told: the set stays, as with [`Lock::Held`].
    Unknown,
}

/// What becomes of some of the listed files. Each listed file is in exactly one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Group {
    /// These go together or not at all.
    Set(Set),
    /// Goes by itself, like any file.
    Single(PathBuf),
    /// These stay. `database`: they are a database, a part of one, or named like one with its journal;
    /// `false` also where that can't be told.
    Stays {
        files: Vec<PathBuf>,
        why: Why,
        database: bool,
    },
}

/// Files that go together or not at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Set {
    pub kind: Kind,
    /// In the order they go. Going back is the reverse.
    pub files: Vec<PathBuf>,
    /// Those of `files` that no rule listed.
    pub added: Vec<PathBuf>,
    /// The lock files of the browser it belongs to, to be looked at again right before the move.
    /// For a cache of a program that has none, the cache's own `index`.
    pub locks: Vec<PathBuf>,
    area: Area,
}

impl Set {
    /// Whether what is found in [`folders`](Self::folders) right before the move belongs to this
    /// set. One that isn't in `files` means that the database changed: it came later. Ask about
    /// every file, and about a folder where the set's folder isn't searched below.
    pub fn claims(&self, path: &Path) -> bool {
        let name = folded_name(path);
        let dir = path.parent().map(fold_path).unwrap_or_default();
        match &self.area {
            Area::Under(roots) => {
                let path = fold_path(path);
                roots.iter().any(|r| under(&path, &fold_path(r)))
            }
            Area::Level(level) => dir == *level && is_leveldb(&name),
            Area::Beside { dir: own, main } => {
                // A log beside a file that is no hive is another program's, and was no part of it.
                let side =
                    |(m, side)| m == main && (side == Side::Sqlite || self.kind == Kind::Hive);
                let values = self.kind != Kind::Hive && is_values_of(&name, main);
                dir == *own && (name == *main || values || side_of(&name).is_some_and(side))
            }
        }
    }

    /// The folders where a file that [`claims`](Self::claims) knows can be, and whether it can be
    /// anywhere below too. One of them may not be there (yet).
    pub fn folders(&self) -> Vec<(PathBuf, bool)> {
        match &self.area {
            Area::Under(roots) => roots.iter().map(|r| (r.clone(), true)).collect(),
            Area::Level(_) | Area::Beside { .. } => {
                let dir = self.files.first().and_then(|f| f.parent());
                dir.map(|d| (d.to_path_buf(), false)).into_iter().collect()
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Sqlite,
    LevelDb,
    /// Chromium's IndexedDB of one website: a LevelDB folder and the folder of its large values.
    IndexedDb,
    /// All that Firefox keeps for one website.
    FirefoxSite,
    /// Chromium's `Service Worker` or `File System`.
    ChromiumStore,
    Hive,
    /// Files named like a database and its journal, which don't start like one.
    Unsure,
    /// One file of a browser that is no database. It needs no other file, but the browser closed.
    /// [`group`] looks only at its locks. Whether the file is a link, read-only or has to stay
    /// (excluded, Mister Cleaner's own) isn't checked here, as it isn't for a [`Group::Single`]:
    /// what moves it (`mcl-changes`, `Engine`) checks both alike, right before the move.
    BrowserFile,
}

/// Why files stay.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    Kept,
    Part,
    ReadOnly,
    Unreadable,
    CloudOnly,
    Unfinished,
    NoLock,
    BrowserOpen,
    BrowserUnknown,
    LockFile,
    Ese,
    FilesBeside,
    NoFile,
}

impl fmt::Display for Why {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Why::Kept => "a file of this database is excluded or too recent, so all of it stays",
            Why::Part => "only a part of this database would go",
            Why::ReadOnly => "a file of this database is read-only",
            Why::Unreadable => "a file can't be read, so what belongs to it isn't known",
            Why::CloudOnly => "a file is only in the cloud, so what belongs to it isn't known",
            Why::Unfinished => {
                "a crash interrupted this database, and it still has to repair itself"
            }
            Why::NoLock => "this database has no lock file, so it may be in use or incomplete",
            Why::BrowserOpen => "the browser it belongs to is open",
            Why::BrowserUnknown => "whether the browser it belongs to is open can't be told",
            Why::LockFile => "a browser shows with this file that it is open",
            Why::Ese => "a database of Windows, which Mister Cleaner doesn't clean yet",
            Why::FilesBeside => "a folder beside this database holds a part of it",
            Why::NoFile => "a folder or a link has taken its place",
        })
    }
}

/// Sorts `listed`, the files of all ticked items together: one item may name a database and
/// another its journal. `keep` says of a file whether it has to stay (excluded, too recent, Mister
/// Cleaner's own); it is asked about files nobody listed too.
pub fn group(
    listed: &[PathBuf],
    keep: &dyn Fn(&Path) -> bool,
    contents: &dyn Contents,
) -> Vec<Group> {
    let mut sorter = Sorter {
        listed: listed.iter().map(|p| (fold_path(p), p.clone())).collect(),
        keep,
        contents,
        folders: HashMap::new(),
        there: HashMap::new(),
        stores: HashMap::new(),
        browsers: HashMap::new(),
        locks: HashMap::new(),
        out: Vec::new(),
    };
    sorter.run();
    sorter.out
}

/// A file or folder, as its folder lists it.
#[derive(Clone, Debug)]
struct Entry {
    path: PathBuf,
    what: What,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    File { len: u64, read_only: bool },
    Folder,
    Link,
}

/// A folder's entries by folded name.
type Folder = BTreeMap<String, Entry>;

struct Sorter<'a> {
    /// By folded path.
    listed: BTreeMap<String, PathBuf>,
    keep: &'a dyn Fn(&Path) -> bool,
    contents: &'a dyn Contents,
    /// Each folder is read once; `None`: it can't be.
    folders: HashMap<String, Option<Rc<Folder>>>,
    /// Whether a file or folder is there, by folded path.
    there: HashMap<String, bool>,
    /// What [`Sorter::store_of`] said of the files of a folder.
    stores: HashMap<String, Option<(Kind, Vec<PathBuf>)>>,
    /// What [`Sorter::browser_of`] said of a folder.
    browsers: HashMap<String, Browser>,
    locks: HashMap<String, Lock>,
    out: Vec<Group>,
}

/// The browser that files belong to, as far as its lock files tell.
#[derive(Clone, Debug, Default)]
struct Browser {
    locks: Vec<PathBuf>,
    /// They can't tell whether it is open: all of it stays.
    unsure: bool,
    /// A program built on Chromium that may have no lock file: its databases stay, and its caches
    /// can still be asked.
    no_lockfile: bool,
}

impl Sorter<'_> {
    fn run(&mut self) {
        let mut stores: BTreeMap<String, (Kind, Vec<PathBuf>, Vec<PathBuf>)> = BTreeMap::new();
        let mut folders: BTreeMap<String, (PathBuf, Vec<PathBuf>)> = BTreeMap::new();
        for path in self.listed.values().cloned().collect::<Vec<_>>() {
            if self.is_lock_file(&path) {
                self.stay(vec![path], Why::LockFile);
            } else if let Some((kind, roots)) = self.store_of(&path) {
                let store = stores.entry(fold_path(&roots[0]));
                store
                    .or_insert_with(|| (kind, roots, Vec::new()))
                    .2
                    .push(path);
            } else {
                let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
                let folder = folders.entry(fold_path(&dir));
                folder.or_insert_with(|| (dir, Vec::new())).1.push(path);
            }
        }
        for (kind, roots, listed) in stores.into_values() {
            self.store(kind, &roots, listed);
        }
        for (dir, listed) in folders.into_values() {
            self.folder(&dir, listed);
        }
    }

    fn stay(&mut self, files: Vec<PathBuf>, why: Why) {
        self.stay_as(files, why, false);
    }

    /// Files of a database stay.
    fn database_stays(&mut self, files: Vec<PathBuf>, why: Why) {
        self.stay_as(files, why, true);
    }

    fn stay_as(&mut self, files: Vec<PathBuf>, why: Why, database: bool) {
        if !files.is_empty() {
            self.out.push(Group::Stays {
                files,
                why,
                database,
            });
        }
    }

    /// Files that need no other: each goes by itself, in a browser only while that is closed.
    fn single(&mut self, files: Vec<PathBuf>) {
        for path in files {
            let dir = path.parent().unwrap_or(Path::new(""));
            let Browser {
                mut locks,
                unsure,
                no_lockfile,
            } = self.browser_of(dir);
            if no_lockfile || locks.is_empty() {
                locks.extend(self.index_of(dir));
            }
            // A file isn't its own lock file: it is opened alone like every other.
            locks.retain(|lock| fold_path(lock) != fold_path(&path));
            let open = self.open(&locks);
            match open.or(unsure.then_some(Why::BrowserUnknown)) {
                Some(why) => self.stay(vec![path], why),
                None if locks.is_empty() => self.out.push(Group::Single(path)),
                None => {
                    let area = Area::beside(dir, &folded_name(&path));
                    self.out.push(Group::Set(Set {
                        kind: Kind::BrowserFile,
                        files: vec![path],
                        added: Vec::new(),
                        locks,
                        area,
                    }));
                }
            }
        }
    }

    /// The index of the Chromium cache in `dir`, which a program holds while it uses the cache.
    fn index_of(&mut self, dir: &Path) -> Option<PathBuf> {
        let index = dir.join("index");
        (self.there(&index) && self.there(&dir.join("data_0"))).then_some(index)
    }

    /// Why files with these lock files have to stay now, if they do.
    fn open(&mut self, locks: &[PathBuf]) -> Option<Why> {
        let mut open = None;
        for lock in locks {
            let contents = self.contents;
            let held = self.locks.entry(fold_path(lock));
            match held.or_insert_with(|| contents.lock(lock)) {
                Lock::Free | Lock::NotThere => {}
                Lock::Held => return Some(Why::BrowserOpen),
                Lock::Unknown => open = Some(Why::BrowserUnknown),
            }
        }
        open
    }

    /// Whether something of that name is there: anything but "not found" counts as there.
    fn there(&mut self, path: &Path) -> bool {
        *self.there.entry(fold_path(path)).or_insert_with(
            || !matches!(fs::symlink_metadata(path), Err(e) if e.kind() == ErrorKind::NotFound),
        )
    }

    fn read(&mut self, dir: &Path) -> Option<Rc<Folder>> {
        let read = self.folders.entry(fold_path(dir));
        read.or_insert_with(|| read_folder(dir).ok().map(Rc::new))
            .clone()
    }

    fn is_lock_file(&mut self, path: &Path) -> bool {
        match folded_name(path).as_str() {
            "parent.lock" => true,
            "lockfile" => path
                .parent()
                .is_some_and(|dir| self.is_chromium(dir) || self.has_preferences(dir)),
            _ => false,
        }
    }

    /// Whether a Chromium browser, or a program built on Chromium, keeps its profiles in `dir`.
    /// `User Data` is the name that Chrome's own code gives it.
    fn is_chromium(&mut self, dir: &Path) -> bool {
        folded_name(dir) == "user data" || self.there(&dir.join("Local State"))
    }

    /// Whether `dir` is a Chromium profile or holds the first one, by the settings in it.
    fn has_preferences(&mut self, dir: &Path) -> bool {
        self.there(&dir.join("Preferences")) || self.there(&dir.join(r"Default\Preferences"))
    }

    /// The browser that the files of `dir` belong to, if any.
    fn browser_of(&mut self, dir: &Path) -> Browser {
        let known = fold_path(dir);
        if let Some(browser) = self.browsers.get(&known) {
            return browser.clone();
        }
        let browser = self.browser_above(dir);
        self.browsers.insert(known, browser.clone());
        browser
    }

    fn browser_above(&mut self, dir: &Path) -> Browser {
        let mut browser = Browser::default();
        // A Chromium profile was seen, and not yet the folder above it with the lock file.
        let mut profile = false;
        for dir in dir.ancestors() {
            let lock = dir.join("parent.lock");
            if self.there(&lock) {
                browser.locks.push(lock);
            } else if dir.parent().is_some_and(|p| folded_name(p) == "profiles") && !is_account(dir)
            {
                // Firefox's caches: the profile's lock file is under Roaming.
                match roaming(dir).map(|d| d.join("parent.lock")) {
                    Some(lock) if self.there(&lock) => browser.locks.push(lock),
                    _ => browser.unsure = true,
                }
            }
            if folded_name(dir) == "profile groups" {
                self.firefox_profiles(dir, &mut browser);
            }
            profile |= self.there(&dir.join("Preferences"));
            let lock = dir.join("lockfile");
            let there = self.there(&lock);
            // Another program's file of that name says nothing about a browser.
            let own = there && (profile || self.has_preferences(dir));
            if own || self.is_chromium(dir) {
                // Only Chrome's own code is known to make one: elsewhere its absence says nothing.
                browser.no_lockfile |= !there && folded_name(dir) != "user data";
                browser.locks.push(lock);
                profile = false;
            }
        }
        browser.no_lockfile |= profile;
        browser
    }

    /// Firefox's `Profile Groups` lies beside `Profiles` and belongs to all of them, and to those
    /// that `profiles.ini` names elsewhere.
    fn firefox_profiles(&mut self, groups: &Path, browser: &mut Browser) {
        let Some(root) = groups.parent() else { return };
        let ini = root.join("profiles.ini");
        if !self.there(&ini) {
            return;
        }
        let profiles = root.join("Profiles");
        let before = browser.locks.len();
        for profile in self.read(&profiles).iter().flat_map(|p| p.values()) {
            // One that Firefox never opened has none.
            let lock = profile.path.join("parent.lock");
            if self.there(&lock) {
                browser.locks.push(lock);
            }
        }
        browser.unsure |= browser.locks.len() == before;
        let named = match self.contents.head(&ini, INI + 1) {
            Head::Bytes(b) if b.len() <= INI => profile_folders(root, &b),
            _ => None,
        };
        let Some(named) = named else {
            browser.unsure = true;
            return;
        };
        for folder in named {
            if folder.parent().map(fold_path) == Some(fold_path(&profiles)) {
                continue;
            }
            let lock = folder.join("parent.lock");
            if self.there(&lock) {
                browser.locks.push(lock);
            } else {
                browser.unsure = true;
            }
        }
    }

    /// The folders that go whole or stay whole and hold `path`: the outermost ones.
    fn store_of(&mut self, path: &Path) -> Option<(Kind, Vec<PathBuf>)> {
        let dir = path.parent()?;
        let known = fold_path(dir);
        if let Some(store) = self.stores.get(&known) {
            return store.clone();
        }
        let store = self.store_above(dir);
        self.stores.insert(known, store.clone());
        store
    }

    fn store_above(&mut self, dir: &Path) -> Option<(Kind, Vec<PathBuf>)> {
        let mut dirs: Vec<&Path> = dir.ancestors().collect();
        dirs.reverse();
        let mut chromium = false;
        for dir in dirs {
            let name = folded_name(dir);
            if name == "service worker" || (chromium && name == "file system") {
                return Some((Kind::ChromiumStore, vec![dir.to_path_buf()]));
            }
            for (end, other) in [(".leveldb", "blob"), (".blob", "leveldb")] {
                if name
                    .strip_suffix(end)
                    .is_some_and(|n| n.ends_with("indexeddb"))
                {
                    let mut roots = vec![dir.to_path_buf(), dir.with_extension(other)];
                    roots.sort_by_key(|r| fold_path(r));
                    return Some((Kind::IndexedDb, roots));
                }
            }
            if self.there(&dir.join(".metadata-v2")) || self.is_site(dir) {
                return Some((Kind::FirefoxSite, vec![dir.to_path_buf()]));
            }
            chromium |= self.is_chromium(dir);
        }
        None
    }

    /// Whether `dir` is what Firefox keeps for one website, by its place in a profile: a folder
    /// without its `.metadata-v2` counts too.
    fn is_site(&mut self, dir: &Path) -> bool {
        let mut above = dir.ancestors().skip(1);
        let (Some(kind), Some(storage), Some(profile)) = (above.next(), above.next(), above.next())
        else {
            return false;
        };
        matches!(
            folded_name(kind).as_str(),
            "default" | "permanent" | "temporary" | "private"
        ) && folded_name(storage) == "storage"
            && (self.there(&profile.join("parent.lock"))
                || profile
                    .parent()
                    .is_some_and(|p| folded_name(p) == "profiles"))
    }

    /// Folders that are one set with everything in them.
    fn store(&mut self, kind: Kind, roots: &[PathBuf], listed: Vec<PathBuf>) {
        let mut members = Vec::new();
        let mut dirs = Vec::new();
        for root in roots {
            if self.there(root) {
                dirs.push(root.clone());
            }
        }
        while let Some(dir) = dirs.pop() {
            let Some(folder) = self.read(&dir) else {
                return self.database_stays(listed, Why::Unreadable);
            };
            for entry in folder.values() {
                match entry.what {
                    What::Folder => dirs.push(entry.path.clone()),
                    What::File { .. } => members.push(entry.clone()),
                    What::Link => return self.database_stays(listed, Why::Unreadable),
                }
            }
        }
        let area = Area::Under(roots.to_vec());
        self.finish(kind, members, listed, false, area);
    }

    fn folder(&mut self, dir: &Path, listed: Vec<PathBuf>) {
        let Some(folder) = self.read(dir) else {
            return self.stay(listed, Why::Unreadable);
        };
        let ese = has_ese(&folder);
        let level = folder
            .keys()
            .any(|n| n == "current" || n.starts_with("manifest-"));
        let mut table = Vec::new();
        // The files with a side file's name, by the name of their main file.
        let mut sides: BTreeMap<String, Sides> = BTreeMap::new();
        for (name, entry) in folder.iter() {
            if level && is_leveldb(name) {
                continue;
            }
            if let Some((main, side)) = side_of(name)
                && folder.get(main).is_some_and(|m| m.what != What::Folder)
            {
                let all = sides.entry(main.to_string()).or_default();
                match side {
                    Side::Sqlite => all.sqlite.push(entry.clone()),
                    Side::Hive => all.hive.push(entry.clone()),
                }
            }
        }
        let mut mains: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for path in listed {
            let name = folded_name(&path);
            if level && is_leveldb(&name) {
                table.push(path);
            } else if ese && is_ese_name(&name) {
                self.database_stays(vec![path], Why::Ese);
            } else {
                let main = match side_of(&name) {
                    Some((main, _)) if sides.contains_key(main) => main.to_string(),
                    _ => name,
                };
                mains.entry(main).or_default().push(path);
            }
        }
        if !table.is_empty() {
            let members = folder.iter().filter(|(n, _)| is_leveldb(n));
            let members = members.map(|(_, e)| e.clone()).collect();
            let area = Area::Level(fold_path(dir));
            self.finish(Kind::LevelDb, members, table, false, area);
        }
        for (main, listed) in mains {
            match sides.remove(&main) {
                Some(sides) => self.with_sides(dir, &folder, &main, sides, listed),
                None => self.alone(dir, &folder, &main, listed),
            }
        }
    }

    /// A file with no file beside it that could be its own.
    fn alone(&mut self, dir: &Path, folder: &Folder, name: &str, listed: Vec<PathBuf>) {
        let Some(entry) = folder.get(name) else {
            return self.single(listed);
        };
        // Listed as a file, and since then a folder or a link is in its place.
        let What::File { len, .. } = entry.what else {
            return self.stay(listed, Why::NoFile);
        };
        if len > 0 && is_super_journal(name) {
            return self.database_stays(listed, Why::Unfinished);
        }
        if values_beside(folder, name) {
            return self.database_stays(listed, Why::FilesBeside);
        }
        // Every file is opened that is long enough to start like a database: one that was cut off, or is
        // being written to, can have any size.
        if len < REGF.len() as u64 {
            return self.single(listed);
        }
        match self.contents.head(&entry.path, HEAD) {
            Head::Bytes(b) if b.starts_with(SQLITE) => {
                self.sqlite(dir, name, vec![entry.clone()], listed);
            }
            Head::Bytes(b) if b.starts_with(REGF) => {
                let area = Area::beside(dir, name);
                self.finish(Kind::Hive, vec![entry.clone()], listed, true, area);
            }
            Head::Bytes(b) if is_ese_head(&b) => self.database_stays(listed, Why::Ese),
            Head::Bytes(_) => self.single(listed),
            Head::CloudOnly => self.stay(listed, Why::CloudOnly),
            Head::Unreadable | Head::NotThere => self.stay(listed, Why::Unreadable),
        }
    }

    /// A file with files beside it that are named like its own.
    fn with_sides(
        &mut self,
        dir: &Path,
        folder: &Folder,
        main: &str,
        sides: Sides,
        listed: Vec<PathBuf>,
    ) {
        let entry = folder[main].clone();
        // What it is can't be told then: named like a database it is, with a journal beside it.
        let named = !sides.sqlite.is_empty();
        if entry.what == What::Link {
            return self.stay_as(listed, Why::Unreadable, named);
        }
        let head = match self.contents.head(&entry.path, HEAD) {
            Head::Bytes(b) => b,
            Head::CloudOnly => return self.stay_as(listed, Why::CloudOnly, named),
            // Gone since its folder was read: something is at work there.
            Head::Unreadable | Head::NotThere => {
                return self.stay_as(listed, Why::Unreadable, named);
            }
        };
        let mut members = vec![entry];
        members.extend(sides.sqlite.iter().cloned());
        if head.starts_with(REGF) {
            members.extend(sides.hive);
            let area = Area::beside(dir, main);
            return self.finish(Kind::Hive, members, listed, true, area);
        }
        // Not a hive: what is named like its logs are other files.
        let hive: Vec<String> = sides.hive.iter().map(|e| fold_path(&e.path)).collect();
        let (logs, listed): (Vec<_>, Vec<_>) = listed
            .into_iter()
            .partition(|p| hive.contains(&fold_path(p)));
        for log in logs {
            self.alone(dir, folder, &folded_name(&log), vec![log]);
        }
        if listed.is_empty() {
            return;
        }
        if values_beside(folder, main) {
            return self.database_stays(listed, Why::FilesBeside);
        }
        if head.starts_with(SQLITE) {
            self.sqlite(dir, main, members, listed);
        } else if is_ese_head(&head) {
            self.database_stays(listed, Why::Ese);
        } else if sides.sqlite.is_empty() {
            self.single(listed);
        } else {
            let area = Area::beside(dir, main);
            self.finish(Kind::Unsure, members, listed, false, area);
        }
    }

    fn sqlite(&mut self, dir: &Path, main: &str, members: Vec<Entry>, listed: Vec<PathBuf>) {
        let area = Area::beside(dir, main);
        self.finish(Kind::Sqlite, members, listed, true, area);
    }

    /// `members` go together, or `listed` stay. `add`: with the main file listed, the others go
    /// along unlisted; the main file is the first member.
    fn finish(
        &mut self,
        kind: Kind,
        mut members: Vec<Entry>,
        listed: Vec<PathBuf>,
        add: bool,
        area: Area,
    ) {
        let is_listed = |e: &Entry| self.listed.contains_key(&fold_path(&e.path));
        let whole = if add {
            members.first().is_some_and(is_listed)
        } else {
            members.iter().all(is_listed)
        };
        let why = if !whole {
            Some(Why::Part)
        } else if members.iter().any(|e| (self.keep)(&e.path)) {
            Some(Why::Kept)
        } else if members.iter().any(|e| !matches!(e.what, What::File { .. })) {
            Some(Why::Unreadable)
        } else if members.iter().any(Entry::read_only) {
            Some(Why::ReadOnly)
        } else if members.iter().any(Entry::unfinished) {
            Some(Why::Unfinished)
        } else if !every_leveldb_has_its_lock(&members) {
            Some(Why::NoLock)
        } else {
            None
        };
        if let Some(why) = why {
            return self.database_stays(listed, why);
        }
        let added: Vec<PathBuf> = members
            .iter()
            .filter(|e| !is_listed(e))
            .map(|e| e.path.clone())
            .collect();
        members.sort_by_key(|e| rank(&folded_name(&e.path)));
        let files: Vec<PathBuf> = members.into_iter().map(|e| e.path).collect();
        let dir = files.first().and_then(|f| f.parent());
        let browser = dir.map(|d| self.browser_of(d)).unwrap_or_default();
        let unsure = browser.unsure || browser.no_lockfile;
        let locks = browser.locks;
        // Only a browser makes these: without a lock file to ask, it may be open.
        let browsers = matches!(
            kind,
            Kind::IndexedDb | Kind::FirefoxSite | Kind::ChromiumStore
        );
        let unknown = unsure || (browsers && locks.is_empty());
        let open = self.open(&locks);
        match open.or(unknown.then_some(Why::BrowserUnknown)) {
            Some(why) => self.database_stays(listed, why),
            None => self.out.push(Group::Set(Set {
                kind,
                files,
                added,
                locks,
                area,
            })),
        }
    }
}

impl Entry {
    fn read_only(&self) -> bool {
        matches!(
            self.what,
            What::File {
                read_only: true,
                ..
            }
        )
    }

    /// The file that ties the journals of several databases together, left by a crash.
    fn unfinished(&self) -> bool {
        matches!(self.what, What::File { len, .. } if len > 0)
            && is_super_journal(&folded_name(&self.path))
    }
}

#[derive(Default)]
struct Sides {
    sqlite: Vec<Entry>,
    hive: Vec<Entry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Sqlite,
    Hive,
}

/// Where a set's files are, to know one that comes later. All folded but the first.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Area {
    /// Everything in these folders.
    Under(Vec<PathBuf>),
    /// The files of a LevelDB database in this folder.
    Level(String),
    /// This file and those named like its own.
    Beside { dir: String, main: String },
}

impl Area {
    fn beside(dir: &Path, main: &str) -> Area {
        Area::Beside {
            dir: fold_path(dir),
            main: main.to_string(),
        }
    }
}

const SQLITE: &[u8] = b"SQLite format 3\0";
const REGF: &[u8] = b"regf";
/// As many first bytes as tell all of them.
pub const HEAD: usize = 16;

/// Whether a file that starts with these bytes, [`HEAD`] of them, is a database: SQLite, a registry
/// hive or ESE. For what goes as a [`Group::Single`] or a [`Kind::BrowserFile`], to look again right
/// before the move: it was none when [`group`] looked.
pub fn starts_like_a_database(head: &[u8]) -> bool {
    head.starts_with(SQLITE) || head.starts_with(REGF) || is_ese_head(head)
}

/// Whether a file is named like a part of a database that means nothing, or harm, without the rest: the
/// side files of SQLite, the tables and logs of LevelDB, the logs of a registry hive, the numbered logs
/// of ESE. A hive's plain `.log` and ESE's newest one (`V01.log`) can't be told from any other log.
pub fn may_be_a_part(path: &Path) -> bool {
    let name = folded_name(path);
    matches!(side_of(&name), Some((_, side)) if side == Side::Sqlite || !name.ends_with(".log"))
        || name.starts_with("manifest-")
        || [".ldb", ".sst", ".dbtmp"]
            .iter()
            .any(|end| name.ends_with(end))
        || is_numbered_log(&name)
        || ese_log_of(&name).is_some()
}

/// Whether a file is one of the large values that Firefox keeps in `1.files` for the database
/// `1.sqlite` beside that folder: they mean nothing without each other.
pub fn is_a_large_value(path: &Path) -> bool {
    path.ancestors().skip(1).any(|dir| {
        folded_name(dir).ends_with(".files")
            && !matches!(fs::symlink_metadata(dir.with_extension("sqlite")),
                Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory))
    })
}

/// The most bytes that a `profiles.ini` is read for; Firefox's has a few hundred.
const INI: usize = 256 * 1024;

/// The profiles' folders that Firefox's `profiles.ini` in `root` names. `None`: a part of it can't
/// be understood, names a network path (`\\server\...`) or has a `..`: Firefox writes none, and a lock file
/// looked for in the wrong place could look missing, and so free.
/// How Firefox reads it: toolkit/profile/nsToolkitProfileService.cpp.
fn profile_folders(root: &Path, ini: &[u8]) -> Option<Vec<PathBuf>> {
    let text = std::str::from_utf8(ini).ok()?;
    if text.contains('\0') {
        return None;
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    // `Path` and `IsRelative` of each section that is a profile's.
    let mut found: Vec<(Option<&str>, Option<&str>)> = Vec::new();
    let mut in_profile = false;
    for line in text
        .split(['\r', '\n'])
        .map(|l| l.trim_start_matches([' ', '\t']))
    {
        if line.starts_with('[') {
            in_profile = line.starts_with("[Profile");
            if in_profile {
                found.push((None, None));
            }
        } else if let (true, Some(profile), Some((key, value))) =
            (in_profile, found.last_mut(), line.split_once('='))
        {
            match key {
                "Path" => profile.0 = Some(value),
                "IsRelative" => profile.1 = Some(value),
                _ => {}
            }
        }
    }
    let mut folders = Vec::new();
    for (path, relative) in found {
        let path = PathBuf::from(path?.replace('/', "\\"));
        let on_a_drive = matches!(
            path.components().next(),
            Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_))
        );
        let path = match relative? {
            "1" if !path.has_root() && !on_a_drive => root.join(path),
            "0" if path.is_absolute() && on_a_drive => path,
            _ => return None,
        };
        folders.push(without_dots(&path)?);
    }
    Some(folders)
}

/// The same place without `.`. `None`: a part of it is `..`.
fn without_dots(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => return None,
            part => out.push(part),
        }
    }
    Some(out)
}

fn is_ese_head(head: &[u8]) -> bool {
    head.get(4..8) == Some(&0x89ab_cdef_u32.to_le_bytes())
}

fn folded_name(path: &Path) -> String {
    fold_path(Path::new(path.file_name().unwrap_or_default()))
}

/// Whether `name` is the folder of the large values of the database `main`.
fn is_values_of(name: &str, main: &str) -> bool {
    let stem = main.strip_suffix(".sqlite");
    stem.is_some() && name.strip_suffix(".files") == stem
}

/// Firefox keeps the large values of `1.sqlite` in the folder `1.files` beside it.
fn values_beside(folder: &Folder, name: &str) -> bool {
    name.strip_suffix(".sqlite")
        .is_some_and(|stem| folder.contains_key(&format!("{stem}.files")))
}

/// An account's own folder, which a PC can keep in a folder named `Profiles` as Firefox does with
/// its own. Only what is surely there counts: in doubt it is a browser's.
fn is_account(dir: &Path) -> bool {
    ["AppData", "NTUSER.DAT"]
        .iter()
        .any(|n| fs::symlink_metadata(dir.join(n)).is_ok())
}

/// The same folder under `Roaming` instead of `Local`.
fn roaming(dir: &Path) -> Option<PathBuf> {
    let parts: Vec<_> = dir.components().collect();
    let local = parts
        .iter()
        .rposition(|c| c.as_os_str().eq_ignore_ascii_case("local"))?;
    let mut out: PathBuf = parts[..local].iter().collect();
    out.push("Roaming");
    out.extend(&parts[local + 1..]);
    Some(out)
}

fn read_folder(dir: &Path) -> std::io::Result<Folder> {
    let mut folder = Folder::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let meta = fs::symlink_metadata(&path)?;
        let what = match kind_of(&meta) {
            analyze::Kind::File(len) => What::File {
                len,
                read_only: meta.permissions().readonly(),
            },
            analyze::Kind::Folder => What::Folder,
            analyze::Kind::Reparse => What::Link,
        };
        // Two names that count as one here, for Windows two files: which of them is meant can't be told.
        if folder
            .insert(folded_name(&path), Entry { path, what })
            .is_some()
        {
            return Err(ErrorKind::InvalidData.into());
        }
    }
    Ok(folder)
}

/// The main file's name, when `name` is named like one of its side files.
fn side_of(name: &str) -> Option<(&str, Side)> {
    let sqlite = ["-journal", "-wal", "-shm"]
        .iter()
        .find_map(|end| name.strip_suffix(end))
        .or_else(|| super_journal_of(name));
    let hive = || {
        [".log", ".log1", ".log2"]
            .iter()
            .find_map(|end| name.strip_suffix(end))
            .or_else(|| {
                let (main, rest) = name.split_once('{')?;
                (rest.ends_with(".tm.blf") || rest.ends_with(".regtrans-ms")).then_some(main)
            })
    };
    sqlite
        .map(|main| (main, Side::Sqlite))
        .or_else(|| hive().map(|main| (main, Side::Hive)))
        .filter(|(main, _)| !main.is_empty())
}

fn super_journal_of(name: &str) -> Option<&str> {
    let (main, rest) = name.rsplit_once("-mj")?;
    (rest.len() >= 6 && rest.bytes().all(|b| b.is_ascii_hexdigit())).then_some(main)
}

fn is_super_journal(name: &str) -> bool {
    super_journal_of(name).is_some()
}

fn is_numbered_log(name: &str) -> bool {
    name.strip_suffix(".log")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// A LevelDB database's file. `LOG` and `LOG.old` are real logs, and none of it.
fn is_leveldb(name: &str) -> bool {
    matches!(name, "current" | "lock")
        || name.starts_with("manifest-")
        || [".ldb", ".sst", ".dbtmp"].iter().any(|e| name.ends_with(e))
        || is_numbered_log(name)
}

/// Each folder with a LevelDB database has the `LOCK` that keeps its program out.
fn every_leveldb_has_its_lock(members: &[Entry]) -> bool {
    let dirs = |of: fn(&str) -> bool| -> BTreeSet<String> {
        members
            .iter()
            .filter(|e| of(&folded_name(&e.path)))
            .filter_map(|e| e.path.parent().map(fold_path))
            .collect()
    };
    let databases = dirs(|n| n == "current" || n.starts_with("manifest-"));
    databases.is_subset(&dirs(|n| n == "lock"))
}

/// The order files go in: what the program looks for first, `LOCK` last. If the PC stops halfway,
/// as little as possible is there to be read together with a new database.
fn rank(name: &str) -> u8 {
    match name {
        "current" => 0,
        "lock" => 9,
        n if is_numbered_log(n) => 1,
        n if n.starts_with("manifest-") => 2,
        n if n.ends_with("-journal") => 4,
        n if n.ends_with("-wal") => 5,
        n if n.ends_with("-shm") => 6,
        n if is_super_journal(n) => 7,
        n if side_of(n).is_some() => 8,
        _ => 3,
    }
}

/// Whether a folder's names say that an ESE database is in it: a file only ESE makes, or a
/// checkpoint or a numbered log with a log of the same base name. The database itself may have any name.
fn has_ese(folder: &Folder) -> bool {
    folder.keys().any(|n| {
        [".jrs", ".jtx", ".jcp", ".jfm"]
            .iter()
            .any(|e| n.ends_with(e))
            || n.strip_suffix(".chk")
                .or_else(|| ese_log_of(n))
                .is_some_and(|base| folder.contains_key(&format!("{base}.log")))
    })
}

/// The base name of a numbered log of ESE: three letters or digits, then 5 or 8 of a number in
/// hexadecimal (`V0100012.log`).
fn ese_log_of(name: &str) -> Option<&str> {
    let (base, number) = name.strip_suffix(".log")?.split_at_checked(3)?;
    (base.bytes().all(|c| c.is_ascii_alphanumeric())
        && matches!(number.len(), 5 | 8)
        && number.bytes().all(|c| c.is_ascii_hexdigit()))
    .then_some(base)
}

/// In a folder with an ESE database: its database, logs and checkpoint.
fn is_ese_name(name: &str) -> bool {
    let Some((stem, ending)) = name.rsplit_once('.') else {
        return false;
    };
    match ending {
        "jrs" | "jtx" | "jcp" | "jfm" | "chk" | "edb" => true,
        // Three letters or digits, then a number in hexadecimal, `tmp`, or nothing.
        "log" => {
            let base = stem.get(..3);
            let rest = stem.get(3..).unwrap_or("");
            base.is_some_and(|b| b.bytes().all(|c| c.is_ascii_alphanumeric()))
                && (rest.is_empty()
                    || rest == "tmp"
                    || (rest.len() >= 5 && rest.bytes().all(|c| c.is_ascii_hexdigit())))
        }
        _ => false,
    }
}
