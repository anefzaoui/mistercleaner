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
//! - Only so many files go at once ([`Ask::room`]): the others wait, a database with all its files.
//! - Databases stay for now, with every file named like a part of one ([`SETS_PROVEN`]).
//! - An item's age limit goes with each of its changes ([`Step::older_than`]).
//! - What Windows wants to move or replace at its next start stays.
//! - Only the person's own places are in the plan: Windows' need a clean of their own.
//! - Nothing that is kept in the cloud goes, as it would go from the person's other devices too. The
//!   engine asks that of each file; here it is asked for a database and for a folder.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::fmt;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use mcl_changes::{Change, Config, Exclusions, MOST_FILES, RegKey as EngineKey, RegRoot};
use mcl_cleaners::sets::{self, Contents, Group, Kind, Set};
use mcl_cleaners::{
    Analysis, Env, Excludes, Hive, Item, NotProtected, OwnFiles, RegKey, RegistryView, Stopped,
    Target, fold_path, real_path, touched_after,
};

pub mod places;

use places::{Side, Sides};

use crate::abilities::SETS_PROVEN;

/// What holds for every plan. Tests change it, to see each rule by itself.
#[derive(Clone, Copy)]
struct Rules {
    databases: bool,
    /// How many files and folders one plan may have.
    most: usize,
}

impl Rules {
    /// Asked whenever a plan is made.
    fn now() -> Rules {
        Rules {
            databases: SETS_PROVEN,
            most: MOST_FILES,
        }
    }
}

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
    /// Whether what is at this path is kept in the cloud, or can't be told not to be.
    pub cloud: &'a dyn Fn(&Path) -> bool,
    /// When the file or folder at this path was last changed in any way, also moved or renamed (the
    /// file system's own time). `None`: it can't be told, which counts as just now.
    pub changed: &'a dyn Fn(&Path) -> Option<SystemTime>,
    /// How many files and folders the engine takes now (its `room`); never more than
    /// [`MOST_FILES`] go.
    pub room: usize,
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
///
/// **What the person is told goes isn't counted here** but from the engine's preview of these changes:
/// it can still refuse a file, as one that has got in use, or whose own mark says that it is in the cloud.
#[derive(Clone, Debug)]
pub struct CleanPlan {
    /// In this order: files, item by item and a set's next to each other; folders, the deepest
    /// first; registry values; keys. The first has the number 1.
    pub changes: Vec<Step>,
    pub sets: Vec<Together>,
    /// What Analyze listed and what stays.
    pub stays: Vec<Stay>,
    /// How many files of each item didn't fit ([`Ask::room`]), by its place in [`Ask::items`]: they
    /// are for the next clean, and in neither `changes` nor `stays`.
    pub wait: Vec<usize>,
    /// Items that nothing is taken for.
    pub refused: Vec<(usize, Refused)>,
    /// Mister Cleaner's own folders and those of other copies, whole: the engine protects them too.
    pub own: Vec<PathBuf>,
    /// Why Analyze ended early, if it did: then there may be more than this plan has.
    pub cut_short: Option<Stopped>,
}

/// One change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub change: Change,
    /// The item it is counted for.
    pub item: usize,
    /// Every ticked item that would take it, `item` too: what is lost is named from all of them.
    pub takers: Vec<usize>,
    /// Its item's age limit as a moment: a file made, written or changed in any way after it stays.
    /// Asked of what the engine's preview saw, and again of the file held open for its move. A
    /// folder has none, as taking what was in it changes it.
    pub older_than: Option<SystemTime>,
}

impl CleanPlan {
    /// The items that something goes for, by their place in [`Ask::items`]: "You lose" names these,
    /// also one whose files are all counted for another.
    pub fn takers(&self) -> Vec<usize> {
        let all: BTreeSet<usize> = self
            .changes
            .iter()
            .flat_map(|s| &s.takers)
            .copied()
            .collect();
        all.into_iter().collect()
    }

    /// How many files wait for the next clean.
    pub fn waiting(&self) -> usize {
        self.wait.iter().sum()
    }

    /// What stays because databases do ([`Why::Database`]), for the page to say once.
    pub fn databases_stay(&self) -> Option<DatabasesStay> {
        let mut all = DatabasesStay { files: 0, bytes: 0 };
        for stay in self.stays.iter().filter(|s| s.why == Why::Database) {
            if let Target::File { size, .. } = &stay.target {
                all.files += 1;
                all.bytes += size;
            }
        }
        (all.files > 0).then_some(all)
    }

    /// The engine's configuration with [`CleanPlan::own`] in it. The engine that runs this plan is
    /// opened with it: it then refuses these places again right before each change.
    pub fn protected(&self, mut config: Config) -> Config {
        for path in &self.own {
            if !config.protected_paths.contains(path) {
                config.protected_paths.push(path.clone());
            }
        }
        config
    }
}

/// The listed files that stay as databases, as parts of one or as named like one: in no count of what
/// goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DatabasesStay {
    pub files: usize,
    pub bytes: u64,
}

impl DatabasesStay {
    /// For the page, once.
    pub fn sentence(&self) -> String {
        let who = match self.files {
            1 => {
                "1 file belongs to a database or is named like a part of one, and stays".to_string()
            }
            n => format!("{n} files belong to databases or are named like a part of one, and stay"),
        };
        format!("{who}: Mister Cleaner leaves databases whole until it can put every one back.")
    }
}

/// What has to hold right before the first file of a set moves (`Together::hold`).
#[derive(Clone)]
pub struct Together {
    /// The set's changes, by their numbers.
    pub first: u32,
    pub last: u32,
    /// The set's files as they were when the plan was made, in the order of its changes.
    pub files: Vec<Seen>,
    /// Whether they are known as a database with all that belongs to it. If not, a file among them
    /// that starts like one has become it since.
    pub database: bool,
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
            .field("files", &self.files)
            .field("database", &self.database)
            .field("locks", &self.locks)
            .field("folders", &self.folders)
            .finish_non_exhaustive()
    }
}

/// A file of a set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub path: PathBuf,
    /// None: it couldn't be told, so it isn't the same later.
    pub was: Option<Was>,
}

/// What shows that a file was changed or replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Was {
    pub size: u64,
    pub created: SystemTime,
    pub changed: SystemTime,
}

impl Was {
    pub fn of(meta: &Metadata) -> Option<Was> {
        Some(Was {
            size: meta.len(),
            created: meta.created().ok()?,
            changed: meta.modified().ok()?,
        })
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
    /// It isn't there any more, or a link leads there now, or that can't be told
    /// ([`mcl_cleaners::Plan::gone`]).
    Gone,
    /// The program of an item that lists it runs.
    Open,
    /// The person or its item excludes it.
    Excluded,
    /// Made or changed too short a time ago for its item ([`Item::min_age`]), as it is now.
    Recent,
    /// It is kept in the cloud, or that can't be told.
    Cloud,
    /// A folder that didn't fit any more ([`Ask::room`]).
    NoRoom,
    /// Its database has more files than ever go at once.
    TooMany,
    /// Nobody has read yet what its item deletes ([`Item::unread`]).
    Unread,
    /// Its item wants the file emptied, not deleted, which isn't done yet.
    Emptied,
    /// Windows moves or replaces it at its next start, or something beside it in the temporary
    /// folder; or that can't be told.
    Restart,
    /// It isn't the person's own but Windows', or shared by all accounts.
    Windows,
    /// It can't be told whether it is the person's.
    Nobodys,
    /// It is a database, or a part of one, or named like one ([`SETS_PROVEN`]). While databases stay it
    /// is said of each, whatever else would keep it now: closing the browser or waiting changes
    /// nothing. Only what the person or its item excludes, and what nobody has read, says that.
    Database,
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
    plan_with(ask, Rules::now())
}

/// [`plan`] as it is once databases go: for tests of what comes after it.
#[cfg(test)]
pub(crate) fn plan_with_databases(ask: &Ask) -> Result<CleanPlan, NotPlanned> {
    let rules = Rules {
        databases: true,
        ..Rules::now()
    };
    plan_with(ask, rules)
}

fn plan_with(ask: &Ask, rules: Rules) -> Result<CleanPlan, NotPlanned> {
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
        rules,
        may,
        sides: Sides::of(ask.env),
        restart: places::at_restart(ask.registry, ask.env),
        temps: places::temps(ask.env),
        folder_dates: RefCell::default(),
        own,
        listed: HashMap::new(),
        excluded,
        near: HashMap::new(),
        clouds: HashMap::new(),
        room: ask.room.min(rules.most),
        wait: vec![0; ask.items.len()],
        waiting: Vec::new(),
        changes: Vec::new(),
        sets: Vec::new(),
        stays: Vec::new(),
    };
    planner.decide(&checked.targets);
    planner.leave(&checked.left_out, Why::Own);
    planner.leave(&checked.gone, Why::Gone);
    planner.files(&checked.targets)?;
    planner.folders(&checked.targets);
    planner.registry(&checked.targets);
    // Last, those that aren't among the targets.
    for target in checked.left_out.iter().chain(&checked.gone) {
        planner.stay_as_decided(target);
    }
    if (ask.stop)() {
        return Err(NotPlanned::Stopped);
    }
    Ok(CleanPlan {
        changes: planner.changes,
        sets: planner.sets,
        stays: planner.stays,
        wait: planner.wait,
        refused,
        own: checked.own,
        cut_short: checked.cut_short,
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
    /// The items that would take it.
    takers: Vec<usize>,
    /// The folder its item names, for a file or folder.
    fate: Result<PathBuf, Why>,
}

/// Files that go next to each other: one, or a set.
struct Block {
    item: usize,
    changes: Vec<Step>,
    set: Option<Set>,
}

struct Planner<'a> {
    ask: &'a Ask<'a>,
    rules: Rules,
    may: Vec<May>,
    own: OwnFiles,
    listed: HashMap<Name, Decided>,
    /// What the person excluded, as it is spelled and as it really is.
    excluded: Vec<String>,
    sides: Sides,
    /// What waits for Windows' next start, folded.
    restart: Vec<String>,
    /// The temporary folders, folded.
    temps: Vec<String>,
    /// What [`Ask::changed`] said of folders.
    folder_dates: RefCell<HashMap<String, Option<SystemTime>>>,
    /// The items with a file that may go in a folder, by the folder.
    near: HashMap<String, Vec<usize>>,
    /// What [`Ask::cloud`] said, by the folder it was asked for.
    clouds: HashMap<String, bool>,
    /// How many files and folders still fit.
    room: usize,
    wait: Vec<usize>,
    /// The files that wait.
    waiting: Vec<PathBuf>,
    changes: Vec<Step>,
    sets: Vec<Together>,
    stays: Vec<Stay>,
}

impl Planner<'_> {
    /// The items that list each target.
    fn listed_by(&self) -> HashMap<Name, Vec<usize>> {
        let mut by: HashMap<Name, Vec<usize>> = HashMap::new();
        for (n, report) in self.ask.analysis.items.iter().enumerate() {
            for target in &report.targets {
                let items = by.entry(Name::of(target)).or_default();
                if items.last() != Some(&n) {
                    items.push(n);
                }
            }
        }
        by
    }

    /// Decides on every target by itself.
    fn decide(&mut self, targets: &[Target]) {
        let by = self.listed_by();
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
    }

    /// These were listed and aren't among the targets.
    fn leave(&mut self, targets: &[Target], why: Why) {
        if targets.is_empty() {
            return;
        }
        let by = self.listed_by();
        for target in targets {
            let name = Name::of(target);
            let decided = Decided {
                item: by[&name][0],
                takers: Vec::new(),
                fate: Err(why),
            };
            self.listed.insert(name, decided);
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
            takers: Vec::new(),
            fate: Err(why),
        };
        if let Some(open) = by.iter().find(|n| matches!(self.may[**n], May::Open)) {
            return stays(*open, Why::Open);
        }
        let mut keeps = None;
        let mut recent = None;
        let mut takers = Vec::new();
        for n in by {
            match &self.may[*n] {
                May::Yes(excludes) if excluded_by(excludes, target) => keeps = keeps.or(Some(*n)),
                // Asked again: Analyze can be some time ago.
                May::Yes(_) if self.is_recent(*n, target, name, roots) => {
                    recent = recent.or(Some(*n))
                }
                May::Yes(_) => takers.push(*n),
                May::Open | May::No => {}
            }
        }
        let Some(&item) = takers.first() else {
            return match (recent, keeps) {
                (Some(n), _) => stays(n, Why::Recent),
                (None, Some(n)) => stays(n, Why::Excluded),
                // Of the refused ones only one that nobody has read lists anything.
                (None, None) => stays(by[0], Why::Unread),
            };
        };
        if self.person_excludes(target) {
            return stays(item, Why::Excluded);
        }
        match self.sides.side(target) {
            Side::Person => {}
            Side::Windows => return stays(item, Why::Windows),
            Side::Nobody => return stays(item, Why::Nobodys),
        }
        let path = match name {
            Name::File(path) | Name::Folder(path) => path,
            Name::Value(..) | Name::Key(_) => {
                let fate = Ok(PathBuf::new());
                return Decided { item, takers, fate };
            }
        };
        if self.waits_for_restart(path) {
            return stays(item, Why::Restart);
        }
        if matches!(target, Target::File { truncate: true, .. }) {
            return stays(item, Why::Emptied);
        }
        // The nearest one, so that the engine is held to as little as possible.
        match nearest(&roots[item], path) {
            Some(root) => Decided {
                item,
                takers,
                fate: Ok(root.clone()),
            },
            None => stays(item, Why::NoFolder),
        }
    }

    /// Whether a file or folder is too recent for an item, by its own dates; in the temporary folder
    /// also by that of the topmost folder it is in below the item's own: what is in a folder that was
    /// moved here keeps its old dates.
    fn is_recent(
        &self,
        n: usize,
        target: &Target,
        name: &Name,
        roots: &[HashMap<String, &PathBuf>],
    ) -> bool {
        let (Target::File { path, .. } | Target::Folder { path }, Some(settled)) =
            (target, self.settled(n))
        else {
            return false;
        };
        if self.is_recent_itself(n, path) {
            return true;
        }
        let (Name::File(folded) | Name::Folder(folded)) = name else {
            return false;
        };
        if !self.temps.iter().any(|temp| within(folded, temp)) {
            return false;
        }
        let roots = &roots[n];
        // From the drive down: the item's outermost folder, then the one below it.
        let above: Vec<&Path> = path.ancestors().skip(1).collect();
        let mut down = above.iter().rev();
        let below = down
            .find(|at| roots.contains_key(&fold_path(at)))
            .and_then(|_| down.next());
        below.is_some_and(|at| {
            let mut dates = self.folder_dates.borrow_mut();
            let date = dates.entry(fold_path(at));
            date.or_insert_with(|| (self.ask.changed)(at))
                .is_none_or(|at| at > settled)
        })
    }

    fn is_recent_itself(&self, n: usize, path: &Path) -> bool {
        self.settled(n)
            .is_some_and(|settled| self.is_later(path, settled))
    }

    /// Whether it was made, written or changed in any way after `settled`, or that can't be told.
    fn is_later(&self, path: &Path, settled: SystemTime) -> bool {
        touched_after(path, settled) || (self.ask.changed)(path).is_none_or(|at| at > settled)
    }

    fn settled(&self, n: usize) -> Option<SystemTime> {
        self.ask.items[n].settled(self.ask.now)
    }

    /// Whether Windows does something with it at its next start, or with something in it.
    fn waits_for_restart(&self, path: &str) -> bool {
        let mut waiting = self.restart.iter();
        waiting.any(|x| within(path, x) || within(x, path))
    }

    /// Whether one of the folders these files are in is kept in the cloud, asked once for each folder,
    /// through a file in it. A file's own mark is the engine's to see.
    fn in_cloud(&mut self, files: &[PathBuf]) -> bool {
        files.iter().any(|path| {
            let asked = self.clouds.entry(folder_of(path));
            *asked.or_insert_with(|| (self.ask.cloud)(path))
        })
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
        if self.excluded.iter().any(|x| within(&folded, x))
            || self.waits_for_restart(&folded)
            || self.own.may_hold(path)
        {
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
            excludes || self.is_recent_itself(*n, path)
        })
    }

    /// The files, sorted into what goes together.
    fn files(&mut self, targets: &[Target]) -> Result<(), NotPlanned> {
        let mut listed = Vec::new();
        // Those that stay anyway, and may be databases: that is said of them then.
        let mut staying = Vec::new();
        let mut sizes: HashMap<String, &Target> = HashMap::new();
        for target in targets {
            let Target::File { path, .. } = target else {
                continue;
            };
            sizes.insert(fold_path(path), target);
            match self.listed[&Name::of(target)].fate {
                Ok(_) => listed.push(path.clone()),
                Err(Why::Excluded | Why::Unread) => self.stay_as_decided(target),
                Err(_) if self.rules.databases => self.stay_as_decided(target),
                Err(_) => staying.push(path.clone()),
            }
        }
        let stopped = Cell::new(false);
        let stop = || {
            stopped.set(stopped.get() || (self.ask.stop)());
            stopped.get()
        };
        let groups = sets::group(
            &listed,
            &|path| stop() || self.keeps(path),
            self.ask.contents,
        );
        let databases: HashSet<String> = sets::group(&staying, &|_| stop(), self.ask.contents)
            .into_iter()
            .flat_map(|group| match group {
                Group::Set(set) if set.kind != Kind::BrowserFile => set.files,
                Group::Stays {
                    files,
                    database: true,
                    ..
                } => files,
                _ => Vec::new(),
            })
            .map(|path| fold_path(&path))
            .collect();
        // What was sorted after a stop isn't to be used.
        if stopped.get() || (self.ask.stop)() {
            return Err(NotPlanned::Stopped);
        }
        for path in staying {
            let folded = fold_path(&path);
            match databases.contains(&folded) || self.may_be_a_part(&path) {
                true => self.stay_all(&[path], Why::Database, &sizes),
                false => self.stay_as_decided(sizes[&folded]),
            }
        }
        let mut blocks = Vec::new();
        for group in groups {
            match group {
                Group::Single(path) if self.may_be_a_part(&path) => {
                    self.stay_all(&[path], Why::Database, &sizes);
                }
                Group::Set(set) if self.stays_as_database(&set) => {
                    self.stay_all(&set.files, Why::Database, &sizes);
                }
                Group::Single(path) => match self.block(&[path], None) {
                    Ok(block) => blocks.push(block),
                    Err(files) => self.stay_all(&files, Why::NoFolder, &sizes),
                },
                // The engine asks it of a file that goes by itself.
                Group::Set(set) if set.kind != Kind::BrowserFile && self.in_cloud(&set.files) => {
                    self.stay_all(&set.files, Why::Cloud, &sizes);
                }
                Group::Set(set) => match self.block(&set.files.clone(), Some(set)) {
                    Ok(block) => blocks.push(block),
                    Err(files) => self.stay_all(&files, Why::NoFolder, &sizes),
                },
                Group::Stays {
                    files,
                    why,
                    database,
                } => {
                    let (databases, others): (Vec<_>, Vec<_>) =
                        files.into_iter().partition(|path| {
                            !self.rules.databases && (database || self.may_be_a_part(path))
                        });
                    self.stay_all(&databases, Why::Database, &sizes);
                    self.stay_all(&others, Why::Set(why), &sizes);
                }
            }
        }
        // Item by item, as the page names the one being cleaned.
        blocks.sort_by_key(|b| b.item);
        for block in blocks {
            let files = || -> Vec<PathBuf> {
                let paths = block.changes.iter().filter_map(|s| s.change.path());
                paths.map(|(path, _)| path.to_owned()).collect()
            };
            if block.changes.len() > self.rules.most {
                self.stay_all(&files(), Why::TooMany, &sizes);
                continue;
            }
            // A smaller one after it may still fit.
            if block.changes.len() > self.room {
                self.waiting.extend(files());
                for step in &block.changes {
                    self.wait[step.item] += 1;
                }
                continue;
            }
            // How they are first, then their age once more: what is written after this isn't as the
            // plan has it, and what was written before is recent now.
            let seen = match &block.set {
                Some(set) => set.files.iter().map(Seen::now).collect(),
                None => Vec::new(),
            };
            let recent = |step: &Step| {
                let path = step.change.path().map(|(path, _)| path);
                step.older_than
                    .is_some_and(|settled| path.is_none_or(|path| self.is_later(path, settled)))
            };
            if block.changes.iter().any(recent) {
                self.stay_all(&files(), Why::Recent, &sizes);
                continue;
            }
            self.room -= block.changes.len();
            let first = self.changes.len() as u32 + 1;
            self.changes.extend(block.changes);
            if let Some(set) = block.set {
                self.sets.push(Together {
                    first,
                    last: self.changes.len() as u32,
                    files: seen,
                    database: !matches!(set.kind, Kind::BrowserFile | Kind::Unsure),
                    locks: set.locks.clone(),
                    folders: folders_of(&set),
                    claims: Arc::new(move |path| set.claims(path)),
                });
            }
        }
        Ok(())
    }

    /// Whether a set stays because databases do. A browser's file that is none may still be named
    /// like a part of one.
    fn stays_as_database(&self, set: &Set) -> bool {
        match set.kind {
            Kind::BrowserFile => set.files.iter().any(|path| self.may_be_a_part(path)),
            _ => !self.rules.databases,
        }
    }

    /// Whether a file by itself stays because databases do: by its name it can be the newest changes
    /// of a database whose main file isn't there just now, or isn't known as one.
    fn may_be_a_part(&self, path: &Path) -> bool {
        sets::is_a_large_value(path) || (!self.rules.databases && sets::may_be_a_part(path))
    }

    /// The changes for files that go together: each belongs to the item that takes it, and one that
    /// nobody listed to the item of the first that is listed. Or the files again, when one isn't in
    /// a folder that its item names.
    fn block(&self, files: &[PathBuf], set: Option<Set>) -> Result<Block, Vec<PathBuf>> {
        let decided = |path: &PathBuf| {
            let decided = self.listed.get(&Name::File(fold_path(path)))?;
            Some((decided, decided.fate.as_ref().ok()?))
        };
        let Some(lead) = files.iter().find_map(decided) else {
            return Err(files.to_vec());
        };
        let mut changes = Vec::new();
        for path in files {
            let own = decided(path);
            let (by, root) = own.unwrap_or(lead);
            if !within(&fold_path(path), &fold_path(root)) {
                return Err(files.to_vec());
            }
            let change = Change::Clean {
                path: path.clone(),
                root: root.clone(),
            };
            let older_than = match own {
                Some(_) => self.settled(by.item),
                // Nobody listed it: the strictest limit of those that take something beside it.
                None => {
                    let near = self.near.get(&folder_of(path)).into_iter().flatten();
                    near.filter_map(|n| self.settled(*n)).min()
                }
            };
            changes.push(Step {
                change,
                item: by.item,
                takers: by.takers.clone(),
                older_than,
            });
        }
        let item = lead.0.item;
        Ok(Block { item, changes, set })
    }

    /// Folders go only when they are empty by then: one with something in it that is known to stay
    /// isn't tried.
    fn folders(&mut self, targets: &[Target]) {
        let mut holding = HashSet::new();
        for path in &self.waiting {
            hold(&mut holding, path);
        }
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
            let Decided { item, takers, fate } = &self.listed[&Name::of(target)];
            let fate = match holding.contains(&fold_path(path)) {
                true if fate.is_ok() => Err(Why::Holds),
                false if fate.is_ok() && (self.ask.cloud)(path) => Err(Why::Cloud),
                false if fate.is_ok() && self.room == 0 => Err(Why::NoRoom),
                _ => fate.clone(),
            };
            match fate {
                Ok(root) => {
                    self.room -= 1;
                    self.changes.push(Step {
                        change: Change::RemoveEmptyFolder {
                            path: path.clone(),
                            root: Some(root),
                        },
                        item: *item,
                        takers: takers.clone(),
                        older_than: None,
                    });
                }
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
        // Who would take something in a key that goes whole: they lose it too.
        let mut along: HashMap<String, BTreeSet<usize>> = HashMap::new();
        for (name, decided) in self.listed.iter().filter(|(_, d)| d.fate.is_ok()) {
            let Some(at) = key_of(name) else {
                continue;
            };
            for key in whole.iter().filter(|key| within(&at, key)) {
                along
                    .entry(key.clone())
                    .or_default()
                    .extend(&decided.takers);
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
            let takers = match target {
                Target::RegistryKey { .. } => along[&at].iter().copied().collect(),
                _ => decided.takers.clone(),
            };
            self.changes.push(Step {
                change,
                item: decided.item,
                takers,
                older_than: None,
            });
        }
    }

    fn stay_as_decided(&mut self, target: &Target) {
        if let Decided {
            item,
            fate: Err(why),
            ..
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

impl Seen {
    fn now(path: &PathBuf) -> Seen {
        Seen {
            path: path.clone(),
            was: std::fs::symlink_metadata(path)
                .ok()
                .and_then(|m| Was::of(&m)),
        }
    }
}

/// Where a file or folder can be that belongs to the set and came since. Nothing belongs to a browser's
/// file that is no database, and a cache has thousands of them in one folder; but one named like
/// Firefox's databases can have large values beside it (`1.files`).
fn folders_of(set: &Set) -> Vec<(PathBuf, bool)> {
    let named = |path: &PathBuf| fold_path(path).ends_with(".sqlite");
    match set.kind {
        Kind::BrowserFile if !set.files.iter().any(named) => Vec::new(),
        _ => set.folders(),
    }
}

/// The nearest of an item's folders that `path`, folded, is in.
fn nearest<'a>(roots: &HashMap<String, &'a PathBuf>, path: &str) -> Option<&'a PathBuf> {
    let mut above = Path::new(path).ancestors();
    above.find_map(|at| roots.get(at.to_str()?)).copied()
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
