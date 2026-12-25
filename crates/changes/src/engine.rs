//! The engine: preview, batch, journal, undo, purge. See the crate's documentation for the design.

use std::any::Any;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::hives::Hives;
use crate::journal::{
    BatchView, Damage, End, Found, Journal, JournalError, Record, RestorePointRecord, Status, Step,
    StepView, Synced, fold, is_full, put, sync, unseen,
};
use crate::model::{
    BatchKind, Change, Exclusions, PackageId, PackageInfo, PathInfo, Pos, RegKey, RegRoot, RegTree,
    State, TargetIndex, Undo, path_text, size,
};
use crate::progress::{CancelledPoint, NoRestorePoint, RunProgress};
use crate::protect::{self, Protected};
use crate::system::{
    EntryKind, ErrorKind, FileId, HELD_SECURITY, OnDisk, SysError, SysResult, System, Taken,
};

/// The holding area's folder in the engine's folder.
pub const HOLDING: &str = "holding";

/// Changes journalled together: their intents in one write to the disk, then their outcomes in
/// another, so a batch of thousands of files doesn't wait for two disk flushes each.
pub const CHUNK: usize = 256;

/// How many files the journal tells of at once, in all its batches: each takes about 1.5 KB of
/// memory as long as the engine is open, and a 32-bit Windows has little. A clean takes what
/// fits, the rest waits for the next one ([`Preview::rest`]).
pub const MOST_FILES: usize = 50_000;

/// Whose changes an engine makes. A run that changes both has an engine of each side, in a process
/// of its own, and two batches that share a number ([`Preview::of_run`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Side {
    /// The computer's, made by a process with an administrator's rights. Its journal and holding
    /// area are for administrators only.
    #[default]
    Windows,
    /// The person's own files and registry, made with their own rights. Its folder is theirs, so
    /// their other programs can change it, as they can what it holds: a process with more rights
    /// than those never opens it ([`EngineError::Raised`]).
    Person {
        /// The folders it may change something in, and nothing outside them: also what an undo
        /// is held to, whatever the journal says.
        places: Vec<PathBuf>,
        /// Folders of their own things (Documents, Desktop, Downloads, …) and the folder Windows
        /// starts programs from (Startup): left alone though they lie in one of `places`, but for
        /// a place inside them.
        personal: Vec<PathBuf>,
    },
}

/// Where the engine keeps its files, and what else it must never touch.
#[derive(Clone, Debug)]
pub struct Config {
    pub side: Side,
    /// The engine's folder: the journal and the holding area (`<dir>\holding`). Never touched by a
    /// change. It must be a folder only administrators can write, outside every account's
    /// profile: `%ProgramData%\Mister Cleaner-<random>\changes`, which [`System::secure_dir`] creates with
    /// an administrators-only DACL (and refuses to use when others can write it).
    pub dir: PathBuf,
    /// More folders no change may touch: the data folder itself (logs, settings, update files),
    /// the program's folder.
    pub protected_paths: Vec<PathBuf>,
    /// Registry keys no change may touch (the program's own settings and uninstall keys).
    pub protected_keys: Vec<RegKey>,
}

/// The caller's answers during a batch.
pub trait Ask {
    /// No restore point could be made (`error` says why): go on without one?
    fn continue_without_restore_point(&mut self, error: &SysError) -> bool;

    /// The first file of a set is about to move ([`Preview::together`]): the last moment to see that
    /// its program runs. `set`: all of its changes that are to be made, this one first. When one of them
    /// can't be made, as far as can be seen without opening it, nobody is asked and the set stays.
    ///
    /// What it gives is kept until the last file of the set has moved, or was left, and dropped before
    /// anything of the next set is asked: a lock file held open, for one. An error leaves every change
    /// of `set` as it is, with why, and the batch goes on. The journal has their intents by then; a
    /// crash in here finds that none was made. After a panic in here, or as what it gave is dropped, the
    /// engine does nothing more until it is opened again.
    ///
    /// What the caller has to keep to:
    /// - Nothing limits how long it takes, and a stop isn't heard meanwhile: the set still moves after a
    ///   yes. All of `set` is looked at once more then: when one of its files, values or other targets
    ///   isn't as it was, that counts as a no for all of them, and so does a first one that is in use as it is
    ///   to move. A later one that is in use, or is written to after the first one was made, stays alone:
    ///   the set is left half made, and the report and the journal say which one stayed.
    /// - It never holds open a file of the set itself: that one couldn't be moved. Nor does it make,
    ///   write or date anew one of its files, values or other targets: that is a change, and the set stays.
    /// - It never opens this engine's folder a second time: that is refused as in use.
    fn before_set(&mut self, set: &[u32]) -> Result<Box<dyn Any>, (Left, String)> {
        let _ = set;
        Ok(Box::new(()))
    }
}

impl<F: FnMut(&SysError) -> bool> Ask for F {
    fn continue_without_restore_point(&mut self, error: &SysError) -> bool {
        self(error)
    }
}

/// What the preview says will happen to one change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// It will be made.
    Apply,
    /// The target is already as asked: nothing to do.
    AlreadyDone,
    /// The target isn't there: nothing to do.
    Missing,
    /// It won't be made, and why.
    Refused(Refusal),
    /// The target's state couldn't be read; it won't be made.
    Unreadable(String),
}

/// Why a change is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// It would touch Mister Cleaner's own files or keys.
    OwnFiles,
    /// The path is relative.
    NotAbsolute,
    /// A part of the path (or of its declared root) is `.` or `..`: never resolved by its text.
    DotPart,
    /// A part of the path ends with a dot or a space, which Windows drops when it reads the path: a
    /// file that was really named so has a twin without it, and that one would go. Named by its
    /// `\\?\` path it is taken as it is.
    ReadAsAnother,
    /// The path isn't Unicode, so the journal couldn't record it exactly.
    NotUnicode,
    /// The path names a stream of a file or folder (`file:name`, `file::$DATA`,
    /// `folder::$INDEX_ALLOCATION`): a `:` after the drive's.
    Stream,
    /// An earlier change of the same batch touches the same thing (`seq`).
    Overlaps(u32),
    /// An empty folder's removal names a file.
    NotAFolder,
    /// A file to clean or to empty is a folder (or something else that is no file).
    NotAFile,
    /// It is, is in, or holds something the person excluded.
    Excluded,
    /// A junction, symbolic link or mount point is on its path, or is the target itself.
    Link,
    /// A registry link key is on the key's way, or is the key itself.
    KeyLink,
    /// It isn't inside the folder its cleaner declared.
    NotInRoot,
    /// A file with more than one hard link: emptying it would empty the others.
    HardLinks,
    /// A file to clean that is marked read-only.
    ReadOnly,
    /// A file to clean that was made or changed after its item's limit ([`Preview::settled_before`]).
    Recent,
    /// A file to clean that is kept in the cloud: it would go from the person's other devices.
    Cloud,
    /// It isn't on the holding area's volume: moving it there would copy it across drives.
    OtherVolume,
    /// It is there but its file system gives no stable identity (FAT, exFAT, a network share),
    /// so none of the identity checks can be made.
    NoIdentity,
    /// A desktop program whose id doesn't name an entry of the computer's Uninstall key
    /// ([`crate::PackageId::desktop_app`]): one registered for the account (`HKCU`), which
    /// anything the account runs could have written and Mister Cleaner would run as
    /// administrator, or an id that reads as anything else.
    UserUninstaller,
    /// `HKCR` or `HKCC`: views of other keys, where a write can land in another hive than the
    /// one read. A change names the key itself (`HKLM\SOFTWARE\Classes\…`,
    /// `HKCU\Software\Classes\…`).
    MergedView,
    /// A hive, a control set or a key every program's keys hang from: never removed whole.
    SystemKey,
    /// Not the person's own, for an engine that changes only that ([`Side::Person`]).
    NotTheirs,
    /// In a folder of the person's own things, which nothing to clean lies in ([`Side::Person`]).
    Personal,
    /// The rest of its set doesn't fit into this batch ([`MOST_FILES`]): it waits with it.
    NoRoom,
    /// Its path couldn't be checked (the system's answer).
    Unchecked(String),
    /// A Store app Windows or other apps rely on, or that may be one.
    Needed,
    /// A Store app belongs to one account: only that account's own side ([`Side::Person`])
    /// removes it, never the computer's.
    OneAccounts,
    /// This change of its set can't be made, and none of a set is without the others.
    ItsSet(u32),
}

/// Why a file or folder to clean was left where it is: what a page counts.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Left {
    /// A program has it open.
    InUse,
    /// The person excluded it.
    Excluded,
    /// It is on another drive than the holding area.
    OtherDrive,
    /// No longer as the preview showed it, or another file is there.
    Changed,
    /// It went by itself.
    Gone,
    /// Windows doesn't let Mister Cleaner have it.
    Denied,
    /// A folder that isn't empty.
    NotEmpty,
    /// It is marked read-only.
    ReadOnly,
    /// It is kept in the cloud (OneDrive and others).
    Cloud,
    /// It was made or changed too short a time ago.
    Recent,
    /// It isn't a place Mister Cleaner takes files from (a link on its way, outside its item's
    /// folder, its own files), or that couldn't be told.
    Refused,
    /// An app Windows or other apps rely on, or that may be one.
    Needed,
    /// Nothing is wrong with it: another one of its set stays ([`Preview::together`]).
    ItsSet,
}

impl Left {
    fn of(e: &SysError) -> Left {
        match e.kind {
            ErrorKind::InUse => Left::InUse,
            ErrorKind::AccessDenied => Left::Denied,
            ErrorKind::NotFound => Left::Gone,
            ErrorKind::Changed => Left::Changed,
            _ => Left::Refused,
        }
    }
}

impl From<&Refusal> for Left {
    fn from(r: &Refusal) -> Left {
        match r {
            Refusal::Excluded => Left::Excluded,
            Refusal::OtherVolume => Left::OtherDrive,
            Refusal::ReadOnly => Left::ReadOnly,
            Refusal::Cloud => Left::Cloud,
            Refusal::Recent => Left::Recent,
            Refusal::Needed => Left::Needed,
            Refusal::ItsSet(_) => Left::ItsSet,
            _ => Left::Refused,
        }
    }
}

/// Why a batch halted ([`Outcome::Halted`]), for a page to say it in its own words. That it was stopped,
/// or that there is no room among the kept files, is said by [`Outcome::Stopped`] and
/// [`EngineError::NoRoom`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Halt {
    /// The drive, or the account's share of it, is full.
    Full,
    /// Anything else: the error's text says what.
    Broke,
}

impl Halt {
    fn of(e: &SysError) -> Halt {
        match e.code.is_some_and(|c| FULL.contains(&c)) {
            true => Halt::Full,
            false => Halt::Broke,
        }
    }
}

/// Windows' ways to say that the drive, or the account's share of it, is full:
/// `ERROR_HANDLE_DISK_FULL`, `ERROR_DISK_FULL`, `ERROR_DISK_QUOTA_EXCEEDED`.
pub(crate) const FULL: [i64; 3] = [39, 112, 1295];

/// A held item that isn't deleted, and why a person has to look at it: only the very file or
/// folder that was confirmed goes, a folder only while it is empty. None for an error that a later
/// try may not have.
fn to_look_at(e: &SysError) -> Option<Found> {
    let why = match e.kind {
        ErrorKind::Changed => "something else is in its place in the holding area",
        ErrorKind::AlreadyExists => "something was put in the folder while it was held",
        _ => return None,
    };
    Some(Found::Unknown(why.to_owned()))
}

/// Whether the holding area takes nothing more: the next file would fail the same way.
fn stuck(e: &SysError) -> bool {
    e.kind == ErrorKind::AlreadyExists || Halt::of(e) == Halt::Full
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::OwnFiles => f.write_str("Mister Cleaner's own files are never changed"),
            Refusal::NotAbsolute => f.write_str("not a full path"),
            Refusal::DotPart => f.write_str("its path has a \".\" or \"..\" part"),
            Refusal::NotUnicode => f.write_str("its name can't be recorded exactly"),
            Refusal::Stream => f.write_str("its path names a stream (a \":\" in a name)"),
            Refusal::Overlaps(seq) => write!(f, "change {seq} of this batch already touches it"),
            Refusal::NotAFolder => f.write_str("it isn't a folder"),
            Refusal::NotAFile => f.write_str("it isn't a file"),
            Refusal::Excluded => f.write_str("it is excluded, or holds something excluded"),
            Refusal::Link => f.write_str("a link (junction or symbolic link) is on its path"),
            Refusal::KeyLink => f.write_str("a registry link is on the key's way"),
            Refusal::NotInRoot => f.write_str("it isn't inside the folder it was found in"),
            Refusal::HardLinks => f.write_str("the file has other hard links"),
            Refusal::ReadOnly => f.write_str("the file is read-only"),
            Refusal::ReadAsAnother => f.write_str(
                "Windows would take another file for it: its name ends with a dot or a space",
            ),
            Refusal::Cloud => f.write_str("the file is kept in the cloud"),
            Refusal::Recent => f.write_str("it was made or changed too short a time ago"),
            Refusal::NoRoom => f.write_str("there is no room for all of its files: the next clean"),
            Refusal::OtherVolume => {
                f.write_str("it is on another drive than Mister Cleaner's holding area")
            }
            Refusal::NoIdentity => f.write_str("its drive can't tell one file from another"),
            Refusal::UserUninstaller => f.write_str(
                "its uninstaller isn't one registered for the computer: run it from Windows' \
                 Settings",
            ),
            Refusal::MergedView => {
                f.write_str("HKCR and HKCC are views of other keys: the key itself must be named")
            }
            Refusal::SystemKey => f.write_str("Windows can't do without this key"),
            Refusal::NotTheirs => {
                f.write_str("it isn't the account's own: that needs an administrator's rights")
            }
            Refusal::Personal => f.write_str(
                "it is in a folder of the person's own things (Documents, Downloads, …)",
            ),
            Refusal::Unchecked(e) => write!(f, "it couldn't be checked ({e})"),
            Refusal::ItsSet(seq) => {
                write!(f, "its set stays: change {seq} of this batch can't be made")
            }
            Refusal::Needed => {
                f.write_str("Windows or other apps may rely on it, or it holds a system of its own, such as Linux")
            }
            Refusal::OneAccounts => f.write_str(
                "a Store app is removed by the account it belongs to, not for the whole computer",
            ),
        }
    }
}

/// One change of a preview.
#[derive(Clone, Debug)]
pub struct PreviewItem {
    /// Its number in the batch, from 1.
    pub seq: u32,
    pub change: Change,
    /// Its target now.
    pub old: State,
    /// Its target after.
    pub new: State,
    pub action: Action,
    pub undo: Undo,
    /// The identity of the file or folder the preview saw, which the batch requires.
    pub(crate) id: Option<FileId>,
    /// All the preview saw of a file to clean, which must be the same when it is taken.
    pub(crate) seen: Option<OnDisk>,
    /// A key to remove, as the preview saw it with everything in it ([`digest`] of its export).
    pub(crate) tree: Option<String>,
}

impl PreviewItem {
    /// The file or folder the preview saw at the change's path, if it is one.
    pub fn old_path(&self) -> Option<PathInfo> {
        match self.old {
            State::Path(p) => p,
            _ => None,
        }
    }

    /// Why a file or folder to clean won't go, when the preview knows already.
    pub fn left(&self) -> Option<Left> {
        if !self.change.goes_on() {
            return None;
        }
        match &self.action {
            Action::Refused(r) => Some(r.into()),
            Action::Missing => Some(Left::Gone),
            Action::Unreadable(_) => Some(Left::Denied),
            Action::Apply | Action::AlreadyDone => None,
        }
    }

    /// What will happen, for the person (it may name files: shown, never logged).
    pub fn text(&self) -> String {
        let what = match &self.change {
            Change::SetValue { key, name, .. } => {
                format!(
                    "{key}, value {}: {} → {}",
                    value_name(name),
                    self.old,
                    self.new
                )
            }
            Change::DeleteValue { key, name } => {
                format!("{key}, value {}: delete ({})", value_name(name), self.old)
            }
            Change::DeleteKey { key } => format!("{key}: delete the key, exported first"),
            Change::Clean { path, .. } | Change::Remove { path, .. } => {
                let what = match &self.old {
                    State::Path(Some(p)) if p.dir => "folder".to_owned(),
                    State::Path(Some(p)) => format!("file, {}", size(p.size)),
                    _ => "missing".to_owned(),
                };
                format!("{} ({what}): move to the holding area", path.display())
            }
            Change::Truncate { path, .. } => {
                let size = match &self.old {
                    State::Path(Some(p)) => size(p.size),
                    _ => "missing".to_owned(),
                };
                format!(
                    "{} (file, {size}): empty it, a copy kept in the holding area",
                    path.display()
                )
            }
            Change::RemoveEmptyFolder { path, .. } => format!(
                "{} (folder): move to the holding area once empty",
                path.display()
            ),
            Change::ServiceStart { service, .. } => {
                format!("Service {service}: start {} → {}", self.old, self.new)
            }
            Change::Task { task, .. } => {
                format!("Scheduled task {task}: {} → {}", self.old, self.new)
            }
            Change::RemovePackage { package } => match &self.old {
                State::Package(Some(p)) => {
                    format!("App {} {} ({}): remove", p.name, p.version, p.publisher)
                }
                _ => format!("App {}: remove", package.id),
            },
            Change::HideMenuEntry { label, .. } => {
                format!("Context menu entry \"{label}\": hide")
            }
        };
        match &self.action {
            Action::Apply if self.change.removes_app() => format!(
                "{what}. Its data, settings and sign-ins are deleted. {}It is closed first if it is \
                 open, and unsaved work in it can be lost. {}",
                match &self.old {
                    State::Package(Some(PackageInfo { work: Some(w), .. })) => {
                        format!(
                            "Also {w} are deleted with it, unless you have them elsewhere too. "
                        )
                    }
                    _ => String::new(),
                },
                self.undo.sentence()
            ),
            Action::Apply => format!("{what}. It {}.", self.undo),
            Action::AlreadyDone => format!("{what}: already so, nothing to do."),
            Action::Missing => format!("{what}: not there, nothing to do."),
            Action::Refused(r) => format!("{what}: not done, {r}."),
            Action::Unreadable(e) => format!("{what}: not done, it can't be read ({e})."),
        }
    }
}

fn value_name(name: &str) -> String {
    if name.is_empty() {
        "(default)".to_owned()
    } else {
        format!("\"{name}\"")
    }
}

/// Exactly what a batch will change, before it runs. Only [`Engine::preview`] makes one, and
/// nothing changes it after: [`Engine::run`] makes what it says and nothing else, and leaves
/// alone what it excluded.
///
/// ```compile_fail
/// fn widen(preview: &mut mcl_changes::Preview) {
///     preview.exclusions = Default::default();
/// }
/// ```
#[derive(Clone, Debug)]
pub struct Preview {
    title: String,
    items: Vec<PreviewItem>,
    /// What the batch leaves alone, checked again when it runs.
    exclusions: Exclusions,
    kind: BatchKind,
    run: Option<u64>,
    at_once: bool,
    /// The first and last change of each set.
    sets: Vec<(u32, u32)>,
    /// The first and last change of each run of files known as databases.
    databases: Vec<(u32, u32)>,
    /// How many changes to files didn't fit.
    rest: usize,
}

impl Preview {
    pub fn title(&self) -> &str {
        &self.title
    }

    /// Each change, in order, with what will happen to it.
    pub fn items(&self) -> &[PreviewItem] {
        &self.items
    }

    /// How many files and folders didn't fit into this batch ([`MOST_FILES`]): they aren't among
    /// its changes, and the next clean can take them. Not looked at, so some may not go then either.
    pub fn rest(&self) -> usize {
        self.rest
    }

    /// What the batch leaves alone.
    pub fn exclusions(&self) -> &Exclusions {
        &self.exclusions
    }

    /// The same preview, its batch marked as made by this ([`Engine::purge`] goes by it). The undo of
    /// a clean's registry entries ends with that of its files.
    pub fn made_by(mut self, kind: BatchKind) -> Preview {
        self.kind = kind;
        for item in &mut self.items {
            let entry = of_value(&item.change) || matches!(item.change, Change::DeleteKey { .. });
            if kind == BatchKind::Clean && entry && item.undo == Undo::Exact {
                item.undo = Undo::UntilPurged;
            }
        }
        self
    }

    /// The same preview, its batch marked with the number both sides of a run share.
    pub fn of_run(mut self, run: u64) -> Preview {
        self.run = Some(run);
        self
    }

    /// The same preview, its changes `first` to `last` one set: they are never split by a stop,
    /// and none is deleted for good before all of them are held. When one of them didn't fit, all
    /// wait for the next clean. When one of them can't be made, none is ([`Refusal::ItsSet`]); one that
    /// is so already, or that isn't there, keeps nobody.
    pub fn together(mut self, first: u32, last: u32) -> Preview {
        let of_set = |i: &&mut PreviewItem| (first..=last).contains(&i.seq);
        if self.rest > 0
            && self.items.iter_mut().filter(of_set).count() < (last - first + 1) as usize
        {
            for item in self.items.iter_mut().filter(of_set) {
                if item.action == Action::Apply {
                    item.action = Action::Refused(Refusal::NoRoom);
                    self.rest += 1;
                }
            }
        }
        self.sets.push((first, last));
        self.whole_set(first, last);
        self
    }

    /// Of a set with a change that can't be made, none is.
    fn whole_set(&mut self, first: u32, last: u32) {
        // In the order of their numbers.
        let from = self.items.partition_point(|i| i.seq < first);
        let to = self.items.partition_point(|i| i.seq <= last);
        let Some(of_set) = self.items.get_mut(from..to) else {
            return;
        };
        let stays =
            |i: &PreviewItem| matches!(i.action, Action::Refused(_) | Action::Unreadable(_));
        let Some(stays) = of_set.iter().find(|i| stays(i)).map(|i| i.seq) else {
            return;
        };
        for item in of_set.iter_mut().filter(|i| i.action == Action::Apply) {
            item.action = Action::Refused(Refusal::ItsSet(stays));
        }
    }

    /// The same preview, the files of its changes `first` to `last` known as a database with all that
    /// belongs to it ([`Preview::together`] keeps them together). Any other file to clean that starts
    /// like a database when it is to be moved is left, also one in a set: it was none when it was
    /// sorted, and what belongs to it may stay behind.
    pub fn known_database(mut self, first: u32, last: u32) -> Preview {
        self.databases.push((first, last));
        self
    }

    /// The same preview, the files to clean of its changes `first` to `last` left alone when they were
    /// made or changed after `limit`: by their dates and by the time of any change, which programs
    /// can't set and a move gives anew. One without all three dates counts as changed after it. The
    /// file that is moved still has the very dates looked at here, or it stays
    /// ([`crate::System::take_file`]). Each change can have a limit of its own; two for one both hold.
    pub fn settled_before(mut self, first: u32, last: u32, limit: SystemTime) -> Preview {
        let limit = file_time(limit);
        for item in &mut self.items {
            let settled = |s: &OnDisk| {
                [s.created, s.modified, s.changed]
                    .iter()
                    .all(|at| (1..=limit).contains(at))
            };
            if (first..=last).contains(&item.seq)
                && item.action == Action::Apply
                && matches!(item.change, Change::Clean { .. })
                && !item.seen.as_ref().is_some_and(settled)
            {
                item.action = Action::Refused(Refusal::Recent);
            }
        }
        let over = |s: &&(u32, u32)| s.0 <= last && first <= s.1;
        for (first, last) in self.sets.iter().filter(over).copied().collect::<Vec<_>>() {
            self.whole_set(first, last);
        }
        self
    }

    fn is_database(&self, seq: u32) -> bool {
        self.databases
            .iter()
            .any(|(first, last)| (*first..=*last).contains(&seq))
    }

    /// The first change of the set `seq` belongs to.
    fn set_of(&self, seq: u32) -> Option<u32> {
        self.sets
            .iter()
            .find(|(first, last)| (*first..=*last).contains(&seq))
            .map(|(first, _)| *first)
    }

    /// Its changes to make in chunks of [`CHUNK`], one longer where a set would be split. An app is
    /// one of its own: Windows may go on with the one it was asked about when Mister Cleaner is
    /// gone, so an intent says that it was asked, and none is written for an app further on.
    fn chunks(&self) -> Vec<Vec<&PreviewItem>> {
        let mut chunks: Vec<Vec<&PreviewItem>> = Vec::new();
        for item in self.to_apply() {
            let set = self.set_of(item.seq);
            let alone = |i: &PreviewItem| i.change.removes_app();
            match chunks.last_mut() {
                Some(chunk)
                    if !alone(item)
                        && !chunk.last().is_some_and(|i| alone(i))
                        && (chunk.len() < CHUNK
                            || set.is_some()
                                && chunk.last().and_then(|i| self.set_of(i.seq)) == set) =>
                {
                    chunk.push(item);
                }
                _ => chunks.push(vec![item]),
            }
        }
        chunks
    }

    /// Whether nothing of `seq`'s set was left where it was, given the changes made.
    fn whole(&self, seq: u32, done: &[u32]) -> bool {
        let Some(set) = self.set_of(seq) else {
            return true;
        };
        self.items
            .iter()
            .filter(|i| self.set_of(i.seq) == Some(set))
            .all(|i| {
                matches!(i.action, Action::Missing | Action::AlreadyDone) || done.contains(&i.seq)
            })
    }

    /// The same preview, its files deleted for good at once: only when the person was asked in so
    /// many words. Each goes the same way, through the holding area, and is deleted from there
    /// with its chunk. What the registry needs for an undo is kept all the same. Files and emptied folders
    /// only: a whole folder's removal takes along what was put deep in it since the preview.
    pub fn deleting_at_once(mut self) -> Preview {
        self.at_once = true;
        self
    }

    pub fn kind(&self) -> BatchKind {
        self.kind
    }

    /// The changes that will be made.
    pub fn to_apply(&self) -> impl Iterator<Item = &PreviewItem> {
        self.items.iter().filter(|i| i.action == Action::Apply)
    }

    /// Nothing to change.
    pub fn is_empty(&self) -> bool {
        self.to_apply().next().is_none()
    }

    /// The lines a person reads, one per change.
    pub fn lines(&self) -> Vec<String> {
        self.items.iter().map(PreviewItem::text).collect()
    }

    /// Counts by kind, for the log: never a path or a value ("2 registry values, 14 files and
    /// folders (3.1 MB); 1 refused").
    pub fn summary(&self) -> String {
        let mut counts: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
        for item in self.to_apply() {
            let e = counts.entry(item.change.category()).or_default();
            e.0 += 1;
            if let State::Path(Some(p)) = &item.old {
                e.1 += p.size;
            }
        }
        let mut parts: Vec<String> = counts
            .iter()
            .map(|(k, (n, bytes))| {
                if *bytes > 0 {
                    format!("{n} {k} ({})", size(*bytes))
                } else {
                    format!("{n} {k}")
                }
            })
            .collect();
        if parts.is_empty() {
            parts.push("nothing to change".to_owned());
        }
        let refused = self
            .items
            .iter()
            .filter(|i| matches!(i.action, Action::Refused(_) | Action::Unreadable(_)))
            .count();
        let mut s = parts.join(", ");
        if refused > 0 {
            s.push_str(&format!("; {refused} not done"));
        }
        s
    }
}

/// How a batch went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The preview had nothing to change: no batch, no restore point.
    NothingToDo,
    /// It went to its end. Not all of it need be made: read [`BatchReport::skipped`] too.
    Complete,
    /// It went to its end, and what became of some changes isn't known yet ([`BatchReport::unknown`]).
    Unsettled,
    /// Stopped at change `at`: the ones before it stay made. The caller offers to undo the batch
    /// ([`Engine::undo_batch`]).
    Halted { at: u32, error: String },
    /// The person stopped it ([`RunProgress::stop`]): what was made stays made, and can be undone
    /// unless it is in [`BatchReport::deleted`].
    Stopped,
    /// Nothing was changed: the batch was cancelled ([`RunProgress::cancel`]), or there was no
    /// restore point and the caller said not to go on.
    Cancelled,
}

/// What a batch did.
#[derive(Clone, Debug)]
pub struct BatchReport {
    /// The batch's id in the journal; none when there was nothing to do.
    pub batch: Option<u64>,
    pub restore_point: Option<RestorePointRecord>,
    pub outcome: Outcome,
    /// Why it halted, when it did.
    pub halt: Option<Halt>,
    /// The changes made, by number.
    pub done: Vec<u32>,
    /// The changes not made because their target changed since the preview, with why.
    pub skipped: Vec<(u32, String)>,
    /// Those of `skipped` that say why in one word: files and folders to clean, apps, and whatever
    /// another program changed right before it was to be made.
    pub left: Vec<(u32, Left)>,
    /// Those of `done` whose file or folder is deleted for good already ([`Preview::deleting_at_once`]).
    pub deleted: Vec<u32>,
    /// Made, or perhaps made, and not said to be done, with what is known: an app Windows hadn't said it
    /// removed in time (it may still do it, [`Engine::settle_apps`]), and a change to the registry that
    /// Windows couldn't put on the disk (settled at the next start or before the next batch).
    pub unknown: Vec<(u32, String)>,
    /// The change the batch stopped at, when it had changed something before it failed.
    pub partial: Option<u32>,
}

/// Why an operation of the engine failed as a whole.
#[derive(Debug)]
pub enum EngineError {
    Journal(JournalError),
    /// Windows couldn't say what the engine needs to know before it starts (the account's SID,
    /// the control set it started with, whether the registry has a 32-bit view of its own).
    System(SysError),
    /// The engine's folder could be written by other accounts ([`System::secure_dir`]): it isn't
    /// used, nothing in it is read.
    Insecure(SysError),
    /// Another program (a virus scanner, a backup) has something in the engine's folder open just
    /// now, so whether it is safe can't be told: nothing is read, and a later try can work.
    InUse(SysError),
    /// This process has more rights than the programs that can write the person's journal
    /// ([`Side::Person`]): acting on it would lend them those rights. Nothing in it is read.
    Raised,
    /// A record couldn't be written after its change was made; the engine stops until it is
    /// opened again (which looks at the system and completes the journal).
    Poisoned,
    /// The journal's drive is full: no room is left for a change's lines, or for those that a clean's undo
    /// would need. What couldn't be written down wasn't begun, or is settled when the engine is opened
    /// again.
    Full,
    /// Changes were made, and the journal couldn't be written after some or all of them: the report says
    /// which were made. They were written down as begun, so the next start finds them, and they can be
    /// undone then (those that
    /// `report.deleted` names can't). Nothing more is done until then.
    NotWritten {
        report: Box<BatchReport>,
        /// The drive is full: the next start needs some room on it first.
        full: bool,
    },
    /// The same of a deletion for good ([`Engine::purge_batch`]): what `report.purged` names is gone, and
    /// the rest is still held.
    NotAllDeleted {
        report: Box<PurgeReport>,
        full: bool,
    },
    /// Other batches took the room since the preview ([`MOST_FILES`]): nothing was started, and a
    /// new preview says what fits now.
    NoRoom,
}

impl EngineError {
    /// Why the engine's folder isn't used.
    fn folder(e: SysError) -> EngineError {
        match e.kind {
            ErrorKind::InUse => EngineError::InUse(e),
            _ => EngineError::Insecure(e),
        }
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            EngineError::Journal(e) => e.fmt(f),
            EngineError::System(e) => write!(
                f,
                "Windows couldn't say what Mister Cleaner needs to know before it changes \
                 anything ({e})"
            ),
            EngineError::Raised => f.write_str(
                "the account's own changes aren't made or undone by a Mister Cleaner started as \
                 administrator: start it normally",
            ),
            EngineError::Insecure(e) => write!(
                f,
                "the change journal's folder isn't protected from other accounts, so Mister \
                 Cleaner doesn't use it ({e})"
            ),
            EngineError::InUse(e) => write!(
                f,
                "another program is using the change journal's folder; try again in a moment ({e})"
            ),
            EngineError::Full => f.write_str(
                "the drive is full: Mister Cleaner changes nothing until there is some room on it",
            ),
            EngineError::NotWritten { report, full } => {
                let half = report.unknown.len() + usize::from(report.partial.is_some());
                let made = match half {
                    0 => "made",
                    _ => "begun or made",
                };
                match report.done.len() + half {
                    1 => write!(f, "1 change was {made}, but the change journal ")?,
                    n => write!(f, "{n} changes were {made}, but the change journal ")?,
                }
                f.write_str(match full {
                    true => "has no room left on the drive. Make some room, then start Mister Cleaner again: ",
                    false => "couldn't be written. Start Mister Cleaner again: ",
                })?;
                f.write_str("it finds what was made, and what was kept can be put back")
            }
            EngineError::NotAllDeleted { report, full } => {
                match report.purged.len() {
                    1 => f.write_str("1 item was deleted for good, but the change journal ")?,
                    n => write!(
                        f,
                        "{n} items were deleted for good, but the change journal "
                    )?,
                }
                f.write_str(match full {
                    true => "has no room left on the drive. Make some room, then start Mister Cleaner again: ",
                    false => "couldn't be written. Start Mister Cleaner again: ",
                })?;
                f.write_str("what is left can be deleted then")
            }
            EngineError::Poisoned => f.write_str(
                "Mister Cleaner lost track of a change and needs to start again before it changes \
                 anything",
            ),
            EngineError::NoRoom => f.write_str(
                "too many files of earlier cleans are still kept: put them back or delete them for \
                 good first",
            ),
        }
    }
}

impl std::error::Error for EngineError {}

impl From<JournalError> for EngineError {
    fn from(e: JournalError) -> EngineError {
        match e {
            JournalError::Io(e) if is_full(&e) => EngineError::Full,
            e => EngineError::Journal(e),
        }
    }
}

impl From<io::Error> for EngineError {
    fn from(e: io::Error) -> EngineError {
        JournalError::Io(e).into()
    }
}

/// Options of an undo.
#[derive(Clone, Copy, Debug, Default)]
pub struct UndoOptions {
    /// Undo even when the target was changed since by something else (its state is neither the
    /// change's old nor its new one): the old state is written over whatever is there.
    pub force: bool,
}

/// Why one change wasn't undone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UndoError {
    NoSuchChange,
    AlreadyUndone,
    /// It failed without changing anything.
    NothingToUndo,
    /// The engine can't undo this kind; the text says how it comes back.
    NotUndoable(Undo),
    /// Its holding item was deleted for good.
    Purged,
    /// A later change (batch, number) that still stands touches the same thing: undo that first.
    Conflict {
        batch: u64,
        seq: u32,
    },
    /// Its target's place fails a check made right before the undo (a link on the way, outside
    /// its declared root, Mister Cleaner's own or the batch's excluded files): nothing was done,
    /// `force` or not.
    Refused(Refusal),
    /// Changed since by something else (what the system shows now); undo with `force`.
    Drifted(String),
    /// Its undo is in progress or its outcome unknown until the engine opens again.
    Pending,
    /// It was made for another account, which has to undo it itself.
    OtherAccount,
    /// The holding item or key export is gone or damaged.
    HoldingMissing(String),
    /// Whether Windows removed the app isn't known yet: not even `force` puts it back before
    /// [`Engine::settle_apps`] has found out.
    NotKnownYet,
    /// The try to put a Store app back ([`Undo::Try`]) failed: its removal stands as it was, and
    /// the Store may still have it.
    NotBack(SysError),
    /// Back in the running Windows, which couldn't write its registry to the disk: a power cut could take
    /// it away again. Its saved copy is kept, and the undo can be asked for again.
    NotOnDisk(SysError),
    System(SysError),
    Journal(String),
}

impl fmt::Display for UndoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UndoError::NoSuchChange => f.write_str("no such change in the journal"),
            UndoError::AlreadyUndone => f.write_str("already undone"),
            UndoError::NothingToUndo => f.write_str("it failed without changing anything"),
            UndoError::NotUndoable(u) => write!(f, "it {u}"),
            UndoError::Purged => f.write_str("the holding area was emptied since"),
            UndoError::Conflict { batch, seq } => {
                write!(
                    f,
                    "change {seq} of batch {batch} touches the same thing: undo it first"
                )
            }
            UndoError::Refused(r) => write!(f, "not put back: {r}"),
            UndoError::Drifted(now) => write!(f, "it was changed since (now {now})"),
            UndoError::Pending => f.write_str("its outcome is known only after a restart"),
            UndoError::OtherAccount => f.write_str("it belongs to another account"),
            UndoError::HoldingMissing(what) => write!(f, "its saved copy is gone: {what}"),
            UndoError::NotKnownYet => {
                f.write_str("whether Windows removed it isn't known yet: look again later")
            }
            UndoError::NotOnDisk(e) => write!(
                f,
                "it is back, but Windows couldn't write the registry to the disk ({e}): try again"
            ),
            UndoError::NotBack(e) if e.kind == ErrorKind::NoAnswer => {
                f.write_str("whether it is back isn't known yet: look again later")
            }
            UndoError::NotBack(e) => write!(
                f,
                "it couldn't be put back ({e}): you can install it again from the Microsoft Store, \
                 if the Store still offers it"
            ),
            UndoError::System(e) => e.fmt(f),
            UndoError::Journal(e) => write!(f, "the journal couldn't be written: {e}"),
        }
    }
}

impl std::error::Error for UndoError {}

/// What an undo of several changes did.
#[derive(Clone, Debug, Default)]
pub struct UndoReport {
    /// Undone, as (batch, number).
    pub undone: Vec<(u64, u32)>,
    /// Not undone, with why (an app with no way back: [`UndoError::NotUndoable`]).
    pub failed: Vec<(u64, u32, UndoError)>,
    /// Not begun, because it was stopped ([`RunProgress::stop`]): they stand as before, and can be
    /// undone later.
    pub not_begun: Vec<(u64, u32)>,
}

/// What a purge did.
#[derive(Clone, Debug, Default)]
pub struct PurgeReport {
    /// Holding items deleted for good, as (batch, number). Also a change whose outcome is unknown and
    /// of which nothing is held: written off, no file deleted for it.
    pub purged: Vec<(u64, u32)>,
    /// Bytes of the files among them.
    pub bytes: u64,
    /// Kept because their batch or change isn't settled (cut by a crash, outcome unknown), because
    /// something of their set is kept, or because nothing of this kind can be deleted for good (a
    /// service, an app): the batch stays in the journal then.
    pub kept: Vec<(u64, u32)>,
    /// Couldn't be deleted (tried again at the next purge).
    pub failed: Vec<(u64, u32, String)>,
    /// Not begun, because it was stopped ([`RunProgress::stop`]): still held, still to undo. (One
    /// whose deletion had begun before can't be undone any more: it is in [`PurgeReport::failed`].)
    pub not_begun: Vec<(u64, u32)>,
    /// Old data of registry values was purged, and the journal still has it: a batch with something
    /// left stays whole in there. It goes with the first [`Engine::compact`] after the rest is purged.
    pub still_told: bool,
}

/// What opening the journal found and settled after a crash.
#[derive(Clone, Debug, Default)]
pub struct Recovery {
    /// Steps the crash cut, and what the engine found.
    pub found: Vec<(u64, u32, Found)>,
    /// Batches the crash cut, now ended as interrupted.
    pub interrupted: Vec<u64>,
    /// What [`Engine::open_damaged`] had to leave out, now or at an earlier start: told at every
    /// start until the person has seen it ([`Engine::damage_seen`]).
    pub damage: Vec<Damage>,
}

/// Where the system stands for a change, compared with its step.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Seen {
    Old,
    New,
    Neither(String),
}

/// When an app that is still there won't be removed any more by a request Windows never answered:
/// several times what Windows gets to answer, which is much more than a removal takes.
const SETTLED: Duration = Duration::from_secs(10 * 60);

/// The same where Windows can't say whether it is at work on the app.
const SETTLED_UNTOLD: Duration = Duration::from_secs(60 * 60);

/// How an app's removal ended.
enum AppEnd {
    Gone,
    Left(Left, String),
    /// It can't be told, or not yet.
    Unknown(String),
}

/// The change engine over a system `S`.
pub struct Engine<S: System> {
    sys: S,
    journal: Journal,
    holding: PathBuf,
    protected: Protected,
    /// How keys are spelled one way on this system.
    hives: Hives,
    /// The folders `protected` was made from, whose identities each preview and batch reads.
    protected_paths: Vec<PathBuf>,
    /// The person's own engine: the folders it may change something in ([`Side::Person`]).
    places: Option<Vec<PathBuf>>,
    /// And those in them it leaves alone.
    personal: Vec<PathBuf>,
    batches: BTreeMap<u64, BatchView>,
    poisoned: bool,
    /// [`MOST_FILES`], fewer in a test.
    pub(crate) most_files: usize,
}

impl<S: System> Engine<S> {
    /// [`Engine::open`] for a damaged journal ([`JournalError::Corrupt`]), when the person asked
    /// for it: from its good lines, the damaged file kept beside it ([`Recovery::damage`]). What
    /// is held is found by its file id, whatever the lines that are left say of it, and nothing is
    /// deleted, not even what a purge was about to. A batch whose first line was lost has no
    /// account: its files go back only with [`UndoOptions::force`]. A held item whose own line
    /// was lost is in [`Engine::stray_items`].
    pub fn open_damaged(sys: S, config: Config) -> Result<(Engine<S>, Recovery), EngineError> {
        Engine::open_with(sys, config, true)
    }

    /// Opens the journal in `config.dir` (holding it locked while the engine lives), replays it,
    /// and settles what a crash cut: each change with an intent and no outcome is looked at on
    /// the system and its outcome appended.
    pub fn open(sys: S, config: Config) -> Result<(Engine<S>, Recovery), EngineError> {
        Engine::open_with(sys, config, false)
    }

    fn open_with(
        mut sys: S,
        config: Config,
        damaged: bool,
    ) -> Result<(Engine<S>, Recovery), EngineError> {
        let (places, personal) = match config.side {
            // Only administrators may write what the engine will act on.
            Side::Windows => {
                sys.secure_dir(&config.dir).map_err(EngineError::folder)?;
                (None, Vec::new())
            }
            // The account's other programs may: never with more rights than theirs.
            Side::Person { places, personal } => {
                if sys.raised().unwrap_or(true) {
                    return Err(EngineError::Raised);
                }
                sys.own_dir(&config.dir).map_err(EngineError::folder)?;
                (Some(places), personal)
            }
        };
        let (mut batches, mut damage) = (BTreeMap::new(), Vec::new());
        let mut each = |r: Record| {
            fold(&mut batches, &r);
            unseen(&mut damage, &r);
        };
        let journal = match damaged {
            true => Journal::open_damaged(&config.dir, ms(sys.now()), &mut each)?,
            false => Journal::open(&config.dir, &mut each)?,
        };
        let holding = config.dir.join(HOLDING);
        fs::create_dir_all(&holding)?;
        // Checked and held as the folder it is in, and with it each batch's folder.
        if places.is_some() {
            sys.own_dir(&holding).map_err(EngineError::folder)?;
        }
        let mut protected = Protected::default();
        for p in std::iter::once(&config.dir).chain(&config.protected_paths) {
            protected.add_path(protect::normal(p));
            if let Ok(real) = fs::canonicalize(p) {
                protected.add_path(protect::normal(&real));
            }
            if let Ok(real) = sys.canonical_path(p) {
                protected.add_path(protect::normal(&real));
            }
        }
        let sid = sys.user_sid().map_err(EngineError::System)?;
        // The control set `CurrentControlSet` is: read, never guessed (a wrong one would let a
        // change reach the running set under the other's name).
        let control_set = match sys.reg_value(
            &RegKey::new(RegRoot::LocalMachine, r"SYSTEM\Select"),
            "Current",
        ) {
            Ok(Some(v)) if v.kind == crate::model::RegValue::DWORD && v.data.len() == 4 => {
                match u32::from_le_bytes([v.data[0], v.data[1], v.data[2], v.data[3]]) {
                    n @ 1..=999 => n,
                    _ => return Err(EngineError::System(no_control_set())),
                }
            }
            Ok(_) => return Err(EngineError::System(no_control_set())),
            Err(e) => return Err(EngineError::System(e)),
        };
        let two_views = sys.two_registry_views().map_err(EngineError::System)?;
        let hives = Hives::new(&sid, control_set, two_views);
        for k in &config.protected_keys {
            for canon in hives.canon_all(k) {
                protected.add_key(&canon);
            }
        }
        let protected_paths = std::iter::once(config.dir.clone())
            .chain(config.protected_paths.iter().cloned())
            .collect();
        let mut engine = Engine {
            sys,
            journal,
            holding,
            protected,
            hives,
            protected_paths,
            places,
            personal,
            batches,
            poisoned: false,
            most_files: MOST_FILES,
        };
        if let Some(line) = engine.journal.zeros_at()
            && engine.held_without_a_line()
        {
            return Err(JournalError::Corrupt { line }.into());
        }
        engine.journal.take_off_cut()?;
        let mut recovery = engine.recover()?;
        engine.keep_spare_again();
        for (batch, seq, found) in engine.settle_apps()? {
            // Told once, as what it is now.
            recovery.found.retain(|f| (f.0, f.1) != (batch, seq));
            recovery.found.push((batch, seq, found));
        }
        // Never from a damaged journal: a line about the key may be among the lost ones.
        if damage.is_empty() {
            engine.remove_unused_copies();
        }
        recovery.damage = damage;
        Ok((engine, recovery))
    }

    /// The person has seen what [`Recovery::damage`] says: later starts don't tell it again.
    pub fn damage_seen(&mut self) -> Result<(), EngineError> {
        let time = self.now();
        self.append_all(vec![Record::DamageSeen { time }])
    }

    pub fn system(&self) -> &S {
        &self.sys
    }

    pub fn system_mut(&mut self) -> &mut S {
        &mut self.sys
    }

    /// The batches in the journal, oldest first.
    pub fn batches(&self) -> impl Iterator<Item = &BatchView> {
        self.batches.values()
    }

    pub fn batch(&self, id: u64) -> Option<&BatchView> {
        self.batches.get(&id)
    }

    /// How many more files a batch can take now ([`MOST_FILES`]). What was put back or freed
    /// counts until [`Engine::compact`] took it out of the journal.
    pub fn room(&self) -> usize {
        self.most_files.saturating_sub(self.files(|_| true))
    }

    /// How many files and folders are still held, or may be, of all batches.
    pub fn held_files(&self) -> usize {
        self.files(|s| {
            !matches!(
                s.status,
                Status::Undone | Status::Purged | Status::Failed { partial: false }
            )
        })
    }

    /// How many changes of all batches are made, or may be: each could still be undone.
    fn not_settled(&self) -> usize {
        self.batches
            .values()
            .flat_map(|b| b.steps.values())
            .filter(|s| {
                !matches!(
                    s.status,
                    Status::Undone | Status::Purged | Status::Failed { partial: false }
                )
            })
            .count()
    }

    /// Fits the journal's spare room to what is left to undo. Where there isn't enough room for it now,
    /// the next start and the next batch try again.
    fn keep_spare_again(&self) {
        match self.journal.keep_spare(self.not_settled()) {
            Ok(true) => {}
            Ok(false) => tracing::warn!("not enough room for the change journal's spare room"),
            Err(e) => {
                tracing::warn!(error = %e.kind(), "no spare room kept for the change journal")
            }
        }
    }

    fn files(&self, which: impl Fn(&StepView) -> bool) -> usize {
        self.batches
            .values()
            .flat_map(|b| b.steps.values())
            .filter(|s| s.step.change.path().is_some() && which(s))
            .count()
    }

    /// The holding area's folder.
    pub fn holding_dir(&self) -> &Path {
        &self.holding
    }

    fn now(&self) -> u64 {
        ms(self.sys.now())
    }

    /// Appends records in one write, flushed to the disk, then folds them in. A failure poisons
    /// the engine: a record may be cut short on the disk, and nothing is written after it until
    /// the engine is opened again (which drops the cut line and looks at the system).
    fn append_all(&mut self, records: Vec<Record>) -> Result<(), EngineError> {
        let wrote = self.append_intents(records, true);
        // What they tell of is done, and isn't written down.
        self.poisoned |= wrote.is_err();
        wrote
    }

    /// [`Engine::append_all`] for what isn't begun yet: when the drive is full nothing was written and
    /// nothing is begun, so the engine goes on. `spare`: they may use the room kept for the journal,
    /// which only an undo and a deletion for good may.
    fn append_intents(&mut self, records: Vec<Record>, spare: bool) -> Result<(), EngineError> {
        if self.poisoned {
            return Err(EngineError::Poisoned);
        }
        if let Err(e) = self.journal.append_all(&records, spare) {
            tracing::error!(error = %e.error.kind(), full = e.full, "change journal write failed");
            if e.full {
                return Err(EngineError::Full);
            }
            self.poisoned = true;
            return Err(EngineError::Poisoned);
        }
        for r in &records {
            fold(&mut self.batches, r);
        }
        Ok(())
    }

    fn append(&mut self, record: Record) -> Result<(), EngineError> {
        self.append_all(vec![record])
    }

    // ---- Preview ----

    /// Reads the system and says exactly what each change will do. Nothing is changed.
    pub fn preview(&self, title: &str, changes: Vec<Change>) -> Preview {
        self.preview_excluding(title, changes, Exclusions::default())
    }

    /// [`Engine::preview`], leaving alone what the person excluded.
    pub fn preview_excluding(
        &self,
        title: &str,
        changes: Vec<Change>,
        exclusions: Exclusions,
    ) -> Preview {
        self.preview_counted(title, changes, exclusions, &RunProgress::default())
            .expect("nobody stops it")
    }

    /// [`Engine::preview_excluding`], counted for a page. None when it was stopped
    /// ([`RunProgress::stop`]): a preview of a part would look like the whole.
    pub fn preview_counted(
        &self,
        title: &str,
        changes: Vec<Change>,
        exclusions: Exclusions,
        progress: &RunProgress,
    ) -> Option<Preview> {
        progress.count_from_0(changes.len());
        let guard = self.guard(&exclusions);
        let mut ids = self.look_at_apps(changes.iter());
        let mut items: Vec<PreviewItem> = Vec::new();
        let (mut room, mut rest) = (self.room(), 0);
        let mut targets = TargetIndex::default();
        // The same places by file identity: two spellings of one (a short 8.3 name) overlap too.
        let mut same_place = IdIndex::default();
        for (i, change) in changes.into_iter().enumerate() {
            if progress.is_stopping() {
                return None;
            }
            let _one = progress.one();
            let seq = i as u32 + 1;
            if room == 0 && change.path().is_some() {
                rest += 1;
                continue;
            }
            let new = new_state(&change);
            let undo = change.undo(&new);
            let mut item = PreviewItem {
                seq,
                old: new.clone(),
                new,
                undo,
                action: Action::Apply,
                change,
                id: None,
                seen: None,
                tree: None,
            };
            // Before anything else opens it: opening a file that is only in the cloud can fetch it.
            let seen = match &item.change {
                Change::Clean { path, .. } => self.sys.look(path),
                _ => Ok(None),
            };
            if matches!(&seen, Ok(Some(s)) if s.cloud) {
                item.action = Action::Refused(Refusal::Cloud);
                items.push(item);
                continue;
            }
            // Only here: a batch makes what its preview allowed, and what was recorded under such a
            // path before it was refused came from the twin's place and goes back there.
            let named = |c| match item.change.path() {
                Some((path, _)) if protect::read_as_another(path) => Err(Refusal::ReadAsAnother),
                _ => Ok(c),
            };
            let checked = self.check(&item.change, &guard, &mut ids).and_then(named);
            let empty_folder = matches!(item.change, Change::RemoveEmptyFolder { .. });
            let by_text = || match empty_folder {
                true => targets.find_up(&item.change.target(&self.hives), (0, 0)),
                false => targets.find(&item.change.target(&self.hives), (0, 0)),
            };
            let by_id = |c: &Checked| same_place.overlap(c, empty_folder);
            if let Err(refusal) = &checked {
                item.action = Action::Refused(refusal.clone());
            } else if let Some(earlier) = by_text()
                .map(|(_, s)| s)
                .into_iter()
                .chain(checked.as_ref().ok().and_then(by_id))
                .max()
            {
                item.action = Action::Refused(Refusal::Overlaps(earlier));
            } else {
                match self.state_of(&item.change, &ids) {
                    Err(e) => item.action = Action::Unreadable(e.to_string()),
                    Ok(old) => {
                        item.action = if !old.exists()
                            && !matches!(
                                item.change,
                                Change::SetValue { .. } | Change::HideMenuEntry { .. }
                            ) {
                            Action::Missing
                        } else if matches!(item.change, Change::RemoveEmptyFolder { .. })
                            && !matches!(old, State::Path(Some(PathInfo { dir: true, .. })))
                        {
                            Action::Refused(Refusal::NotAFolder)
                        } else if let Change::Truncate { .. } = item.change {
                            match old {
                                State::Path(Some(PathInfo { dir: true, .. })) => {
                                    Action::Refused(Refusal::NotAFile)
                                }
                                State::Path(Some(PathInfo { size: 0, .. })) => Action::AlreadyDone,
                                _ => Action::Apply,
                            }
                        } else if old == item.new {
                            Action::AlreadyDone
                        } else {
                            match seen {
                                Err(e) => Action::Unreadable(e.to_string()),
                                // A folder in a listed file's place would go with all that is in it.
                                Ok(Some(s)) if s.kind != EntryKind::File => {
                                    Action::Refused(Refusal::NotAFile)
                                }
                                Ok(Some(s)) if s.read_only => Action::Refused(Refusal::ReadOnly),
                                Ok(seen) => {
                                    item.seen = seen;
                                    Action::Apply
                                }
                            }
                        };
                        item.undo = item.change.undo(&old);
                        item.old = old;
                    }
                }
            }
            if item.action == Action::Apply {
                room -= usize::from(item.change.path().is_some());
                targets.insert(&item.change.target(&self.hives), (0, seq));
                if let Ok(c) = &checked {
                    same_place.insert(c, seq);
                    item.id = c.target;
                }
                if let Change::DeleteKey { key } = &item.change {
                    // One that can't be read whole has none, and the batch leaves it with why.
                    item.tree = self.key_digest(key).unwrap_or_default();
                }
            }
            items.push(item);
        }
        Some(Preview {
            title: title.to_owned(),
            items,
            exclusions,
            kind: BatchKind::default(),
            run: None,
            at_once: false,
            sets: Vec::new(),
            databases: Vec::new(),
            rest,
        })
    }

    /// The Store apps `changes` remove, read together.
    fn look_at_apps<'a>(&self, changes: impl Iterator<Item = &'a Change>) -> IdCache {
        let mut wanted = Vec::new();
        // The computer's own side refuses them unread.
        if self.places.is_some() {
            wanted.extend(changes.filter_map(|c| match c {
                Change::RemovePackage { package } if c.removes_app() => Some(package.clone()),
                _ => None,
            }));
        }
        let read = match wanted.is_empty() {
            true => Vec::new(),
            false => self.sys.packages(&wanted),
        };
        IdCache {
            apps: Rc::new(wanted.into_iter().zip(read).collect()),
            ..IdCache::default()
        }
    }

    /// A change's target now; an app as it was read with the others.
    fn state_of(&self, change: &Change, ids: &IdCache) -> SysResult<State> {
        match change {
            Change::RemovePackage { package } => {
                Ok(State::Package(ids.package(&self.sys, package)?))
            }
            _ => read_state(&self.sys, &self.hives, change),
        }
    }

    /// Why a change may not be made, whatever the system's state: Mister Cleaner's own files and
    /// keys, the exclusions, and for a path, a link anywhere on it, a declared root it isn't in,
    /// a file with other hard links to empty; for a path that passes, the identities it read.
    /// Checked in the preview and again right before the change and its undo are made (a folder
    /// swapped for a junction since is caught then).
    fn check(&self, change: &Change, guard: &Guard, ids: &mut IdCache) -> Result<Checked, Refusal> {
        // The computer's own things aren't the person's engine's to change, nor is a file open
        // in a program (emptied where it is, it could be a link's end by then).
        if self.places.is_some()
            && !change.removes_app()
            && matches!(
                change,
                Change::Truncate { .. }
                    | Change::ServiceStart { .. }
                    | Change::Task { .. }
                    | Change::RemovePackage { .. }
            )
        {
            return Err(Refusal::NotTheirs);
        }
        if let Some((path, root)) = change.path() {
            return self.check_path(change, path, root, guard, ids);
        }
        let (key, tree) = match change {
            Change::SetValue { key, .. } | Change::DeleteValue { key, .. } => (key.clone(), false),
            Change::DeleteKey { key } => (key.clone(), true),
            Change::HideMenuEntry { hide, .. } => (hide.value().0, false),
            Change::RemovePackage { package } => {
                // Only an uninstaller registered for the computer is run (HKLM: only
                // administrators can write it), its entry read strictly.
                if package.kind == crate::model::PackageKind::Desktop
                    && package.desktop_app().is_none()
                {
                    return Err(Refusal::UserUninstaller);
                }
                if change.removes_app() {
                    if self.places.is_none() {
                        return Err(Refusal::OneAccounts);
                    }
                    match ids.package(&self.sys, package) {
                        Ok(Some(info)) if info.needed => return Err(Refusal::Needed),
                        Ok(_) => {}
                        Err(e) => return Err(Refusal::Unchecked(e.to_string())),
                    }
                }
                return Ok(Checked::default());
            }
            _ => return Ok(Checked::default()),
        };
        // Compared in one spelling: HKCU is HKU\<SID>, the 32-bit view is WOW6432Node.
        let change_key = key.clone();
        let Some(key) = self.hives.canon(&key) else {
            return Err(Refusal::MergedView);
        };
        if self.places.is_some() {
            let sid = self.hives.account().to_lowercase();
            let own = [format!(r"hku\{sid}"), format!(r"hku\{sid}_classes")];
            if !own
                .iter()
                .any(|o| &key != o && crate::model::key_within(&key, o))
            {
                return Err(Refusal::NotTheirs);
            }
        }
        // A hive, a control set, a trunk: never removed whole, whoever asks.
        if tree && Hives::is_trunk(&key) {
            return Err(Refusal::SystemKey);
        }
        if self.protected.key(&key, tree) {
            return Err(Refusal::OwnFiles);
        }
        if guard.excluded.key(&key, tree) {
            // A key is never removed with an exclusion under it.
            return Err(Refusal::Excluded);
        }
        // No link key on its way: a write through one lands where the link leads.
        match real(&self.hives, &change_key).and_then(|k| self.sys.reg_link_on_path(&k)) {
            Ok(false) => Ok(Checked::default()),
            Ok(true) => Err(Refusal::KeyLink),
            Err(e) => Err(Refusal::Unchecked(e.to_string())),
        }
    }

    fn check_path(
        &self,
        change: &Change,
        path: &Path,
        root: Option<&Path>,
        guard: &Guard,
        ids: &mut IdCache,
    ) -> Result<Checked, Refusal> {
        if path_text(path).is_none() || root.is_some_and(|r| path_text(r).is_none()) {
            return Err(Refusal::NotUnicode);
        }
        if !protect::absolute(path) || root.is_some_and(|r| !protect::absolute(r)) {
            return Err(Refusal::NotAbsolute);
        }
        // The root check below walks the path's ancestors by their text: a `..` would walk out.
        if protect::has_dot_part(path) || root.is_some_and(protect::has_dot_part) {
            return Err(Refusal::DotPart);
        }
        if protect::names_stream(path) || root.is_some_and(protect::names_stream) {
            return Err(Refusal::Stream);
        }
        // By spelling first (cheap, and what the identity can't see when the path is missing).
        let mut forms = vec![protect::normal(path)];
        if let Ok(real) = self.sys.canonical_path(path) {
            forms.push(protect::normal(&real));
        }
        if forms.iter().any(|p| self.protected.path(p)) {
            return Err(Refusal::OwnFiles);
        }
        if forms.iter().any(|p| guard.excluded.path(p)) {
            return Err(Refusal::Excluded);
        }
        // No link anywhere on the path, the path itself included.
        match self.sys.link_on_path(path) {
            Ok(None) => {}
            Ok(Some(_)) => return Err(Refusal::Link),
            Err(e) => return Err(Refusal::Unchecked(e.to_string())),
        }
        // By identity: every spelling of one folder (short names, trailing dots, `\\?\`) is one
        // file id.
        let target = match ids.get(&self.sys, path) {
            Ok(id) => id,
            Err(e) => return Err(Refusal::Unchecked(e.to_string())),
        };
        let mut above = Vec::new();
        let mut parent = None;
        for a in path.ancestors().skip(1) {
            match ids.get(&self.sys, a) {
                Ok(Some(id)) => {
                    parent.get_or_insert(id);
                    above.push(id.key());
                }
                Ok(None) => {}
                Err(e) => return Err(Refusal::Unchecked(e.to_string())),
            }
        }
        let inside = |fence: &Fence| {
            target.is_some_and(|t| {
                fence.inside.contains(&t.key()) || fence.holders.contains(&t.key())
            }) || above.iter().any(|a| fence.inside.contains(a))
        };
        if inside(&guard.own) {
            return Err(Refusal::OwnFiles);
        }
        if inside(&guard.excluded_ids) {
            return Err(Refusal::Excluded);
        }
        if let Some(places) = &guard.places {
            // Inside one of its places, never one of them itself.
            if !above.iter().any(|a| places.contains(a)) {
                return Err(Refusal::NotTheirs);
            }
            // Nor what holds one of the person's own folders: it would go along. (By its text too,
            // for a folder that isn't there now.)
            let text = protect::normal(path);
            if target.is_some_and(|t| guard.personal.holders.contains(&t.key()))
                || guard
                    .personal
                    .names
                    .iter()
                    .any(|n| protect::within(n, &text))
            {
                return Err(Refusal::Personal);
            }
            // The nearest of the two kinds decides: a cache in Documents may be cleaned,
            // Documents not. By its text too, as the folder may not be there (an undo makes the
            // folders it needs).
            for a in path.ancestors() {
                let id = match ids.get(&self.sys, a) {
                    Ok(id) => id.map(|id| id.key()),
                    Err(e) => return Err(Refusal::Unchecked(e.to_string())),
                };
                if guard.personal.names.contains(&protect::normal(a))
                    || id.is_some_and(|id| guard.personal.ids.contains(&id))
                {
                    return Err(Refusal::Personal);
                }
                if a != path && id.is_some_and(|id| places.contains(&id)) {
                    break;
                }
            }
            if let Some(why) = &guard.personal.unknown {
                return Err(Refusal::Unchecked(why.clone()));
            }
        }
        // There without an identity: nothing above can be relied on.
        if target.is_none() && matches!(self.sys.path_info(path), Ok(Some(_))) {
            return Err(Refusal::NoIdentity);
        }
        // Into the holding area only by a rename on one volume (its own, or for an undo, the
        // way back): never a copy across drives.
        let volume = target.map(|t| t.volume).or(above.first().map(|a| a.0));
        if let Some(volume) = volume {
            match guard.holding_volume {
                Some(h) if h == volume => {}
                Some(_) => return Err(Refusal::OtherVolume),
                None => {
                    return Err(Refusal::Unchecked(
                        "the holding area's drive couldn't be read".to_owned(),
                    ));
                }
            }
        }
        if let Some(root) = root {
            // By identity. Only when neither is there is the text asked: a folder spelled as its
            // root is it (the undo of the root's own removal), and what is written below it is in
            // it (the undo of a clean whose folder was removed since). Two spellings that read
            // the same can name two folders (`\\?\D:\Cache.` and `D:\Cache`).
            let in_root = match ids.get(&self.sys, root) {
                Ok(Some(r)) => {
                    target.is_some_and(|t| t.key() == r.key()) || above.contains(&r.key())
                }
                Ok(None) => {
                    target.is_none()
                        && (protect::normal(path) == protect::normal(root)
                            || self.below_a_missing(root, path, &above, ids))
                }
                Err(_) => false,
            };
            if !in_root {
                return Err(Refusal::NotInRoot);
            }
        }
        if let (Change::Truncate { .. }, Some(t)) = (change, target)
            && t.links > 1
        {
            return Err(Refusal::HardLinks);
        }
        Ok(Checked {
            target,
            above,
            parent,
        })
    }

    /// Whether a path that isn't there lies in a root that isn't there either: it is written below it,
    /// name for name, and the nearest folder that is there (`above`, nearest first) is above the root
    /// too.
    fn below_a_missing(
        &self,
        root: &Path,
        path: &Path,
        above: &[(u64, u128)],
        ids: &mut IdCache,
    ) -> bool {
        let lower = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
        let mut over_root = root.ancestors().skip(1);
        lower(path).starts_with(lower(root))
            && above.first().is_some_and(|nearest| {
                over_root
                    .any(|a| matches!(ids.get(&self.sys, a), Ok(Some(id)) if id.key() == *nearest))
            })
    }

    /// The checks of a preview or a batch: own folders' and exclusions' identities, read now.
    fn guard(&self, exclusions: &Exclusions) -> Guard {
        let mut guard = Guard {
            holding_volume: self
                .holding
                .ancestors()
                .find_map(|a| self.sys.file_id(a).ok().flatten())
                .map(|id| id.volume),
            ..Guard::default()
        };
        guard.places = self.places.as_ref().map(|places| {
            let id = |p: &PathBuf| self.sys.file_id(p).ok().flatten();
            places.iter().filter_map(id).map(|id| id.key()).collect()
        });
        for given in &self.personal {
            // As it is named, and where it really is (moved behind a link).
            let real = match self.sys.canonical_path(given) {
                Ok(real) => Some(real),
                Err(e) if e.kind == ErrorKind::NotFound => None,
                Err(e) => {
                    guard.personal.unknown = Some(e.to_string());
                    None
                }
            };
            for p in std::iter::once(given).chain(&real) {
                guard.personal.names.insert(protect::normal(p));
                match self.sys.file_id(p) {
                    Ok(id) => guard.personal.ids.extend(id.map(|id| id.key())),
                    Err(e) => guard.personal.unknown = Some(e.to_string()),
                }
                for above in p.ancestors().skip(1) {
                    match self.sys.file_id(above) {
                        Ok(id) => guard.personal.holders.extend(id.map(|id| id.key())),
                        Err(e) => guard.personal.unknown = Some(e.to_string()),
                    }
                }
            }
        }
        for p in &self.protected_paths {
            guard.own.add(&self.sys, p);
        }
        for p in &exclusions.paths {
            guard.excluded.add_path(protect::normal(p));
            if let Ok(real) = self.sys.canonical_path(p) {
                guard.excluded.add_path(protect::normal(&real));
            }
            guard.excluded_ids.add(&self.sys, p);
        }
        for k in &exclusions.keys {
            for canon in self.hives.canon_all(k) {
                guard.excluded.add_key(&canon);
            }
        }
        guard
    }

    // ---- Batches ----

    /// Runs a preview's changes as one batch: a restore point first (if none can be made, `ask`
    /// decides whether to go on), then each change, journalled before and after. A change whose
    /// target is no longer what the preview showed is skipped. The first change that fails stops
    /// the batch ([`Outcome::Halted`]): the ones before it stay made, and the caller offers to
    /// undo the batch.
    pub fn run(
        &mut self,
        preview: &Preview,
        ask: &mut dyn Ask,
    ) -> Result<BatchReport, EngineError> {
        self.run_with_progress(preview, ask, &RunProgress::default())
    }

    /// [`Engine::run`], with what a page shows meanwhile and its Cancel. A batch cancelled before
    /// its changes start changes nothing ([`Outcome::Cancelled`]), its report says what became of
    /// the restore point ([`RestorePointRecord::Cancelled`]), and `ask` isn't asked.
    pub fn run_with_progress(
        &mut self,
        preview: &Preview,
        ask: &mut dyn Ask,
        progress: &RunProgress,
    ) -> Result<BatchReport, EngineError> {
        if self.poisoned {
            return Err(EngineError::Poisoned);
        }
        let items: Vec<&PreviewItem> = preview.to_apply().collect();
        let mut report = BatchReport {
            batch: None,
            restore_point: None,
            outcome: Outcome::NothingToDo,
            halt: None,
            done: Vec::new(),
            skipped: Vec::new(),
            left: Vec::new(),
            deleted: Vec::new(),
            unknown: Vec::new(),
            partial: None,
        };
        if items.is_empty() {
            return Ok(report);
        }
        // What an earlier batch left open is settled first: a change made over it would be taken for its
        // outcome. Where that can't be, nothing is changed at its place.
        self.settle(self.open_in_registry())?;
        let mut open_before = TargetIndex::default();
        for (batch, seq, _, step) in self.open_in_registry() {
            open_before.insert(&step.change.target(&self.hives), (batch, seq));
        }
        let files = items.iter().filter(|i| i.change.path().is_some());
        if files.count() > self.room() {
            return Err(EngineError::NoRoom);
        }
        // What this batch does has to be put back on a drive that is full by then.
        let undoable = self.not_settled();
        if !self.journal.keep_spare(undoable + items.len())? {
            self.keep_spare_again();
            return Err(EngineError::Full);
        }
        let mut batch = self.batches.keys().next_back().map_or(1, |b| b + 1);
        // The batch's folder in the holding area, made now: a number whose folder is already
        // there (left by batches of a journal lost since) is taken, and nothing is written over.
        loop {
            match fs::create_dir(self.holding.join(format!("b{batch}"))) {
                Ok(()) => break,
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => batch += 1,
                Err(e) => return Err(e.into()),
            }
        }
        report.batch = Some(batch);
        let time = self.now();
        let first = Record::Batch {
            batch,
            time,
            title: preview.title.clone(),
            changes: items.len(),
            exclusions: preview.exclusions.clone(),
            kind: preview.kind,
            account: self.hives.account().to_owned(),
            run: preview.run,
            at_once: preview.at_once,
        };
        if let Err(e) = self.append_intents(vec![first], false) {
            if matches!(e, EngineError::Full) {
                // Empty: the batch never was.
                let _ = fs::remove_dir(self.holding.join(format!("b{batch}")));
            }
            return Err(e);
        }
        tracing::info!(batch, summary = %preview.summary(), "change batch starts");

        // None on the person's side: that takes an administrator.
        let stopped = match self.places {
            Some(_) => false,
            None => {
                let rp = self.restore_point(batch, &preview.title, ask, progress)?;
                report.restore_point = Some(rp.clone());
                matches!(
                    rp,
                    RestorePointRecord::Cancelled { .. }
                        | RestorePointRecord::Failed {
                            continued: false,
                            ..
                        }
                )
            }
        };
        // The last moment a Cancel counts: from here on it is refused.
        if stopped || !progress.start_changes() {
            tracing::info!(batch, "change batch cancelled: nothing changed");
            let time = self.now();
            self.append(Record::End {
                batch,
                time,
                end: End::Cancelled,
            })?;
            self.keep_spare_again();
            report.outcome = Outcome::Cancelled;
            return Ok(report);
        }

        let guard = self.guard(&preview.exclusions);
        // Read once for all of them; each is read again right before it goes (`remove_app`).
        let going = preview.items.iter().filter(|i| i.action == Action::Apply);
        let apps = self.look_at_apps(going.map(|i| &i.change));
        let mut halted: Option<(u32, Halt, String)> = None;
        let mut stopped = false;
        let mut dealt_with = 0;
        // The set of the last change made, or that may be.
        let mut begun = None;
        progress.count_from_0(items.len());
        for chunk in preview.chunks() {
            dealt_with += chunk.len();
            if progress.is_stopping() {
                stopped = true;
                break;
            }
            // 1. Each target read again, and what its undo needs saved, before any of the chunk
            //    is made. The preview refused overlapping changes, so none affects another's
            //    state, except what empties a folder: its removal compares only "a folder is
            //    there" here and checks that it is empty when it is made.
            let before_chunk = report.done.len();
            let mut before = Vec::new();
            let mut steps = Vec::new();
            let first = chunk[0].seq;
            for item in chunk {
                let seq = item.seq;
                let pos = (batch, seq);
                let leaves = item.change.goes_on();
                let left = |why: Left| leaves.then_some(why);
                let target = item.change.target(&self.hives);
                if open_before.find(&target, (0, 0)).is_some() {
                    let reason = "an earlier change there isn't on the disk yet: left as it is";
                    before.push(self.skipped(
                        pos,
                        reason.to_owned(),
                        left(Left::Refused),
                        &mut report,
                    ));
                    continue;
                }
                let now = match self.state_of(&item.change, &apps) {
                    Ok(s) => s,
                    Err(e) if leaves => {
                        let reason = format!("it couldn't be read ({e}): left as it is");
                        before.push(self.skipped(pos, reason, left(Left::of(&e)), &mut report));
                        continue;
                    }
                    Err(e) => {
                        halted = Some((seq, Halt::of(&e), e.to_string()));
                        break;
                    }
                };
                if now != item.old {
                    let why = match now.exists() || self.app_there(&item.old) != Ok(false) {
                        true => Left::Changed,
                        false => Left::Gone,
                    };
                    let reason = "changed since the preview".to_owned();
                    before.push(self.skipped(pos, reason, left(why), &mut report));
                    continue;
                }
                // Its place checked before anything is read there for its undo (its security,
                // its export), and again right before it is made.
                match self.check(&item.change, &guard, &mut apps.only_apps()) {
                    Err(r) => {
                        let reason = format!("{r}: left untouched");
                        before.push(self.skipped(pos, reason, left((&r).into()), &mut report));
                        continue;
                    }
                    Ok(c) if !same_file(item.id, c.target) => {
                        let reason = "replaced since the preview: left untouched".to_owned();
                        before.push(self.skipped(pos, reason, left(Left::Changed), &mut report));
                        continue;
                    }
                    Ok(_) => {}
                }
                match self.prepare(batch, item, preview.set_of(seq)) {
                    // Its undo couldn't be saved whole: left as it is, the batch goes on.
                    Err(Prep::Skip(why, reason)) => {
                        tracing::warn!(batch, seq, "change skipped: its undo couldn't be saved");
                        before.push(self.skipped(pos, reason, left(why), &mut report));
                    }
                    Ok(step) => {
                        let time = self.now();
                        before.push(Record::Intent {
                            batch,
                            seq,
                            time,
                            step: Box::new(step.clone()),
                        });
                        steps.push((seq, step, item.seen));
                    }
                    Err(Prep::Halt(why, e)) => {
                        halted = Some((seq, why, e));
                        break;
                    }
                }
            }
            // One of a set that can't be made keeps the others, while nothing of the set is. Keys' copies
            // that nothing needs any more go before that is written down: no line would tell of them.
            let unneeded = self.leave_sets(
                preview,
                begun,
                halted.as_ref().map(|(at, _, why)| (*at, why.as_str())),
                &mut before,
                &mut steps,
                &mut report,
            );
            for copy in unneeded {
                let _ = fs::remove_file(copy);
            }
            // 2. Their intents reach the disk before any of them is made.
            if let Err(e) = self.append_intents(before, false) {
                let EngineError::Full = e else {
                    // What the chunks before it made is said all the same.
                    return Err(unwritten(e, report));
                };
                // None of the chunk is begun: the batch ends here, and what it made stays to undo.
                for (seq, step, _) in &steps {
                    if let (Change::DeleteKey { .. }, Some(copy)) =
                        (&step.change, self.held((batch, *seq), step))
                    {
                        let _ = fs::remove_file(copy);
                    }
                }
                let at = steps.first().map_or(first, |(seq, ..)| *seq);
                halted = Some((at, Halt::Full, e.to_string()));
                break;
            }
            // 3. Made in order; their outcomes reach the disk together.
            let mut after = Vec::new();
            // The saved copy of each key to remove.
            let exports: BTreeMap<u32, PathBuf> = steps
                .iter()
                .filter(|(_, step, _)| matches!(step.change, Change::DeleteKey { .. }))
                .filter_map(|(seq, step, _)| Some((*seq, self.held((batch, *seq), step)?)))
                .collect();
            let mut failed: Option<(u32, Halt, String)> = None;
            let mut in_set = None;
            let members: Vec<(u32, Step, Option<OnDisk>)> = steps
                .iter()
                .filter(|(_, step, _)| step.set.is_some())
                .cloned()
                .collect();
            // What the caller said of the set being moved, once it was asked.
            let mut asked: Option<Result<Box<dyn Any>, SetStays>> = None;
            for (seq, step, seen) in steps {
                let pos = (batch, seq);
                let time = self.now();
                // Between two changes, never inside a set.
                stopped |= progress.is_stopping() && (step.set.is_none() || step.set != in_set);
                if step.set != in_set {
                    let before = asked.take();
                    self.outside(|| drop(before));
                }
                in_set = step.set;
                if stopped {
                    let reason = "not made: the batch was stopped".to_owned();
                    after.push(self.skipped(pos, reason, None, &mut report));
                    continue;
                }
                if let Some((at, ..)) = &failed {
                    let reason = format!("not made: the batch stopped at change {at}");
                    after.push(self.skipped(pos, reason, None, &mut report));
                    continue;
                }
                let _one = progress.one();
                let left = |why: Left| step.change.goes_on().then_some(why);
                let mut looked = None;
                if step.set.is_some() && asked.is_none() && !step.change.removes_app() {
                    let of_set: Vec<_> = members
                        .iter()
                        .filter(|(n, one, _)| *n >= seq && one.set == step.set)
                        .collect();
                    // One that isn't as it was keeps all of the set, and nobody is asked.
                    let mut answer =
                        self.still_whole(batch, &of_set, &guard, &apps)
                            .and_then(|_| {
                                let numbers: Vec<u32> = of_set.iter().map(|(n, ..)| *n).collect();
                                let answer = self.outside(|| ask.before_set(&numbers));
                                answer.map_err(|(why, reason)| (None, (Some(why), reason)))
                            });
                    // The caller may have taken its time: looked at once more, before anything of the
                    // set is made.
                    if answer.is_ok() {
                        match self.still_whole(batch, &of_set, &guard, &apps) {
                            Ok(now) => looked = Some(now),
                            Err(stays) => {
                                let held = std::mem::replace(&mut answer, Err(stays));
                                self.outside(|| drop(held));
                            }
                        }
                    }
                    asked = Some(answer);
                }
                if let Some(Err((of, stays))) = &asked {
                    tracing::info!(batch, seq, ?of, why = ?stays.0, "its set is left as it is");
                    let (why, reason) = match of {
                        Some(of) if *of != seq => for_its_set(*of, stays),
                        _ => stays.clone(),
                    };
                    after.push(self.skipped(pos, reason, why, &mut report));
                    continue;
                }
                let looked = match looked {
                    Some(checked) => Ok(checked),
                    None => self.last_look(pos, &step, &guard, &apps),
                };
                let checked = match looked {
                    Ok(checked) => checked,
                    Err((why, reason)) => {
                        after.push(self.skipped(pos, reason, why, &mut report));
                        continue;
                    }
                };
                if step.change.removes_app() {
                    after.push(match self.remove_app(&step) {
                        AppEnd::Gone => {
                            begun = step.set;
                            report.done.push(seq);
                            Record::Done { batch, seq, time }
                        }
                        AppEnd::Left(why, reason) => {
                            tracing::info!(batch, seq, ?why, "app left as it is");
                            self.skipped(pos, reason, Some(why), &mut report)
                        }
                        AppEnd::Unknown(why) => {
                            tracing::warn!(batch, seq, "app removal not known yet");
                            begun = step.set;
                            report.unknown.push((seq, why.clone()));
                            let found = Found::Unknown(why);
                            Record::Recovered {
                                batch,
                                seq,
                                time,
                                found,
                            }
                        }
                    });
                    continue;
                }
                // Why it stays, when nothing of it was made.
                let mut stays: Option<Stays> = None;
                match self.apply(
                    pos,
                    &step,
                    &checked,
                    seen.as_ref(),
                    preview.is_database(seq),
                ) {
                    Ok(made @ (Made::Yes | Made::Unlocked)) => {
                        // Before its outcome: a crash that cuts the line after it finds the
                        // change unsettled, and locks the item then.
                        if made == Made::Unlocked {
                            after.push(Record::Lock {
                                batch,
                                seq,
                                time,
                                locked: false,
                            });
                        }
                        after.push(Record::Done { batch, seq, time });
                        report.done.push(seq);
                        begun = step.set;
                    }
                    Ok(Made::NotEmpty) => {
                        let reason = "not empty: left as it is".to_owned();
                        stays = Some((left(Left::NotEmpty), reason));
                    }
                    // Swapped between its check and the call (the system saw another file on the
                    // handle it opened): nothing was done. Of a key too: its removal answers so only
                    // before the first subkey goes, so its saved copy may be deleted below. Not when it
                    // is held all the same (it couldn't go back): that has to stay in the journal.
                    Err(e)
                        if e.kind == ErrorKind::Changed
                            && (!step.change.moves()
                                || matches!(self.held_there(pos, &step), Ok(false))) =>
                    {
                        tracing::warn!(batch, seq, "change target swapped as it was made");
                        let reason = format!("changed as it was to be made ({e}): left untouched");
                        stays = Some((Some(Left::Changed), reason));
                    }
                    // A file or folder to clean that didn't move: left, the next one may go.
                    Err(e)
                        if step.change.may_be_left()
                            && !stuck(&e)
                            && matches!(self.held_there(pos, &step), Ok(false)) =>
                    {
                        tracing::info!(batch, seq, error = %e.log_form(), "left as it is");
                        let reason = format!("{e}: left as it is");
                        stays = Some((left(Left::of(&e)), reason));
                    }
                    Err(e) => {
                        if self.moved(pos, &step).is_some() {
                            after.extend(self.lock_again(pos, &step));
                        }
                        // Did it change anything before failing?
                        let now = self.seen(pos, &step);
                        let partial = !matches!(now, Ok(Seen::Old));
                        tracing::warn!(batch, seq, error = %e.log_form(), partial, "change failed");
                        // Another program wrote into the key: what is there now is newer than
                        // its copy, and only the person can say that it may go.
                        let theirs = match now {
                            Ok(Seen::Neither(why))
                                if matches!(step.change, Change::DeleteKey { .. })
                                    && !self.half_removed(pos, &step) =>
                            {
                                Some(Found::Unknown(why))
                            }
                            _ => None,
                        };
                        after.push(match theirs {
                            Some(found) => Record::Recovered {
                                batch,
                                seq,
                                time,
                                found,
                            },
                            None => Record::Failed {
                                batch,
                                seq,
                                time,
                                error: e.to_string(),
                                partial,
                            },
                        });
                        report.partial = partial.then_some(seq);
                        failed = Some((seq, Halt::of(&e), e.to_string()));
                    }
                }
                if let Some((why, reason)) = stays {
                    // The first of its set: the others stay with it.
                    if step.set.is_some() && step.set != begun {
                        let all = Err((Some(seq), (why, reason.clone())));
                        let held = asked.replace(all);
                        self.outside(|| drop(held));
                    }
                    after.push(self.skipped(pos, reason, why, &mut report));
                }
            }
            self.outside(|| drop(asked));
            // On the disk before "done" is: a power cut would bring back what was removed, or half of
            // a key, and take back a value. All after the last write, each hive once: one flush writes
            // the whole of it. What is in one that can't be written isn't called done: it stays open, as
            // after a crash, and the next start or batch settles it.
            let mut flushed: HashMap<String, Option<String>> = HashMap::new();
            let mut open: HashSet<u32> = HashSet::new();
            for &seq in &report.done[before_chunk..] {
                let Some(hive) = self.hive((batch, seq)) else {
                    continue;
                };
                let error = flushed.entry(hive).or_insert_with(|| {
                    let e = self.flush_registry((batch, seq)).err()?;
                    tracing::warn!(batch, seq, error = %e.log_form(), "changes not on the disk yet");
                    Some(e.to_string())
                });
                if let Some(e) = error {
                    let why = format!("made, and not on the disk yet ({e}): looked at again later");
                    report.unknown.push((seq, why));
                    open.insert(seq);
                }
            }
            report.done.retain(|seq| !open.contains(seq));
            after.retain(|r| !matches!(r, Record::Done { seq, .. } if open.contains(seq)));
            // A key left as it is has no step for a purge to find its copy by: gone once that is
            // written down.
            let unused: Vec<PathBuf> = after
                .iter()
                .filter_map(|r| match r {
                    Record::Skipped { seq, .. } => exports.get(seq).cloned(),
                    _ => None,
                })
                .collect();
            if let Err(e) = self.append_all(after) {
                return Err(unwritten(e, report));
            }
            for copy in unused {
                let _ = fs::remove_file(copy);
            }
            // Those left before any was made count too; what a stop left doesn't.
            if !stopped && failed.is_none() {
                progress.count_is(dealt_with);
            }
            // Stopped before this chunk's deletion was written down: it stays held.
            stopped |= preview.at_once && progress.is_stopping();
            if preview.at_once && !stopped {
                let mut made = report.done[before_chunk..].to_vec();
                made.retain(|&seq| preview.whole(seq, &report.done));
                if let Err(e) = self.delete_now(batch, &made, &mut report) {
                    return Err(unwritten(e, report));
                }
            }
            if failed.is_some() {
                halted = failed;
            }
            if halted.is_some() || stopped {
                break;
            }
        }
        let end = match halted {
            Some((at, why, error)) => {
                tracing::warn!(batch, at, ?why, "change batch halted");
                report.halt = Some(why);
                report.outcome = Outcome::Halted {
                    at,
                    error: error.clone(),
                };
                End::Halted { at, error }
            }
            None if stopped => {
                tracing::info!(batch, "change batch stopped");
                report.outcome = Outcome::Stopped;
                End::Stopped
            }
            None => {
                report.outcome = match report.unknown.is_empty() {
                    true => Outcome::Complete,
                    false => Outcome::Unsettled,
                };
                End::Complete
            }
        };
        let time = self.now();
        if let Err(e) = self.append(Record::End { batch, time, end }) {
            return Err(unwritten(e, report));
        }
        self.keep_spare_again();
        tracing::info!(
            batch,
            done = report.done.len(),
            skipped = report.skipped.len(),
            "change batch ended"
        );
        Ok(report)
    }

    /// The restore point before a batch, journalled; if none can be made, `ask` decides whether
    /// to go on.
    fn restore_point(
        &mut self,
        batch: u64,
        title: &str,
        ask: &mut dyn Ask,
        progress: &RunProgress,
    ) -> Result<RestorePointRecord, EngineError> {
        let rp = match self
            .sys
            .create_restore_point(&format!("Mister Cleaner: {}", title), progress)
        {
            Err(NoRestorePoint::Cancelled(point)) => RestorePointRecord::Cancelled { point },
            // Cancelled as it was made, or as it failed: nobody is asked, nothing is changed.
            Ok(point) if progress.is_cancelled() => RestorePointRecord::Cancelled {
                point: CancelledPoint::Made {
                    sequence: point.sequence,
                },
            },
            Err(NoRestorePoint::Failed(e)) if progress.is_cancelled() => {
                tracing::warn!(batch, error = %e.log_form(), "no restore point");
                RestorePointRecord::Cancelled {
                    // Any other error may have come after Windows began it.
                    point: match e.kind {
                        ErrorKind::Disabled | ErrorKind::Unsupported => CancelledPoint::NotMade,
                        // Another point is in the way: Windows wasn't asked.
                        ErrorKind::InUse => CancelledPoint::NotAsked,
                        _ => CancelledPoint::Unknown { sequence: None },
                    },
                }
            }
            Ok(point) => RestorePointRecord::Made { point },
            Err(NoRestorePoint::Failed(e)) => {
                tracing::warn!(batch, error = %e.log_form(), "no restore point");
                let continued = ask.continue_without_restore_point(&e);
                RestorePointRecord::Failed {
                    error: e.to_string(),
                    continued,
                }
            }
        };
        let time = self.now();
        self.append(Record::RestorePoint {
            batch,
            time,
            result: rp.clone(),
        })?;
        Ok(rp)
    }

    /// Deletes for good, from the holding area, the files among these changes just made.
    fn delete_now(
        &mut self,
        batch: u64,
        made: &[u32],
        report: &mut BatchReport,
    ) -> Result<(), EngineError> {
        let files: Vec<(u32, Step)> = made
            .iter()
            .filter_map(|&seq| Some((seq, self.step(batch, seq)?.step.clone())))
            .filter(|(_, s)| s.change.path().is_some())
            .collect();
        let time = self.now();
        let intent = |&(seq, _): &(u32, Step)| Record::PurgeIntent { batch, seq, time };
        // From here on they can't be undone, whatever happens next.
        self.append_all(files.iter().map(intent).collect())?;
        let mut after = Vec::new();
        for (seq, step) in &files {
            match self.delete_holding((batch, *seq), step) {
                Ok(_) => {
                    let time = self.now();
                    after.push(Record::Purged {
                        batch,
                        seq: *seq,
                        time,
                    });
                    report.deleted.push(*seq);
                }
                // Left as purging, for the next start or purge to try again, or for a person.
                Err(e) => {
                    tracing::warn!(batch, seq, error = %e.log_form(), "held item not deleted");
                    let time = self.now();
                    after.extend(to_look_at(&e).map(|found| Record::Recovered {
                        batch,
                        seq: *seq,
                        time,
                        found,
                    }));
                }
            }
        }
        self.append_all(after)
    }

    /// Counts a change not made in the report; its record.
    fn skipped(
        &self,
        (batch, seq): Pos,
        reason: String,
        left: Option<Left>,
        report: &mut BatchReport,
    ) -> Record {
        report.skipped.push((seq, reason.clone()));
        report.left.extend(left.map(|l| (seq, l)));
        Record::Skipped {
            batch,
            seq,
            time: self.now(),
            reason,
            left,
        }
    }

    /// The step of a change: what its undo needs, saved before it is made (a key's export is
    /// written to the holding area here).
    fn prepare(&mut self, batch: u64, item: &PreviewItem, set: Option<u32>) -> Result<Step, Prep> {
        let mut step = Step {
            change: item.change.clone(),
            old: item.old.clone(),
            new: item.new.clone(),
            created_keys: Vec::new(),
            holding: None,
            digest: None,
            id: item.id,
            security: None,
            set,
        };
        match &item.change {
            Change::SetValue { key, .. } => {
                let key = real(&self.hives, key).map_err(Prep::halt)?;
                step.created_keys = self.missing_keys(&key).map_err(Prep::halt)?;
            }
            Change::HideMenuEntry { hide, .. } => {
                let (key, _, _) = hide.value();
                let key = real(&self.hives, &key).map_err(Prep::halt)?;
                step.created_keys = self.missing_keys(&key).map_err(Prep::halt)?;
            }
            Change::DeleteKey { key } => {
                let key = &real(&self.hives, key).map_err(Prep::halt)?;
                // A key that can't come back exactly (a subkey or a security descriptor that
                // can't be read) isn't removed.
                let tree = match self.sys.reg_export_key(key) {
                    Ok(Some(tree)) if tree_complete(&tree) => tree,
                    Ok(Some(_)) => {
                        return Err(Prep::Skip(
                            Left::Denied,
                            "its security couldn't be read, so it couldn't come back exactly: \
                             left as it is"
                                .to_owned(),
                        ));
                    }
                    Ok(None) => return Err(Prep::halt("the key is gone")),
                    Err(e) => {
                        return Err(Prep::Skip(
                            Left::of(&e),
                            format!("it couldn't be saved whole ({e}): left as it is"),
                        ));
                    }
                };
                match self.sys.reg_can_make(key, &tree) {
                    Ok(true) => {}
                    Ok(false) => {
                        return Err(Prep::Skip(
                            Left::Denied,
                            "part of it belongs to another account, or its permissions don't allow it, \
                             so it couldn't be made again: left as it is"
                                .to_owned(),
                        ));
                    }
                    Err(e) => {
                        return Err(Prep::Skip(
                            Left::of(&e),
                            format!(
                                "whether it could be made again isn't known ({e}): left as it is"
                            ),
                        ));
                    }
                }
                let bytes = serde_json::to_vec(&tree).map_err(Prep::halt)?;
                if item.tree.as_deref() != Some(digest(&bytes).as_str()) {
                    return Err(Prep::Skip(
                        Left::Changed,
                        "it changed since the preview: left as it is".to_owned(),
                    ));
                }
                step.holding = holding_rel(batch, item.seq, &step.change);
                let path = self
                    .held((batch, item.seq), &step)
                    .ok_or_else(|| Prep::halt("no place for the key's export"))?;
                let saved = SavedKey {
                    key: Some(key.clone()),
                    tree,
                };
                let saved = serde_json::to_vec(&saved).map_err(Prep::halt)?;
                write_atomic(&path, &saved).map_err(|e| {
                    let why = match is_full(&e) {
                        true => Halt::Full,
                        false => Halt::Broke,
                    };
                    Prep::Halt(why, format!("the key's export couldn't be saved: {e}"))
                })?;
                step.digest = Some(digest(&bytes));
            }
            Change::Clean { path, .. }
            | Change::Remove { path, .. }
            | Change::RemoveEmptyFolder { path, .. } => {
                // Its own security, put back with it: held, it is for administrators only (the
                // person's own keeps it).
                let id = expect_id(item.id).map_err(Prep::halt)?;
                let own = self.places.is_some();
                match self.sys.file_security(path, id) {
                    Ok(_) if own => {}
                    Ok(sddl) => step.security = Some(sddl),
                    Err(e) => {
                        return Err(Prep::Skip(
                            Left::of(&e),
                            format!("its security couldn't be read ({e}): left as it is"),
                        ));
                    }
                }
                step.holding = holding_rel(batch, item.seq, &step.change);
            }
            Change::Truncate { .. } => {
                step.holding = holding_rel(batch, item.seq, &step.change);
            }
            _ => {}
        }
        Ok(step)
    }

    /// The keys above and at `key` (a real key) that don't exist, top one first.
    fn missing_keys(&self, key: &RegKey) -> SysResult<Vec<RegKey>> {
        let mut missing = Vec::new();
        let mut k = Some(key.clone());
        while let Some(cur) = k {
            if cur.path.is_empty() || self.sys.reg_key(&cur)?.is_some() {
                break;
            }
            k = cur.parent();
            missing.push(cur);
        }
        missing.reverse();
        Ok(missing)
    }

    /// Where a step's holding item is (the moved file or folder, a truncated file's copy, a key's
    /// export): worked out from its batch and number only, never read from the journal's text. A
    /// step whose recorded place isn't that one (an edited journal) has no holding item: nothing
    /// is moved back from it, read from it or deleted for it.
    fn held(&self, (batch, seq): Pos, step: &Step) -> Option<PathBuf> {
        let rel = holding_rel(batch, seq, &step.change)?;
        if step.holding.as_deref() != Some(rel.as_str()) {
            return None;
        }
        let (folder, name) = rel.split_once('/')?;
        Some(self.holding.join(folder).join(name))
    }

    /// [`Engine::held`], or the error an operation that needs it gives.
    fn held_or_err(&self, at: Pos, step: &Step) -> SysResult<PathBuf> {
        self.held(at, step)
            .ok_or_else(|| SysError::new(ErrorKind::NotFound, "no holding item recorded"))
    }

    /// Whether the holding area has a step's item.
    fn held_there(&self, at: Pos, step: &Step) -> SysResult<bool> {
        match self.held(at, step) {
            Some(item) => Ok(self.sys.path_info(&item)?.is_some()),
            None => Ok(false),
        }
    }

    /// Whether the copy an emptying keeps was finished: it gets the file's write time last, after its
    /// content is on the disk. None for another change, or without a copy.
    fn copy_is_whole(&self, at: Pos, step: &Step) -> SysResult<Option<bool>> {
        let (Change::Truncate { .. }, Some(copy)) = (&step.change, self.held(at, step)) else {
            return Ok(None);
        };
        let copy = self.sys.path_info(&copy)?;
        Ok(copy.map(|c| step.old == State::Path(Some(c))))
    }

    /// The identity of the very file or folder a step moved, when the holding area has it: then
    /// the move was made, whatever is at its old place now.
    fn moved(&self, at: Pos, step: &Step) -> Option<FileId> {
        if !step.change.moves() {
            return None;
        }
        let now = self.sys.file_id(&self.held(at, step)?).ok()??;
        step.id?.same(&now).then_some(now)
    }

    /// Makes a held item one for administrators only. Not one with other names (hard links):
    /// they share its rights, and its owner would be kept from them too. Nor the person's own.
    fn lock(&mut self, held: &Path, id: FileId) -> SysResult<()> {
        if self.places.is_some() || id.links > 1 {
            return Ok(());
        }
        self.sys.set_file_security(held, id, HELD_SECURITY)
    }

    /// Gives a held file with other names its own rights back when it was locked: the other name was
    /// made as it was being locked, and the PC stopped before they were given back.
    fn unlock_shared(&mut self, held: &Path, id: FileId, step: &Step) -> SysResult<()> {
        let Some(own) = step.security.as_deref() else {
            return Ok(());
        };
        if self.places.is_none() && id.links > 1 && self.sys.has_held_security(held, id)? {
            self.sys.set_file_security(held, id, own)?;
        }
        Ok(())
    }

    /// Locks the item of a step that stays held (one with other names gets its own rights back if
    /// it was locked); the record that says it couldn't be, or that it is now when it wasn't.
    fn lock_again(&mut self, at: Pos, step: &Step) -> Option<Record> {
        let id = self.moved(at, step)?;
        let held = self.held(at, step)?;
        let set = self.lock(&held, id).and_then(|()| {
            // Counted anew: another name can be made as it is locked.
            let now = self.moved(at, step).unwrap_or(id);
            self.unlock_shared(&held, now, step)
        });
        let locked = match set {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(batch = at.0, seq = at.1, error = %e.log_form(), "held item's rights not set");
                false
            }
        };
        let was = !self.step(at.0, at.1).is_some_and(|s| s.unlocked);
        (locked != was).then(|| Record::Lock {
            batch: at.0,
            seq: at.1,
            time: self.now(),
            locked,
        })
    }

    /// One file to clean, taken into the holding area by one handle ([`System::take_file`]).
    /// `database`: also when it starts like one.
    fn take(
        &mut self,
        at: Pos,
        step: &Step,
        path: &Path,
        seen: &OnDisk,
        database: bool,
    ) -> SysResult<Made> {
        let to = self.held_or_err(at, step)?;
        let into = self.nearest_folder(&to)?;
        // One with other names isn't locked: they share its rights.
        let lock = (self.places.is_none() && seen.id.links <= 1).then_some(HELD_SECURITY);
        let own = step.security.as_deref();
        Ok(
            match self
                .sys
                .take_file(path, &to, seen, own, into, lock, database)?
            {
                Taken::Held => Made::Yes,
                Taken::Unlocked => {
                    tracing::warn!(batch = at.0, seq = at.1, "held item not locked down");
                    Made::Unlocked
                }
            },
        )
    }

    /// Moves a file or folder into the holding area and locks it down. One that can't be locked
    /// goes back; if that fails too, it is held all the same ([`Made::Unlocked`]).
    fn hold(&mut self, at: Pos, step: &Step, path: &Path, checked: &Checked) -> SysResult<Made> {
        let id = expect_id(checked.target)?;
        let from = expect_id(checked.parent)?;
        let to = self.held_or_err(at, step)?;
        let into = self.nearest_folder(&to)?;
        self.sys.move_path(path, &to, id, into)?;
        let Err(e) = self.lock(&to, id) else {
            return Ok(Made::Yes);
        };
        tracing::warn!(batch = at.0, seq = at.1, error = %e.log_form(), "held item not locked down");
        match self.sys.move_path(&to, path, id, from) {
            Ok(()) => Err(e),
            Err(_) => Ok(Made::Unlocked),
        }
    }

    /// Makes a change (an empty folder's removal leaves a folder that isn't empty). `checked` is
    /// what its check read right before: the system acts only on that file, and an empty folder
    /// found not empty goes back into the folder it saw.
    fn apply(
        &mut self,
        at: Pos,
        step: &Step,
        checked: &Checked,
        seen: Option<&OnDisk>,
        database: bool,
    ) -> SysResult<Made> {
        let target = checked.target;
        if let Change::Truncate { path, .. } = &step.change {
            let id = expect_id(target)?;
            let copy = self.held_or_err(at, step)?;
            let State::Path(Some(old)) = &step.old else {
                return Err(SysError::new(ErrorKind::Changed, "it wasn't there"));
            };
            self.sys.copy_file(path, &copy, id)?;
            if let Err(e) = self.sys.truncate_file(path, id, old) {
                // The file is as it was: its copy isn't needed (a skipped change has no step
                // for a purge to find it by).
                let _ = delete_copy(&mut self.sys, &copy);
                return Err(e);
            }
            return Ok(Made::Yes);
        }
        if let Change::RemoveEmptyFolder { path, .. } = &step.change {
            let id = expect_id(target)?;
            if !self.sys.folder_is_empty(path, id)? {
                return Ok(Made::NotEmpty);
            }
            let made = self.hold(at, step, path, checked)?;
            let to = self.held_or_err(at, step)?;
            // Asked again now that only administrators can add to it: something made in it
            // since the first answer goes back with it.
            if !self.sys.folder_is_empty(&to, id)? {
                if let (Some(sddl), None) = (&step.security, &self.places) {
                    self.sys.set_file_security(&to, id, sddl)?;
                }
                self.sys
                    .move_path(&to, path, id, expect_id(checked.parent)?)?;
                return Ok(Made::NotEmpty);
            }
            return Ok(made);
        }
        if let Change::Clean { path, .. } = &step.change {
            let seen = seen.ok_or_else(|| {
                SysError::new(ErrorKind::Changed, "it wasn't there at the preview")
            })?;
            return self.take(at, step, path, seen, database);
        }
        if let Change::Remove { path, .. } = &step.change {
            return self.hold(at, step, path, checked);
        }
        let made = match &step.change {
            Change::SetValue { key, name, value } => {
                let key = real(&self.hives, key)?;
                self.sys.reg_set_value(&key, name, value)
            }
            Change::HideMenuEntry { hide, .. } => {
                let (key, name, value) = hide.value();
                let key = real(&self.hives, &key)?;
                self.sys.reg_set_value(&key, &name, &value)
            }
            Change::DeleteValue { key, name } => {
                let key = real(&self.hives, key)?;
                self.sys.reg_delete_value(&key, name)
            }
            Change::DeleteKey { key } => {
                // What another program wrote since the export was saved is in no undo.
                let changed = |why: String| SysError::new(ErrorKind::Changed, why);
                if self.key_digest(key)? != step.digest {
                    return Err(changed("the key changed since it was saved".to_owned()));
                }
                let saved = self.export(at, step).map_err(|e| changed(e.to_string()))?;
                // And each part of it is looked at again right before it goes.
                self.sys.reg_delete_key_as(&real(&self.hives, key)?, &saved)
            }
            Change::ServiceStart { service, start } => self.sys.set_service_start(service, *start),
            Change::Task { task, enabled } => self.sys.set_task_enabled(task, *enabled),
            Change::RemovePackage { package } => self.sys.remove_package(package),
            Change::Clean { .. }
            | Change::Remove { .. }
            | Change::RemoveEmptyFolder { .. }
            | Change::Truncate { .. } => Ok(()),
        };
        made.map(|()| Made::Yes)
    }

    /// Code that isn't the engine's: when it panics, nothing more is done until the engine is opened
    /// again, which looks at every change that has no outcome.
    fn outside<T>(&mut self, f: impl FnOnce() -> T) -> T {
        self.poisoned = true;
        let given = f();
        self.poisoned = false;
        given
    }

    /// Whether a change may be made now, or why it is left. Right before it, with nothing remembered
    /// from the changes before it: a folder swapped for a junction, a target moved out of its root or a
    /// hard link made since (by another program, during this very chunk) leaves it untouched. So does
    /// what another program wrote since the chunk's checks: it is in no undo. `apps`: the Store apps read
    /// for the whole run; the removal of one reads it anew itself ([`Engine::remove_app`]).
    fn last_look(
        &self,
        (batch, seq): Pos,
        step: &Step,
        guard: &Guard,
        apps: &IdCache,
    ) -> Result<Checked, Stays> {
        let left = |why: Left| step.change.goes_on().then_some(why);
        let checked = match self.check(&step.change, guard, &mut apps.only_apps()) {
            // The very file or folder the preview saw, not one that looks like it.
            Ok(checked) if !same_file(step.id, checked.target) => {
                tracing::warn!(batch, seq, "change target replaced since the preview");
                let reason = "replaced since the preview: left untouched".to_owned();
                let why = match checked.target {
                    Some(_) => Left::Changed,
                    None => Left::Gone,
                };
                return Err((left(why), reason));
            }
            Ok(checked) => checked,
            Err(r) => {
                tracing::warn!(batch, seq, "change refused when it was to be made");
                return Err((left((&r).into()), format!("{r}: left untouched")));
            }
        };
        match self.moved_on(step) {
            None => Ok(checked),
            Some((why, reason)) => {
                tracing::info!(batch, seq, ?why, "left as it is");
                Err((Some(why), reason))
            }
        }
    }

    /// Whether all of a set, with nothing of it made, is as the preview and its undo have it: what was
    /// read of the first one, or the first that isn't.
    fn still_whole(
        &self,
        batch: u64,
        of_set: &[&(u32, Step, Option<OnDisk>)],
        guard: &Guard,
        apps: &IdCache,
    ) -> Result<Checked, SetStays> {
        let mut first = None;
        for (seq, step, seen) in of_set {
            let checked = self
                .still((batch, *seq), step, seen.as_ref(), guard, apps)
                .map_err(|stays| (Some(*seq), stays))?;
            first.get_or_insert(checked);
        }
        Ok(first.unwrap_or_default())
    }

    /// Before the intents of a chunk are written: of a set that one change can't be made of, none is, but
    /// for the set that was begun in an earlier chunk. `halted`: the change the batch ends at, and why.
    /// What it gives are the saved copies of keys that no change needs any more.
    fn leave_sets(
        &self,
        preview: &Preview,
        begun: Option<u32>,
        halted: Option<(u32, &str)>,
        before: &mut [Record],
        steps: &mut Vec<(u32, Step, Option<OnDisk>)>,
        report: &mut BatchReport,
    ) -> Vec<PathBuf> {
        let mut stay: BTreeMap<u32, (u32, Stays)> = BTreeMap::new();
        let left = before.iter().filter_map(|r| match r {
            Record::Skipped {
                seq, reason, left, ..
            } => Some((*seq, (*left, reason.clone()))),
            _ => None,
        });
        for (seq, stays) in left.chain(halted.map(|(at, why)| (at, (None, why.to_owned())))) {
            if let Some(set) = preview.set_of(seq).filter(|s| Some(*s) != begun) {
                stay.entry(set).or_insert((seq, stays));
            }
        }
        if stay.is_empty() {
            return Vec::new();
        }
        let mut copies = Vec::new();
        for record in before {
            let Record::Intent {
                batch, seq, step, ..
            } = record
            else {
                continue;
            };
            let Some((of, stays)) = step.set.and_then(|s| stay.get(&s)) else {
                continue;
            };
            let pos = (*batch, *seq);
            if let Change::DeleteKey { .. } = step.change {
                copies.extend(self.held(pos, step));
            }
            let (why, reason) = for_its_set(*of, stays);
            *record = self.skipped(pos, reason, why, report);
        }
        steps.retain(|(_, step, _)| step.set.is_none_or(|s| !stay.contains_key(&s)));
        copies
    }

    /// Whether a change of a set is still what the preview and its undo have, content and dates too:
    /// asked while nothing of the set is made. [`Engine::apply`] asks the same of each as it is made.
    fn still(
        &self,
        at: Pos,
        step: &Step,
        seen: Option<&OnDisk>,
        guard: &Guard,
        apps: &IdCache,
    ) -> Result<Checked, Stays> {
        let checked = self.last_look(at, step, guard, apps)?;
        let same = match &step.change {
            Change::Clean { path, .. } => self.sys.look(path).map(|now| now.as_ref() == seen),
            Change::DeleteKey { key } => self.key_digest(key).map(|now| now == step.digest),
            change => read_state(&self.sys, &self.hives, change).map(|now| now == step.old),
        };
        match same {
            Ok(true) => Ok(checked),
            Ok(false) => {
                let reason = "changed since the preview: left as it is".to_owned();
                Err((Some(Left::Changed), reason))
            }
            Err(e) => {
                let reason = format!("it couldn't be read ({e}): left as it is");
                Err((Some(Left::of(&e)), reason))
            }
        }
    }

    /// Why a registry value, a service or a task isn't what the undo would bring back any more: read
    /// again right before it is written. A key and a file are compared where they are changed.
    fn moved_on(&self, step: &Step) -> Option<(Left, String)> {
        if !matches!(
            step.change,
            Change::SetValue { .. }
                | Change::DeleteValue { .. }
                | Change::HideMenuEntry { .. }
                | Change::ServiceStart { .. }
                | Change::Task { .. }
        ) {
            return None;
        }
        match read_state(&self.sys, &self.hives, &step.change) {
            Ok(now) if now == step.old => None,
            Ok(now) if !now.exists() && matches!(step.change, Change::DeleteValue { .. }) => {
                Some((Left::Gone, "already gone".to_owned()))
            }
            Ok(_) => {
                let reason = "changed since the preview: left as it is".to_owned();
                Some((Left::Changed, reason))
            }
            Err(e) => {
                let reason = format!("it couldn't be read ({e}): left as it is");
                Some((Left::of(&e), reason))
            }
        }
    }

    /// Whether a key is a part of its saved copy, with nothing in it that isn't there: what a removal
    /// cut in the middle leaves. Anything newer than the copy is its program's.
    fn half_removed(&self, at: Pos, step: &Step) -> bool {
        let Change::DeleteKey { key } = &step.change else {
            return false;
        };
        let now = real(&self.hives, key).and_then(|key| self.sys.reg_export_key(&key));
        match (now, self.export(at, step)) {
            (Ok(Some(now)), Ok(saved)) => left_of(&saved, &now),
            _ => false,
        }
    }

    /// Whether the account still has the app `old` names, in any version: an update changes its
    /// full name.
    fn app_there(&self, old: &State) -> SysResult<bool> {
        match old {
            State::Package(Some(PackageInfo {
                family: Some(family),
                ..
            })) => self.sys.has_app(family),
            _ => Ok(false),
        }
    }

    /// Removes one app: read again right before, since the ones before it took their time, and
    /// judged after by whether it is there, not by what the call said.
    fn remove_app(&mut self, step: &Step) -> AppEnd {
        let Change::RemovePackage { package } = &step.change else {
            return AppEnd::Left(Left::Refused, "not an app: left as it is".to_owned());
        };
        match read_state(&self.sys, &self.hives, &step.change) {
            Ok(State::Package(Some(info))) if info.needed => {
                let reason = format!("{}: left untouched", Refusal::Needed);
                return AppEnd::Left(Left::Needed, reason);
            }
            Ok(now) if now == step.old => {}
            Ok(now) => {
                let there = now.exists() || self.app_there(&step.old) != Ok(false);
                return match there {
                    true => AppEnd::Left(
                        Left::Changed,
                        "updated or changed since the preview: left as it is".to_owned(),
                    ),
                    false => AppEnd::Left(Left::Gone, "already gone".to_owned()),
                };
            }
            Err(e) => {
                let reason = format!("it couldn't be read ({e}): left as it is");
                return AppEnd::Left(Left::of(&e), reason);
            }
        }
        let said = self.sys.remove_package(package);
        if let Err(e) = &said {
            tracing::warn!(error = %e.log_form(), "app removal answered with an error");
        }
        let now = read_state(&self.sys, &self.hives, &step.change)
            .and_then(|now| Ok(now.exists() || self.app_there(&step.old)?));
        match (said, now) {
            (_, Ok(false)) => AppEnd::Gone,
            (Err(e), _) if e.kind == ErrorKind::NoAnswer => {
                AppEnd::Unknown("Windows hadn't said yet whether it removed it".to_owned())
            }
            (_, Err(e)) => AppEnd::Unknown(format!("it couldn't be read afterwards: {e}")),
            // It went, and is there: another version took its place in that very moment.
            (Err(e), Ok(true)) if e.kind == ErrorKind::NotFound => AppEnd::Left(
                Left::Changed,
                "updated as it was to be removed: left as it is".to_owned(),
            ),
            (Err(e), Ok(true)) => AppEnd::Left(Left::of(&e), format!("{e}: left as it is")),
            (Ok(()), Ok(true)) => {
                AppEnd::Unknown("Windows said it removed it, and it is still there".to_owned())
            }
        }
    }

    /// The identity of the nearest folder above `path` that is there: where a move into the
    /// holding area goes into.
    fn nearest_folder(&self, path: &Path) -> SysResult<FileId> {
        for a in path.ancestors().skip(1) {
            if let Some(id) = self.sys.file_id(a)? {
                return Ok(id);
            }
        }
        Err(SysError::new(ErrorKind::NotFound, "no folder above it"))
    }

    /// Where the system stands for a step: as before it, as after, or neither.
    fn seen(&self, at: Pos, step: &Step) -> SysResult<Seen> {
        if let Change::Truncate { path, .. } = &step.change {
            let here = self.sys.path_info(path)?;
            let held = match self.held(at, step) {
                Some(copy) => self.sys.path_info(&copy)?,
                None => None,
            };
            let old = match &step.old {
                State::Path(p) => *p,
                _ => None,
            };
            // A copy without the emptying is "as before"; the copy is cleaned up by the purge.
            return Ok(match (here, held) {
                (Some(a), _) if Some(a) == old => Seen::Old,
                (Some(_), Some(copy)) if Some(copy) != old => {
                    Seen::Neither("its copy was never finished".to_owned())
                }
                (Some(a), Some(_)) if a.size == 0 => Seen::New,
                (None, _) => Seen::Neither("the file is gone".to_owned()),
                (Some(_), None) => Seen::Neither("its copy is gone".to_owned()),
                (Some(_), Some(_)) => Seen::Neither("written since".to_owned()),
            });
        }
        match &step.change {
            Change::Clean { .. } | Change::Remove { .. } | Change::RemoveEmptyFolder { .. } => {
                let here = match read_state(&self.sys, &self.hives, &step.change)? {
                    State::Path(p) => p,
                    _ => None,
                };
                let held = match self.held(at, step) {
                    Some(item) => self.sys.path_info(&item)?,
                    None => None,
                };
                let old = match &step.old {
                    State::Path(p) => *p,
                    _ => None,
                };
                Ok(match (here, held) {
                    (Some(a), None) if Some(a) == old => Seen::Old,
                    (None, Some(_)) => Seen::New,
                    (Some(_), Some(_)) => {
                        Seen::Neither("both at its place and in the holding area".to_owned())
                    }
                    (None, None) => {
                        Seen::Neither("neither at its place nor in the holding area".to_owned())
                    }
                    (Some(_), None) => Seen::Neither("changed at its place".to_owned()),
                })
            }
            Change::DeleteKey { key } => match self.sys.reg_export_key(&real(&self.hives, key)?)? {
                None => Ok(Seen::New),
                Some(now) => match self.export(at, step) {
                    Ok(saved) if trees_equal(&saved, &now) => Ok(Seen::Old),
                    Ok(_) => Ok(Seen::Neither(
                        "the key is partly removed or changed".to_owned(),
                    )),
                    Err(e) => Ok(Seen::Neither(e.to_string())),
                },
            },
            Change::RemovePackage { .. } => {
                let now = read_state(&self.sys, &self.hives, &step.change)?;
                Ok(
                    if now.exists() == step.old.exists() || self.app_there(&step.old)? {
                        Seen::Old
                    } else {
                        Seen::New
                    },
                )
            }
            change => {
                let now = read_state(&self.sys, &self.hives, change)?;
                Ok(if now == step.new {
                    Seen::New
                } else if now == step.old {
                    Seen::Old
                } else {
                    Seen::Neither(now.to_string())
                })
            }
        }
    }

    /// The hash of a key as its export has it: every value, subkey and rule of it. None for a key
    /// that isn't there.
    fn key_digest(&self, key: &RegKey) -> SysResult<Option<String>> {
        let Some(tree) = self.sys.reg_export_key(&real(&self.hives, key)?)? else {
            return Ok(None);
        };
        serde_json::to_vec(&tree)
            .map(|bytes| Some(digest(&bytes)))
            .map_err(|e| SysError::new(ErrorKind::Other, e.to_string()))
    }

    /// A key removal's saved export, checked against its hash.
    fn export(&self, at: Pos, step: &Step) -> Result<RegTree, UndoError> {
        let path = self
            .held(at, step)
            .ok_or_else(|| UndoError::HoldingMissing("no export recorded".to_owned()))?;
        let bytes = fs::read(path)
            .map_err(|e| UndoError::HoldingMissing(format!("the key's export: {e}")))?;
        // The digest is of the key alone, as it was compared before it was removed.
        let tree: Option<RegTree> = serde_json::from_slice(&bytes).ok();
        let same = |tree: &RegTree| {
            let bytes = serde_json::to_vec(tree).ok();
            bytes.is_some_and(|b| step.digest.as_deref() == Some(digest(&b).as_str()))
        };
        tree.filter(same)
            .ok_or_else(|| UndoError::HoldingMissing("the key's export was changed".to_owned()))
    }

    // ---- Recovery ----

    /// Looks again at the apps whose removal Windows hadn't answered in time, and writes down what
    /// became of each: gone, or still there. One that can't be read stays unknown, and so does one
    /// that is there less than ten minutes after it was first noted that its outcome isn't known (as
    /// Windows gave no answer, or at the first look after a crash): Windows may still remove it. The
    /// time of the request itself says nothing, as the computer may have been off since. (A known
    /// limit: when it goes off right after that first look, its time off counts too; "still there" is
    /// written down then, and the list of removed apps compares that with Windows.) A restart of the
    /// computer proves nothing, as Windows can go on after it; while Windows says that it is at work
    /// on the app, it stays unknown.
    /// One whose way back a crash cut was gone before: it is back when it is there, else its removal
    /// stands.
    ///
    /// Only these are looked at. What is written down as done, undone or not made stays so in the
    /// journal, whatever became of the app since: the person, the Store or Windows itself may have
    /// brought it back or removed it, also right after a power cut. Whoever shows apps from the
    /// journal has to compare them with what Windows has now.
    pub fn settle_apps(&mut self) -> Result<Vec<(u64, u32, Found)>, EngineError> {
        let now = self.now();
        let this = &*self;
        let unknown: Vec<(Pos, Duration, bool, Step)> = this
            .batches
            .values()
            .flat_map(|b| b.steps.values().map(move |s| (b, s)))
            .filter(|(_, s)| matches!(s.status, Status::Unknown(_)) && s.step.change.removes_app())
            // Whether this account has it says nothing of another's.
            .filter(|(b, s)| !this.foreign(b, &s.step, false))
            .map(|(b, s)| {
                // Either way: a clock set back mustn't make it wait for years.
                let waited = Duration::from_millis(now.abs_diff(s.unknown_since.unwrap_or(s.time)));
                ((b.id, s.seq), waited, s.undoing, s.step.clone())
            })
            .collect();
        let mut settled = Vec::new();
        for ((batch, seq), waited, undoing, step) in unknown {
            let over = || {
                let Change::RemovePackage { package } = &step.change else {
                    return false;
                };
                match self.sys.app_at_work(package) {
                    Ok(at_work) => !at_work && waited >= SETTLED,
                    Err(_) => waited >= SETTLED_UNTOLD,
                }
            };
            let found = match self.seen((batch, seq), &step) {
                Ok(Seen::New) if undoing => Found::NotUndone,
                Ok(Seen::Old) if undoing => Found::Undone,
                Ok(Seen::New) => Found::Applied,
                Ok(Seen::Old) if over() => Found::NotApplied,
                Ok(_) | Err(_) => continue,
            };
            self.append(Record::Recovered {
                batch,
                seq,
                time: self.now(),
                found: found.clone(),
            })?;
            settled.push((batch, seq, found));
        }
        Ok(settled)
    }

    /// What the journal says of a change after lines of it were lost ([`Engine::open_damaged`]):
    /// a file is held when it is found in the holding area by its id, and nothing is deleted.
    fn settle_doubtful(&mut self, recovery: &mut Recovery) -> Result<(), EngineError> {
        let doubtful: Vec<(Pos, Status, Step)> = self
            .batches
            .values()
            .flat_map(|b| b.steps.values().map(move |s| ((b.id, s.seq), s)))
            .filter(|(_, s)| s.doubtful)
            .map(|(at, s)| (at, s.status.clone(), s.step.clone()))
            .collect();
        for (at, status, step) in doubtful {
            let found = if self.moved(at, &step).is_some() {
                (status != Status::Done).then_some(Found::Applied)
            } else if status == Status::Purging {
                match self.held_there(at, &step) {
                    Ok(true) if step.change.moves() => Some(Found::Unknown(
                        "it was about to be deleted, and another file is in its place".to_owned(),
                    )),
                    Ok(true) => Some(Found::Unknown("it was about to be deleted".to_owned())),
                    Ok(false) => Some(Found::Purged),
                    // Not known now: it must not be deleted by the next start.
                    Err(e) => Some(Found::Unknown(format!("couldn't be read: {e}"))),
                }
            } else if status == Status::Done && step.change.moves() {
                match self.seen(at, &step) {
                    Ok(Seen::Old) => Some(Found::Undone),
                    Ok(Seen::Neither(why)) => Some(Found::Unknown(why)),
                    Ok(Seen::New) | Err(_) => None,
                }
            } else {
                // Settled by what follows, or as the lines say.
                None
            };
            let Some(found) = found else { continue };
            let mut records = Vec::new();
            if found == Found::Applied {
                records.extend(self.lock_again(at, &step));
            }
            records.push(Record::Recovered {
                batch: at.0,
                seq: at.1,
                time: self.now(),
                found: found.clone(),
            });
            self.append_all(records)?;
            recovery.found.push((at.0, at.1, found));
        }
        Ok(())
    }

    /// A cut can leave the first lines of a write: a set of which a part was to be deleted for good
    /// goes whole, since half a database is worth nothing. Not after damage, where nothing is deleted.
    fn go_on_with_sets(&mut self) -> Result<(), EngineError> {
        // Only one still to be settled says so: after damage none is, and a part of the set that is
        // gone by then says nothing of the rest.
        let gone = |s: &&StepView| s.status == Status::Purging;
        let mut intents = Vec::new();
        for b in self.batches.values() {
            let begun: HashSet<u32> = b
                .steps
                .values()
                .filter(gone)
                .filter_map(|s| s.step.set)
                .collect();
            let unsure: HashSet<u32> = b
                .steps
                .values()
                .filter(|s| s.doubtful)
                .filter_map(|s| s.step.set)
                .collect();
            for s in b.steps.values().filter(|s| s.status == Status::Done) {
                if s.step
                    .set
                    .is_some_and(|set| begun.contains(&set) && !unsure.contains(&set))
                    && !self.foreign(b, &s.step, true)
                {
                    intents.push(Record::PurgeIntent {
                        batch: b.id,
                        seq: s.seq,
                        time: self.now(),
                    });
                }
            }
        }
        self.append_all(intents)
    }

    fn recover(&mut self) -> Result<Recovery, EngineError> {
        let mut recovery = Recovery::default();
        self.settle_doubtful(&mut recovery)?;
        self.go_on_with_sets()?;
        let this = &*self;
        let cut: Vec<(u64, u32, Status, Step)> = this
            .batches
            .values()
            .flat_map(|b| {
                b.steps
                    .values()
                    .filter(move |s| {
                        matches!(
                            s.status,
                            Status::Pending | Status::Undoing | Status::Purging
                        ) && !match b.account {
                            // Whose it was isn't known: only an account's own registry can't be
                            // told by looking.
                            None => s.status != Status::Purging && per_account(&s.step),
                            Some(_) => this.foreign(b, &s.step, s.status == Status::Purging),
                        }
                    })
                    .map(|s| (b.id, s.seq, s.status.clone(), s.step.clone()))
            })
            .collect();
        recovery.found.extend(self.settle(cut)?);
        // What an earlier run couldn't lock down.
        let open: Vec<(Pos, Step)> = self
            .batches
            .values()
            .flat_map(|b| b.steps.values().map(move |s| ((b.id, s.seq), s)))
            .filter(|(_, s)| s.unlocked && s.status == Status::Done)
            .map(|(at, s)| (at, s.step.clone()))
            .collect();
        for (at, step) in open {
            if let Some(lock) = self.lock_again(at, &step) {
                self.append(lock)?;
            }
        }
        let open: Vec<u64> = self
            .batches
            .values()
            .filter(|b| b.end.is_none())
            .map(|b| b.id)
            .collect();
        for batch in open {
            let time = self.now();
            self.append(Record::End {
                batch,
                time,
                end: End::Interrupted,
            })?;
            recovery.interrupted.push(batch);
        }
        Ok(recovery)
    }

    /// Looks at steps whose outcome isn't written down (changes, undos and deletions for good), and writes
    /// down what became of each. One that can't be told yet stays open.
    fn settle(
        &mut self,
        steps: Vec<(u64, u32, Status, Step)>,
    ) -> Result<Vec<(u64, u32, Found)>, EngineError> {
        let mut found_so = Vec::new();
        // Nothing is written in the registry meanwhile: each hive once.
        let mut on_disk: HashMap<String, bool> = HashMap::new();
        for (batch, seq, status, step) in steps {
            // As in the run itself: on the disk before anything is said of it. What a cut could still
            // take back stays open, with its saved copy.
            if status != Status::Purging
                && let Some(hive) = self.hive((batch, seq))
            {
                let on_disk = *on_disk.entry(hive).or_insert_with(|| {
                    let flushed = self.flush_registry((batch, seq));
                    if let Err(e) = &flushed {
                        tracing::warn!(batch, seq, error = %e.log_form(), "change not on the disk yet");
                    }
                    flushed.is_ok()
                });
                if !on_disk {
                    continue;
                }
            }
            let found = match status {
                Status::Purging => match self.delete_holding((batch, seq), &step) {
                    Ok(_) => Found::Purged,
                    Err(e) => match to_look_at(&e) {
                        Some(found) => found,
                        // Left as purging: the next purge tries again. Never undoable again.
                        None => continue,
                    },
                },
                Status::Undoing if self.moved((batch, seq), &step).is_some() => Found::NotUndone,
                _ if self.moved((batch, seq), &step).is_some() => Found::Applied,
                _ => match (self.seen((batch, seq), &step), status) {
                    // What is held stays unsettled until it can be looked at.
                    (Err(_), _) if step.change.moves() => continue,
                    (Err(e), _) => Found::Unknown(format!("couldn't be read: {e}")),
                    (Ok(Seen::New), Status::Pending) => Found::Applied,
                    // Windows goes on when the program that asked is gone.
                    (Ok(Seen::Old), Status::Pending) if step.change.removes_app() => {
                        Found::Unknown("Windows may still be removing it".to_owned())
                    }
                    (Ok(Seen::Old), Status::Pending) => Found::NotApplied,
                    // A move is one step: nothing held and something at its place is a file that
                    // never went, and was written, or made anew, by its program since the crash.
                    (Ok(Seen::Neither(_)), Status::Pending)
                        if step.change.moves()
                            && matches!(self.held_there((batch, seq), &step), Ok(false))
                            && step.change.path().is_some_and(|(path, _)| {
                                matches!(self.sys.path_info(path), Ok(Some(_)))
                            }) =>
                    {
                        Found::NotApplied
                    }
                    // It is emptied only after its copy is whole: what emptied it, or wrote to it, was
                    // its program.
                    (Ok(Seen::Neither(_)), Status::Pending)
                        if matches!(self.copy_is_whole((batch, seq), &step), Ok(Some(false))) =>
                    {
                        Found::NotApplied
                    }
                    // Another folder is there, and the old one is still held: it wasn't put back.
                    (Ok(Seen::Neither(_)), Status::Undoing)
                        if self.made_again((batch, seq), &step) =>
                    {
                        Found::NotUndone
                    }
                    // Its removal was cut, or an undo that put it back: what is missing can come back.
                    (Ok(Seen::Neither(_)), _) if self.half_removed((batch, seq), &step) => {
                        Found::Partial
                    }
                    (Ok(Seen::Old), _) => Found::Undone,
                    (Ok(Seen::New), _) => Found::NotUndone,
                    (Ok(Seen::Neither(why)), _) => Found::Unknown(why),
                },
            };
            // Held after all, and the crash may have come before its lockdown: locked before it is
            // written down as settled, since no later start looks at a settled one again.
            let mut records = Vec::new();
            if matches!(found, Found::Applied | Found::NotUndone) {
                records.extend(self.lock_again((batch, seq), &step));
            }
            records.push(Record::Recovered {
                batch,
                seq,
                time: self.now(),
                found: found.clone(),
            });
            self.append_all(records)?;
            tracing::warn!(batch, seq, found = found.label(), "open change settled");
            found_so.push((batch, seq, found));
        }
        Ok(found_so)
    }

    /// This account's changes to the registry whose outcome is open: Windows couldn't put them, or their
    /// undo, on the disk.
    fn open_in_registry(&self) -> Vec<(u64, u32, Status, Step)> {
        self.batches
            .values()
            .flat_map(|b| b.steps.values().map(move |s| (b, s)))
            .filter(|(b, s)| {
                matches!(s.status, Status::Pending | Status::Undoing)
                    && s.step.change.key().is_some()
                    && !self.foreign(b, &s.step, false)
            })
            .map(|(b, s)| (b.id, s.seq, s.status.clone(), s.step.clone()))
            .collect()
    }

    /// Whether a step was another account's: everything in the person's own journal, and an entry
    /// of `HKCU` in the administrators', where it would name this account's. What is held of
    /// the latter is deleted all the same (`deleting`).
    /// A batch whose account isn't known counts as another's.
    fn foreign(&self, batch: &BatchView, step: &Step, deleting: bool) -> bool {
        let Some(account) = &batch.account else {
            return true;
        };
        account != self.hives.account() && (self.places.is_some() || !deleting && per_account(step))
    }

    // ---- Undo ----

    /// Undoes one change (`batch`, number `seq`).
    pub fn undo_change(
        &mut self,
        batch: u64,
        seq: u32,
        options: UndoOptions,
    ) -> Result<(), UndoError> {
        let mut report = UndoReport::default();
        self.undo_list(
            &[(batch, seq)],
            options,
            &mut report,
            &RunProgress::default(),
        );
        match report.failed.pop() {
            Some((_, _, e)) => Err(e),
            None => Ok(()),
        }
    }

    /// Whether the app of a removal that is undone, or that never happened, is gone all the same:
    /// removed again by somebody, or by our own request after all. It can be put back then, by its
    /// last removal. An error when Windows can't say: it isn't called gone.
    fn app_gone(&self, at: Pos, step: &Step) -> Result<bool, UndoError> {
        let family = |s: &Step| match &s.old {
            State::Package(Some(p)) if s.change.removes_app() => p.family.clone(),
            _ => None,
        };
        let Some(ours) = family(step) else {
            return Ok(false);
        };
        if self.app_there(&step.old).map_err(UndoError::System)? {
            return Ok(false);
        }
        let same = |s: &Step| family(s).is_some_and(|f| f.eq_ignore_ascii_case(&ours));
        let steps = self.batches.values().rev().flat_map(|b| {
            let steps = b.steps.values().rev();
            steps.map(move |s| (b, s))
        });
        for (b, s) in steps {
            if (b.id, s.seq) <= at {
                break;
            }
            if same(&s.step) && !self.foreign(b, &s.step, false) {
                return Err(UndoError::Conflict {
                    batch: b.id,
                    seq: s.seq,
                });
            }
        }
        Ok(true)
    }

    /// Whether a change can be undone now, and what its undo needs.
    fn undo_check(
        &self,
        batch: u64,
        seq: u32,
        options: UndoOptions,
        standing: &TargetIndex,
        guard: &Guard,
    ) -> Result<UndoPlan, UndoError> {
        let view = self
            .batches
            .get(&batch)
            .and_then(|b| b.steps.get(&seq))
            .ok_or(UndoError::NoSuchChange)?;
        let mut half = false;
        // Whatever a cut left unknown of it: the old folder is held, and another is at its place.
        let again = matches!(view.status, Status::Done | Status::Unknown(_))
            && self.made_again((batch, seq), &view.step);
        match &view.status {
            _ if again => {}
            Status::Done => {}
            // What is left of a half removed key is as it was, or its program wrote there since. Of
            // the other kinds none is half made: what is neither as before nor as changed isn't ours.
            Status::Failed { partial: true } => {
                half = !options.force && self.half_removed((batch, seq), &view.step);
            }
            Status::Undone | Status::Failed { partial: false }
                if self.app_gone((batch, seq), &view.step)? => {}
            Status::Failed { partial: false } => return Err(UndoError::NothingToUndo),
            // Windows may still be at it: what is there now says nothing.
            Status::Unknown(_) if view.step.change.removes_app() => {
                return Err(UndoError::NotKnownYet);
            }
            Status::Unknown(why) if !options.force => return Err(UndoError::Drifted(why.clone())),
            Status::Unknown(_) => {}
            Status::Undone => return Err(UndoError::AlreadyUndone),
            Status::Purging | Status::Purged => return Err(UndoError::Purged),
            // What isn't on the disk yet (the change, or an undo of it) can be put back in the running
            // Windows all the same: what is there now says how.
            Status::Pending | Status::Undoing if view.step.change.key().is_some() => {
                half = !options.force && self.half_removed((batch, seq), &view.step);
            }
            Status::Pending | Status::Undoing => return Err(UndoError::Pending),
        }
        let over = match (options.force, half) {
            (true, _) => Over::All,
            (false, true) => Over::Missing,
            (false, false) => Over::Nothing,
        };
        let step = &view.step;
        // Half a database, beside the one its program made since.
        let set_gone = |s: &StepView| {
            s.step.set == step.set && matches!(s.status, Status::Purging | Status::Purged)
        };
        if step.set.is_some() && self.batches[&batch].steps.values().any(set_gone) {
            return Err(UndoError::Purged);
        }
        let undo = step.change.undo(&step.old);
        if !undo.is_automatic() {
            return Err(UndoError::NotUndoable(undo));
        }
        if self.batches.get(&batch).is_some_and(|b| {
            // Whose it was is lost: the person can say that it is theirs, but for an account's own
            // registry, where another's would be written into this one's.
            let said = b.account.is_none() && options.force && !per_account(step);
            self.foreign(b, step, false) && !said
        }) {
            return Err(UndoError::OtherAccount);
        }
        // Before what a later change took in the new folder: that isn't in the old one's way.
        if again
            && self
                .check(&step.change, guard, &mut IdCache::default())
                .is_ok()
        {
            return Ok(UndoPlan::Revert(Box::new(step.clone()), None, over));
        }
        // A later change that still stands on the same target comes first.
        if let Some((b, s)) = standing.find(&step.change.target(&self.hives), (batch, seq)) {
            return Err(UndoError::Conflict { batch: b, seq: s });
        }
        // Its place is checked before the system is read there (a link key on the way would
        // be read through), and again right before the undo.
        if let Err(r) = self.check(&step.change, guard, &mut IdCache::default()) {
            return Err(UndoError::Refused(r));
        }
        match self.seen((batch, seq), step).map_err(UndoError::System)? {
            Seen::New => {}
            // Already as before: nothing to write; recorded as undone.
            Seen::Old => return Ok(UndoPlan::AlreadyBefore),
            Seen::Neither(now) if over == Over::Nothing => return Err(UndoError::Drifted(now)),
            Seen::Neither(_) => {}
        }
        if let Change::Clean { .. }
        | Change::Remove { .. }
        | Change::RemoveEmptyFolder { .. }
        | Change::Truncate { .. } = step.change
        {
            // Nothing can be moved back without its holding item, force or not.
            let held = match self.held((batch, seq), step) {
                Some(item) => self.sys.path_info(&item).map_err(UndoError::System)?,
                None => None,
            };
            if held.is_none() {
                return Err(UndoError::HoldingMissing(
                    "not in the holding area".to_owned(),
                ));
            }
            // Half a copy never goes over a log, force or not.
            let whole = self.copy_is_whole((batch, seq), step);
            if whole.map_err(UndoError::System)? == Some(false) {
                return Err(UndoError::HoldingMissing(
                    "its copy was never finished".to_owned(),
                ));
            }
        }
        let tree = match step.change {
            Change::DeleteKey { .. } => Some(self.export((batch, seq), step)?),
            _ => None,
        };
        Ok(UndoPlan::Revert(Box::new(step.clone()), tree, over))
    }

    /// Undoes changes of one batch, in the order given (at most [`CHUNK`]): their undo intents
    /// reach the disk together before any is undone, their outcomes together after.
    fn undo_chunk(
        &mut self,
        chunk: &[(u64, u32)],
        options: UndoOptions,
        standing: &mut TargetIndex,
        report: &mut UndoReport,
        progress: &RunProgress,
    ) {
        // The chunk's own changes are undone together, last first: none blocks another.
        let targets: Vec<Option<crate::model::Target>> = chunk
            .iter()
            .map(|&(b, s)| self.step(b, s).map(|v| v.step.change.target(&self.hives)))
            .collect();
        for (t, &pos) in targets.iter().zip(chunk) {
            if let Some(t) = t {
                standing.remove(t, pos);
            }
        }
        // The checks of each batch's run, with the exclusions it was run with.
        let mut guards: HashMap<u64, Guard> = HashMap::new();
        for &(batch, _) in chunk {
            guards.entry(batch).or_insert_with(|| {
                let exclusions = self
                    .batches
                    .get(&batch)
                    .map(|b| b.exclusions.clone())
                    .unwrap_or_default();
                self.guard(&exclusions)
            });
        }
        let mut results: Vec<Option<UndoError>> = Vec::with_capacity(chunk.len());
        let mut plans = Vec::new();
        let mut intents = Vec::new();
        // Those that never stood whole: a failed undo doesn't make them so.
        let mut unsure = HashSet::new();
        // Those that were open: they stay so until they are undone, and on the disk.
        let mut open = HashSet::new();
        for (i, &(batch, seq)) in chunk.iter().enumerate() {
            let status = self.step(batch, seq).map(|s| &s.status);
            if status.is_some_and(|s| *s != Status::Done) {
                unsure.insert(i);
            }
            if matches!(status, Some(Status::Pending | Status::Undoing)) {
                open.insert(i);
            }
            match self.undo_check(batch, seq, options, standing, &guards[&batch]) {
                Ok(plan) => {
                    let time = self.now();
                    intents.push(Record::UndoIntent { batch, seq, time });
                    plans.push((i, plan));
                    results.push(None);
                }
                Err(e) => results.push(Some(e)),
            }
        }
        if let Err(e) = self.append_intents(intents, true) {
            for (i, _) in plans {
                results[i] = Some(UndoError::Journal(e.to_string()));
            }
        } else {
            let mut after = Vec::new();
            let mut undone = Vec::new();
            for (i, plan) in plans {
                let _one = progress.one();
                let (batch, seq) = chunk[i];
                let mut partial = false;
                let result = match plan {
                    UndoPlan::AlreadyBefore => Ok(()),
                    UndoPlan::Revert(step, tree, over) => {
                        let guard = &guards[&batch];
                        // Right before it: the same checks as before the change itself, so an
                        // undo never writes through a link made since, outside its root, or
                        // into Mister Cleaner's own or the batch's excluded files.
                        match self.check(&step.change, guard, &mut IdCache::default()) {
                            Err(r) => Err(UndoError::Refused(r)),
                            // Up to a whole chunk was undone since its place was looked at.
                            Ok(_) if self.made_again((batch, seq), &step) => {
                                self.leave_the_new_folder((batch, seq), &step)
                            }
                            Ok(checked) => {
                                self.free_to_undo((batch, seq), &step, over).and_then(|()| {
                                    let at = (batch, seq);
                                    let r = self.revert(at, &step, tree.as_ref(), &checked, over);
                                    // Its program was faster.
                                    if r.is_err() && self.made_again(at, &step) {
                                        let left = self.leave_the_new_folder(at, &step);
                                        if left.is_err() {
                                            after.extend(self.lock_again(at, &step));
                                        }
                                        return left;
                                    }
                                    if over == Over::Nothing && self.found_taken(at, &step, &r) {
                                        // Nothing was written: it stands as it was made.
                                    } else if r.is_err() && self.moved(at, &step).is_some() {
                                        // Still held, whole: it stands, locked down again.
                                        after.extend(self.lock_again(at, &step));
                                    } else {
                                        // Did it put part back before failing?
                                        // An app is back or it isn't: its removal stands.
                                        partial = r.is_err()
                                            && !step.change.removes_app()
                                            && !matches!(self.seen(at, &step), Ok(Seen::New));
                                    }
                                    r.map_err(match step.change.undo(&step.old) {
                                        Undo::Try => UndoError::NotBack,
                                        _ => UndoError::System,
                                    })
                                })
                            }
                        }
                    }
                };
                match result {
                    Ok(()) => undone.push(i),
                    Err(e) => {
                        let time = self.now();
                        // As done, its saved copy could be deleted for good. An app has none: it was gone
                        // before the try, and is back or it isn't.
                        if unsure.contains(&i)
                            && let Some(step) = self.step(batch, seq).map(|s| s.step.clone())
                            && !step.change.removes_app()
                        {
                            partial |= match self.seen((batch, seq), &step) {
                                Ok(Seen::Old) => false,
                                // Whole as changed: a held file stands, and can go back later. An empty
                                // folder may hold what a program put in it meanwhile.
                                Ok(Seen::New) => matches!(
                                    step.change,
                                    Change::DeleteKey { .. } | Change::RemoveEmptyFolder { .. }
                                ),
                                _ => true,
                            };
                        }
                        let log = match &e {
                            UndoError::System(e) | UndoError::NotBack(e) => e.log_form(),
                            _ => "refused".to_owned(),
                        };
                        tracing::warn!(batch, seq, error = %log, "undo failed");
                        if !open.contains(&i) {
                            after.push(Record::UndoFailed {
                                batch,
                                seq,
                                time,
                                error: e.to_string(),
                                partial,
                            });
                        }
                        results[i] = Some(e);
                    }
                }
            }
            // On the disk before "undone" is, also what was found as it was before: a power cut
            // would take it back, and no later undo or purge would know. All after the last write,
            // since one flush writes every key of a hive.
            for i in undone {
                let (batch, seq) = chunk[i];
                match self.flush_registry((batch, seq)) {
                    Ok(()) => {
                        let time = self.now();
                        after.push(Record::Undone { batch, seq, time });
                    }
                    // No outcome: the disk may have all of it, a part or nothing. It stays open, with
                    // its saved copy, and the next undo or start looks again.
                    Err(e) => {
                        tracing::warn!(batch, seq, error = %e.log_form(), "undo not on the disk");
                        results[i] = Some(UndoError::NotOnDisk(e));
                    }
                }
            }
            if let Err(e) = self.append_all(after) {
                // The undos happened; the next open finds them so.
                tracing::error!("undo outcomes not journalled: {e}");
            }
        }
        for ((&(batch, seq), result), t) in chunk.iter().zip(results).zip(targets) {
            match result {
                None => report.undone.push((batch, seq)),
                Some(e) => {
                    // Still standing: it blocks earlier changes on the same target.
                    if let (Some(t), true) = (t, self.stands(batch, seq)) {
                        standing.insert(&t, (batch, seq));
                    }
                    report.failed.push((batch, seq, e));
                }
            }
        }
        tracing::info!(
            undone = report.undone.len(),
            failed = report.failed.len(),
            "changes undone"
        );
    }

    /// Puts on the disk what a change, or its undo, wrote in the registry; nothing for the others.
    fn flush_registry(&mut self, (batch, seq): Pos) -> SysResult<()> {
        let key = self.step(batch, seq).and_then(|s| s.step.change.key());
        match key {
            Some(key) => self.sys.reg_flush(&real(&self.hives, &key)?),
            None => Ok(()),
        }
    }

    /// The hive a change writes in, by its name; none when it writes in no registry.
    fn hive(&self, (batch, seq): Pos) -> Option<String> {
        let key = self.step(batch, seq)?.step.change.key()?;
        // Its root and the first part of its path: `hklm\software`, `hku\<sid>`.
        Some(match self.hives.canon(&key) {
            Some(path) => path.split('\\').take(2).collect::<Vec<_>>().join("\\"),
            // By itself: once too often is no harm.
            None => key.to_string().to_lowercase(),
        })
    }

    /// Whether an undo that wasn't to write over anything found its place taken, and wrote nothing.
    fn found_taken(&self, at: Pos, step: &Step, undone: &SysResult<()>) -> bool {
        let Err(e) = undone else { return false };
        match (&step.change, e.kind) {
            (Change::DeleteKey { .. }, ErrorKind::AlreadyExists) => true,
            (Change::Truncate { .. }, ErrorKind::Changed) => true,
            // Refused at the open, or with a part of the content written already: another program
            // can hold a lock on the rest of the file.
            (Change::Truncate { .. }, ErrorKind::InUse) => {
                matches!(self.seen(at, step), Ok(Seen::New))
            }
            _ => false,
        }
    }

    /// Whether a plain folder is at the place of a folder that was removed: not a link, nor one kept in the
    /// cloud. Its program made it anew.
    fn there_again(&self, change: &Change) -> bool {
        let Change::RemoveEmptyFolder { path, .. } = change else {
            return false;
        };
        matches!(self.sys.path_info(path), Ok(Some(p)) if p.dir)
            && matches!(self.sys.look(path), Ok(Some(f)) if f.kind == EntryKind::Folder && !f.cloud)
    }

    /// [`Engine::there_again`], and the old one is still held, with nothing in it.
    fn made_again(&self, at: Pos, step: &Step) -> bool {
        self.there_again(&step.change)
            && self.moved(at, step).is_some_and(|id| {
                let held = self.held(at, step);
                held.is_some_and(|h| matches!(self.sys.folder_is_empty(&h, id), Ok(true)))
            })
    }

    /// The undo of an emptied folder that is there again: the new one stays as it is, with its own rights
    /// and dates, and the empty one that was held goes. The deletion itself says whether it is empty.
    fn leave_the_new_folder(&mut self, at: Pos, step: &Step) -> Result<(), UndoError> {
        let held = self.held_or_err(at, step).map_err(UndoError::System)?;
        let id = expect_id(step.id).map_err(UndoError::System)?;
        self.sys
            .delete_empty_folder(&held, id)
            .map_err(|e| match e.kind {
                ErrorKind::AlreadyExists => UndoError::Drifted(
                    "another folder is there, and something is in the held one".to_owned(),
                ),
                _ => UndoError::System(e),
            })
    }

    /// Looks at a change's place again right before its undo writes there: what another program made
    /// since is left, unless the person said that it may go. A half removed key has to be one still.
    fn free_to_undo(&self, at: Pos, step: &Step, over: Over) -> Result<(), UndoError> {
        // An app's undo asks Windows itself.
        if over == Over::All || step.change.removes_app() {
            return Ok(());
        }
        match self.seen(at, step).map_err(UndoError::System)? {
            Seen::Neither(_) if over == Over::Missing && self.half_removed(at, step) => Ok(()),
            Seen::Neither(now) => Err(UndoError::Drifted(now)),
            Seen::New | Seen::Old => Ok(()),
        }
    }

    /// Writes a step's old state back. `checked` is what the check right before it read: a
    /// file or folder goes back only into the folder it saw. Without the person's word ([`Over::All`]),
    /// a key or a file's content that is there by then isn't written over: the same call says so.
    fn revert(
        &mut self,
        at: Pos,
        step: &Step,
        tree: Option<&RegTree>,
        checked: &Checked,
        over: Over,
    ) -> SysResult<()> {
        let old_value = match &step.old {
            State::Value(v) => v.clone(),
            _ => None,
        };
        match &step.change {
            Change::SetValue { key, name, .. } | Change::DeleteValue { key, name } => {
                self.revert_value(key, name, old_value.as_ref(), &step.created_keys)
            }
            Change::HideMenuEntry { hide, .. } => {
                let (key, name, _) = hide.value();
                self.revert_value(&key, &name, old_value.as_ref(), &step.created_keys)
            }
            Change::DeleteKey { key } => match tree {
                Some(tree) => {
                    let key = real(&self.hives, key)?;
                    if over != Over::Missing {
                        return self.sys.reg_import_key(&key, tree, over != Over::All);
                    }
                    self.complete_key(&key, tree)
                }
                None => Err(SysError::new(ErrorKind::NotFound, "the key's export")),
            },
            Change::Clean { path, .. }
            | Change::Remove { path, .. }
            | Change::RemoveEmptyFolder { path, .. } => {
                let from = self.held_or_err(at, step)?;
                // The holding item is the file the change moved (a rename keeps its identity),
                // with its own security back first. One with other names may never have been locked,
                // and they may have been given another since: only when it is locked now.
                let id = expect_id(step.id)?;
                let shared = self.moved(at, step).is_some_and(|now| now.links > 1);
                let locked =
                    self.places.is_none() && (!shared || self.sys.has_held_security(&from, id)?);
                if let (Some(sddl), true) = (&step.security, locked) {
                    self.sys.set_file_security(&from, id, sddl)?;
                }
                self.sys
                    .move_path(&from, path, id, expect_id(checked.parent)?)
            }
            Change::Truncate { path, .. } => {
                let copy = self.held_or_err(at, step)?;
                // The file the change emptied, and no other.
                let id = expect_id(step.id)?;
                self.sys.write_back(&copy, path, id, over != Over::All)?;
                // The copy isn't needed any more; a purge removes it if this fails.
                let _ = delete_copy(&mut self.sys, &copy);
                Ok(())
            }
            Change::ServiceStart { service, .. } => match step.old {
                State::Service(Some(start)) => self.sys.set_service_start(service, start),
                _ => Err(SysError::new(ErrorKind::NotFound, "no old start type")),
            },
            Change::Task { task, .. } => match step.old {
                State::Task(Some(on)) => self.sys.set_task_enabled(task, on),
                _ => Err(SysError::new(ErrorKind::NotFound, "no old task state")),
            },
            Change::RemovePackage { .. } => match &step.old {
                State::Package(Some(PackageInfo {
                    family: Some(family),
                    ..
                })) if step.change.removes_app() => {
                    // Judged by whether it is there, not by what the call said.
                    let said = self.sys.register_app(family);
                    let there = self.sys.has_app(family).map_err(|e| {
                        let why = format!("it couldn't be looked for afterwards: {e}");
                        SysError::new(ErrorKind::NoAnswer, why)
                    })?;
                    match (there, said) {
                        (true, _) => Ok(()),
                        (false, Err(e)) => Err(e),
                        (false, Ok(())) => Err(SysError::new(ErrorKind::Other, "it isn't back")),
                    }
                }
                _ => Err(SysError::new(
                    ErrorKind::Unsupported,
                    "this removal isn't undone by Mister Cleaner",
                )),
            },
        }
    }

    /// Makes what is missing of a half removed key, each missing part a new key, as long as the rest is as
    /// in its copy: looked at before it, and after it, when all of it has to be there.
    fn complete_key(&mut self, key: &RegKey, saved: &RegTree) -> SysResult<()> {
        let changed = || {
            let why = "its program changed the key as it was put back";
            SysError::new(ErrorKind::Changed, why)
        };
        let now = self.sys.reg_export_key(key)?;
        if now.as_ref().is_some_and(|now| !left_of(saved, now)) {
            return Err(changed());
        }
        let mut missing = Vec::new();
        missing_of(key, saved, now.as_ref(), &mut missing);
        for (key, tree) in missing {
            self.sys.reg_import_key(&key, tree, true)?;
        }
        match self.sys.reg_export_key(key)? {
            Some(now) if left_of(saved, &now) && left_of(&now, saved) => Ok(()),
            _ => Err(changed()),
        }
    }

    fn revert_value(
        &mut self,
        key: &RegKey,
        name: &str,
        old: Option<&crate::model::RegValue>,
        created: &[RegKey],
    ) -> SysResult<()> {
        let key = &real(&self.hives, key)?;
        // Only what the write could have created: the key itself and the keys above it, never
        // a trunk, whatever the journal says.
        let canon = |k: &RegKey| self.hives.canon(k).unwrap_or_default();
        let own = canon(key);
        let created: Vec<RegKey> = created
            .iter()
            .filter_map(|k| self.hives.real(k))
            .filter(|k| {
                let c = canon(k);
                !c.is_empty() && crate::model::key_within(&own, &c) && !Hives::is_trunk(&c)
            })
            .collect();
        match old {
            Some(v) => self.sys.reg_set_value(key, name, v),
            None => {
                match self.sys.reg_delete_value(key, name) {
                    Ok(()) => {}
                    Err(e) if e.kind == ErrorKind::NotFound => {}
                    Err(e) => return Err(e),
                }
                // The keys the write created go too, deepest first, when nothing else is in them.
                for k in created.iter().rev() {
                    match self.sys.reg_delete_empty_key(k) {
                        Ok(()) => {}
                        Err(e)
                            if matches!(e.kind, ErrorKind::NotFound | ErrorKind::AlreadyExists) => {
                        }
                        Err(e) => return Err(e),
                    }
                }
                Ok(())
            }
        }
    }

    /// Undoes a batch: its changes that stand, last first. Goes on past a change it can't undo
    /// (an app removal, a change made since by something else) and reports each.
    pub fn undo_batch(&mut self, batch: u64, options: UndoOptions) -> UndoReport {
        self.undo_batch_counted(batch, options, &RunProgress::default())
    }

    /// [`Engine::undo_batch`], counted for a page, which can stop it ([`UndoReport::not_begun`]).
    pub fn undo_batch_counted(
        &mut self,
        batch: u64,
        options: UndoOptions,
        progress: &RunProgress,
    ) -> UndoReport {
        let mut report = UndoReport::default();
        self.undo_batch_into(batch, options, &mut report, progress);
        report
    }

    fn undo_batch_into(
        &mut self,
        batch: u64,
        options: UndoOptions,
        report: &mut UndoReport,
        progress: &RunProgress,
    ) {
        let Some(b) = self.batches.get(&batch) else {
            report.failed.push((batch, 0, UndoError::NoSuchChange));
            return;
        };
        let list: Vec<(u64, u32)> = b
            .steps
            .values()
            .rev()
            .filter(|s| !matches!(s.status, Status::Undone | Status::Failed { partial: false }))
            .map(|s| (batch, s.seq))
            .collect();
        progress.count_from_0(list.len());
        self.undo_list(&list, options, report, progress);
    }

    /// Undoes changes in the order given.
    fn undo_list(
        &mut self,
        list: &[(u64, u32)],
        options: UndoOptions,
        report: &mut UndoReport,
        progress: &RunProgress,
    ) {
        self.undo_in_chunks(list, options, report, progress);
        self.keep_spare_again();
    }

    fn undo_in_chunks(
        &mut self,
        list: &[(u64, u32)],
        options: UndoOptions,
        report: &mut UndoReport,
        progress: &RunProgress,
    ) {
        let mut standing = TargetIndex::default();
        for b in self.batches.values() {
            for s in b.steps.values() {
                // Another account's entry only has the same name as this one's.
                if self.stands(b.id, s.seq) && !self.foreign(b, &s.step, false) {
                    standing.insert(&s.step.change.target(&self.hives), (b.id, s.seq));
                }
            }
        }
        // A chunk's undos are checked before any of them is made, so a chunk never holds two on
        // the same target (a value set by two batches is undone one batch at a time). An app is a
        // chunk of its own, as when it was removed.
        let mut start = 0;
        let mut in_chunk = TargetIndex::default();
        let app = |engine: &Self, (batch, seq): (u64, u32)| {
            let step = engine.step(batch, seq);
            step.is_some_and(|s| s.step.change.removes_app())
        };
        for (i, &(batch, seq)) in list.iter().enumerate() {
            let target = self
                .step(batch, seq)
                .map(|s| s.step.change.target(&self.hives));
            let clash = target
                .as_ref()
                .is_some_and(|t| in_chunk.find(t, (0, 0)).is_some());
            let alone = i > start && (app(self, list[i]) || app(self, list[i - 1]));
            if i > start && (clash || alone || i - start == CHUNK) {
                if !self.undo_or_stop(list, start..i, options, &mut standing, report, progress) {
                    return;
                }
                start = i;
                in_chunk = TargetIndex::default();
            }
            if let Some(t) = &target {
                in_chunk.insert(t, (batch, seq));
            }
        }
        if start < list.len() {
            let last = start..list.len();
            self.undo_or_stop(list, last, options, &mut standing, report, progress);
        }
    }

    /// Undoes one chunk of the list, or stops before it, but never inside a set: what is left of a
    /// set begun before is undone first. False when it stopped: the rest is in the report, and
    /// stands as it did.
    fn undo_or_stop(
        &mut self,
        list: &[(u64, u32)],
        chunk: std::ops::Range<usize>,
        options: UndoOptions,
        standing: &mut TargetIndex,
        report: &mut UndoReport,
        progress: &RunProgress,
    ) -> bool {
        let set = |&(batch, seq): &(u64, u32)| Some((batch, self.step(batch, seq)?.step.set?));
        let mut end = chunk.end;
        if progress.is_stopping() {
            end = chunk.start;
            while end > 0
                && end < chunk.end
                && set(&list[end]).is_some_and(|s| Some(s) == set(&list[end - 1]))
            {
                end += 1;
            }
        }
        if end > chunk.start {
            self.undo_chunk(&list[chunk.start..end], options, standing, report, progress);
            // Those refused before any was undone count too.
            progress.count_is(end);
        }
        if end == chunk.end {
            return true;
        }
        report.not_begun.extend(&list[end..]);
        false
    }

    fn step(&self, batch: u64, seq: u32) -> Option<&StepView> {
        self.batches.get(&batch).and_then(|b| b.steps.get(&seq))
    }

    /// Whether a change stands (or may): an undo of an earlier one on its target waits for it.
    fn stands(&self, batch: u64, seq: u32) -> bool {
        self.step(batch, seq).is_some_and(|s| match s.status {
            // Another folder is at its place: what was in the old one can go into that.
            _ if self.there_again(&s.step.change) => false,
            // Nothing of it is held any more (a virus scanner took it, or nobody knows): no undo of
            // it can come first, so none is waited for. (What is at its place now is never written
            // over.)
            Status::Done | Status::Unknown(_) if s.step.change.moves() => {
                !matches!(self.held_there((batch, seq), &s.step), Ok(false))
            }
            Status::Done
            | Status::Pending
            | Status::Undoing
            | Status::Unknown(_)
            | Status::Failed { partial: true } => true,
            _ => false,
        })
    }

    /// Undoes every batch started at `since` or later, newest first.
    pub fn undo_since(&mut self, since: SystemTime, options: UndoOptions) -> UndoReport {
        let since = ms(since);
        let ids: Vec<u64> = self
            .batches
            .values()
            .rev()
            .filter(|b| b.time >= since)
            .map(|b| b.id)
            .collect();
        let mut list = Vec::new();
        for id in ids {
            if let Some(b) = self.batches.get(&id) {
                list.extend(
                    b.steps
                        .values()
                        .rev()
                        .filter(|s| {
                            !matches!(s.status, Status::Undone | Status::Failed { partial: false })
                        })
                        .map(|s| (id, s.seq)),
                );
            }
        }
        let mut report = UndoReport::default();
        self.undo_list(&list, options, &mut report, &RunProgress::default());
        report
    }

    // ---- Purge ----

    /// Deletes for good what an undo of the batches of this kind, started before `before`, would need,
    /// of the changes that are settled ([`Engine::purge_batch`]).
    ///
    /// Nothing in the app may call this yet. It goes by the clock alone, and a clock that stood in the past
    /// and is put right makes a clean of a minute ago look years old: its undo would end at once. Who
    /// calls it has to count the days that the app has really seen pass, and to give the batches that are
    /// old by that count. Until then room is made only when the person asks for it, one batch by its number.
    pub fn purge(
        &mut self,
        kind: BatchKind,
        before: SystemTime,
    ) -> Result<PurgeReport, EngineError> {
        let before = ms(before);
        let old = |b: &&BatchView| b.kind == kind && b.time < before;
        let batches = self.batches.values().filter(old).map(|b| b.id).collect();
        self.free(batches, &RunProgress::default())
    }

    /// Deletes for good what an undo of this batch would need: the files and folders held for it, the
    /// saved copies of its keys, and the old data of its registry values, which only the journal has:
    /// it is rewritten without them ([`PurgeReport::still_told`]). The kept copies of a damaged journal
    /// aren't touched. A purged change can't be undone. One that a crash cut, of unknown outcome, or of
    /// a batch that hasn't ended is kept: an undo may still need it. A set goes whole or not at all.
    /// Of a batch the journal doesn't know, nothing is purged.
    pub fn purge_batch(&mut self, batch: u64) -> Result<PurgeReport, EngineError> {
        self.purge_batch_counted(batch, &RunProgress::default())
    }

    /// [`Engine::purge_batch`], counted for a page, which can stop it
    /// ([`PurgeReport::not_begun`]).
    pub fn purge_batch_counted(
        &mut self,
        batch: u64,
        progress: &RunProgress,
    ) -> Result<PurgeReport, EngineError> {
        self.free(
            self.batches
                .contains_key(&batch)
                .then_some(batch)
                .into_iter()
                .collect(),
            progress,
        )
    }

    fn free(
        &mut self,
        batch_ids: Vec<u64>,
        progress: &RunProgress,
    ) -> Result<PurgeReport, EngineError> {
        if self.poisoned {
            return Err(EngineError::Poisoned);
        }
        let mut report = PurgeReport::default();
        // (batch, seq, already purging, step) of every item to delete; batches left unsettled.
        let mut doomed: Vec<(u64, u32, bool, Step)> = Vec::new();
        let mut unsettled = Vec::new();
        // The sets of which something is kept.
        let mut kept_sets: HashSet<(u64, u32)> = HashSet::new();
        for batch in &batch_ids {
            let b = &self.batches[batch];
            for s in b.steps.values() {
                let held = s.step.holding.is_some();
                let over = matches!(
                    s.status,
                    Status::Undone | Status::Failed { partial: false } | Status::Purged
                );
                let other = !held && !of_value(&s.step.change);
                if other && over {
                    continue;
                }
                // Another account's registry can't be put on the disk from here (see below).
                if other || self.foreign(b, &s.step, held) {
                    unsettled.push(b.id);
                    report.kept.push((b.id, s.seq));
                    kept_sets.extend(s.step.set.map(|set| (b.id, set)));
                    continue;
                }
                // Of unknown outcome, and nothing of it is held: no undo can need it, and it would
                // keep its batch, and the rest of its set, for ever.
                let nothing_held = matches!(s.status, Status::Unknown(_))
                    && s.step.change.path().is_some()
                    && matches!(self.held_there((b.id, s.seq), &s.step), Ok(false));
                match s.status {
                    Status::Done | Status::Purging if b.end.is_some() => {
                        doomed.push((b.id, s.seq, s.status == Status::Purging, s.step.clone()));
                    }
                    Status::Unknown(_) if nothing_held && b.end.is_some() => {
                        doomed.push((b.id, s.seq, false, s.step.clone()));
                    }
                    // Its export isn't needed any more (the key is back, or never went).
                    Status::Undone | Status::Failed { partial: false } | Status::Purged => {
                        let item = self.held((b.id, s.seq), &s.step);
                        if let (Change::Truncate { .. }, Some(copy)) = (&s.step.change, &item)
                            && matches!(self.sys.path_info(copy), Ok(Some(_)))
                        {
                            let _ = delete_copy(&mut self.sys, copy);
                        }
                        if let (Change::DeleteKey { .. }, Some(export)) = (&s.step.change, &item) {
                            let _ = fs::remove_file(export);
                        }
                    }
                    _ => {
                        unsettled.push(b.id);
                        report.kept.push((b.id, s.seq));
                        kept_sets.extend(s.step.set.map(|set| (b.id, set)));
                    }
                }
            }
        }
        doomed.retain(|(batch, seq, purging, step)| {
            let goes = *purging
                || step
                    .set
                    .is_none_or(|set| !kept_sets.contains(&(*batch, set)));
            if !goes {
                report.kept.push((*batch, *seq));
            }
            goes
        });
        // A removal that is only in memory would be back after a power cut, with nothing left that
        // tells of it: on the disk first, each key once.
        let mut flushed: HashMap<String, Option<String>> = HashMap::new();
        doomed.retain(|(batch, seq, purging, step)| {
            let Some(key) = step.change.key().filter(|_| !purging) else {
                return true;
            };
            if self.foreign(&self.batches[batch], step, false) {
                return true;
            }
            let error = flushed
                .entry(key.to_string().to_lowercase())
                .or_insert_with(|| {
                    let done = self.flush_registry((*batch, *seq));
                    done.err().map(|e| e.to_string())
                });
            if let Some(e) = error {
                unsettled.push(*batch);
                report.failed.push((*batch, *seq, e.clone()));
            }
            error.is_none()
        });
        // Its removal isn't on the disk, so it stays, and with it the rest of its set.
        let stays: HashSet<(u64, u32)> = report
            .failed
            .iter()
            .filter_map(|(batch, seq, _)| Some((*batch, self.step(*batch, *seq)?.step.set?)))
            .collect();
        doomed.retain(|(batch, seq, purging, step)| {
            let goes = *purging || step.set.is_none_or(|set| !stays.contains(&(*batch, set)));
            if !goes {
                unsettled.push(*batch);
                report.kept.push((*batch, *seq));
            }
            goes
        });
        // As in a run: the lines of a set reach the disk in one write.
        let mut chunks: Vec<&[(u64, u32, bool, Step)]> = Vec::new();
        let mut rest = &doomed[..];
        while !rest.is_empty() {
            let mut end = rest.len().min(CHUNK);
            let set = |i: usize| rest[i].3.set.map(|set| (rest[i].0, set));
            while end < rest.len() && set(end).is_some() && set(end) == set(end - 1) {
                end += 1;
            }
            let (chunk, after) = rest.split_at(end);
            chunks.push(chunk);
            rest = after;
        }
        progress.count_from_0(doomed.len());
        for chunk in chunks {
            // A chunk never ends inside a set.
            if progress.is_stopping() {
                for (batch, seq, purging, _) in chunk {
                    unsettled.push(*batch);
                    match purging {
                        true => {
                            let why = "its deletion was stopped before its end".to_owned();
                            report.failed.push((*batch, *seq, why));
                        }
                        false => report.not_begun.push((*batch, *seq)),
                    }
                }
                continue;
            }
            let mut intents = Vec::new();
            for (batch, seq, purging, _) in chunk {
                if !purging {
                    let time = self.now();
                    intents.push(Record::PurgeIntent {
                        batch: *batch,
                        seq: *seq,
                        time,
                    });
                }
            }
            // From here on these changes can't be undone, whatever happens next.
            if let Err(e) = self.append_intents(intents, true) {
                return Err(not_all_deleted(e, report));
            }
            let mut after = Vec::new();
            for (batch, seq, _, step) in chunk {
                let _one = progress.one();
                match self.delete_holding((*batch, *seq), step) {
                    Ok(bytes) => {
                        let time = self.now();
                        after.push(Record::Purged {
                            batch: *batch,
                            seq: *seq,
                            time,
                        });
                        report.purged.push((*batch, *seq));
                        report.bytes += bytes;
                    }
                    Err(e) => {
                        unsettled.push(*batch);
                        let Some(found) = to_look_at(&e) else {
                            report.failed.push((*batch, *seq, e.to_string()));
                            continue;
                        };
                        let time = self.now();
                        after.push(Record::Recovered {
                            batch: *batch,
                            seq: *seq,
                            time,
                            found,
                        });
                        report.kept.push((*batch, *seq));
                    }
                }
            }
            if let Err(e) = self.append_all(after) {
                return Err(not_all_deleted(e, report));
            }
        }
        for batch in batch_ids {
            if !unsettled.contains(&batch) {
                // Empty now; a folder with anything left stays.
                let _ = fs::remove_dir(self.holding.join(format!("b{batch}")));
            }
        }
        // What the values held is in their lines.
        let purged: HashSet<Pos> = report.purged.iter().copied().collect();
        let told: Vec<Pos> = doomed
            .iter()
            .filter(|(batch, seq, _, step)| {
                of_value(&step.change) && purged.contains(&(*batch, *seq))
            })
            .map(|(batch, seq, ..)| (*batch, *seq))
            .collect();
        if !told.is_empty() {
            let rewritten = self.compact().is_ok();
            report.still_told = !rewritten || told.iter().any(|at| self.step(at.0, at.1).is_some());
        }
        self.keep_spare_again();
        tracing::info!(
            purged = report.purged.len(),
            kept = report.kept.len(),
            failed = report.failed.len(),
            "holding area purged"
        );
        Ok(report)
    }

    /// The batch folders in the holding area that no batch of the journal owns, oldest first:
    /// what the batches of a journal set aside ([`crate::journal::set_aside`]) or lost moved
    /// there. The engine can't undo those any more; a person decides whether they go
    /// ([`Engine::purge_orphaned`]).
    pub fn orphaned(&self) -> Vec<u64> {
        let Ok(entries) = fs::read_dir(&self.holding) else {
            return Vec::new();
        };
        let mut found: Vec<u64> = entries
            .filter_map(|e| e.ok())
            .filter_map(|e| e.file_name().to_str()?.strip_prefix('b')?.parse().ok())
            .filter(|b| !self.batches.contains_key(b))
            .collect();
        found.sort_unstable();
        found
    }

    /// What lies in the folder of a batch the journal knows, but belongs to none of its changes
    /// (their lines were lost): its batch, and where it is. Shown, never touched.
    pub fn stray_items(&self) -> Vec<(u64, PathBuf)> {
        let mut found = Vec::new();
        for b in self.batches.values() {
            let folder = self.holding.join(format!("b{}", b.id));
            let known: HashSet<PathBuf> = b
                .steps
                .values()
                .filter_map(|s| self.held((b.id, s.seq), &s.step))
                .collect();
            let Ok(entries) = fs::read_dir(&folder) else {
                continue;
            };
            let mut stray: Vec<PathBuf> = entries
                .filter_map(|e| Some(folder.join(e.ok()?.file_name())))
                .filter(|item| !known.contains(item))
                .collect();
            stray.sort();
            found.extend(stray.into_iter().map(|item| (b.id, item)));
        }
        found
    }

    /// Whether something is held that no line of the journal tells of, though its line had arrived. A
    /// key's copy is saved before its line, so one whose key is still there, as it was or changed
    /// since, tells of no lost line. One whose key is gone does: its removal came after the line. Not
    /// when the journal has that change as skipped: its line is there, and something else took the key.
    fn held_without_a_line(&self) -> bool {
        let unowned = self.orphaned().into_iter().flat_map(|b| {
            let entries = fs::read_dir(self.holding.join(format!("b{b}")));
            entries.into_iter().flatten().flatten().map(|e| e.path())
        });
        self.stray_items()
            .into_iter()
            .map(|(batch, item)| (Some(batch), item))
            .chain(unowned.map(|item| (None, item)))
            .any(|(batch, item)| {
                let name = item.file_name().and_then(|n| n.to_str());
                let skipped = |seq| {
                    let view = batch.and_then(|b| self.batches.get(&b));
                    view.is_some_and(|v| v.skipped.iter().any(|(n, _)| *n == seq))
                };
                match name.and_then(copy_number) {
                    None => true,
                    Some((seq, _)) if skipped(seq) => false,
                    // Never finished, so no line and no removal came after it.
                    Some((_, false)) => false,
                    // Flushed before it got its name: a cut leaves it whole, with its key's name.
                    Some((_, true)) => {
                        let saved = fs::read(&item).ok();
                        let saved = saved.and_then(|b| serde_json::from_slice::<SavedKey>(&b).ok());
                        let there = saved.and_then(|s| self.sys.reg_export_key(&s.key?).ok()?);
                        there.is_none()
                    }
                }
            })
    }

    /// Removes the copies of keys that a cut left before their lines were written: of a batch that was
    /// cut, numbered behind everything the journal knows of it, and only when the key is there just as
    /// the copy has it. One that was never written to its end can't bring anything back, and goes too.
    /// Any other stays and is shown ([`Engine::stray_items`]).
    ///
    /// The folder of a batch is made just before its first line: one that a cut left without any goes
    /// too, if it is really empty. Never a link.
    fn remove_unused_copies(&mut self) {
        // The empty folders of a journal set aside keep its numbers from being given twice.
        let unowned = match self.journal.has_one_aside() {
            true => Vec::new(),
            false => self.orphaned(),
        };
        for batch in unowned {
            let folder = self.holding.join(format!("b{batch}"));
            if fs::symlink_metadata(&folder).is_ok_and(|m| m.file_type().is_dir()) {
                // Windows refuses it while anything is in it.
                let _ = fs::remove_dir(&folder);
            }
        }
        for (batch, item) in self.stray_items() {
            let Some(view) = self.batches.get(&batch) else {
                continue;
            };
            let known = view.steps.keys().copied();
            let last = known.chain(view.skipped.iter().map(|(seq, _)| *seq)).max();
            let name = item.file_name().and_then(|n| n.to_str());
            let Some((seq, whole)) = name.and_then(copy_number) else {
                continue;
            };
            if view.end != Some(End::Interrupted) || Some(seq) <= last {
                continue;
            }
            let unused = match fs::read(&item).map(|b| serde_json::from_slice::<SavedKey>(&b)) {
                Ok(Ok(SavedKey {
                    key: Some(key),
                    tree,
                })) => matches!(self.sys.reg_export_key(&key), Ok(Some(now)) if now == tree),
                Ok(Err(_)) => !whole,
                _ => false,
            };
            if unused {
                let removed = fs::remove_file(&item).is_ok();
                tracing::info!(batch, seq, removed, "unused copy of a key");
            }
        }
    }

    /// Deletes an orphaned batch folder ([`Engine::orphaned`]) and everything in it, for good:
    /// through [`System::delete_tree`], with the folder's identity read right before (no step
    /// pins one). A batch the journal owns is refused ([`ErrorKind::Invalid`]): its items go by
    /// [`Engine::purge`].
    pub fn purge_orphaned(&mut self, batch: u64) -> SysResult<()> {
        if self.batches.contains_key(&batch) {
            return Err(SysError::new(
                ErrorKind::Invalid,
                "the journal owns this batch: purge it",
            ));
        }
        let dir = self.holding.join(format!("b{batch}"));
        if let Some(id) = self.sys.file_id(&dir)? {
            self.sys.delete_tree(&dir, id)?;
        }
        // What is left of it (the key exports the engine wrote itself), in its own folder.
        match fs::remove_dir_all(&dir) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(SysError::new(ErrorKind::Other, e.to_string())),
        }
        tracing::info!(batch, "orphaned holding folder purged");
        Ok(())
    }

    // ---- Compaction ----

    /// Rewrites the journal without the batches nothing is left to do for: ended, every change
    /// undone, purged or failed without changing anything, and nothing left in their holding folder,
    /// which goes too. Of the newest batch the first and last line stay, so batch numbers go on. The
    /// journal is otherwise only ever appended to; this keeps it, and what opening and undo read, the
    /// size of what can still be undone. Returns how many batches went.
    pub fn compact(&mut self) -> Result<usize, EngineError> {
        if self.poisoned {
            return Err(EngineError::Poisoned);
        }
        let newest = self.batches.keys().next_back().copied();
        let mut gone: HashSet<u64> = self
            .batches
            .values()
            .filter(|b| b.end.is_some())
            .filter(|b| {
                b.steps.values().all(|s| {
                    matches!(
                        s.status,
                        Status::Undone | Status::Purged | Status::Failed { partial: false }
                    )
                })
            })
            .filter(|b| {
                let folder = self.holding.join(format!("b{}", b.id));
                // Empty after an undo: gone in one step, which Windows refuses while anything is in it.
                // Never a link, and never one of a batch that isn't settled (left out above).
                if fs::symlink_metadata(&folder).is_ok_and(|m| m.file_type().is_dir()) {
                    let _ = fs::remove_dir(&folder);
                }
                fs::symlink_metadata(&folder).is_err()
            })
            // The newest one, emptied before.
            .filter(|b| Some(b.id) != newest || !b.steps.is_empty())
            .map(|b| b.id)
            .collect();
        if gone.is_empty() {
            return Ok(0);
        }
        let path = self.holding.with_file_name(crate::journal::FILE);
        let kept: Vec<Record> = crate::journal::read(&path)?
            .into_iter()
            .filter(|r| match r.batch() {
                Some(b) if gone.contains(&b) => {
                    Some(b) == newest && matches!(r, Record::Batch { .. } | Record::End { .. })
                }
                _ => true,
            })
            .collect();
        if let Err(e) = self.journal.rewrite(&kept) {
            tracing::error!(error = %e.error.kind(), whole = e.whole, "change journal rewrite failed");
            if e.whole {
                // The old one is in its place and open: everything goes on with it.
                return Err(e.error.into());
            }
            // Where the journal stands isn't known for sure: nothing more until it opens again.
            self.poisoned = true;
            return Err(EngineError::Poisoned);
        }
        if let Some(batch) = newest.filter(|b| gone.remove(b)) {
            self.batches.entry(batch).and_modify(|b| {
                b.steps.clear();
                b.skipped.clear();
                b.left.clear();
                b.restore_point = None;
            });
        }
        self.batches.retain(|id, _| !gone.contains(id));
        tracing::info!(batches = gone.len(), "change journal compacted");
        Ok(gone.len())
    }

    /// Deletes a step's holding item; the bytes that gave back to the drive: those of each file whose last
    /// name went, in a folder too.
    fn delete_holding(&mut self, at: Pos, step: &Step) -> SysResult<u64> {
        let Some(path) = self.held(at, step) else {
            return Ok(0);
        };
        match &step.change {
            Change::DeleteKey { .. } => match fs::remove_file(&path) {
                Ok(()) => Ok(0),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(0),
                Err(e) => Err(SysError::new(ErrorKind::Other, e.to_string())),
            },
            _ => {
                if self.sys.path_info(&path)?.is_none() {
                    return Ok(0);
                }
                match &step.change {
                    Change::Truncate { .. } => delete_copy(&mut self.sys, &path),
                    // Itself only: what was made in it since is nobody's to delete unseen.
                    Change::RemoveEmptyFolder { .. } => self
                        .sys
                        .delete_empty_folder(&path, expect_id(step.id)?)
                        .map(|()| 0),
                    // The file or folder the change moved there, by the identity it was held
                    // with: nothing that took its place since.
                    _ => self.sys.delete_tree(&path, expect_id(step.id)?),
                }
            }
        }
    }
}

/// File ids of folders no change may touch, and of the folders above them.
#[derive(Debug, Default)]
struct Fence {
    inside: HashSet<(u64, u128)>,
    holders: HashSet<(u64, u128)>,
}

impl Fence {
    fn add<S: System>(&mut self, sys: &S, path: &Path) {
        if let Ok(Some(id)) = sys.file_id(path) {
            self.inside.insert(id.key());
        }
        for a in path.ancestors().skip(1) {
            if let Ok(Some(id)) = sys.file_id(a) {
                self.holders.insert(id.key());
            }
        }
    }
}

/// Why a change isn't made: what its report says of it, if it has a word, and the reason.
type Stays = (Option<Left>, String);

/// Why nothing of a set is made. With a number: that change isn't as it was, and the reason is its own.
type SetStays = (Option<u32>, Stays);

/// Why a change stays that could be made: change `of` of its set can't.
fn for_its_set(of: u32, (_, reason): &Stays) -> Stays {
    let reason = format!("its set stays, for change {of}: {reason}");
    (Some(Left::ItsSet), reason)
}

/// What a path's check read: its file id (none when missing), those of the folders above it
/// that exist, and the nearest of them (where an undo moves it back into).
#[derive(Debug, Default)]
struct Checked {
    target: Option<FileId>,
    above: Vec<(u64, u128)>,
    parent: Option<FileId>,
}

/// The file ids of a preview's changes so far, and of the folders above them.
#[derive(Default)]
struct IdIndex {
    targets: HashMap<(u64, u128), u32>,
    holders: HashMap<(u64, u128), u32>,
}

impl IdIndex {
    /// The latest change this one overlaps: the same file or folder, one above it, or (unless
    /// it is an empty folder's removal, which may follow them) one inside it.
    fn overlap(&self, c: &Checked, empty_folder: bool) -> Option<u32> {
        let t = c.target.map(|t| t.key());
        let same_or_above = t
            .iter()
            .chain(&c.above)
            .filter_map(|k| self.targets.get(k).copied());
        let inside = t
            .filter(|_| !empty_folder)
            .and_then(|k| self.holders.get(&k).copied());
        same_or_above.chain(inside).max()
    }

    fn insert(&mut self, c: &Checked, seq: u32) {
        if let Some(t) = c.target {
            self.targets.insert(t.key(), seq);
        }
        for a in &c.above {
            self.holders.insert(*a, seq);
        }
    }
}

/// What a preview or a batch checks every path and key against.
#[derive(Debug, Default)]
struct Guard {
    /// The volume serial of the holding area.
    holding_volume: Option<u64>,
    own: Fence,
    excluded: Protected,
    excluded_ids: Fence,
    /// The person's own engine: the identities of the folders it may change something in.
    places: Option<HashSet<(u64, u128)>>,
    personal: Personal,
}

/// The folders of the person's own things, by name and by identity.
#[derive(Debug, Default)]
struct Personal {
    names: HashSet<String>,
    ids: HashSet<(u64, u128)>,
    /// The folders above them, which would take them along.
    holders: HashSet<(u64, u128)>,
    /// Why one of them couldn't be told: nothing is changed then.
    unknown: Option<String>,
}

/// What was read during one preview or one chunk: file ids by path, and Store apps.
#[derive(Default)]
struct IdCache {
    files: HashMap<PathBuf, Option<FileId>>,
    apps: Rc<Vec<(PackageId, SysResult<Option<PackageInfo>>)>>,
}

impl IdCache {
    fn get<S: System>(&mut self, sys: &S, path: &Path) -> SysResult<Option<FileId>> {
        if let Some(id) = self.files.get(path) {
            return Ok(*id);
        }
        let id = sys.file_id(path)?;
        self.files.insert(path.to_owned(), id);
        Ok(id)
    }

    /// The same apps, and no files.
    fn only_apps(&self) -> IdCache {
        IdCache {
            apps: self.apps.clone(),
            ..IdCache::default()
        }
    }

    /// An app as it was read with the others, or now.
    fn package<S: System>(&self, sys: &S, id: &PackageId) -> SysResult<Option<PackageInfo>> {
        match self.apps.iter().find(|(p, _)| p == id) {
            Some((_, read)) => read.clone(),
            None => sys.package(id),
        }
    }
}

impl FileId {
    /// Whether two ids, read at different times, are one file's.
    pub fn same(&self, other: &FileId) -> bool {
        // Windows 7 has the low half of a volume's number only.
        let short = self.volume >> 32 == 0 || other.volume >> 32 == 0;
        self.id == other.id
            && (self.volume == other.volume || short && self.volume as u32 == other.volume as u32)
    }

    fn key(&self) -> (u64, u128) {
        (self.volume, self.id)
    }
}

/// Why a change's step couldn't be prepared.
enum Prep {
    /// The system or the disk failed: the batch stops.
    Halt(Halt, String),
    /// This change's undo couldn't be saved: it alone is left as it is.
    Skip(Left, String),
}

/// What [`Engine::apply`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Made {
    Yes,
    /// Made, but its held item couldn't be locked down, nor moved back.
    Unlocked,
    /// A folder that isn't empty: left.
    NotEmpty,
}

impl Prep {
    fn halt(e: impl fmt::Display) -> Prep {
        Prep::Halt(Halt::Broke, e.to_string())
    }
}

/// Whether every key of an export has its security descriptor: without it, an undo couldn't
/// put the key back exactly.
fn tree_complete(tree: &RegTree) -> bool {
    tree.security.is_some() && tree.subkeys.iter().all(tree_complete)
}

/// What an undo found it has to do.
enum UndoPlan {
    /// The target is already as before the change.
    AlreadyBefore,
    /// Write the old state back (with the key's export for a key removal).
    Revert(Box<Step>, Option<RegTree>, Over),
}

/// What an undo may write over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Over {
    /// Nothing that isn't as the change left it.
    Nothing,
    /// Nothing either: a key that was removed in part gets what is missing of it.
    Missing,
    /// Whatever is there: the person said so ([`UndoOptions::force`]).
    All,
}

/// The real key the system is handed ([`Hives::real`]); a merged view has none (and was
/// refused before it got here).
fn real(hives: &Hives, key: &RegKey) -> SysResult<RegKey> {
    hives
        .real(key)
        .ok_or_else(|| SysError::new(ErrorKind::Invalid, "HKCR and HKCC are views of other keys"))
}

/// The state a change leaves its target in.
fn new_state(change: &Change) -> State {
    match change {
        Change::SetValue { value, .. } => State::Value(Some(value.clone())),
        Change::HideMenuEntry { hide, .. } => State::Value(Some(hide.value().2)),
        Change::DeleteValue { .. } => State::Value(None),
        Change::DeleteKey { .. } => State::Key(false),
        Change::Clean { .. } | Change::Remove { .. } | Change::RemoveEmptyFolder { .. } => {
            State::Path(None)
        }
        Change::Truncate { .. } => State::Path(Some(PathInfo {
            dir: false,
            size: 0,
            modified: 0,
        })),
        Change::ServiceStart { start, .. } => State::Service(Some(*start)),
        Change::Task { enabled, .. } => State::Task(Some(*enabled)),
        Change::RemovePackage { .. } => State::Package(None),
    }
}

/// A change's target as the system shows it now.
fn read_state<S: System>(sys: &S, hives: &Hives, change: &Change) -> SysResult<State> {
    Ok(match change {
        Change::SetValue { key, name, .. } | Change::DeleteValue { key, name } => {
            State::Value(sys.reg_value(&real(hives, key)?, name)?)
        }
        Change::HideMenuEntry { hide, .. } => {
            let (key, name, _) = hide.value();
            State::Value(sys.reg_value(&real(hives, &key)?, &name)?)
        }
        Change::DeleteKey { key } => State::Key(sys.reg_key(&real(hives, key)?)?.is_some()),
        Change::Clean { path, .. }
        | Change::Remove { path, .. }
        | Change::Truncate { path, .. } => State::Path(sys.path_info(path)?),
        // A folder emptied by the batch's earlier changes has a new write time: only "a folder
        // is there" counts.
        Change::RemoveEmptyFolder { path, .. } => {
            State::Path(sys.path_info(path)?.map(|p| PathInfo {
                dir: p.dir,
                size: 0,
                modified: 0,
            }))
        }
        Change::ServiceStart { service, .. } => State::Service(sys.service_start(service)?),
        Change::Task { task, .. } => State::Task(sys.task_enabled(task)?),
        Change::RemovePackage { package } => State::Package(sys.package(package)?),
    })
}

/// A batch's error, with its report when something was made.
fn unwritten(e: EngineError, report: BatchReport) -> EngineError {
    if report.done.is_empty() && report.unknown.is_empty() && report.partial.is_none() {
        return e;
    }
    EngineError::NotWritten {
        full: matches!(e, EngineError::Full),
        report: Box::new(report),
    }
}

/// A deletion's error, with its report when something is gone.
fn not_all_deleted(e: EngineError, report: PurgeReport) -> EngineError {
    if report.purged.is_empty() {
        return e;
    }
    EngineError::NotAllDeleted {
        full: matches!(e, EngineError::Full),
        report: Box::new(report),
    }
}

/// Two exports compare equal whatever the order Windows listed values and subkeys in, and
/// whatever the case of names.
fn trees_equal(a: &RegTree, b: &RegTree) -> bool {
    fn norm(t: &RegTree) -> String {
        let mut values: Vec<String> = t
            .values
            .iter()
            .map(|v| {
                format!(
                    "{}={}:{:?}",
                    v.name.to_lowercase(),
                    v.value.kind,
                    v.value.data
                )
            })
            .collect();
        values.sort();
        // Class and volatility too: a key put back without them isn't the same key.
        values.push(format!("class={:?};volatile={}", t.class, t.volatile));
        let mut subs: Vec<String> = t
            .subkeys
            .iter()
            .map(|s| format!("[{}]{}", s.name.to_lowercase(), norm(s)))
            .collect();
        subs.sort();
        format!("{{{};{}}}", values.join(","), subs.join(","))
    }
    norm(a) == norm(b)
}

/// Whether `now` is what a removal of `saved` left when it was cut. Keys go from their subkeys up, each
/// whole: one that is there still has all its values, and only subkeys can be missing.
fn left_of(saved: &RegTree, now: &RegTree) -> bool {
    saved.same_values(&now.values)
        && (&saved.class, saved.volatile, &saved.security)
            == (&now.class, now.volatile, &now.security)
        && now
            .subkeys
            .iter()
            .all(|sub| saved.subkey(&sub.name).is_some_and(|s| left_of(s, sub)))
}

/// The parts of a key's saved copy that aren't there any more, each with its place: the whole key, or
/// subkeys at any depth.
fn missing_of<'a>(
    key: &RegKey,
    saved: &'a RegTree,
    now: Option<&RegTree>,
    missing: &mut Vec<(RegKey, &'a RegTree)>,
) {
    let Some(now) = now else {
        return missing.push((key.clone(), saved));
    };
    for sub in &saved.subkeys {
        missing_of(&key.child(&sub.name), sub, now.subkey(&sub.name), missing);
    }
}

/// Deletes a truncated file's copy, which the engine made in its own folder (its identity
/// read right before: no change pinned one).
fn delete_copy<S: System>(sys: &mut S, copy: &Path) -> SysResult<u64> {
    match sys.file_id(copy)? {
        Some(id) => sys.delete_tree(copy, id),
        None => Ok(0),
    }
}

/// Whether the file a check read now is the one the preview pinned (a change with nothing
/// pinned, not a file's, passes).
fn same_file(pinned: Option<FileId>, now: Option<FileId>) -> bool {
    match pinned {
        None => true,
        Some(p) => now.is_some_and(|n| n.key() == p.key()),
    }
}

/// `SYSTEM\Select\Current` missing or not a control set's number.
fn no_control_set() -> SysError {
    SysError::new(
        ErrorKind::NotFound,
        "the control set Windows started with can't be read",
    )
}

/// The identity a file operation is to check, or [`ErrorKind::Changed`] when there was none to
/// read (the target is gone, or its file system gives none).
fn expect_id(id: Option<FileId>) -> SysResult<FileId> {
    id.ok_or_else(|| SysError::new(ErrorKind::Changed, "no file identity to check"))
}

/// A step's holding item, relative to the holding folder: `b<batch>/<seq>` for a moved file or
/// folder and a truncated file's copy, `b<batch>/<seq>.key.json` for a key's export; none for
/// the other kinds.
fn holding_rel(batch: u64, seq: u32, change: &Change) -> Option<String> {
    match change {
        Change::DeleteKey { .. } => Some(format!("b{batch}/{seq}.key.json")),
        Change::Clean { .. }
        | Change::Remove { .. }
        | Change::RemoveEmptyFolder { .. }
        | Change::Truncate { .. } => Some(format!("b{batch}/{seq}")),
        _ => None,
    }
}

/// Milliseconds since 1970.
pub(crate) fn ms(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_millis() as u64
}

/// A change of one registry value: what its undo needs is in its line of the journal.
fn of_value(change: &Change) -> bool {
    matches!(change, Change::SetValue { .. } | Change::DeleteValue { .. })
}

/// Whether it changed an account's own registry (`HKCU`) or apps, which are others for each
/// account.
fn per_account(step: &Step) -> bool {
    if step.change.removes_app() {
        return true;
    }
    let key = step.change.key();
    key.is_some_and(|k| k.root == RegRoot::CurrentUser)
}

/// FNV-1a 64, as hex: a check that a key export is the one written.
pub(crate) fn digest(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// A key's saved copy: everything in it, and which key it is, for a copy that no line tells of.
#[derive(serde::Serialize, serde::Deserialize)]
struct SavedKey {
    #[serde(default)]
    key: Option<RegKey>,
    #[serde(flatten)]
    tree: RegTree,
}

/// A time as Windows keeps a file's: 100 ns since 1601; 0 for one before.
pub(crate) fn file_time(at: SystemTime) -> u64 {
    /// From 1601-01-01 to 1970-01-01.
    const BEFORE: u128 = 11_644_473_600 * 10_000_000;
    let ticks = match at.duration_since(UNIX_EPOCH) {
        Ok(since) => BEFORE + since.as_nanos() / 100,
        Err(e) => BEFORE.saturating_sub(e.duration().as_nanos().div_ceil(100)),
    };
    u64::try_from(ticks).unwrap_or(u64::MAX)
}

/// The number in the name of a key's saved copy, and whether it has the name of a finished one.
fn copy_number(name: &str) -> Option<(u32, bool)> {
    let (seq, whole) = match name.strip_suffix(".key.json") {
        Some(seq) => (seq, true),
        None => (name.strip_suffix(".key.tmp")?, false),
    };
    Some((seq.parse().ok()?, whole))
}

/// Writes a new file whole or not at all: a temporary file, flushed, then renamed. A file that
/// is already there is never written over.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::symlink_metadata(path).is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "a file of that name is already in the holding area",
        ));
    }
    let tmp = path.with_extension("tmp");
    let written = fs::File::create(&tmp)
        .and_then(|mut f| {
            put(&mut f, bytes)?;
            sync(&f, Synced::KeyCopy)
        })
        .and_then(|()| fs::rename(&tmp, path));
    if written.is_err() {
        // Nobody would take it away: its batch's folder would never be empty.
        let _ = fs::remove_file(&tmp);
    }
    written
}
