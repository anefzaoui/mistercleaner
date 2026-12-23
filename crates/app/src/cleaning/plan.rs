//! What a clean would change (#19): from what Analyze listed for the ticked items to the change
//! engine's changes, in their order, and what stays and why. It changes nothing and doesn't know the
//! engine: that runs exactly this plan, or nothing.
//!
//! - Files that are one database go together or stay together ([`Together`]), whichever items list
//!   them.
//! - An item's own exclusions count for its own files: another ticked item may take the same file.
//!   The person's exclusions count for all.
//! - What an item of an open program lists stays, also when another ticked item lists it.
//! - A list that Analyze didn't finish is never said to be the whole ([`CleanPlan::cut_short`]).

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use mcl_changes::{Change, Exclusions, RegKey as EngineKey, RegRoot};
use mcl_cleaners::sets::{self, Contents, Group, Set};
use mcl_cleaners::{
    Analysis, Env, Excludes, Hive, Item, NotProtected, OwnFiles, RegKey, RegistryView, Stopped,
    Target, fold_path, real_path,
};

/// What a plan is made from.
pub struct Ask<'a> {
    /// The ticked items, as Analyze was given them.
    pub items: &'a [&'a Item],
    pub analysis: &'a Analysis,
    pub env: &'a Env,
    pub registry: &'a dyn RegistryView,
    /// The items, by their place in `items`, whose program runs.
    pub open: &'a HashSet<usize>,
    /// What the person excluded.
    pub excluded: &'a Exclusions,
    pub contents: &'a dyn Contents,
    /// Asked on the way: once it says yes, there is no plan.
    pub stop: &'a dyn Fn() -> bool,
    pub now: SystemTime,
}

/// Why there is no plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotPlanned {
    /// The person stopped it, or stopped Analyze.
    Stopped,
    /// Mister Cleaner's own files can't be told from others.
    NotProtected(NotProtected),
    /// Analyze looked at other items than these.
    OtherItems,
}

/// What a clean would change. Everything is said with the item it belongs to, by its place in
/// [`Ask::items`]: of several that list the same file, the first that may take it.
#[derive(Clone, Debug)]
pub struct CleanPlan {
    /// In this order: files, item by item and a set's next to each other; folders, the deepest
    /// first; registry values; keys. The first has the number 1.
    pub changes: Vec<(Change, usize)>,
    pub sets: Vec<Together>,
    /// What Analyze listed and what stays.
    pub stays: Vec<Stay>,
    /// Items that nothing is taken for.
    pub refused: Vec<(usize, Refused)>,
    /// Mister Cleaner's own folders and those of other copies, whole: the engine protects them too.
    pub own: Vec<PathBuf>,
    /// Why Analyze ended early, if it did: then there may be more than this plan has.
    pub cut_short: Option<Stopped>,
}

/// What has to hold right before the first file of a set moves.
#[derive(Clone)]
pub struct Together {
    /// The set's changes, by their numbers.
    pub first: u32,
    pub last: u32,
    /// Held without sharing until the last file has moved, where they are there; never made.
    pub locks: Vec<PathBuf>,
    /// Where files can be that came since; with `true`, in its subfolders too.
    pub folders: Vec<(PathBuf, bool)>,
    /// Whether what is found there belongs to the set ([`Set::claims`]): one that isn't among its
    /// changes means that the set stays.
    pub claims: Arc<dyn Fn(&Path) -> bool + Send + Sync>,
}

impl fmt::Debug for Together {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Together")
            .field("first", &self.first)
            .field("last", &self.last)
            .field("locks", &self.locks)
            .field("folders", &self.folders)
            .finish_non_exhaustive()
    }
}

/// Something listed that isn't touched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stay {
    pub item: usize,
    pub target: Target,
    pub why: Why,
}

/// Why something listed stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    /// It is Mister Cleaner's own, or may be.
    Own,
    /// The program of an item that lists it runs.
    Open,
    /// The person or its item excludes it.
    Excluded,
    /// Nobody has read yet what its item deletes ([`Item::unread`]).
    Unread,
    /// Its item wants the file emptied, not deleted, which isn't done yet.
    Emptied,
    /// It isn't in a folder that its item names.
    NoFolder,
    /// Something in this folder or key stays.
    Holds,
    /// Its database stays, or it can't be told what belongs to it.
    Set(sets::Why),
}

/// Why nothing is taken for an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Nobody has read yet what it deletes.
    Unread,
    /// What it excludes can't be placed on this computer, each with the reason.
    Exclusions(Vec<String>),
}

/// Makes the plan. Files are opened only by [`Ask::contents`].
pub fn plan(ask: &Ask) -> Result<CleanPlan, NotPlanned> {
    let reports = &ask.analysis.items;
    let same = reports
        .iter()
        .map(|r| &r.item)
        .eq(ask.items.iter().map(|i| &i.id));
    if !same {
        return Err(NotPlanned::OtherItems);
    }
    if (ask.stop)() || ask.analysis.stopped == Some(Stopped::Cancelled) {
        return Err(NotPlanned::Stopped);
    }
    let checked = ask
        .analysis
        .plan(ask.registry)
        .map_err(NotPlanned::NotProtected)?;
    let own = ask.analysis.own_files().map_err(NotPlanned::NotProtected)?;
    let mut refused = Vec::new();
    let may: Vec<May> = (0..ask.items.len())
        .map(|n| match May::of(ask, n) {
            Ok(may) => may,
            Err(why) => {
                refused.push((n, why));
                May::No
            }
        })
        .collect();
    let paths = &ask.excluded.paths;
    let real = paths.iter().filter_map(|path| real_path(path));
    let excluded = paths.iter().cloned().chain(real);
    let excluded = excluded.map(|path| fold_path(&path)).collect();
    let mut planner = Planner {
        ask,
        may,
        own,
        listed: HashMap::new(),
        excluded,
        near: HashMap::new(),
        changes: Vec::new(),
        sets: Vec::new(),
        stays: Vec::new(),
    };
    planner.decide(&checked.targets, &checked.left_out);
    planner.files(&checked.targets)?;
    planner.folders(&checked.targets);
    planner.registry(&checked.targets);
    // Last, those that are Mister Cleaner's own: they aren't among the targets.
    for target in &checked.left_out {
        planner.stay_as_decided(target);
    }
    if (ask.stop)() {
        return Err(NotPlanned::Stopped);
    }
    Ok(CleanPlan {
        changes: planner.changes,
        sets: planner.sets,
        stays: planner.stays,
        refused,
        own: checked.own,
        cut_short: ask.analysis.stopped,
    })
}

/// Whether an item's files may go.
enum May {
    /// All but those.
    Yes(Excludes),
    Open,
    No,
}

impl May {
    fn of(ask: &Ask, n: usize) -> Result<May, Refused> {
        if ask.items[n].unread {
            return Err(Refused::Unread);
        }
        let excludes = Excludes::of(ask.items[n], ask.env).map_err(Refused::Exclusions)?;
        Ok(match ask.open.contains(&n) {
            true => May::Open,
            false => May::Yes(excludes),
        })
    }
}

/// A target as it is compared.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Name {
    File(String),
    Folder(String),
    Value(String, String),
    Key(String),
}

impl Name {
    fn of(target: &Target) -> Name {
        match target {
            Target::File { path, .. } => Name::File(fold_path(path)),
            Target::Folder { path } => Name::Folder(fold_path(path)),
            Target::RegistryValue { key, name } => Name::Value(fold_key(key), name.to_lowercase()),
            Target::RegistryKey { key } => Name::Key(fold_key(key)),
        }
    }
}

/// What is decided of a target by itself.
struct Decided {
    item: usize,
    /// The folder its item names, for a file or folder.
    fate: Result<PathBuf, Why>,
}

/// Files that go next to each other: one, or a set.
struct Block {
    item: usize,
    changes: Vec<(Change, usize)>,
    set: Option<Set>,
}

struct Planner<'a> {
    ask: &'a Ask<'a>,
    may: Vec<May>,
    own: OwnFiles,
    listed: HashMap<Name, Decided>,
    /// What the person excluded, as it is spelled and as it really is.
    excluded: Vec<String>,
    /// The items with a file that may go in a folder, by the folder.
    near: HashMap<String, Vec<usize>>,
    changes: Vec<(Change, usize)>,
    sets: Vec<Together>,
    stays: Vec<Stay>,
}

impl Planner<'_> {
    /// Decides on every target by itself.
    fn decide(&mut self, targets: &[Target], own: &[Target]) {
        let mut by: HashMap<Name, Vec<usize>> = HashMap::new();
        for (n, report) in self.ask.analysis.items.iter().enumerate() {
            for target in &report.targets {
                let items = by.entry(Name::of(target)).or_default();
                if items.last() != Some(&n) {
                    items.push(n);
                }
            }
        }
        let roots: Vec<HashMap<String, &PathBuf>> = self
            .ask
            .analysis
            .items
            .iter()
            .map(|r| r.roots.iter().map(|p| (fold_path(p), p)).collect())
            .collect();
        for target in targets {
            let name = Name::of(target);
            let decided = self.decide_one(target, &name, &by[&name], &roots);
            if let (Target::File { path, .. }, Ok(_)) = (target, &decided.fate) {
                let near = self.near.entry(folder_of(path)).or_default();
                for n in &by[&name] {
                    if matches!(self.may[*n], May::Yes(_)) && !near.contains(n) {
                        near.push(*n);
                    }
                }
            }
            self.listed.insert(name, decided);
        }
        for target in own {
            let name = Name::of(target);
            let item = by[&name][0];
            let fate = Err(Why::Own);
            self.listed.insert(name, Decided { item, fate });
        }
    }

    fn decide_one(
        &self,
        target: &Target,
        name: &Name,
        by: &[usize],
        roots: &[HashMap<String, &PathBuf>],
    ) -> Decided {
        let stays = |item: usize, why: Why| Decided {
            item,
            fate: Err(why),
        };
        if let Some(open) = by.iter().find(|n| matches!(self.may[**n], May::Open)) {
            return stays(*open, Why::Open);
        }
        let mut keeps = None;
        let mut takes = None;
        for n in by {
            match &self.may[*n] {
                May::Yes(excludes) if excluded_by(excludes, target) => keeps = keeps.or(Some(*n)),
                May::Yes(_) => takes = takes.or(Some(*n)),
                May::Open | May::No => {}
            }
        }
        let Some(item) = takes else {
            return match keeps {
                Some(n) => stays(n, Why::Excluded),
                // Of the refused ones only one that nobody has read lists anything.
                None => stays(by[0], Why::Unread),
            };
        };
        if self.person_excludes(target) {
            return stays(item, Why::Excluded);
        }
        let path = match name {
            Name::File(path) | Name::Folder(path) => path,
            Name::Value(..) | Name::Key(_) => {
                let fate = Ok(PathBuf::new());
                return Decided { item, fate };
            }
        };
        if matches!(target, Target::File { truncate: true, .. }) {
            return stays(item, Why::Emptied);
        }
        // The nearest one, so that the engine is held to as little as possible.
        let mut above = Path::new(path).ancestors();
        let root = above.find_map(|at| roots[item].get(at.to_str()?));
        match root {
            Some(root) => Decided {
                item,
                fate: Ok((*root).clone()),
            },
            None => stays(item, Why::NoFolder),
        }
    }

    /// Whether the person excluded it, something above it, or for a folder or key something in it.
    fn person_excludes(&self, target: &Target) -> bool {
        let paths = &self.excluded;
        let keys = &self.ask.excluded.keys;
        match target {
            Target::File { path, .. } => {
                let path = fold_path(path);
                paths.iter().any(|x| within(&path, x))
            }
            Target::Folder { path } => {
                let path = fold_path(path);
                paths.iter().any(|x| within(&path, x) || within(x, &path))
            }
            Target::RegistryValue { key, .. } => {
                let key = engine_key(key);
                keys.iter().any(|x| key.is_within(x))
            }
            Target::RegistryKey { key } => {
                let key = engine_key(key);
                keys.iter().any(|x| key.is_within(x) || x.is_within(&key))
            }
        }
    }

    /// Whether a file has to stay, whatever it belongs to: asked of files nobody listed too, which
    /// would go because a listed one does. For those the items count that take something in the
    /// same folder.
    fn keeps(&self, path: &Path) -> bool {
        let folded = fold_path(path);
        match self
            .listed
            .get(&Name::File(folded.clone()))
            .map(|d| &d.fate)
        {
            Some(Ok(_)) => return false,
            // As if its item weren't ticked.
            Some(Err(Why::Unread)) | None => {}
            Some(Err(_)) => return true,
        }
        if self.excluded.iter().any(|x| within(&folded, x)) || self.own.may_hold(path) {
            return true;
        }
        let Some(near) = self.near.get(&folder_of(path)) else {
            return true;
        };
        near.iter().any(|n| {
            let excludes = match &self.may[*n] {
                May::Yes(excludes) => excludes.keeps(path),
                May::Open | May::No => true,
            };
            excludes || self.ask.items[*n].is_too_recent(path, self.ask.now)
        })
    }

    /// The files, sorted into what goes together.
    fn files(&mut self, targets: &[Target]) -> Result<(), NotPlanned> {
        let mut listed = Vec::new();
        let mut sizes: HashMap<String, &Target> = HashMap::new();
        for target in targets {
            let Target::File { path, .. } = target else {
                continue;
            };
            sizes.insert(fold_path(path), target);
            match self.listed[&Name::of(target)].fate {
                Ok(_) => listed.push(path.clone()),
                Err(_) => self.stay_as_decided(target),
            }
        }
        let stopped = Cell::new(false);
        let groups = sets::group(
            &listed,
            &|path| {
                stopped.set(stopped.get() || (self.ask.stop)());
                stopped.get() || self.keeps(path)
            },
            self.ask.contents,
        );
        // What was sorted after a stop isn't to be used.
        if stopped.get() || (self.ask.stop)() {
            return Err(NotPlanned::Stopped);
        }
        let mut blocks = Vec::new();
        for group in groups {
            match group {
                Group::Single(path) => match self.block(&[path], None) {
                    Ok(block) => blocks.push(block),
                    Err(files) => self.stay_all(&files, Why::NoFolder, &sizes),
                },
                Group::Set(set) => match self.block(&set.files.clone(), Some(set)) {
                    Ok(block) => blocks.push(block),
                    Err(files) => self.stay_all(&files, Why::NoFolder, &sizes),
                },
                Group::Stays { files, why } => self.stay_all(&files, Why::Set(why), &sizes),
            }
        }
        // Item by item, as the page names the one being cleaned.
        blocks.sort_by_key(|b| b.item);
        for block in blocks {
            let first = self.changes.len() as u32 + 1;
            self.changes.extend(block.changes);
            if let Some(set) = block.set {
                self.sets.push(Together {
                    first,
                    last: self.changes.len() as u32,
                    locks: set.locks.clone(),
                    folders: set.folders(),
                    claims: Arc::new(move |path| set.claims(path)),
                });
            }
        }
        Ok(())
    }

    /// The changes for files that go together: each belongs to the item that takes it, and one that
    /// nobody listed to the item of the first that is listed. Or the files again, when one isn't in
    /// a folder that its item names.
    fn block(&self, files: &[PathBuf], set: Option<Set>) -> Result<Block, Vec<PathBuf>> {
        let decided = |path: &PathBuf| {
            let decided = self.listed.get(&Name::File(fold_path(path)))?;
            Some((decided.item, decided.fate.as_ref().ok()?))
        };
        let Some((item, lead)) = files.iter().find_map(decided) else {
            return Err(files.to_vec());
        };
        let mut changes = Vec::new();
        for path in files {
            let (n, root) = decided(path).unwrap_or((item, lead));
            if !within(&fold_path(path), &fold_path(root)) {
                return Err(files.to_vec());
            }
            let change = Change::Clean {
                path: path.clone(),
                root: root.clone(),
            };
            changes.push((change, n));
        }
        Ok(Block { item, changes, set })
    }

    /// Folders go only when they are empty by then: one with something in it that is known to stay
    /// isn't tried.
    fn folders(&mut self, targets: &[Target]) {
        let mut holding = HashSet::new();
        for stay in &self.stays {
            if let Target::File { path, .. } | Target::Folder { path } = &stay.target {
                hold(&mut holding, path);
            }
        }
        // The deepest first, as `Analysis::plan` has them.
        for target in targets {
            let Target::Folder { path } = target else {
                continue;
            };
            let Decided { item, fate } = &self.listed[&Name::of(target)];
            let fate = match holding.contains(&fold_path(path)) {
                true if fate.is_ok() => Err(Why::Holds),
                _ => fate.clone(),
            };
            match fate {
                Ok(root) => self.changes.push((
                    Change::RemoveEmptyFolder {
                        path: path.clone(),
                        root: Some(root),
                    },
                    *item,
                )),
                Err(why) => {
                    hold(&mut holding, path);
                    self.stays.push(Stay {
                        item: *item,
                        target: target.clone(),
                        why,
                    });
                }
            }
        }
    }

    /// Values, then keys. A key goes with everything in it: not when something in it stays, and
    /// what is in it isn't changed by itself.
    fn registry(&mut self, targets: &[Target]) {
        let key_of = |name: &Name| match name {
            Name::Value(key, _) | Name::Key(key) => Some(key.clone()),
            Name::File(_) | Name::Folder(_) => None,
        };
        let staying: Vec<String> = self
            .listed
            .iter()
            .filter(|(_, decided)| decided.fate.is_err())
            .filter_map(|(name, _)| key_of(name))
            .collect();
        let mut whole: Vec<String> = Vec::new();
        let is_key = |t: &&Target| matches!(t, Target::RegistryKey { .. });
        for target in targets.iter().filter(is_key) {
            let name = Name::of(target);
            let (Name::Key(key), Ok(_)) = (&name, &self.listed[&name].fate) else {
                continue;
            };
            match staying.iter().any(|s| within(s, key)) {
                true => {
                    self.listed.get_mut(&name).expect("listed").fate = Err(Why::Holds);
                }
                false => whole.push(key.clone()),
            }
        }
        for target in targets {
            let name = Name::of(target);
            let Some(at) = key_of(&name) else {
                continue;
            };
            let decided = &self.listed[&name];
            if decided.fate.is_err() {
                self.stay_as_decided(target);
                continue;
            }
            let goes_along = whole.iter().any(|key| match target {
                Target::RegistryKey { .. } => at != *key && within(&at, key),
                _ => within(&at, key),
            });
            if goes_along {
                continue;
            }
            let change = match target {
                Target::RegistryValue { key, name } => Change::DeleteValue {
                    key: engine_key(key),
                    name: name.clone(),
                },
                Target::RegistryKey { key } => Change::DeleteKey {
                    key: engine_key(key),
                },
                Target::File { .. } | Target::Folder { .. } => continue,
            };
            self.changes.push((change, decided.item));
        }
    }

    fn stay_as_decided(&mut self, target: &Target) {
        if let Decided {
            item,
            fate: Err(why),
        } = &self.listed[&Name::of(target)]
        {
            self.stays.push(Stay {
                item: *item,
                target: target.clone(),
                why: *why,
            });
        }
    }

    /// Of `files`, those that were listed: the others are nothing the person was told of.
    fn stay_all(&mut self, files: &[PathBuf], why: Why, targets: &HashMap<String, &Target>) {
        for path in files {
            let path = fold_path(path);
            let Some(target) = targets.get(&path) else {
                continue;
            };
            let item = self.listed[&Name::File(path)].item;
            self.stays.push(Stay {
                item,
                target: (*target).clone(),
                why,
            });
        }
    }
}

/// Notes every folder above `path`: each holds something that stays.
fn hold(holding: &mut HashSet<String>, path: &Path) {
    for above in path.ancestors().skip(1) {
        if !holding.insert(fold_path(above)) {
            break;
        }
    }
}

fn excluded_by(excludes: &Excludes, target: &Target) -> bool {
    match target {
        Target::File { path, .. } | Target::Folder { path } => excludes.keeps(path),
        Target::RegistryValue { key, name } => excludes.keeps_key(key, Some(name)),
        Target::RegistryKey { key } => excludes.keeps_key(key, None),
    }
}

fn folder_of(path: &Path) -> String {
    path.parent().map(fold_path).unwrap_or_default()
}

fn fold_key(key: &RegKey) -> String {
    key.to_string().to_lowercase()
}

/// Whether `inner` is `outer` or in it, both as they are compared.
fn within(inner: &str, outer: &str) -> bool {
    let outer = outer.trim_end_matches('\\');
    inner
        .strip_prefix(outer)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// The key as the engine names it.
fn engine_key(key: &RegKey) -> EngineKey {
    let root = match key.hive {
        Hive::CurrentUser => RegRoot::CurrentUser,
        Hive::LocalMachine => RegRoot::LocalMachine,
        Hive::Users => RegRoot::Users,
        Hive::ClassesRoot => RegRoot::ClassesRoot,
        Hive::CurrentConfig => RegRoot::CurrentConfig,
    };
    EngineKey::new(root, &key.path)
}

#[cfg(test)]
mod tests;
