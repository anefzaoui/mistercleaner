//! Analyze: what the selected items would clean, found without changing anything.
//!
//! The walk's promises:
//! - it never follows a reparse point (a junction, a symbolic link, a mount point; also cloud
//!   placeholders and other reparse files): it neither enters nor lists one, and counts it;
//! - it never leaves the folders an item declares: it only goes down from them, through what it
//!   listed itself, and refuses `.` and `..` names;
//! - it never lists anything in or above a protected folder (Mister Cleaner's own);
//! - it stops at the [`Limits`] (entries looked at, targets listed, depth, time) and says so.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use regex::Regex;

use crate::env::Env;
use crate::model::{EntryKind, Exclude, FileRule, FolderPolicy, Item, Rule};
use crate::pattern::{self, Dialect, Glob, PathPattern};
use crate::registry::{RegKey, RegistryView};

/// One thing to clean: the hand-over to the change engine, which backs it up and applies it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// Delete the file, or with `truncate` empty it. `size` is its size when Analyze saw it.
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
    /// Folder entries looked at, across every item.
    pub max_entries: u64,
    /// Targets listed, across every item.
    pub max_targets: usize,
    /// Folders below an item's folder.
    pub max_depth: usize,
    /// Wall time.
    pub max_time: Duration,
}

impl Default for Limits {
    fn default() -> Limits {
        Limits {
            max_entries: 2_000_000,
            max_targets: 500_000,
            max_depth: 64,
            max_time: Duration::from_secs(120),
        }
    }
}

/// Which limit stopped Analyze.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stopped {
    Entries,
    Targets,
    Time,
}

#[derive(Clone, Debug, Default)]
pub struct Options {
    /// Folders never listed nor entered, nor removed as an emptied parent: Mister Cleaner's own
    /// (its program and data folders, its backups).
    pub protected: Vec<PathBuf>,
    pub limits: Limits,
}

/// What was left out, and why.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Skipped {
    pub reparse_points: u64,
    pub protected: u64,
    pub excluded: u64,
    /// Folders or entries that could not be read (no access, gone meanwhile).
    pub unreadable: u64,
    /// Folders deeper than [`Limits::max_depth`].
    pub too_deep: u64,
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
}

#[derive(Clone, Debug, Default)]
pub struct Analysis {
    pub items: Vec<ItemReport>,
    pub stopped: Option<Stopped>,
    pub entries_seen: u64,
}

impl Analysis {
    pub fn bytes(&self) -> u64 {
        self.items.iter().map(|i| i.bytes).sum()
    }

    pub fn files(&self) -> u64 {
        self.items.iter().map(|i| i.files).sum()
    }

    /// Every target once, in the order to apply them: files, then folders deepest first, then
    /// registry values, then keys.
    pub fn plan(&self) -> Vec<Target> {
        let mut seen = HashSet::new();
        let mut out: Vec<Target> = self
            .items
            .iter()
            .flat_map(|i| i.targets.iter())
            .filter(|t| seen.insert(identity(t)))
            .cloned()
            .collect();
        out.sort_by_key(|t| match t {
            Target::File { .. } => (0, 0),
            Target::Folder { path } => (1, usize::MAX - path.components().count()),
            Target::RegistryValue { .. } => (2, 0),
            Target::RegistryKey { .. } => (3, 0),
        });
        out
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

fn fold_path(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").to_lowercase()
}

/// Lists what `items` would clean. Reads folders and asks `registry`; changes nothing.
pub fn analyze(
    items: &[&Item],
    env: &Env,
    registry: &dyn RegistryView,
    options: &Options,
) -> Analysis {
    let mut walk = Walk {
        env,
        limits: options.limits,
        protected: options.protected.iter().map(|p| fold_path(p)).collect(),
        start: Instant::now(),
        entries: 0,
        targets: 0,
        stopped: None,
        counted: HashSet::new(),
    };
    let mut out = Analysis::default();
    for item in items {
        let mut report = ItemReport {
            item: item.id.clone(),
            ..ItemReport::default()
        };
        let excludes = Excludes::new(item, env, &mut report);
        for rule in &item.rules {
            if walk.stopped.is_some() {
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
                Rule::InFile { command, path } => report.in_file.push(format!("{command}: {path}")),
            }
        }
        out.items.push(report);
    }
    out.stopped = walk.stopped;
    out.entries_seen = walk.entries;
    out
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
    let target = match value {
        Some(name) if registry.value_exists(key, name) => Target::RegistryValue {
            key: key.clone(),
            name: name.to_string(),
        },
        None if registry.key_exists(key) => Target::RegistryKey { key: key.clone() },
        _ => return,
    };
    walk.push(report, target);
}

/// An item's exclusions, expanded.
struct Excludes {
    files: Vec<(PathPattern, Vec<Glob>)>,
    trees: Vec<(PathPattern, Vec<Glob>)>,
    registry: Vec<(RegKey, Option<String>)>,
}

impl Excludes {
    fn new(item: &Item, env: &Env, report: &mut ItemReport) -> Excludes {
        let mut x = Excludes {
            files: Vec::new(),
            trees: Vec::new(),
            registry: Vec::new(),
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
                        if tree {
                            x.trees.push((p, names.clone()));
                        } else {
                            x.files.push((p, names.clone()));
                        }
                    }
                }
                Err(e) => report.unresolved.push(format!("exclude: {e}")),
            }
        }
        x
    }

    fn path(&self, path: &Path) -> bool {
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

struct Walk<'a> {
    env: &'a Env,
    limits: Limits,
    protected: Vec<String>,
    start: Instant,
    entries: u64,
    targets: usize,
    stopped: Option<Stopped>,
    /// Files already counted in an earlier item's bytes.
    counted: HashSet<String>,
}

struct Compiled {
    regex: Option<Regex>,
    nregex: Option<Regex>,
    wholeregex: Option<Regex>,
    nwholeregex: Option<Regex>,
}

/// What a folder entry is, read without following it.
enum Kind {
    File(u64),
    Folder,
    Reparse,
}

fn kind_of(meta: &fs::Metadata) -> Kind {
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

/// Reads what `path` is without following it (a junction or link is reported as such).
fn kind_at(path: &Path) -> Option<Kind> {
    fs::symlink_metadata(path).ok().map(|m| kind_of(&m))
}

impl Walk<'_> {
    fn over(&mut self) -> bool {
        if self.stopped.is_none() {
            if self.entries >= self.limits.max_entries {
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
            if self.counted.insert(fold_path(path)) {
                report.bytes += size;
            }
        }
        self.targets += 1;
        report.targets.push(target);
    }

    /// Whether `path` is protected, or (`or_above`) holds a protected folder.
    fn is_protected(&self, path: &Path, or_above: bool) -> bool {
        let p = fold_path(path);
        self.protected
            .iter()
            .any(|q| under(&p, q) || (or_above && under(q, &p)))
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
                self.in_folder(&folder, 0, rule, &names, &compiled, excludes, report);
                if rule.folders == FolderPolicy::SubfoldersAndSelf {
                    self.folder_target(&folder, rule, &compiled, excludes, report);
                }
            }
        }
    }

    /// The folders a pattern matches, found by listing from its drive down; never through a
    /// reparse point, never into a protected folder.
    fn folders(&mut self, p: &PathPattern, report: &mut ItemReport) -> Vec<PathBuf> {
        let mut current = vec![PathBuf::from(format!("{}\\", p.drive))];
        for glob in &p.names {
            let mut next = Vec::new();
            for dir in current {
                if self.over() {
                    return Vec::new();
                }
                match glob.as_literal() {
                    Some(name) => {
                        let path = dir.join(name);
                        self.entries += 1;
                        match kind_at(&path) {
                            Some(Kind::Folder) if self.is_protected(&path, false) => {
                                report.skipped.protected += 1
                            }
                            Some(Kind::Folder) => next.push(path),
                            Some(Kind::Reparse) => report.skipped.reparse_points += 1,
                            _ => {}
                        }
                    }
                    _ => {
                        let Ok(read) = fs::read_dir(&dir) else {
                            report.skipped.unreadable += 1;
                            continue;
                        };
                        for entry in read {
                            if self.over() {
                                break;
                            }
                            self.entries += 1;
                            let Ok(entry) = entry else {
                                report.skipped.unreadable += 1;
                                continue;
                            };
                            let name = entry.file_name().to_string_lossy().into_owned();
                            if !glob.matches(&name) {
                                continue;
                            }
                            match entry.metadata().map(|m| kind_of(&m)) {
                                Ok(Kind::Folder) if self.is_protected(&entry.path(), false) => {
                                    report.skipped.protected += 1
                                }
                                Ok(Kind::Folder) => next.push(entry.path()),
                                Ok(Kind::Reparse) => report.skipped.reparse_points += 1,
                                Ok(Kind::File(_)) => {}
                                Err(_) => report.skipped.unreadable += 1,
                            }
                        }
                    }
                }
            }
            current = next;
        }
        current
    }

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
    ) {
        let Ok(read) = fs::read_dir(folder) else {
            report.skipped.unreadable += 1;
            return;
        };
        let mut entries: Vec<(PathBuf, String, Result<Kind, ()>)> = Vec::new();
        for entry in read {
            if self.over() {
                return;
            }
            self.entries += 1;
            match entry {
                Ok(e) => entries.push((
                    e.path(),
                    e.file_name().to_string_lossy().into_owned(),
                    e.metadata().map(|m| kind_of(&m)).map_err(|_| ()),
                )),
                Err(_) => report.skipped.unreadable += 1,
            }
        }
        // A stable order, so two runs list the same targets in the same order.
        entries.sort_by_key(|a| a.1.to_lowercase());
        let name_ok = |name: &str| names.is_empty() || names.iter().any(|g| g.matches(name));
        for (path, name, kind) in entries {
            if self.over() {
                return;
            }
            debug_assert!(path.starts_with(folder));
            match kind {
                Err(()) => report.skipped.unreadable += 1,
                Ok(Kind::Reparse) => report.skipped.reparse_points += 1,
                Ok(_) if self.is_protected(&path, false) => report.skipped.protected += 1,
                Ok(Kind::File(size)) => {
                    if !name_ok(&name) || rule.only == Some(EntryKind::Folder) {
                        continue;
                    }
                    if !compiled.accepts(&name, &path) {
                        continue;
                    }
                    if excludes.path(&path) {
                        report.skipped.excluded += 1;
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
                            report.skipped.too_deep += 1;
                            continue;
                        }
                        self.in_folder(&path, depth + 1, rule, names, compiled, excludes, report);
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
        if self.is_protected(path, true) {
            report.skipped.protected += 1;
            return;
        }
        if excludes.path(path) {
            report.skipped.excluded += 1;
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
fn under(p: &str, q: &str) -> bool {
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

/// Whether a Winapp2 path pattern (`DetectFile`) names a file or folder that exists, found
/// without following reparse points.
pub(crate) fn exists(path: &str, env: &Env) -> bool {
    let Ok(patterns) = pattern::expand(path, env, Dialect::Winapp2) else {
        return false;
    };
    let mut walk = Walk {
        env,
        limits: Limits::default(),
        protected: Vec::new(),
        start: Instant::now(),
        entries: 0,
        targets: 0,
        stopped: None,
        counted: HashSet::new(),
    };
    let mut scratch = ItemReport::default();
    patterns.into_iter().any(|mut p| {
        let Some(last) = p.names.pop() else {
            return false;
        };
        walk.folders(&p, &mut scratch)
            .into_iter()
            .any(|dir| match last.as_literal() {
                Some(name) => {
                    matches!(kind_at(&dir.join(name)), Some(Kind::File(_) | Kind::Folder))
                }
                None => fs::read_dir(&dir).is_ok_and(|read| {
                    read.flatten().any(|e| {
                        last.matches(&e.file_name().to_string_lossy())
                            && e.metadata()
                                .is_ok_and(|m| !matches!(kind_of(&m), Kind::Reparse))
                    })
                }),
            })
    })
}
