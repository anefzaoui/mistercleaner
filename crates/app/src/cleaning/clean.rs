//! Earlier cleans, as Custom Clean's page has them (#19): what it orders ([`Cleaner`]) and what it
//! is told ([`News`]). The page never sees the change engine. Until the engine's side is built,
//! only the stand-in ([`demo`]) answers, with made-up files, in debug builds and tests; no build
//! can clean anything, and Run Cleaner's button stays off.

#[cfg(any(test, debug_assertions))]
pub mod demo;
pub mod words;

/// Deleting for good: "Delete for good now" for a clean that is kept. Off until a deletion has been
/// through its own power cuts in the test machines (#19). Off, the page doesn't mention it: a clean
/// is kept, and can be undone. The page takes this once ([`crate::pages::custom::Clean`]), so its
/// tests have both.
pub const DELETING_FOR_GOOD: bool = false;

/// What the page orders. Each order returns at once; the answer comes as [`News`], with the number
/// the order had. One order that changes something at a time: the page gives the next one when the
/// last has been answered.
pub trait Cleaner {
    /// Puts the files of these cleans back.
    fn undo(&mut self, order: u64, cleans: Vec<u64>);
    /// Puts these files back over what is in their place, and no others: the person was shown
    /// each. Each is looked at again right before, and one that isn't as it was when it was told
    /// of stays, as [`Kept::Newer`].
    fn put_back_anyway(&mut self, order: u64, files: Vec<CutFile>);
    /// Deletes the kept files of these cleans.
    fn delete_for_good(&mut self, order: u64, cleans: Vec<u64>);
    /// Puts back these files of a clean, by their places in its list ([`News::Files`]). Only the
    /// Registry section's fixes are undone one by one ([`Whose::one_by_one`]).
    fn undo_some(&mut self, order: u64, clean: u64, which: Vec<usize>) {
        tracing::error!(
            order,
            clean,
            n = which.len(),
            "this can't be undone one by one"
        );
    }
    /// Asks for the earlier cleans, the newest first.
    fn ask_past(&mut self, order: u64);
    /// Asks for the files of an earlier clean, by its number.
    fn ask_files(&mut self, order: u64, clean: u64);
    /// How far the order under way is; read each frame, never waits.
    fn progress(&self) -> Option<Progress>;
    /// What came since the last call, and the number of the order it answers.
    fn news(&mut self) -> Option<(u64, News)>;
}

/// Whose earlier work the panel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Whose {
    /// Custom Clean's cleans.
    #[default]
    Cleans,
    /// The Registry section's fixes (#20): registry entries only, and each can be undone alone.
    Fixes,
}

impl Whose {
    pub fn one_by_one(self) -> bool {
        self == Whose::Fixes
    }
}

/// What a cleaner tells the page.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// The order wasn't started: nothing was changed, for sure.
    Failed(Failed),
    /// It ended early, or nobody knows how far it came. When that is known it is [`News::PutBack`]
    /// or [`News::Deleted`], with what was done.
    Unfinished(Failed),
    PutBack(PutBack),
    Deleted(Deleted),
    Past(Vec<Past>),
    Files(Vec<File>),
}

/// How far an order is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub done: u64,
    pub of: u64,
}

impl Progress {
    pub fn fraction(&self) -> f32 {
        self.done.min(self.of) as f32 / self.of.max(1) as f32
    }
}

/// Why an order wasn't started, or not finished: [`News`] says which.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the engine's side tells the others (#19)")
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failed {
    /// No room to note what is moved, on this drive.
    NoRoom(String),
    /// Other accounts can write to the folder where the files are kept.
    Insecure(String),
    /// Another program has something in that folder open.
    InUse,
    /// Another Mister Cleaner is at work.
    Busy,
    /// Another page is.
    OtherPage,
    /// Started as administrator.
    Raised,
    /// A folder of the person's can't be found.
    Folder(String),
    Inside,
}

/// An earlier clean.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Past {
    pub clean: u64,
    pub at: Moment,
    pub files: u64,
    pub bytes: u64,
    /// Registry keys and values.
    pub registry: u64,
    pub state: PastState,
}

/// Files and registry entries of a clean, together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub files: u64,
    pub bytes: u64,
    /// Registry entries: a backup of them is kept.
    pub registry: u64,
}

impl Held {
    pub fn any(self) -> bool {
        self.files + self.registry > 0
    }

    pub fn and(self, more: Held) -> Held {
        Held {
            files: self.files + more.files,
            bytes: self.bytes + more.bytes,
            registry: self.registry + more.registry,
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
    /// A deletion for good left this: it is still kept, and can be undone.
    PartlyDeleted(Held),
    /// For good, the backup of its registry entries too.
    Deleted,
}

impl PastState {
    /// Something of it is still there: it can be put back or deleted.
    pub fn held(self) -> bool {
        matches!(
            self,
            PastState::Kept | PastState::PartlyUndone(_) | PastState::PartlyDeleted(_)
        )
    }
}

/// A moment on this PC's clock. In the order of time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Moment {
    pub year: u16,
    pub day: Day,
    pub hour: u8,
    pub minute: u8,
    /// Whose the day, and of the year, it is now.
    pub today: bool,
    pub this_year: bool,
}

/// What an undo did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PutBack {
    pub files: u64,
    pub registry: u64,
    /// The files that stay kept, and why.
    pub left: Vec<(Kept, u64)>,
    /// The registry entries that do.
    pub left_registry: Vec<(Kept, u64)>,
    /// The files that [`Kept::Cut`] counts.
    pub cut: Vec<CutFile>,
    /// What stays kept, in words that name it, a line each: said instead of the counts.
    pub notes: Vec<String>,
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
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the engine's side tells the others (#19)")
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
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
    /// Not known until the next start.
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
    /// What wasn't, files and backups together, and why: it is still kept.
    pub left: Vec<(NotDeleted, u64)>,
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
    /// What became of it in a crash isn't known: an undo may still need it.
    Unsettled,
}

/// A file of an earlier clean, or a registry key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct File {
    pub path: String,
    /// The registry value's name, when it is a value of the key at `path`.
    pub value: Option<String>,
    /// It is a registry key or value: it has no size.
    pub registry: bool,
    pub bytes: u64,
    pub fate: Fate,
}

/// What became of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Kept,
    Deleted,
    Back,
}

/// A day of this PC's calendar. In the order of time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    pub month: u8,
    pub day: u8,
}
