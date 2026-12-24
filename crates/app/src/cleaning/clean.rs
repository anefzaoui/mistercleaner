//! Cleaning, as Custom Clean's page has it (#19): what it orders ([`Cleaner`]) and what it is
//! told ([`News`]). The page never sees the change engine: [`super::real`] is its side. While
//! [`crate::abilities::CLEAN`] is off, only the stand-in ([`demo`]) answers, with made-up files, in debug
//! builds and tests, and Run Cleaner's button stays off.

#[cfg(any(test, debug_assertions))]
pub mod demo;
pub mod words;

use super::task::Selected;

/// Deleting for good: "Delete for good now" for a clean that is kept, and "Delete them now" in the
/// question before one. Off until a deletion has been
/// through its own power cuts in the test machines (#19). Off, the page doesn't mention it: a clean
/// is kept, and can be undone. The page takes it from here and nowhere else
/// ([`crate::pages::custom::Clean`]); only its tests and the stand-in can have it on.
pub const DELETING_FOR_GOOD: bool = false;

/// "Put back anyway", over what is in a file's place. Off until the engine's side is built: its last
/// look at each file, right before, is what the question promises. Taken as [`DELETING_FOR_GOOD`] is.
pub const PUT_BACK_ANYWAY: bool = false;

/// What the page orders. Each order returns at once; the answer comes as [`News`], with the number
/// the order had. One order that changes something at a time: the page gives the next one when the
/// last has been answered.
pub trait Cleaner {
    /// Looks at what cleaning `items` would do: nothing is changed, and no program is touched.
    /// Which programs run is asked once: what the plan leaves for one and what [`Looked::of`] is
    /// given are the same list, or files would go that neither the number nor "You lose" has.
    /// Again with the same items, it looks anew. An item that nothing can be done of yet has no part
    /// in the plan; of one that is partly built the plan says what isn't ([`Planned::missing`]).
    fn look(&mut self, order: u64, items: Vec<Selected>);
    /// Cleans what the look under this number told ([`Looked`]), the one the person said yes to,
    /// and nothing else. When it isn't there any more, nothing is cleaned: [`News::Failed`].
    fn clean(&mut self, order: u64, look: u64, how: How);
    /// Ends this look (then nothing is told of it any more), or this clean, undo or deletion after what
    /// it is at. Then it is answered as always, with what it didn't begin ([`End::Stopped`],
    /// [`PutBack::rest`], [`Deleted::rest`]): that stays as it was. One that was through already is
    /// told as whole.
    fn stop(&mut self, order: u64);
    /// Puts the files of these cleans back, in this order: the newest first, as a later clean may
    /// have taken the same file, or a folder that an earlier one's files go back into.
    fn undo(&mut self, order: u64, cleans: Vec<u64>);
    /// Puts these files back over what is in their place, and no others: the person was shown
    /// each. Each is looked at again right before, and one that isn't as it was when it was told
    /// of stays, as [`Kept::Newer`].
    fn put_back_anyway(&mut self, order: u64, files: Vec<CutFile>);
    /// Deletes the kept files of these cleans, and what an earlier deletion of them failed at.
    fn delete_for_good(&mut self, order: u64, cleans: Vec<u64>);
    /// Asks for the earlier cleans, the newest first. One that is undone or deleted as a whole isn't
    /// among them any more: the engine takes it out of its record, so what became of it is said by
    /// the answer to the order itself.
    fn ask_past(&mut self, order: u64);
    /// Asks for the files of an item or of an earlier clean.
    fn ask_files(&mut self, order: u64, of: Of);
    /// How far the order under way is, once that is known; read each frame, never waits.
    fn progress(&self) -> Option<Progress>;
    /// What came since the last call, and the number of the order it answers.
    fn news(&mut self) -> Option<(u64, News)>;
}

/// What happens to the files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum How {
    /// Kept: the clean can be undone.
    #[default]
    Keep,
    /// Kept first, as with [`How::Keep`], and when all of it is kept, deleted for good, the backup of
    /// the registry entries too. Stopped while it keeps, it deletes nothing, and is told as
    /// [`How::Keep`]. Stopped while it deletes, what it didn't come to is still kept and can be undone
    /// ([`Cleaned::kept`]). So one that is cut off can be told as well.
    DeleteNow,
}

/// Whose files are asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    /// All that would go by the look under this number, and nothing of what stays.
    Look(u64),
    /// An item of the last clean, by its place in [`Cleaned::items`].
    Item(usize),
    /// An earlier clean, by its number.
    Clean(u64),
}

/// What a cleaner tells the page.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Looked(Looked),
    Cleaned(Cleaned),
    /// The order wasn't started: nothing was changed, for sure.
    Failed(Failed),
    /// It ended early, or nobody knows how far it came. When that is known it is
    /// [`News::Cleaned`], [`News::PutBack`] or [`News::Deleted`], with what was done.
    Unfinished(Failed),
    PutBack(PutBack),
    Deleted(Deleted),
    Past(Vec<Past>),
    Files(Vec<File>),
}

/// How far an order is: files, emptied folders and registry entries together. One count for the whole
/// order, also when it is about several cleans ([`Progress::within`]): it never starts again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// Files and registry entries dealt with, those that stay included, and all there are. The
    /// engine counts both together (`RunProgress::counted`), each order from 0.
    pub done: u64,
    pub of: u64,
    /// The item it is at.
    pub item: Option<String>,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        self.done.min(self.of) as f32 / self.of.max(1) as f32
    }

    /// This, of one of several cleans, as a part of them all: the engine counts each from 0. `before`:
    /// what those before it had; `all`: what they have together.
    pub fn within(self, before: u64, all: u64) -> Progress {
        Progress {
            done: before + self.done.min(self.of),
            of: all,
            ..self
        }
    }
}

/// What a clean did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cleaned {
    /// Its number, when something of it is kept: also of a clean with [`How::DeleteNow`] that
    /// couldn't delete all of it. The list then has it as [`PastState::PartlyDeleted`].
    pub clean: Option<u64>,
    pub how: How,
    pub end: End,
    /// What went, and what stayed.
    pub all: Counts,
    pub items: Vec<ItemCleaned>,
    pub seconds: f32,
    /// Files that didn't fit any more.
    pub rest: u64,
    /// With [`How::DeleteNow`], stopped or ended while it deleted: so much of `all` is still kept,
    /// and can be undone.
    pub kept: Held,
    /// With [`How::DeleteNow`]: so much of `all` was begun on and couldn't be deleted. It is still
    /// there, and can only be deleted ([`PastState::PartlyDeleted`]).
    pub stuck: Held,
    /// [`Looked::databases`], of the look it cleaned.
    pub databases: (u64, u64),
    /// The programs that were started since the look, with what stayed for each. Those files are in
    /// [`Counts::left`] too, as in use; one with an item that nothing went of is in
    /// [`ItemCleaned::open`] instead.
    pub started: Vec<OpenProgram>,
    /// [`Deleted::still_told`], of a clean with [`How::DeleteNow`].
    pub still_told: bool,
    /// Registry keys that were begun and not finished: a part of them is gone, and their backup is
    /// kept. In no other count.
    pub half: u64,
    /// Nobody knows whether these went. In no other count, and an undo leaves them.
    pub unknown: Held,
}

/// How a clean ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum End {
    /// It went to its end. That alone says nothing of what it did: everything may have been skipped, so
    /// what the page says comes from the numbers of [`Cleaned`].
    #[default]
    Whole,
    /// By the person; so much wasn't looked at any more.
    Stopped(Held),
    /// By itself, on the way: what went until then is in the numbers.
    Broke {
        why: Failed,
        /// So much wasn't looked at any more.
        rest: Held,
    },
}

/// One item of a clean.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemCleaned {
    pub label: String,
    pub counts: Counts,
    /// Its program ran: nothing of it was tried. With the files that stayed for it.
    pub open: Option<OpenProgram>,
    /// What isn't done of it yet, so it is still there ([`Planned::missing`]).
    pub missing: Vec<&'static str>,
    /// Files that went and that it names too, but that are counted for another item ([`Planned::shared`]).
    pub shared: u64,
}

/// Why an order wasn't started, or not finished: [`News`] says which.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the engine's side tells the others (#19)")
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    /// No room to note what is moved: this drive is full.
    NoRoom(String),
    /// Other cleans took the places for kept files since the look, on a drive that has room: a new
    /// look counts them.
    TooMany,
    /// The record of what is moved can't be written, on a drive that has room.
    Unwritten,
    /// That record is damaged.
    Damaged,
    /// A newer Mister Cleaner wrote it.
    NewerRecord,
    /// The engine doesn't know any more what it wrote last: only a new start reads that again.
    Restart,
    /// Other accounts can write to the folder where the files are kept.
    Insecure(String),
    /// Another program has something in that folder open.
    InUse,
    /// Another Mister Cleaner is at work.
    Busy,
    /// Another page is.
    OtherPage,
    /// This Mister Cleaner is closing, or Windows is.
    Ending,
    /// Started as administrator.
    Raised,
    /// A folder of the person's can't be found.
    Folder(String),
    Inside,
}

/// An earlier clean.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Past {
    /// Its number; a later clean has a larger one.
    pub clean: u64,
    pub at: Moment,
    pub files: u64,
    pub bytes: u64,
    /// Registry keys and values.
    pub registry: u64,
    /// Folders that were removed, as they were empty.
    pub folders: u64,
    /// Without what `gone` and `unsure` count.
    pub state: PastState,
    /// What can't come back, as its kept copy is gone.
    pub gone: Held,
    /// What a crash left with nobody knowing what became of it. That stays so after a new start:
    /// neither an undo nor a deletion touches it.
    pub unsure: Held,
    /// The programs whose files are in what is kept, of which nobody can see whether they run.
    pub unseen: Vec<String>,
}

/// Files and registry entries of a clean, together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub files: u64,
    pub bytes: u64,
    /// Registry entries: a backup of them is kept.
    pub registry: u64,
    /// Emptied folders: an undo makes them again. Nothing of them is kept that could be deleted.
    pub folders: u64,
}

impl Held {
    pub fn any(self) -> bool {
        self.files + self.registry + self.folders > 0
    }

    /// It is one thing: "is", and not "are".
    pub fn one(self) -> bool {
        self.files + self.registry + self.folders == 1
    }

    /// There is something a deletion for good can take.
    pub fn takes_room(self) -> bool {
        self.files + self.registry > 0
    }

    pub fn without(self, less: Held) -> Held {
        Held {
            files: self.files.saturating_sub(less.files),
            bytes: self.bytes.saturating_sub(less.bytes),
            registry: self.registry.saturating_sub(less.registry),
            folders: self.folders.saturating_sub(less.folders),
        }
    }

    pub fn and(self, more: Held) -> Held {
        Held {
            files: self.files + more.files,
            bytes: self.bytes + more.bytes,
            registry: self.registry + more.registry,
            folders: self.folders + more.folders,
        }
    }
}

/// What can still be done with an earlier clean.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PastState {
    /// Its files are kept, and the backup of its registry entries.
    Kept,
    /// Undone, but this is still kept.
    PartlyUndone(Held),
    #[default]
    Undone,
    /// A deletion for good left this. `kept`: it wasn't begun on, so it is still kept and can be
    /// undone. `stuck`: it was begun on and failed. From then on an undo is refused, also of the
    /// other files of the same database; it can only be deleted.
    PartlyDeleted { kept: Held, stuck: Held },
    /// For good, the backup of its registry entries too.
    Deleted,
}

impl PastState {
    /// Something of it is still kept, and can be put back.
    pub fn held(self) -> bool {
        match self {
            PastState::Kept | PastState::PartlyUndone(_) => true,
            PastState::PartlyDeleted { kept, .. } => kept.any(),
            PastState::Undone | PastState::Deleted => false,
        }
    }

    /// Something of it is still there to delete, also what can't be put back any more.
    pub fn deletable(self) -> bool {
        match self {
            PastState::Kept => true,
            PastState::PartlyUndone(h) => h.takes_room(),
            PastState::PartlyDeleted { kept, stuck } => kept.and(stuck).takes_room(),
            PastState::Undone | PastState::Deleted => false,
        }
    }
}

/// A moment on this PC's clock. In the order of time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Moment {
    pub year: u16,
    pub day: Day,
    pub hour: u8,
    pub minute: u8,
    /// Of the day, and of the year, it is now.
    pub today: bool,
    pub this_year: bool,
}

/// What an undo did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PutBack {
    pub files: u64,
    pub registry: u64,
    /// Folders made again.
    pub folders: u64,
    /// The files that stay kept, and why.
    pub left: Vec<(Kept, u64)>,
    /// The registry entries that do.
    pub left_registry: Vec<(Kept, u64)>,
    /// The emptied folders that couldn't be made again. Nothing is kept of them.
    pub left_folders: Vec<(Kept, u64)>,
    /// The files that [`Kept::Cut`] counts.
    pub cut: Vec<CutFile>,
    /// The programs that ran, whose files [`Kept::Open`] counts.
    pub open: Vec<OpenProgram>,
    /// Not begun, as the person stopped it: still kept, for a later undo.
    pub rest: Held,
}

/// A file or registry key that an earlier undo was cut off in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CutFile {
    pub clean: u64,
    /// The cleaner's own number for it, and for what was in its place when this was told.
    pub id: u64,
    pub path: String,
    /// It is a registry key.
    pub registry: bool,
}

/// Why a file or a registry entry wasn't put back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// A program that has files in this clean runs: none of the clean is put back under it.
    Open,
    /// Something newer is in its place.
    Newer,
    /// A later clean took the same file.
    Later,
    /// The kept copy is gone.
    Missing,
    Denied,
    /// Its folder isn't safe any more.
    Unsafe,
    OtherAccount,
    /// What became of it in a crash isn't known, now or after a new start: it isn't put back, as
    /// what is in its place may be the file itself.
    Unknown,
    /// An earlier undo was cut off in the middle of it (a power cut), and the kept copy is whole.
    /// Told only when both are known for sure: else it is [`Kept::Newer`].
    Cut,
}

/// What a deletion for good did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Deleted {
    pub files: u64,
    pub bytes: u64,
    /// Registry entries whose backup is gone.
    pub registry: u64,
    /// What wasn't, files and backups together, and why. Whether it can still be undone:
    /// [`NotDeleted::begun`]. The other files of a database are counted with the one that failed.
    pub left: Vec<(NotDeleted, u64)>,
    /// Not begun, as the person stopped it: still kept, and can be undone.
    pub rest: Held,
    /// The old data of registry entries that were deleted is in the engine's record still: it goes
    /// once the rest of that clean is deleted too.
    pub still_told: bool,
}

/// Why something kept wasn't deleted for good.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the engine's side tells the others (#19)")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotDeleted {
    InUse,
    Denied,
    /// Windows couldn't say that it is gone for good: trying again may help.
    Unknown,
    /// What became of it in a crash isn't known. An undo doesn't put it back either
    /// ([`Kept::Unknown`]).
    Unsettled,
}

impl NotDeleted {
    /// Its deletion was begun: it can't be undone any more, though it is still there.
    pub fn begun(self) -> bool {
        self != NotDeleted::Unsettled
    }
}

/// A file of an item or of an earlier clean, or a registry key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: String,
    /// It is a registry key: it has no size.
    pub registry: bool,
    pub bytes: u64,
    pub fate: Fate,
}

/// What became of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Kept,
    Deleted,
    /// Its deletion failed: it can't be undone, only deleted.
    Stuck,
    /// The kept copy is gone: it can't come back.
    Lost,
    /// A registry key of which a part is gone; its backup is kept.
    Half,
    /// Nobody knows whether it went.
    Unknown,
    /// The clean ended before it came to this one.
    NotBegun,
    Back,
    /// A clean would take it.
    Goes,
    Stayed(Why),
}

/// What a clean would do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Looked {
    pub all: Counts,
    /// Every item something goes of, also those that cost the person nothing.
    pub goes: Vec<Goes>,
    /// What the person loses in this clean, by its name: "Firefox cookies".
    pub loses: Vec<String>,
    /// Programs of the ticked items that run now. A hint, told by their file names: which files
    /// are in use shows only when they are to be taken.
    pub open: Vec<OpenProgram>,
    /// Files that don't fit in this clean, as only so many are kept at once, all cleans
    /// together: they are for the next one, and aren't in `all`.
    pub rest: u64,
    /// Files that stay because they belong to databases, and their size. They are in no count, not in
    /// [`Counts::left`] either: this version leaves every database whole.
    pub databases: (u64, u64),
    /// How many files the record tells of now, all cleans together. One that was put back counts too,
    /// until all of its clean is undone or deleted: then the engine takes the clean out.
    pub held: u64,
    /// The programs of what goes that nobody can see running or not, each once: the person is asked to
    /// close them.
    pub unseen: Vec<String>,
    /// Items that nothing goes from, and not because their program runs.
    pub empty: usize,
    /// The look ended before it had seen everything: there may be more than this.
    pub partial: bool,
    /// So many of the files in `all` were listed by no item: they belong to a database that is, and
    /// can only go with it.
    pub added: u64,
}

/// An item of which something goes, as the question names it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Goes {
    pub label: String,
    pub what: Held,
    /// [`Planned::shared`].
    pub shared: u64,
    /// [`Planned::missing`].
    pub missing: Vec<&'static str>,
}

/// One item's part in a clean.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Planned {
    /// Its name in the list, with its group's: "Google Chrome - Cookies".
    pub label: String,
    /// What the person loses with it, by its name: "Firefox cookies". None for a cache.
    pub loses: Option<String>,
    /// The program that runs and keeps it out, named as in [`OpenProgram`].
    pub program: Option<String>,
    /// The program it belongs to, when nobody can see whether that one runs.
    pub unseen: Option<String>,
    pub counts: Counts,
    /// What Mister Cleaner can't do of it yet, so it is still there after the clean: "the list of
    /// pages you visited". Then only a part of what it loses goes.
    pub missing: Vec<&'static str>,
    /// Of its files, those that no item listed ([`Looked::added`]).
    pub added: u64,
    /// Files that go and that it names too, but that are counted for another ticked item: each file
    /// counts once. What the person loses with them is still lost, so it is told for this item too.
    /// The plan has them (`CleanPlan::takers`).
    pub shared: u64,
}

impl Looked {
    /// Adds the items up. This is the only way to a number and to "You lose", so both are told
    /// from the same plan: an item of a program that is open has no part in either (its files
    /// are left), and one that nothing goes from takes nothing from the person. `open`: the list
    /// the plan was made with, not a newer one.
    pub fn of(items: Vec<Planned>, open: Vec<OpenProgram>) -> Looked {
        let mut looked = Looked {
            open,
            ..Looked::default()
        };
        for item in items {
            let mut open = looked.open.iter_mut();
            if let Some(o) = open.find(|o| item.program.as_ref() == Some(&o.name)) {
                o.files += item.counts.files;
                o.bytes += item.counts.bytes;
                o.registry += item.counts.registry;
                continue;
            }
            let c = item.counts;
            // One that isn't built as a whole isn't said to have nothing.
            let goes = c.any() || item.shared > 0;
            looked.empty += usize::from(!goes && item.missing.is_empty());
            if goes {
                if let Some(name) = item.unseen.filter(|n| !looked.unseen.contains(n)) {
                    looked.unseen.push(name);
                }
                let part = !item.missing.is_empty();
                let what = item.loses.map(|what| match part {
                    true => format!("part of {what}"),
                    false => what,
                });
                if let Some(what) = what.filter(|w| !looked.loses.contains(w)) {
                    looked.loses.push(what);
                }
                looked.goes.push(Goes {
                    label: item.label,
                    what: c.held(),
                    shared: item.shared,
                    missing: item.missing,
                });
            }
            looked.all.add(c);
            looked.added += item.added;
        }
        looked
    }

    /// Not one file more can be kept: nothing can be cleaned before an earlier clean is undone or
    /// its files are deleted for good.
    pub fn full(&self) -> bool {
        self.all.files == 0 && self.rest > 0
    }
}

/// Files, emptied folders and registry entries, together.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub files: u64,
    pub bytes: u64,
    /// Registry keys and values.
    pub registry: u64,
    /// Folders that are removed, as nothing is in them any more.
    pub folders: u64,
    /// The files and folders that stay, and why.
    pub left: Vec<(Why, u64)>,
    /// The registry entries that do.
    pub left_registry: Vec<(Why, u64)>,
}

impl Counts {
    /// All items of a clean together: the result's first line and its rows then agree.
    pub fn of(items: &[ItemCleaned]) -> Counts {
        let mut all = Counts::default();
        for i in items {
            all.add(i.counts.clone());
        }
        all
    }

    /// Something goes, of whatever kind.
    pub fn any(&self) -> bool {
        self.held().any()
    }

    /// What goes, without what stays.
    pub fn held(&self) -> Held {
        Held {
            files: self.files,
            bytes: self.bytes,
            registry: self.registry,
            folders: self.folders,
        }
    }

    fn add(&mut self, c: Counts) {
        self.folders += c.folders;
        self.files += c.files;
        self.bytes += c.bytes;
        self.registry += c.registry;
        for (all, more) in [
            (&mut self.left, c.left),
            (&mut self.left_registry, c.left_registry),
        ] {
            for (why, n) in more {
                Why::add(all, why, n);
            }
        }
    }
}

/// A program that runs now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OpenProgram {
    pub name: String,
    /// It has no window, as Edge for a while after its last one closed: the person can't see that
    /// it runs, so it is never called open.
    pub background: bool,
    /// What stays because of it.
    pub files: u64,
    pub bytes: u64,
    pub registry: u64,
}

impl OpenProgram {
    pub fn new(name: &str, background: bool) -> OpenProgram {
        OpenProgram {
            name: name.into(),
            background,
            ..OpenProgram::default()
        }
    }

    /// Those of a clean's items, each once with all that stayed for it.
    pub fn of(items: &[ItemCleaned]) -> Vec<OpenProgram> {
        let mut all = Vec::new();
        for p in items.iter().filter_map(|i| i.open.as_ref()) {
            p.add_to(&mut all);
        }
        all
    }

    /// Counts what stayed for it with the same program's in `all`.
    pub fn add_to(&self, all: &mut Vec<OpenProgram>) {
        match all.iter_mut().find(|o| o.name == self.name) {
            Some(o) => {
                o.files += self.files;
                o.bytes += self.bytes;
                o.registry += self.registry;
            }
            None => all.push(self.clone()),
        }
    }
}

/// A day of this PC's calendar. In the order of time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    pub month: u8,
    pub day: u8,
}

/// Why a file stays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    InUse,
    /// Changed after it was listed.
    Changed,
    /// It went by itself: nothing stayed, so it isn't counted as such.
    Gone,
    Denied,
    ReadOnly,
    Cloud,
    OtherDrive,
    Excluded,
    /// The folder itself stays, as something is still in it: it counts folders, and no files.
    NotEmpty,
    /// Not a place Mister Cleaner takes files from.
    Refused,
    /// Made or changed in the last 24 hours.
    Recent,
    /// Needs administrator rights.
    Rights,
    /// The entry that names it hasn't been read by a person yet.
    Unread,
    /// Windows moves or replaces it when it starts next, or something beside it, or that can't be told.
    Restart,
    /// Its item empties it and doesn't delete it: that isn't built yet.
    ToEmpty,
    /// Files that belong together go together, and one of them stays.
    Set,
    /// It couldn't be told whether its program runs, or whether it is still the same file.
    Untold,
}

impl Why {
    /// Counts `n` more that stay for `why`.
    pub fn add(left: &mut Vec<(Why, u64)>, why: Why, n: u64) {
        match left.iter_mut().find(|(w, _)| *w == why) {
            Some((_, all)) => *all += n,
            None => left.push((why, n)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(what: &str, program: &str, files: u64, left: Vec<(Why, u64)>) -> Planned {
        Planned {
            label: format!("Item {files}"),
            missing: Vec::new(),
            loses: (!what.is_empty()).then(|| what.into()),
            program: (!program.is_empty()).then(|| program.into()),
            unseen: None,
            counts: Counts {
                files,
                bytes: files * 10,
                left,
                ..Counts::default()
            },
            added: files / 10,
            shared: 0,
        }
    }

    /// "You lose" and the number come from the same items: what is left isn't lost.
    #[test]
    fn what_stays_is_neither_counted_nor_lost() {
        let items = || {
            vec![
                item("Firefox cookies", "Firefox", 5, vec![]),
                item("", "Firefox", 100, vec![(Why::Recent, 2)]),
                item("Chrome history", "Chrome", 7, vec![(Why::Recent, 1)]),
                item("Edge cookies", "Edge", 0, vec![(Why::Rights, 3)]),
                item("", "", 20, vec![(Why::Recent, 4)]),
            ]
        };
        let firefox = OpenProgram::new("Firefox", false);
        let l = Looked::of(items(), vec![firefox]);
        assert_eq!(l.loses, ["Chrome history"]);
        let stays = &l.open[0];
        assert_eq!((stays.files, stays.bytes), (105, 1_050));
        assert_eq!((l.all.files, l.all.bytes), (27, 270));
        assert_eq!(l.added, 2, "not those of Firefox, which stay");
        assert_eq!(l.empty, 1, "Edge's, which needs rights; not Firefox's");
        assert_eq!(l.all.left, [(Why::Recent, 5), (Why::Rights, 3)]);
        let l = Looked::of(items(), vec![]);
        assert_eq!(l.loses, ["Firefox cookies", "Chrome history"]);
        assert_eq!(l.all.files, 132);
    }

    /// A program that nobody can see running is named once, and only when something of it goes.
    #[test]
    fn programs_nobody_can_see_are_named_for_what_goes() {
        let of = |unseen: &str, files| Planned {
            unseen: Some(unseen.into()),
            ..item("", "", files, vec![])
        };
        let l = Looked::of(vec![of("B", 2), of("A", 1), of("B", 3), of("C", 0)], vec![]);
        assert_eq!(l.unseen, ["B", "A"]);
    }

    /// Everything that goes is named, also what costs nothing; what stays isn't.
    #[test]
    fn every_item_that_goes_is_named() {
        let items = vec![
            item("Firefox cookies", "Firefox", 5, vec![]),
            item("", "", 20, vec![]),
            item("", "", 0, vec![(Why::Rights, 3)]),
            Planned {
                label: "Folders".into(),
                counts: Counts {
                    folders: 2,
                    ..Counts::default()
                },
                ..Planned::default()
            },
        ];
        let l = Looked::of(items, vec![OpenProgram::new("Firefox", false)]);
        let names: Vec<&str> = l.goes.iter().map(|g| g.label.as_str()).collect();
        assert_eq!(names, ["Item 20", "Folders"]);
        assert_eq!((l.all.folders, l.empty), (2, 1));
    }

    /// A file that two ticked items name counts once, and what is lost with it is told for both.
    #[test]
    fn what_another_item_counts_is_still_lost() {
        let shared = Planned {
            shared: 5,
            ..item("Chrome sessions", "", 0, vec![])
        };
        let l = Looked::of(vec![item("", "", 5, vec![]), shared.clone()], vec![]);
        assert_eq!((l.all.files, l.empty), (5, 0));
        assert_eq!(l.loses, ["Chrome sessions"]);
        assert_eq!(
            words::goes(&l.goes[1]),
            "Item 0: 5 files counted with another item."
        );
        let own = Planned {
            shared: 1,
            ..item("Chrome sessions", "", 2, vec![])
        };
        let l = Looked::of(vec![own], vec![]);
        assert_eq!(
            words::goes(&l.goes[0]),
            "Item 2: 2 files, 20 bytes, and 1 file counted with another item."
        );
        // Its program runs: nothing of it goes.
        let open = Planned {
            program: Some("Chrome".into()),
            ..shared
        };
        let l = Looked::of(vec![open], vec![OpenProgram::new("Chrome", false)]);
        assert!(l.loses.is_empty() && l.goes.is_empty());
    }

    /// Of an item that isn't built as a whole only a part is lost, and it says what stays; one of
    /// which nothing can be done isn't there at all.
    #[test]
    fn a_partly_built_item_loses_only_a_part() {
        let partly = |files| Planned {
            missing: vec!["the list of pages you visited"],
            ..item("Chrome history", "", files, vec![])
        };
        let l = Looked::of(vec![partly(4)], vec![]);
        assert_eq!(l.loses, ["part of Chrome history"]);
        assert_eq!(l.goes[0].missing, ["the list of pages you visited"]);
        let l = Looked::of(vec![partly(0)], vec![]);
        assert!(l.loses.is_empty() && l.goes.is_empty());
        assert_eq!(l.empty, 0, "it isn't said to have nothing");
    }
}
