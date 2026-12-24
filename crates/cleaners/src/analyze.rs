//! Analyze: what the selected items would clean, found without changing anything.
//!
//! The walk's promises:
//! - it never follows a reparse point (a junction, a symbolic link, a mount point; also cloud
//!   placeholders and other reparse files): it neither enters nor lists one, and counts it;
//! - it never leaves the folders an item declares: it only goes down from them, through what it
//!   listed itself, and refuses `.` and `..` names;
//! - it never lists anything in or above Mister Cleaner's own folders, whatever spelling names
//!   them ([`crate::own`]): every path it builds is the folder's real one (long names, the case
//!   the file system has), and the own folders are made real the same way first;
//! - it stops at the [`Limits`] (entries looked at, targets listed, depth, time) and says so.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{BuildHasher, RandomState};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime};

use regex::Regex;

use crate::env::Env;
use crate::kinds::ItemKind;
use crate::model::{Detect, EntryKind, Exclude, FileRule, FolderPolicy, Item, Rule};
use crate::own::{NotProtected, OwnFolders, Settled, is_still_real, opens_as_another};
use crate::pattern::{self, Dialect, Glob, PathPattern};
use crate::registry::{RegKey, RegistryView, ValueText};
use crate::shortcut;

/// One thing to clean: the hand-over to the change engine, which backs it up and applies it.
/// The list can go stale: the change engine opens each target again without following links and
/// re-checks reparse points, the item's folders and the own folders before it acts (see
/// docs/ARCHITECTURE.md).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// Delete the file, or with `truncate` empty it. `size` is its size when Analyze saw it.
    /// Emptying a file with more than one hard link would empty its other names too: the change
    /// engine checks the link count and refuses (this crate can't read it in safe stable Rust).
    File {
        path: PathBuf,
        size: u64,
        truncate: bool,
    },
    /// Remove the folder only if it is empty once the files listed before it are gone.
    Folder { path: PathBuf },
    /// Delete the value.
    RegistryValue { key: RegKey, name: String },
    /// Delete the key with everything under it.
    RegistryKey { key: RegKey },
}

/// When Analyze stops early.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Folder entries looked at, across every item; each once, however many rules list its folder
    /// (what listing one again costs is time, which has its own limit).
    pub max_entries: u64,
    /// Targets listed, across every item, one that several rules list each time: what bounds the
    /// memory.
    pub max_targets: usize,
    /// Folders below an item's folder.
    pub max_depth: usize,
    /// Wall time.
    pub max_time: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            max_entries: 500_000,
            max_targets: 300_000,
            max_depth: 64,
            max_time: Duration::from_secs(60),
        }
    }
}

/// Which limit stopped Analyze, or whether the caller did ([`Progress::cancel`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stopped {
    Entries,
    Targets,
    Time,
    Cancelled,
}

/// A running Analyze's progress, shared with another thread (a window showing it): how many
/// items it has started and how many folder entries it has looked at, and a way to stop it. Analyze
/// on a thread of its own reports here; the window reads it each frame and never waits for it.
#[derive(Debug, Default)]
pub struct Progress {
    cancel: AtomicBool,
    items: AtomicUsize,
    entries: AtomicU64,
}

impl Progress {
    pub fn new() -> Arc<Progress> {
        Arc::new(Progress::default())
    }

    /// Asks Analyze to stop as soon as it can. What it found until then is kept, and
    /// [`Analysis::stopped`] says [`Stopped::Cancelled`].
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    /// The items started so far (the one in progress included).
    pub fn items_started(&self) -> usize {
        self.items.load(Ordering::Relaxed)
    }

    /// The folder entries looked at so far.
    pub fn entries_seen(&self) -> u64 {
        self.entries.load(Ordering::Relaxed)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    pub limits: Limits,
    /// Where Analyze reports how far it is, and looks whether it should stop.
    pub progress: Option<Arc<Progress>>,
    /// The time an item's age limit ([`Item::min_age`]) counts back from; `None`: now.
    pub now: Option<SystemTime>,
}

/// What was left out, and why: each place once per item, however many of its rules meet it
/// (an entry the listing couldn't even name counts each time).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Skipped {
    pub reparse_points: u64,
    /// Mister Cleaner's own files and folders, the folders that hold one, and what may be one.
    pub protected: u64,
    pub excluded: u64,
    /// Folders or entries that could not be read (no access, gone meanwhile), or whose name
    /// Windows opens as another one (a dot or a space at its end).
    pub unreadable: u64,
    /// Folders deeper than [`Limits::max_depth`].
    pub too_deep: u64,
    /// Made or changed too recently ([`Item::min_age`]): nothing is wrong, they wait.
    pub recent: u64,
}

/// One item's findings.
#[derive(Clone, Debug, Default)]
pub struct ItemReport {
    pub item: String,
    pub targets: Vec<Target>,
    /// Files' bytes (each file counted once, for the first item that lists it).
    pub bytes: u64,
    pub files: u64,
    pub skipped: Skipped,
    /// Paths it could not use: an unknown variable, a path that isn't local and absolute, a
    /// regular expression Rust's engine doesn't take.
    pub unresolved: Vec<String>,
    /// In-file edits it names but doesn't measure (`chrome.history: <path>`).
    pub in_file: Vec<String>,
    /// Analyze stopped before it was through with this item: there may be more than is listed.
    pub cut_short: bool,
    /// Its files are shortcuts that led nowhere ([`Item::only_dead_shortcuts`]).
    pub dead_shortcuts: bool,
}

#[derive(Clone, Debug)]
pub struct Analysis {
    pub items: Vec<ItemReport>,
    pub stopped: Option<Stopped>,
    pub entries_seen: u64,
    /// Questions put to the file system: what a path is, its real path, a folder's listing (one,
    /// however many entries it has). What an analysis costs, whatever the disk's speed.
    pub disk_questions: u64,
    /// What it left out and read the definitions with, for [`Analysis::plan`] to ask again.
    own: OwnFolders,
    env: Env,
    /// The folders of the other copies met ([`crate::Copies`]).
    copies: Vec<PathBuf>,
}

/// What to clean, checked again when it was asked for ([`Analysis::plan`]).
#[derive(Clone, Debug)]
pub struct Plan {
    /// Every target once, in the order to apply them: files, then folders deepest first, then
    /// registry values, then keys.
    pub targets: Vec<Target>,
    /// Listed by Analyze, and no longer sure not to be Mister Cleaner's own; or a shortcut listed for
    /// leading nowhere that isn't sure to any more.
    pub left_out: Vec<Target>,
    /// Mister Cleaner's own folders, and what other copies met keep ([`crate::Copies`]): the change
    /// engine protects these too.
    pub own: Vec<PathBuf>,
    /// Why Analyze stopped early, if it did ([`Analysis::stopped`]): then this isn't all there is, and
    /// a clean of it must not be said to be complete.
    pub cut_short: Option<Stopped>,
}

impl Analysis {
    pub fn bytes(&self) -> u64 {
        self.items.iter().map(|i| i.bytes).sum()
    }

    pub fn files(&self) -> u64 {
        self.items.iter().map(|i| i.files).sum()
    }

    /// The one way from what was listed to what may be cleaned: every target once, each checked
    /// against Mister Cleaner's own folders again, as they are now. Ask for it when cleaning
    /// starts, not when the list is shown: a folder can become a link in between, and a file a
    /// hard link. Refused when the own folders can't be made sure of.
    pub fn plan(&self, registry: &dyn RegistryView) -> Result<Plan, NotProtected> {
        let mut disk = Disk::default();
        let mut own = self.own.settle(&mut disk)?;
        own.met(&self.copies);
        let mut seen = HashSet::new();
        type Listed<'a> = Vec<(&'a Target, bool)>;
        let (targets, left_out): (Listed, Listed) = self
            .items
            .iter()
            .flat_map(|i| i.targets.iter().map(|t| (t, i.dead_shortcuts)))
            .filter(|(t, _)| seen.insert(identity(t)))
            .partition(|(t, dead)| match t {
                Target::File { path, .. } => {
                    is_still_real(path, &mut disk)
                        && (!dead || shortcut::leads_nowhere(path, &self.env, &mut disk))
                        && !own.holds(path, false)
                        && !own.is_in_a_copy(path, &mut disk)
                        && !own.is_other_name(path, &mut disk)
                }
                Target::Folder { path } => {
                    is_still_real(path, &mut disk)
                        && !own.holds(path, true)
                        && !own.is_in_a_copy(path, &mut disk)
                        && !own.has_a_copy(path, &mut disk)
                }
                Target::RegistryValue { key, name } => {
                    !names_own(key, Some(name), registry, &own, &self.env, &mut disk)
                }
                Target::RegistryKey { key } => {
                    !names_own(key, None, registry, &own, &self.env, &mut disk)
                }
            });
        let whole =
            |all: Listed| -> Vec<Target> { all.into_iter().map(|(t, _)| t.clone()).collect() };
        let (mut targets, left_out) = (whole(targets), whole(left_out));
        targets.sort_by_key(|t| match t {
            Target::File { .. } => (0, 0),
            Target::Folder { path } => (1, usize::MAX - path.components().count()),
            Target::RegistryValue { .. } => (2, 0),
            Target::RegistryKey { .. } => (3, 0),
        });
        let mut protect = self.own.paths().to_vec();
        for path in own.of_copies() {
            if !protect.contains(&path) {
                protect.push(path);
            }
        }
        Ok(Plan {
            targets,
            left_out,
            own: protect,
            cut_short: self.stopped,
        })
    }
}

/// Whether a registry value (its name, or the text it holds) names a place in Mister Cleaner's
/// own folders; for a whole key (`None`), whether its default value does, as the key of a program
/// or a file type has it. A list that only mentions one of our files among others (Explorer's list of
/// programs that ran) is still cleaned. Unreadable: counts as naming one.
fn names_own(
    key: &RegKey,
    value: Option<&str>,
    registry: &dyn RegistryView,
    own: &Settled,
    env: &Env,
    disk: &mut Disk,
) -> bool {
    let name = value.unwrap_or_default();
    own.is_named_in(name, env, disk)
        || match registry.value_text(key, name) {
            ValueText::Text(text) => own.is_named_in(&text, env, disk),
            ValueText::NoText => false,
            ValueText::Unreadable => true,
        }
}

fn identity(t: &Target) -> String {
    match t {
        Target::File { path, .. } => format!("f:{}", fold_path(path)),
        Target::Folder { path } => format!("d:{}", fold_path(path)),
        Target::RegistryValue { key, name } => format!("v:{}|{}", key, name).to_lowercase(),
        Target::RegistryKey { key } => format!("k:{key}").to_lowercase(),
    }
}

pub(crate) fn fold_path(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// Whether `child` sits directly in `dir`, compared as folded text (both are real paths).
fn is_child_of(child: &Path, dir: &Path) -> bool {
    let fold = |p: &Path| fold_path(p).trim_end_matches('\\').to_string();
    child
        .parent()
        .is_some_and(|parent| fold(parent) == fold(dir))
}

/// Lists what `items` would clean, never anything of Mister Cleaner's own (`own`). Reads folders
/// and asks `registry`; changes nothing. Refused when the own folders can't be made sure of.
pub fn analyze(
    items: &[&Item],
    env: &Env,
    registry: &dyn RegistryView,
    own: &OwnFolders,
    options: &Options,
) -> Result<Analysis, NotProtected> {
    let mut disk = Disk::default();
    let settled = own.settle(&mut disk)?;
    let mut walk = Walk::new(env, options.limits, Some(settled));
    walk.disk = disk;
    walk.progress = options.progress.clone();
    let now = options.now.unwrap_or_else(SystemTime::now);
    let mut out = Analysis {
        items: Vec::new(),
        stopped: None,
        entries_seen: 0,
        disk_questions: 0,
        own: own.clone(),
        env: env.clone(),
        copies: Vec::new(),
    };
    for (n, item) in items.iter().enumerate() {
        if let Some(p) = &walk.progress {
            p.items.store(n + 1, Ordering::Relaxed);
        }
        // A cancel or a limit reached since the last item stops it before its first rule.
        walk.over();
        walk.skipped_at.clear();
        // A limit further back than time goes leaves everything out.
        walk.settled = item
            .min_age
            .map(|age| now.checked_sub(age).unwrap_or(SystemTime::UNIX_EPOCH));
        walk.only_dead_shortcuts = item.only_dead_shortcuts;
        let mut report = ItemReport {
            item: item.id.clone(),
            dead_shortcuts: item.only_dead_shortcuts,
            ..ItemReport::default()
        };
        let excludes = Excludes::new(item, env, &mut walk.disk, &mut report);
        for rule in &item.rules {
            // What it must leave alone has to be known before anything is listed.
            if walk.stopped.is_some() || item.kind == ItemKind::NotOffered || excludes.unknown {
                break;
            }
            match rule {
                Rule::Files(r) => walk.files(r, &excludes, &mut report),
                Rule::Registry { key, value } => registry_target(
                    key,
                    value.as_deref(),
                    registry,
                    &excludes,
                    &mut walk,
                    &mut report,
                ),
                Rule::InFile { command, path, .. } => {
                    report.in_file.push(format!("{command}: {path}"))
                }
            }
        }
        report.cut_short = walk.stopped.is_some();
        out.items.push(report);
    }
    out.copies = walk.own.as_ref().map_or(vec![], |own| own.found().to_vec());
    out.stopped = walk.stopped;
    out.entries_seen = walk.entries;
    out.disk_questions = walk.disk.questions;
    Ok(out)
}

fn registry_target(
    key: &RegKey,
    value: Option<&str>,
    registry: &dyn RegistryView,
    excludes: &Excludes,
    walk: &mut Walk,
    report: &mut ItemReport,
) {
    if excludes.registry(key, value) {
        report.skipped.excluded += 1;
        return;
    }
    let exists = match value {
        Some(name) => registry.value_exists(key, name),
        None => registry.key_exists(key),
    };
    if !exists {
        return;
    }
    if value.is_none() {
        // A whole key goes with everything under it: never when an exclusion lies inside it
        // (the exclusion would go too), and never a key that is too broad to delete whole.
        if let Some(inside) = excludes.registry_inside(key) {
            report.unresolved.push(format!(
                "{key}: not deleted whole, the exclusion {inside} lies inside it"
            ));
            return;
        }
        if let Some(why) = crate::registry::too_broad(key) {
            report
                .unresolved
                .push(format!("{key}: not deleted whole, {why}"));
            return;
        }
    }
    if let Some(own) = &walk.own
        && names_own(key, value, registry, own, walk.env, &mut walk.disk)
    {
        let at = format!("{key}|{}", value.unwrap_or_default());
        walk.skip(&mut report.skipped.protected, Path::new(&at));
        return;
    }
    let target = match value {
        Some(name) => Target::RegistryValue {
            key: key.clone(),
            name: name.to_string(),
        },
        None => Target::RegistryKey { key: key.clone() },
    };
    walk.push(report, target);
}

/// An item's exclusions on this computer: what Analyze leaves out, and what cleaning has to leave
/// alone. They are the item's own: another ticked item may take the same file.
#[derive(Clone, Debug)]
pub struct Excludes {
    files: Vec<(PathPattern, Vec<Glob>)>,
    trees: Vec<(PathPattern, Vec<Glob>)>,
    registry: Vec<(RegKey, Option<String>)>,
    /// One of them couldn't be placed.
    unknown: bool,
}

impl Excludes {
    /// The exclusions of `item`, or why some can't be placed (a variable this computer doesn't
    /// have): Analyze lists nothing for such an item, and nothing of it may be cleaned.
    pub fn of(item: &Item, env: &Env) -> Result<Excludes, Vec<String>> {
        let mut report = ItemReport::default();
        let excludes = Excludes::new(item, env, &mut Disk::default(), &mut report);
        if excludes.unknown {
            Err(report.unresolved)
        } else {
            Ok(excludes)
        }
    }

    /// Whether the item leaves this file alone. A real path, as Analyze lists it.
    pub fn keeps(&self, path: &Path) -> bool {
        self.path(path)
    }

    /// Whether the item leaves this value alone, or, without one, this key: also when something in
    /// or below the key is excluded, as the key goes whole.
    pub fn keeps_key(&self, key: &RegKey, value: Option<&str>) -> bool {
        self.registry(key, value) || (value.is_none() && self.registry_inside(key).is_some())
    }

    fn new(item: &Item, env: &Env, disk: &mut Disk, report: &mut ItemReport) -> Excludes {
        let mut x = Excludes {
            files: Vec::new(),
            trees: Vec::new(),
            registry: Vec::new(),
            unknown: false,
        };
        for e in &item.excludes {
            let (folder, names, tree) = match e {
                Exclude::Files { folder, names } => (folder, names, false),
                Exclude::Tree { folder, names } => (folder, names, true),
                Exclude::Registry { key, value } => {
                    x.registry.push((key.clone(), value.clone()));
                    continue;
                }
            };
            match pattern::expand(folder, env, Dialect::Winapp2) {
                Ok(patterns) => {
                    let names: Vec<Glob> = names
                        .iter()
                        .map(|n| Glob::parse(n, Dialect::Winapp2))
                        .collect();
                    for p in patterns {
                        let p = real_prefix(p, disk);
                        if tree {
                            x.trees.push((p, names.clone()));
                        } else {
                            x.files.push((p, names.clone()));
                        }
                    }
                }
                Err(e) => {
                    x.unknown = true;
                    report.unresolved.push(format!("exclude: {e}"));
                }
            }
        }
        x
    }

    fn path(&self, path: &Path) -> bool {
        if self.files.is_empty() && self.trees.is_empty() {
            return false;
        }
        let names: Vec<String> = path_names(path);
        let Some((drive, names)) = names.split_first() else {
            return false;
        };
        let name = names.last().map(String::as_str).unwrap_or_default();
        let masks_match =
            |masks: &[Glob]| masks.is_empty() || masks.iter().any(|m| m.matches(name));
        self.files.iter().any(|(p, masks)| {
            p.drive.eq_ignore_ascii_case(drive)
                && names.len() == p.names.len() + 1
                && prefix_matches(&p.names, names)
                && masks_match(masks)
        }) || self.trees.iter().any(|(p, masks)| {
            p.drive.eq_ignore_ascii_case(drive)
                && names.len() > p.names.len()
                && prefix_matches(&p.names, names)
                && masks_match(masks)
        })
    }

    /// An exclusion at or below `key`, which deleting `key` whole would take with it.
    fn registry_inside(&self, key: &RegKey) -> Option<String> {
        self.registry.iter().find_map(|(k, v)| {
            let inside = k.hive == key.hive
                && (k.path.eq_ignore_ascii_case(&key.path)
                    || k.path
                        .to_lowercase()
                        .starts_with(&format!("{}\\", key.path.to_lowercase())));
            inside.then(|| match v {
                Some(v) => format!("{k}|{v}"),
                None => k.to_string(),
            })
        })
    }

    fn registry(&self, key: &RegKey, value: Option<&str>) -> bool {
        self.registry.iter().any(|(k, v)| {
            let under = key.hive == k.hive
                && (key.path.eq_ignore_ascii_case(&k.path)
                    || key
                        .path
                        .to_lowercase()
                        .starts_with(&format!("{}\\", k.path.to_lowercase())));
            under
                && match v {
                    None => true,
                    Some(v) => value.is_some_and(|value| value.eq_ignore_ascii_case(v)),
                }
        })
    }
}

/// The pattern with its leading literal names replaced by the real path of the deepest of them
/// that exists, so it compares with the real paths the walk builds (an environment value may use
/// a short 8.3 name).
fn real_prefix(mut p: PathPattern, disk: &mut Disk) -> PathPattern {
    let literal = p
        .names
        .iter()
        .take_while(|g| g.as_literal().is_some())
        .count();
    for n in (1..=literal).rev() {
        let mut path = PathBuf::from(format!("{}\\", p.drive));
        for g in &p.names[..n] {
            path.push(g.as_literal().unwrap_or_default());
        }
        if let Some(real) = disk.real_path(&path) {
            let names = path_names(&real);
            if let Some((drive, rest)) = names.split_first() {
                let mut out: Vec<Glob> = rest.iter().map(|n| Glob::literal(n)).collect();
                out.extend(p.names.drain(n..));
                p.drive = drive.to_ascii_uppercase();
                p.names = out;
            }
            break;
        }
    }
    p
}

fn prefix_matches(pattern: &[Glob], names: &[String]) -> bool {
    pattern.iter().zip(names).all(|(g, n)| g.matches(n))
}

/// A path as names, the drive first (`C:`), without the separators.
fn path_names(path: &Path) -> Vec<String> {
    path.to_string_lossy()
        .split(['\\', '/'])
        .filter(|n| !n.is_empty())
        .map(str::to_string)
        .collect()
}

/// Paths met before, whatever their case. Only a number is kept of each, as there can be hundreds of
/// thousands: two paths with the same number would be taken for one (one chance in a hundred
/// million with 500,000 paths), so nothing but a count may go by it.
#[derive(Default)]
struct Paths {
    keys: RandomState,
    met: HashSet<u64>,
}

impl Paths {
    /// Whether `path` is met for the first time.
    fn insert(&mut self, path: &Path) -> bool {
        self.met.insert(self.keys.hash_one(fold_path(path)))
    }
}

struct Walk<'a> {
    env: &'a Env,
    disk: Disk,
    limits: Limits,
    /// Mister Cleaner's own folders; `None` where nothing is listed to be cleaned (detection).
    own: Option<Settled>,
    start: Instant,
    entries: u64,
    targets: usize,
    stopped: Option<Stopped>,
    progress: Option<Arc<Progress>>,
    /// Files already counted in an earlier item's bytes.
    counted: Paths,
    /// The folders whose entries are already counted ([`Limits::max_entries`]).
    listed: Paths,
    /// Places this item already left out, so two rules meeting one count it once.
    skipped_at: HashSet<String>,
    /// This item leaves out what was made or changed after this time.
    settled: Option<SystemTime>,
    /// This item takes only shortcuts that lead nowhere.
    only_dead_shortcuts: bool,
    /// The places already asked about, each as a definition or the environment spells it in its
    /// folder's real path. The definitions' thousands of rules start from the same few folders and
    /// mostly name programs that aren't there, so without this nearly every question is one
    /// already answered. See [`Walk::folders`] for what happens when an answer has changed since.
    seen: HashMap<PathBuf, Place>,
    /// The drives asked about so far, a few at most.
    drives: Vec<(String, Drive)>,
}

/// What a drive letter stands for.
#[derive(Clone, Copy)]
enum Drive {
    /// Its own root.
    Itself,
    /// A folder of another drive (`subst`), or a share.
    Elsewhere,
    /// Something whose real path can't be read.
    Unreadable,
    Missing,
}

impl Drive {
    /// Of a letter whose root is `root` and whose root's real path is `real`.
    fn of(root: &Path, real: &Path) -> Drive {
        if fold_path(real) == fold_path(root) {
            Drive::Itself
        } else {
            Drive::Elsewhere
        }
    }
}

/// What the file system said about a folder's name.
#[derive(Clone)]
enum Place {
    /// A folder, and its real path, a child of the folder it was looked up in.
    Folder(PathBuf),
    /// A reparse point, or a name that leads out of the folder it was looked up in.
    Reparse,
    /// A folder whose real path couldn't be read.
    Unreadable,
    /// Nothing, or a file.
    NoFolder,
}

/// A folder [`Walk::walk_down`] reached.
struct Reached {
    path: PathBuf,
    /// Whether an answer remembered from earlier was used on the way.
    remembered: bool,
}

/// The real path of an existing file or folder: long names, the file system's case, no `\\?\`
/// prefix, no trailing dots or spaces. `None` when it can't be opened or isn't on a local drive.
pub fn real_path(path: &Path) -> Option<PathBuf> {
    let canonical = fs::canonicalize(path).ok()?;
    let text = canonical.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => Some(PathBuf::from(rest)),
        Some(_) => None,
        None => Some(canonical),
    }
}

/// The one way from here to the file system, which counts what it is asked
/// ([`Analysis::disk_questions`]).
#[derive(Default)]
pub(crate) struct Disk {
    pub(crate) questions: u64,
    /// A folder that refuses to be opened: an access rule can't make one for every account, as a
    /// program with the backup privilege on reads past it.
    #[cfg(test)]
    pub(crate) refuses: Option<PathBuf>,
}

impl Disk {
    /// Reads what `path` is without following it (a junction or link is reported as such).
    pub(crate) fn kind_at(&mut self, path: &Path) -> Option<Kind> {
        self.questions += 1;
        fs::symlink_metadata(path).ok().map(|m| kind_of(&m))
    }

    /// Whether `path` is a file, or can't be told not to be: anything but a folder or a missing one
    /// counts, a link too.
    pub(crate) fn may_be_file(&mut self, path: &Path) -> bool {
        self.questions += 1;
        match fs::symlink_metadata(path) {
            Ok(m) => !matches!(kind_of(&m), Kind::Folder),
            Err(e) => !matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory),
        }
    }

    /// [`real_path`], counted.
    pub(crate) fn real_path(&mut self, path: &Path) -> Option<PathBuf> {
        self.questions += 1;
        real_path(path)
    }

    /// Whether surely nothing is at `path`, a full one: every folder on the way that is there is a
    /// plain one, and the first name that isn't there is missing as the file system says it. Behind a
    /// link everything looks missing while the link's drive is away, so a link on the way is no
    /// answer; nor is a file on the way, no access, or any other error.
    pub(crate) fn is_missing(&mut self, path: &Path) -> bool {
        let mut way: Vec<&Path> = path.ancestors().collect();
        // The drive itself, last here, isn't asked for.
        way.pop();
        for at in way.into_iter().rev() {
            self.questions += 1;
            match fs::symlink_metadata(at) {
                Ok(m) if matches!(kind_of(&m), Kind::Folder) => {}
                Ok(_) => return false,
                Err(e) => return e.kind() == ErrorKind::NotFound,
            }
        }
        false
    }

    /// Whether `path` is a file whose content is on this computer, not only in the cloud.
    pub(crate) fn is_here(&mut self, path: &Path) -> bool {
        self.questions += 1;
        fs::symlink_metadata(path)
            .is_ok_and(|m| matches!(kind_of(&m), Kind::File(_)) && !is_away(&m))
    }

    /// When `path` was made or last changed, whichever is later, asked of the file itself: a
    /// folder's listing can be behind for a file a program holds open.
    fn touched(&mut self, path: &Path) -> Option<SystemTime> {
        self.questions += 1;
        touched(&fs::symlink_metadata(path).ok()?)
    }

    pub(crate) fn read_dir(&mut self, dir: &Path) -> std::io::Result<fs::ReadDir> {
        self.questions += 1;
        #[cfg(test)]
        self.refused(dir)?;
        fs::read_dir(dir)
    }

    /// The error of opening the folder a test had refuse ([`Disk::refuses`]).
    #[cfg(test)]
    pub(crate) fn refused(&self, path: &Path) -> std::io::Result<()> {
        match self.refuses.as_deref() == Some(path) {
            true => Err(std::io::ErrorKind::PermissionDenied.into()),
            false => Ok(()),
        }
    }
}

/// When a file or folder was made or last changed, whichever is later: a file copied or unpacked
/// today can carry an old change date. `None` when either can't be read.
fn touched(meta: &fs::Metadata) -> Option<SystemTime> {
    later(meta.created().ok()?, meta.modified().ok()?)
}

/// From Windows' first date, 1601-01-01, to Unix's.
const BEFORE_UNIX: Duration = Duration::from_secs(11_644_473_600);

/// The later of two dates of a file; `None` when one is Windows' zero, which a drive that stores
/// no such date gives.
fn later(created: SystemTime, changed: SystemTime) -> Option<SystemTime> {
    let stored = |at: SystemTime| {
        at.duration_since(SystemTime::UNIX_EPOCH - BEFORE_UNIX)
            .is_ok_and(|since| !since.is_zero())
    };
    (stored(created) && stored(changed)).then(|| created.max(changed))
}

struct Compiled {
    regex: Option<Regex>,
    nregex: Option<Regex>,
    wholeregex: Option<Regex>,
    nwholeregex: Option<Regex>,
}

/// Whether opening this file would fetch it from the cloud or a slow store.
fn is_away(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
        const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x4_0000;
        const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
        meta.file_attributes()
            & (FILE_ATTRIBUTE_OFFLINE
                | FILE_ATTRIBUTE_RECALL_ON_OPEN
                | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
            != 0
    }
    #[cfg(not(windows))]
    {
        let _ = meta;
        false
    }
}

/// What a folder entry is, read without following it.
pub(crate) enum Kind {
    File(u64),
    Folder,
    Reparse,
}

pub(crate) fn kind_of(meta: &fs::Metadata) -> Kind {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Kind::Reparse;
        }
    }
    if meta.file_type().is_symlink() {
        Kind::Reparse
    } else if meta.is_dir() {
        Kind::Folder
    } else {
        Kind::File(meta.len())
    }
}

impl Walk<'_> {
    fn over(&mut self) -> bool {
        if self.stopped.is_none() {
            if let Some(p) = &self.progress {
                p.entries.store(self.entries, Ordering::Relaxed);
            }
            if self.progress.as_ref().is_some_and(|p| p.is_cancelled()) {
                self.stopped = Some(Stopped::Cancelled);
            } else if self.entries >= self.limits.max_entries {
                self.stopped = Some(Stopped::Entries);
            } else if self.targets >= self.limits.max_targets {
                self.stopped = Some(Stopped::Targets);
            } else if self.start.elapsed() >= self.limits.max_time {
                self.stopped = Some(Stopped::Time);
            }
        }
        self.stopped.is_some()
    }

    fn push(&mut self, report: &mut ItemReport, target: Target) {
        if self.over() {
            return;
        }
        if let Target::File { path, size, .. } = &target {
            report.files += 1;
            if self.counted.insert(path) {
                report.bytes += size;
            }
        }
        self.targets += 1;
        report.targets.push(target);
    }

    /// What `name` in `dir` (a real path) is, asked once in an analysis; and whether the answer
    /// is a remembered one.
    fn place(&mut self, dir: &Path, name: &str) -> (Place, bool) {
        let path = dir.join(name);
        if let Some(place) = self.seen.get(&path) {
            return (place.clone(), true);
        }
        self.entries += 1;
        let place = match self.disk.kind_at(&path) {
            // The folder's real path: a short (8.3) name or another spelling becomes the one
            // own folders are compared with. The folder was just seen not to be a reparse
            // point, and every folder above it was too, so this follows no link.
            Some(Kind::Folder) => match self.disk.real_path(&path) {
                // The real path must still be a child of the folder it was looked up in:
                // anything else (a link swapped in after the check above, a name Windows reads
                // as another path) left it.
                Some(real) if is_child_of(&real, dir) => Place::Folder(real),
                Some(_) => Place::Reparse,
                None => Place::Unreadable,
            },
            Some(Kind::Reparse) => Place::Reparse,
            _ => Place::NoFolder,
        };
        self.seen.insert(path, place.clone());
        (place, false)
    }

    /// What a drive's root is, asked once in an analysis: a letter that stands for a folder on
    /// another drive (`subst`) counts as a link, as everything on it has another real path.
    fn drive(&mut self, drive: &str, root: &Path) -> Drive {
        if let Some((_, known)) = self.drives.iter().find(|(d, _)| d == drive) {
            return *known;
        }
        let found = match self.disk.real_path(root) {
            Some(real) => Drive::of(root, &real),
            None if self.disk.kind_at(root).is_some() => Drive::Unreadable,
            None => Drive::Missing,
        };
        self.drives.push((drive.to_string(), found));
        found
    }

    /// Whether a folder reached through remembered answers is still that folder now: a folder
    /// whose real path is its own, so neither it nor any folder above it became a link.
    fn still_there(&mut self, dir: &Reached) -> bool {
        !dir.remembered
            || (matches!(self.disk.kind_at(&dir.path), Some(Kind::Folder))
                && self
                    .disk
                    .real_path(&dir.path)
                    .is_some_and(|real| fold_path(&real) == fold_path(&dir.path)))
    }

    /// Whether `path` is Mister Cleaner's own, or (`or_above`) holds an own folder.
    /// Another copy's too ([`Settled::is_of_a_copy`]): only its own name is looked at, as the folders
    /// above it were asked about on the way down.
    fn is_own(&mut self, path: &Path, or_above: bool) -> bool {
        self.own.as_mut().is_some_and(|o| {
            o.holds(path, or_above)
                || o.is_of_a_copy(path, &mut self.disk)
                || (or_above && o.has_a_copy(path, &mut self.disk))
        })
    }

    /// Whether the file at `path` is, or may be, an own file under another name.
    fn is_other_name(&mut self, path: &Path) -> bool {
        self.own
            .as_mut()
            .is_some_and(|o| o.is_other_name(path, &mut self.disk))
    }

    fn files(&mut self, rule: &FileRule, excludes: &Excludes, report: &mut ItemReport) {
        let patterns = match pattern::expand(&rule.folder, self.env, rule.dialect) {
            Ok(p) => p,
            Err(e) => {
                report.unresolved.push(e.to_string());
                return;
            }
        };
        let compiled = match compile(rule) {
            Ok(c) => c,
            Err(e) => {
                report.unresolved.push(e);
                return;
            }
        };
        let names: Vec<Glob> = rule
            .names
            .iter()
            .map(|n| Glob::parse(n, rule.dialect))
            .collect();
        for p in patterns {
            for folder in self.folders(&p, report) {
                if self.over() {
                    return;
                }
                let keeps = self.in_folder(&folder, 0, rule, &names, &compiled, excludes, report);
                if rule.folders == FolderPolicy::SubfoldersAndSelf && !keeps {
                    self.folder_target(&folder, rule, &compiled, excludes, report);
                }
            }
        }
    }

    /// The folders a pattern matches, found by listing from its drive down; never through a
    /// reparse point, never into an own folder.
    ///
    /// What earlier rules asked on the way is remembered, so it can be out of date. A folder
    /// reached that way is checked again right before anything is read in it; when it is no
    /// longer the same, everything remembered is dropped and the pattern is walked afresh. What
    /// stays possible is to miss a folder created since an earlier rule found it missing: it is
    /// then not listed, so not cleaned.
    fn folders(&mut self, p: &PathPattern, report: &mut ItemReport) -> Vec<PathBuf> {
        if let Some(found) = self.walk_down(p, report) {
            return found;
        }
        self.seen.clear();
        // A pattern never asks about one place twice, so this walk has nothing remembered.
        self.walk_down(p, report).unwrap_or_default()
    }

    /// [`Walk::folders`] once; `None` when a remembered folder isn't the same any more.
    fn walk_down(&mut self, p: &PathPattern, report: &mut ItemReport) -> Option<Vec<PathBuf>> {
        let root = PathBuf::from(format!("{}\\", p.drive));
        match self.drive(&p.drive, &root) {
            Drive::Itself => {}
            Drive::Elsewhere => {
                self.skip(&mut report.skipped.reparse_points, &root);
                return Some(Vec::new());
            }
            Drive::Unreadable => {
                self.skip(&mut report.skipped.unreadable, &root);
                return Some(Vec::new());
            }
            Drive::Missing => return Some(Vec::new()),
        }
        let mut current = vec![Reached {
            path: root,
            remembered: false,
        }];
        for glob in &p.names {
            let mut next = Vec::new();
            for dir in current {
                if self.over() {
                    return Some(Vec::new());
                }
                match glob.as_literal() {
                    Some(name) => {
                        let (place, remembered) = self.place(&dir.path, name);
                        match place {
                            Place::Folder(real) if self.is_own(&real, false) => {
                                self.skip(&mut report.skipped.protected, &real)
                            }
                            Place::Folder(real) => next.push(Reached {
                                path: real,
                                remembered: remembered || dir.remembered,
                            }),
                            Place::Reparse => {
                                self.skip(&mut report.skipped.reparse_points, &dir.path.join(name))
                            }
                            Place::Unreadable => {
                                self.skip(&mut report.skipped.unreadable, &dir.path.join(name))
                            }
                            Place::NoFolder => {}
                        }
                    }
                    None => {
                        if !self.still_there(&dir) {
                            return None;
                        }
                        let Ok(read) = self.disk.read_dir(&dir.path) else {
                            self.skip(&mut report.skipped.unreadable, &dir.path);
                            continue;
                        };
                        let new = u64::from(self.listed.insert(&dir.path));
                        for entry in read {
                            if self.over() {
                                break;
                            }
                            self.entries += new;
                            let Ok(entry) = entry else {
                                report.skipped.unreadable += 1;
                                continue;
                            };
                            let name = entry.file_name().to_string_lossy().into_owned();
                            if !glob.matches(&name) {
                                continue;
                            }
                            let path = entry.path();
                            match entry.metadata().map(|m| kind_of(&m)) {
                                Ok(Kind::Folder) if opens_as_another(&name) => {
                                    self.skip(&mut report.skipped.unreadable, &path)
                                }
                                Ok(Kind::Folder) if self.is_own(&path, false) => {
                                    self.skip(&mut report.skipped.protected, &path)
                                }
                                Ok(Kind::Folder) => next.push(Reached {
                                    path,
                                    remembered: false,
                                }),
                                Ok(Kind::Reparse) => {
                                    self.skip(&mut report.skipped.reparse_points, &path)
                                }
                                Ok(Kind::File(_)) => {}
                                Err(_) => self.skip(&mut report.skipped.unreadable, &path),
                            }
                        }
                    }
                }
            }
            current = next;
        }
        for dir in &current {
            if !self.still_there(dir) {
                return None;
            }
        }
        Some(current.into_iter().map(|dir| dir.path).collect())
    }

    /// Lists what `rule` takes in `folder`. Whether something in or below it is excluded: then the
    /// folder stays too, whatever the rule says.
    #[allow(clippy::too_many_arguments)]
    fn in_folder(
        &mut self,
        folder: &Path,
        depth: usize,
        rule: &FileRule,
        names: &[Glob],
        compiled: &Compiled,
        excludes: &Excludes,
        report: &mut ItemReport,
    ) -> bool {
        let Ok(read) = self.disk.read_dir(folder) else {
            self.skip(&mut report.skipped.unreadable, folder);
            return false;
        };
        let new = u64::from(self.listed.insert(folder));
        let mut keeps = false;
        let name_ok = |name: &str| names.is_empty() || names.iter().any(|g| g.matches(name));
        // Each entry is handled as the listing gives it, so a huge folder costs no memory; NTFS
        // lists names in order, so two runs list the same targets in the same order.
        for entry in read {
            if self.over() {
                return true;
            }
            self.entries += new;
            let Ok(entry) = entry else {
                report.skipped.unreadable += 1;
                continue;
            };
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let meta = entry.metadata();
            let kind = meta.as_ref().map(kind_of).map_err(|_| ());
            debug_assert!(path.starts_with(folder));
            match kind {
                Err(()) => self.skip(&mut report.skipped.unreadable, &path),
                Ok(Kind::Reparse) => self.skip(&mut report.skipped.reparse_points, &path),
                // What is asked of this path would be answered by, and done to, another one.
                Ok(_) if opens_as_another(&name) => {
                    self.skip(&mut report.skipped.unreadable, &path)
                }
                Ok(_) if self.is_own(&path, false) => {
                    self.skip(&mut report.skipped.protected, &path)
                }
                Ok(Kind::File(size)) => {
                    let excluded = excludes.path(&path);
                    keeps |= excluded;
                    if !name_ok(&name) || rule.only == Some(EntryKind::Folder) {
                        continue;
                    }
                    if !compiled.accepts(&name, &path) {
                        continue;
                    }
                    if excluded {
                        self.skip(&mut report.skipped.excluded, &path);
                        continue;
                    }
                    // The listing's dates first: they cost nothing, and a recent one settles it.
                    if self.is_recent(meta.ok().and_then(|m| touched(&m)))
                        || self.is_recent_now(&path)
                    {
                        self.skip(&mut report.skipped.recent, &path);
                        continue;
                    }
                    // Last: it can cost a look at the file itself.
                    if self.is_other_name(&path) {
                        self.skip(&mut report.skipped.protected, &path);
                        continue;
                    }
                    if self.only_dead_shortcuts
                        && !shortcut::leads_nowhere(&path, self.env, &mut self.disk)
                    {
                        continue;
                    }
                    let target = Target::File {
                        path,
                        size,
                        truncate: rule.truncate,
                    };
                    self.push(report, target);
                }
                Ok(Kind::Folder) => {
                    if rule.recurse {
                        if depth + 1 > self.limits.max_depth {
                            self.skip(&mut report.skipped.too_deep, &path);
                            continue;
                        }
                        let inside = self.in_folder(
                            &path,
                            depth + 1,
                            rule,
                            names,
                            compiled,
                            excludes,
                            report,
                        );
                        keeps |= inside || excludes.path(&path);
                        if inside {
                            continue;
                        }
                        if matches!(
                            rule.folders,
                            FolderPolicy::Subfolders | FolderPolicy::SubfoldersAndSelf
                        ) {
                            self.folder_target(&path, rule, compiled, excludes, report);
                        }
                    } else if rule.folders == FolderPolicy::Matching && name_ok(&name) {
                        self.folder_target(&path, rule, compiled, excludes, report);
                    }
                }
            }
        }
        keeps
    }

    /// Whether something touched at `at` is too recent for this item; a time that couldn't be
    /// read counts as recent.
    fn is_recent(&self, at: Option<SystemTime>) -> bool {
        self.settled
            .is_some_and(|settled| at.is_none_or(|at| at > settled))
    }

    /// [`Walk::is_recent`], asked of the file or folder itself.
    fn is_recent_now(&mut self, path: &Path) -> bool {
        self.settled.is_some() && {
            let at = self.disk.touched(path);
            self.is_recent(at)
        }
    }

    /// Counts a place this item leaves out, once however many of its rules meet it.
    fn skip(&mut self, count: &mut u64, at: &Path) {
        if self.skipped_at.insert(fold_path(at)) {
            *count += 1;
        }
    }

    fn folder_target(
        &mut self,
        path: &Path,
        rule: &FileRule,
        compiled: &Compiled,
        excludes: &Excludes,
        report: &mut ItemReport,
    ) {
        if rule.only == Some(EntryKind::File) {
            return;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !compiled.accepts(&name, path) {
            return;
        }
        if self.is_own(path, true) {
            self.skip(&mut report.skipped.protected, path);
            return;
        }
        if excludes.path(path) {
            self.skip(&mut report.skipped.excluded, path);
            return;
        }
        if self.is_recent_now(path) {
            self.skip(&mut report.skipped.recent, path);
            return;
        }
        self.push(
            report,
            Target::Folder {
                path: path.to_path_buf(),
            },
        );
    }
}

/// `p` is `q` or below it (both folded).
pub(crate) fn under(p: &str, q: &str) -> bool {
    let q = q.trim_end_matches('\\');
    p == q || (p.starts_with(q) && p[q.len()..].starts_with('\\'))
}

fn compile(rule: &FileRule) -> Result<Compiled, String> {
    let one = |r: &Option<String>| -> Result<Option<Regex>, String> {
        r.as_deref()
            .map(|r| Regex::new(r).map_err(|e| format!("regular expression {r}: {e}")))
            .transpose()
    };
    Ok(Compiled {
        regex: one(&rule.filter.regex)?,
        nregex: one(&rule.filter.nregex)?,
        wholeregex: one(&rule.filter.wholeregex)?,
        nwholeregex: one(&rule.filter.nwholeregex)?,
    })
}

impl Compiled {
    fn accepts(&self, name: &str, path: &Path) -> bool {
        let whole = path.to_string_lossy();
        self.regex.as_ref().is_none_or(|r| r.is_match(name))
            && self.nregex.as_ref().is_none_or(|r| !r.is_match(name))
            && self.wholeregex.as_ref().is_none_or(|r| r.is_match(&whole))
            && self
                .nwholeregex
                .as_ref()
                .is_none_or(|r| !r.is_match(&whole))
    }
}

/// Whether each item's application is there (see [`crate::detected`]), within one shared
/// budget: `None` for the items not checked once the limits ran out.
pub fn detect_all(
    items: &[&Item],
    env: &Env,
    registry: &dyn RegistryView,
    limits: &Limits,
) -> Vec<Option<bool>> {
    let mut walk = Walk::new(env, *limits, None);
    items
        .iter()
        .map(|item| {
            if walk.over() {
                return None;
            }
            let found = item.detect.is_empty()
                || item.detect.iter().any(|d| match d {
                    Detect::RegistryKey(key) => registry.key_exists(key),
                    Detect::Special(_) => true,
                    Detect::Path(path) => exists(&mut walk, path),
                });
            // A check cut short by the limits is not an answer.
            (!walk.over() || found).then_some(found)
        })
        .collect()
}

impl<'a> Walk<'a> {
    fn new(env: &'a Env, limits: Limits, own: Option<Settled>) -> Walk<'a> {
        Walk {
            env,
            disk: Disk::default(),
            limits,
            own,
            start: Instant::now(),
            entries: 0,
            targets: 0,
            stopped: None,
            progress: None,
            counted: Paths::default(),
            listed: Paths::default(),
            skipped_at: HashSet::new(),
            settled: None,
            only_dead_shortcuts: false,
            seen: HashMap::new(),
            drives: Vec::new(),
        }
    }
}

/// The files and folders whose presence says `item`'s application is there: its `DetectFile`
/// paths that exist, wildcards resolved, found the same careful way as [`detect_all`] (without
/// following reparse points), within `limits`; the first match of each, at most `max`. None for
/// an item detected by a registry key or a named check only. Where the application's own icon is
/// looked for starts from these.
pub fn detected_paths(item: &Item, env: &Env, limits: &Limits, max: usize) -> Vec<PathBuf> {
    let mut walk = Walk::new(env, *limits, None);
    item.detect
        .iter()
        .filter_map(|d| match d {
            Detect::Path(path) if !walk.over() => first_match(&mut walk, path),
            _ => None,
        })
        .take(max)
        .collect()
}

/// Whether a Winapp2 path pattern (`DetectFile`) names a file or folder that exists, found
/// without following reparse points.
fn exists(walk: &mut Walk, path: &str) -> bool {
    first_match(walk, path).is_some()
}

/// The first file or folder a Winapp2 path pattern (`DetectFile`) names that exists, found
/// without following reparse points.
fn first_match(walk: &mut Walk, path: &str) -> Option<PathBuf> {
    let Ok(patterns) = pattern::expand(path, walk.env, Dialect::Winapp2) else {
        return None;
    };
    let mut scratch = ItemReport::default();
    patterns.into_iter().find_map(|mut p| {
        let last = p.names.pop()?;
        walk.folders(&p, &mut scratch)
            .into_iter()
            .find_map(|dir| match last.as_literal() {
                Some(name) => {
                    let at = dir.join(name);
                    matches!(walk.disk.kind_at(&at), Some(Kind::File(_) | Kind::Folder))
                        .then_some(at)
                }
                None => walk.disk.read_dir(&dir).ok()?.flatten().find_map(|e| {
                    (last.matches(&e.file_name().to_string_lossy())
                        && e.metadata()
                            .is_ok_and(|m| !matches!(kind_of(&m), Kind::Reparse)))
                    .then(|| e.path())
                }),
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drive that stores no dates gives Windows' zero, 1601: unknown, never old.
    #[test]
    fn a_date_at_windows_zero_is_unknown() {
        let zero = SystemTime::UNIX_EPOCH - BEFORE_UNIX;
        let day = |n: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(n * 86_400);
        assert_eq!(later(day(3), day(5)), Some(day(5)));
        assert_eq!(later(day(5), day(3)), Some(day(5)));
        assert_eq!(later(zero, day(3)), None);
        assert_eq!(later(day(3), zero), None);
        assert_eq!(later(zero, zero), None);
        // And what is unknown stays.
        let env = Env::new();
        let mut walk = Walk::new(&env, Limits::default(), None);
        walk.settled = Some(day(10));
        assert!(walk.is_recent(later(zero, day(3))));
        assert!(!walk.is_recent(later(day(3), day(3))));
    }

    /// Only what is missing or a folder is surely no file; a path Windows refuses to look at isn't.
    #[test]
    fn what_cannot_be_looked_at_may_be_a_file() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("folder")).unwrap();
        fs::write(dir.path().join("file"), "").unwrap();
        let may = |name: &str| Disk::default().may_be_file(&dir.path().join(name));
        assert!(may("file"));
        #[cfg(windows)]
        assert!(may("refused?"));
        assert!(!may("folder"));
        assert!(!may("missing"));
        assert!(!may(r"missing\file"));
    }

    /// A letter that stands for a folder of another drive: nothing is listed through it. (The
    /// letter is made up: `subst` would add one to the whole account.)
    #[test]
    fn nothing_is_listed_through_a_letter_for_another_folder() {
        let root = Path::new(r"Q:\");
        assert!(matches!(
            Drive::of(root, Path::new(r"C:\Apps\MisterCleaner")),
            Drive::Elsewhere
        ));
        assert!(matches!(Drive::of(root, Path::new(r"q:\")), Drive::Itself));

        let dir = tempfile::tempdir().unwrap();
        let real = real_path(dir.path()).unwrap();
        fs::create_dir(real.join("App")).unwrap();
        let env = Env::new().with("AppData", real.display().to_string());
        let pattern = &pattern::expand(r"%AppData%\App", &env, Dialect::Winapp2).unwrap()[0];
        let mut walk = Walk::new(&env, Limits::default(), None);
        let mut report = ItemReport::default();
        assert_eq!(walk.folders(pattern, &mut report), [real.join("App")]);
        walk.drives = vec![(pattern.drive.clone(), Drive::Elsewhere)];
        assert_eq!(walk.folders(pattern, &mut report), [] as [PathBuf; 0]);
        assert_eq!(report.skipped.reparse_points, 1);
    }

    #[test]
    fn a_real_path_must_stay_in_its_folder() {
        assert!(is_child_of(Path::new(r"C:\Data"), Path::new(r"C:\")));
        assert!(is_child_of(
            Path::new(r"C:\Data\A\Local"),
            Path::new(r"c:\data\a")
        ));
        assert!(is_child_of(
            Path::new(r"C:\Data\A\Local"),
            Path::new(r"C:\Data\A\")
        ));
        // A folder that resolved somewhere else (a swapped-in link, a drive in the name).
        assert!(!is_child_of(
            Path::new(r"C:\Windows"),
            Path::new(r"C:\Data\A\Local\App")
        ));
        assert!(!is_child_of(
            Path::new(r"C:\Data\A\Local\App\Sub"),
            Path::new(r"C:\Data\A")
        ));
        assert!(!is_child_of(Path::new(r"D:\Data"), Path::new(r"C:\")));
        assert!(!is_child_of(Path::new(r"C:\"), Path::new(r"C:\")));
    }
}
