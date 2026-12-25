//! The change journal: `<dir>\journal.jsonl`, one JSON record per line, only ever appended.
//!
//! Each record is written with one write and flushed to the disk (`sync_all`) before the engine
//! goes on, so after a crash or a power cut the file holds every record whose step was taken. A
//! line is its number in the file, a checksum and the record's JSON. Part of a line at the
//! end, without its line end, is what a cut write leaves, and so are zeros from there to the very end
//! (the disk had made room for the write, and its bytes never arrived): it is saved beside the
//! journal and taken off when it is opened. Anything else that doesn't read, a line missing or out of
//! its order is damage the engine didn't make. So are zeros anywhere else, a file of only zeros, and
//! zeros at the end while something is held that no line tells of: lines that had arrived were lost
//! then. Then the journal refuses to open ([`JournalError::Corrupt`])
//! rather than guess; [`crate::Engine::open_damaged`] opens it from its good lines.
//!
//! **A new field.** One this version doesn't know is ignored when it is read. So a field, or a
//! record, that changes what may be undone or deleted needs a new [`FORMAT`]: an older Mister
//! Cleaner then leaves the journal alone. Every line's checksum counts the format in, so a line is
//! never read as another format's, not even when the first line, which names it, is lost. **The
//! first line keeps its shape in every format:** `1 <checksum> {"t":"header","format":<n>}`.
//!
//! Changes are journalled in chunks of up to [`crate::CHUNK`]: the chunk's intents in one write,
//! flushed, before any of them is made; then their outcomes in another. So a batch of thousands
//! of files costs two disk flushes per chunk, not two per file, and an intent is still on the
//! disk before its change.
//!
//! A change is journalled twice: its [`Record::Intent`] (batch, number, time, the change, the
//! old and new state, what its undo needs) before it is made, and its outcome ([`Record::Done`]
//! or [`Record::Failed`]) after. An intent without an outcome is a change the crash cut: the
//! engine looks at the system when it opens and appends what it found ([`Record::Recovered`]).
//! Undo and purge are journalled the same way, intent first.
//!
//! The journal holds paths and registry values exactly, since undo needs them. It stays in the
//! engine's folder, which only administrators can write: it is never logged, never put in a
//! crash report, never sent anywhere.

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, BufRead, BufReader, Seek, SeekFrom, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::engine::{FULL, Left, digest};
use crate::model::{BatchKind, Change, Exclusions, RegKey, State};
use crate::progress::CancelledPoint;
use crate::system::RestorePoint;

/// The journal's format; a journal of a newer format is opened by nothing older, and one of an
/// older one (none was released) by nothing.
pub const FORMAT: u32 = 4;
/// The journal's file name in the engine's folder.
pub const FILE: &str = "journal.jsonl";
/// The file one engine at a time holds locked.
pub const LOCK: &str = "journal.lock";

/// A line of the journal: a record's JSON, its number in the file (from 1) and a checksum of both
/// and of the format (for the header, the one it names).
pub(crate) fn line(n: u64, json: &str) -> String {
    let format = match n {
        1 => format_named(json).unwrap_or(FORMAT),
        _ => FORMAT,
    };
    format!("{n} {} {json}\n", sum(format, &n.to_string(), json))
}

fn sum(format: u32, n: &str, json: &str) -> String {
    digest(format!("{format} {n} {json}").as_bytes())
}

/// A line's number, checksum and JSON, as they stand there.
fn parts(line: &[u8]) -> Option<(&str, &str, &str)> {
    let mut parts = std::str::from_utf8(line).ok()?.splitn(3, ' ');
    Some((parts.next()?, parts.next()?, parts.next()?))
}

/// A line's number and record, when its checksum is right.
fn read_line(line: &[u8]) -> Option<(u64, Record)> {
    let (n, given, json) = parts(line)?;
    if sum(FORMAT, n, json) != given {
        return None;
    }
    Some((n.parse().ok()?, serde_json::from_str(json).ok()?))
}

/// These records as lines, numbered from `first`.
fn to_lines(first: u64, records: &[Record]) -> io::Result<Vec<u8>> {
    let mut lines = Vec::new();
    for (n, r) in (first..).zip(records) {
        let json = serde_json::to_string(r).map_err(io::Error::other)?;
        lines.extend_from_slice(line(n, &json).as_bytes());
    }
    Ok(lines)
}

/// What a change's undo needs, written before the change is made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub change: Change,
    pub old: State,
    pub new: State,
    /// Keys a value's write created (top one first), removed again by its undo when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub created_keys: Vec<RegKey>,
    /// Where in the holding area the moved item or the key's export is, `/`-separated, relative
    /// to the holding folder: always `b<batch>/<seq>` or `b<batch>/<seq>.key.json`. The engine
    /// works the place out from the batch and number and uses it only when this says the same;
    /// it never follows this text anywhere else.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub holding: Option<String>,
    /// The key export's FNV-1a 64 hash, checked before it is imported. It catches damage, not
    /// a forgery (it sits in the same folder): what keeps others from editing the journal and
    /// the exports is the folder's administrators-only DACL ([`crate::System::secure_dir`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digest: Option<String>,
    /// The identity of the file or folder the preview saw at the change's path: the change is
    /// made only on it, its holding item is it, and its undo puts back only it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<crate::system::FileId>,
    /// The moved file or folder's own security descriptor (SDDL) before it was held: held, it
    /// is for administrators only ([`crate::HELD_SECURITY`]), and its undo puts this back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub security: Option<String>,
    /// The first change of the set it belongs to ([`crate::Preview::together`]), a database and
    /// its journal say: they go together or not at all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<u32>,
}

/// What became of a batch's restore point.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", rename_all = "snake_case")]
pub enum RestorePointRecord {
    Made {
        point: RestorePoint,
    },
    /// The batch was cancelled while it was being made: what became of it.
    Cancelled {
        #[serde(flatten)]
        point: CancelledPoint,
    },
    /// None was made; `continued` is the caller's answer to going on without one.
    Failed {
        error: String,
        continued: bool,
    },
}

/// How a batch ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum End {
    /// Every change of the preview was made or skipped.
    Complete,
    /// Stopped at change `at`; the ones before it stay made, and undoing the batch is offered.
    Halted { at: u32, error: String },
    /// The person stopped it on its way: what was made stays made, the rest isn't.
    Stopped,
    /// Stopped before any change: cancelled, or the caller said no to going on without a restore
    /// point.
    Cancelled,
    /// Cut by a crash; found so when the engine opened next.
    Interrupted,
}

/// What the engine found, opening after a crash, for a step the crash cut.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "found", content = "why", rename_all = "snake_case")]
pub enum Found {
    /// The change was made.
    Applied,
    /// The change wasn't made.
    NotApplied,
    /// The change was partly made (a key partly removed); undo puts back what is missing.
    Partial,
    /// The undo was made.
    Undone,
    /// The undo wasn't made: the change stands.
    NotUndone,
    /// The holding item was deleted (what was left of it).
    Purged,
    /// Neither the old nor the new state: something else changed it. Undo needs `force`.
    Unknown(String),
}

impl Found {
    /// Its name, for the log (never the "why", which may name a value).
    pub fn label(&self) -> &'static str {
        match self {
            Found::Applied => "applied",
            Found::NotApplied => "not applied",
            Found::Partial => "partly applied",
            Found::Undone => "undone",
            Found::NotUndone => "not undone",
            Found::Purged => "purged",
            Found::Unknown(_) => "unknown",
        }
    }
}

/// One line of the journal. Times are milliseconds since 1970 (UTC).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum Record {
    /// The first line.
    Header {
        format: u32,
    },
    /// A batch starts: its title, how many changes its preview will make, and what it leaves
    /// alone (checked again before each of its undos).
    Batch {
        batch: u64,
        time: u64,
        title: String,
        changes: usize,
        #[serde(default, skip_serializing_if = "Exclusions::is_empty")]
        exclusions: Exclusions,
        /// What made it.
        kind: BatchKind,
        /// The SID of the account it was made for.
        account: String,
        /// The number it shares with the other side's batch of the same run ([`crate::Side`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run: Option<u64>,
        /// The person chose to have its files deleted for good at once, not held for an undo.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        at_once: bool,
    },
    RestorePoint {
        batch: u64,
        time: u64,
        #[serde(flatten)]
        result: RestorePointRecord,
    },
    /// A change is about to be made.
    Intent {
        batch: u64,
        seq: u32,
        time: u64,
        step: Box<Step>,
    },
    Done {
        batch: u64,
        seq: u32,
        time: u64,
    },
    /// The change failed; `partial` when the system no longer is as before (undo puts it back).
    Failed {
        batch: u64,
        seq: u32,
        time: u64,
        error: String,
        partial: bool,
    },
    /// Not made: its target was no longer what the preview showed, or the batch stopped before
    /// it (its intent, written with its chunk's, is void).
    Skipped {
        batch: u64,
        seq: u32,
        time: u64,
        reason: String,
        /// For a file or folder to clean: which of the reasons a page counts.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        left: Option<Left>,
    },
    /// Whether a held item is for administrators only ([`crate::HELD_SECURITY`]). Written when
    /// it couldn't be made so, and when it was at a later start.
    Lock {
        batch: u64,
        seq: u32,
        time: u64,
        locked: bool,
    },
    End {
        batch: u64,
        time: u64,
        #[serde(flatten)]
        end: End,
    },
    UndoIntent {
        batch: u64,
        seq: u32,
        time: u64,
    },
    Undone {
        batch: u64,
        seq: u32,
        time: u64,
    },
    /// The undo failed; `partial` when it put part back before failing (the target is then
    /// neither as before nor as after).
    UndoFailed {
        batch: u64,
        seq: u32,
        time: u64,
        error: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        partial: bool,
    },
    /// The holding item is about to be deleted for good: from here on the change can't be
    /// undone.
    PurgeIntent {
        batch: u64,
        seq: u32,
        time: u64,
    },
    Purged {
        batch: u64,
        seq: u32,
        time: u64,
    },
    Recovered {
        batch: u64,
        seq: u32,
        time: u64,
        #[serde(flatten)]
        found: Found,
    },
    /// Lines before this one were lost, and it was opened all the same: what the others say of a
    /// change may not be the last word, so each is looked at again.
    Damaged {
        time: u64,
        lines: usize,
        /// The file name of the damaged journal, kept beside this one.
        #[serde(default)]
        kept: String,
    },
    /// The person has seen what was said of the damage before this line.
    DamageSeen {
        time: u64,
    },
}

/// Why the journal can't be used.
#[derive(Debug)]
pub enum JournalError {
    Io(io::Error),
    /// Another Mister Cleaner holds it.
    Busy,
    /// Line `line` (from 1) is damaged, isn't the one that comes next, or starts a batch already
    /// started.
    Corrupt {
        line: usize,
    },
    /// Written by a newer Mister Cleaner.
    NewerFormat(u32),
    /// In a format from before the first release.
    OldFormat(u32),
}

impl std::fmt::Display for JournalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JournalError::Io(e) => write!(f, "the change journal can't be read or written: {e}"),
            JournalError::Busy => f.write_str("another Mister Cleaner is using the change journal"),
            JournalError::Corrupt { line } => {
                write!(f, "the change journal is damaged at line {line}")
            }
            JournalError::NewerFormat(n) => write!(
                f,
                "the change journal was written by a newer Mister Cleaner (format {n})"
            ),
            JournalError::OldFormat(n) => write!(
                f,
                "the change journal is in a format that was never released ({n})"
            ),
        }
    }
}

impl std::error::Error for JournalError {}

impl From<io::Error> for JournalError {
    fn from(e: io::Error) -> JournalError {
        JournalError::Io(e)
    }
}

/// The open journal, locked for this engine.
pub(crate) struct Journal {
    file: File,
    /// The journal's path.
    path: std::path::PathBuf,
    /// The number of the next line.
    next: u64,
    /// What a cut write left at its end, until [`Journal::take_off_cut`].
    cut: Option<Cut>,
    _lock: File,
}

/// The end of a journal that a write was cut in.
struct Cut {
    bytes: Vec<u8>,
    /// The journal's length without it, and the number of its line.
    good_len: u64,
    line: usize,
}

/// What a damaged journal was opened without.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Damage {
    /// When it was opened from its good lines (ms since 1970).
    pub time: u64,
    /// How many lines were left out.
    pub lines: usize,
    /// The file name of the journal as it was, kept beside the new one.
    pub kept: String,
}

/// The damage the person hasn't seen yet, oldest first: what `record`, the journal's next one,
/// makes of `found`.
pub(crate) fn unseen(found: &mut Vec<Damage>, record: &Record) {
    match record {
        Record::Damaged { time, lines, kept } => found.push(Damage {
            time: *time,
            lines: *lines,
            kept: kept.clone(),
        }),
        Record::DamageSeen { .. } => found.clear(),
        _ => {}
    }
}

/// Where a rewritten journal is written before it takes the journal's place.
const NEW: &str = "journal.jsonl.new";

/// Room the journal keeps for itself, used when the drive is full: without lines in the journal, what is held
/// could be neither put back nor deleted for good.
const SPARE: &str = "journal.spare";
/// More than a cut write saved aside, the last lines of a clean that ran out of room and the lines of a few
/// failed tries take.
const SPARE_SIZE: u64 = 1 << 20;
/// Beside that, for each change that can still be put back: its undo writes two lines, 164 bytes in all, and
/// after a crash a third.
const SPARE_EACH: u64 = 256;
/// How much of it is written at once.
const BLOCK: usize = 1 << 16;

/// Lines that couldn't be written.
pub(crate) struct Unwritten {
    pub(crate) error: io::Error,
    /// The drive is full, and the journal is as it was before them.
    pub(crate) full: bool,
}

impl From<io::Error> for Unwritten {
    fn from(error: io::Error) -> Unwritten {
        Unwritten { error, full: false }
    }
}

/// Whether Windows says that the drive, or the account's share of it, is full.
pub(crate) fn is_full(e: &io::Error) -> bool {
    e.raw_os_error()
        .is_some_and(|c| FULL.contains(&i64::from(c)))
}

/// Writes to a file of the journal's folder. (A test says how much room its drive has.)
pub(crate) fn put(file: &mut File, bytes: &[u8]) -> io::Result<()> {
    #[cfg(test)]
    room::take(file, bytes)?;
    file.write_all(bytes)
}

/// What an undo needs of the engine's own files, each put on the disk before anything counts on it.
#[derive(Clone, Copy)]
pub(crate) enum Synced {
    /// The journal's lines, and its place after a rewrite.
    Journal,
    /// A rewrite's new journal, before it takes the old one's place.
    NewJournal,
    /// A key's saved copy.
    KeyCopy,
}

#[cfg(any(test, feature = "fake"))]
thread_local! {
    /// How often this thread put each on the disk.
    static SYNCED: std::cell::Cell<[u64; 3]> = const { std::cell::Cell::new([0; 3]) };
}

/// How often this thread put `what` on the disk. (For the made-up Windows: whether a step of it came
/// before or after the journal's last flush.)
#[cfg(any(test, feature = "fake"))]
pub(crate) fn synced(what: Synced) -> u64 {
    SYNCED.get()[what as usize]
}

/// Puts a file on the disk, and counts that: a flush taken out is a count that is missing.
pub(crate) fn sync(file: &File, what: Synced) -> io::Result<()> {
    file.sync_all()?;
    #[cfg(any(test, feature = "fake"))]
    {
        let mut all = SYNCED.get();
        all[what as usize] += 1;
        SYNCED.set(all);
    }
    let _ = what;
    Ok(())
}

/// A drive with only so much room for the journal's files, on this thread.
#[cfg(test)]
pub(crate) mod room {
    use std::cell::Cell;
    use std::fs::File;
    use std::io::{self, Write};

    thread_local! {
        static LEFT: Cell<Option<u64>> = const { Cell::new(None) };
        static FAILS_AFTER: Cell<Option<u32>> = const { Cell::new(None) };
    }

    /// After `n` more writes, one fails for another reason than a full drive.
    pub(crate) fn fail_after(n: u32) {
        FAILS_AFTER.set(Some(n));
    }

    /// None: as much as there really is.
    pub(crate) fn set(left: Option<u64>) {
        LEFT.set(left);
    }

    pub(super) fn give(bytes: u64) {
        LEFT.set(LEFT.get().map(|n| n + bytes));
    }

    /// Room for `bytes` more, or Windows' answer.
    pub(super) fn grow(bytes: u64) -> io::Result<()> {
        match LEFT.get() {
            Some(left) if left < bytes => Err(io::Error::from_raw_os_error(112)),
            left => {
                LEFT.set(left.map(|n| n - bytes));
                Ok(())
            }
        }
    }

    /// As [`grow`], what still fits written: a full drive cuts a write short.
    pub(super) fn take(file: &mut File, bytes: &[u8]) -> io::Result<()> {
        match FAILS_AFTER.get() {
            Some(0) => {
                FAILS_AFTER.set(None);
                return Err(io::Error::from_raw_os_error(5));
            }
            n => FAILS_AFTER.set(n.map(|n| n - 1)),
        }
        let fits = LEFT.get().unwrap_or(u64::MAX).min(bytes.len() as u64);
        if fits < bytes.len() as u64 {
            file.write_all(&bytes[..fits as usize])?;
            LEFT.set(Some(0));
        }
        grow(bytes.len() as u64)
    }
}

/// Why a journal wasn't rewritten.
#[derive(Debug)]
pub(crate) struct NotRewritten {
    pub(crate) error: io::Error,
    /// The old journal is in its place and open, as if nothing had been tried.
    pub(crate) whole: bool,
}

impl From<NotRewritten> for JournalError {
    fn from(e: NotRewritten) -> JournalError {
        JournalError::Io(e.error)
    }
}

impl Journal {
    /// Opens (or starts) the journal in `dir`, what a cut write left at its end still on it (until
    /// [`Journal::take_off_cut`]), and gives each of its records to `each`, in order, as it reads it: they
    /// aren't all in memory at once. After an error, what `each` was given counts for nothing.
    pub(crate) fn open(dir: &Path, each: &mut dyn FnMut(Record)) -> Result<Journal, JournalError> {
        let lock = Journal::lock(dir)?;
        let path = dir.join(FILE);
        let read = parse_file(&path, each)?;
        if let Some(&line) = read.bad.first() {
            return Err(JournalError::Corrupt { line });
        }
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let mut journal = Journal {
            file,
            path,
            next: read.good + 1,
            cut: (!read.cut.is_empty()).then_some(Cut {
                bytes: read.cut,
                good_len: read.good_len,
                line: read.good as usize + 1,
            }),
            _lock: lock,
        };
        if read.good == 0 {
            let header = Record::Header { format: FORMAT };
            journal
                .append_all(std::slice::from_ref(&header), false)
                .map_err(|e| e.error)?;
            each(header);
        }
        Ok(journal)
    }

    /// The line that ends in zeros, if the journal does: a write that never arrived, or, when
    /// something is held that no line tells of, lines that were lost.
    pub(crate) fn zeros_at(&self) -> Option<usize> {
        let cut = self.cut.as_ref()?;
        cut.bytes.contains(&0).then_some(cut.line)
    }

    /// Whether a damaged journal is kept beside this one ([`set_aside`]), or it can't be told.
    pub(crate) fn has_one_aside(&self) -> bool {
        let Some(Ok(entries)) = self.path.parent().map(fs::read_dir) else {
            return true;
        };
        entries.into_iter().any(|e| {
            e.map_or(true, |e| {
                let name = e.file_name();
                name.to_string_lossy().starts_with("journal.damaged-")
            })
        })
    }

    /// Takes off what a cut write left at the end, saved beside the journal first. Before anything is
    /// written.
    pub(crate) fn take_off_cut(&mut self) -> io::Result<()> {
        let Some(cut) = &self.cut else {
            return Ok(());
        };
        let dir = self.path.parent().unwrap_or(Path::new(""));
        let mut more = cut.bytes.len() as u64;
        loop {
            match keep(dir, "journal.cut-", ".txt", &cut.bytes) {
                Err(e) if is_full(&e) && self.give_spare(more) => more = (2 * more).max(4096),
                Err(e) => return Err(e),
                Ok(_) => break,
            }
        }
        let f = OpenOptions::new().write(true).open(&self.path)?;
        f.set_len(cut.good_len)?;
        f.sync_all()?;
        self.cut = None;
        Ok(())
    }

    /// [`Journal::open`] for one that is damaged: from its good lines, the damaged file kept
    /// beside it. One that isn't is opened as ever.
    pub(crate) fn open_damaged(
        dir: &Path,
        time: u64,
        each: &mut dyn FnMut(Record),
    ) -> Result<Journal, JournalError> {
        let lock = Journal::lock(dir)?;
        let path = dir.join(FILE);
        // All of them at once here: they are written again.
        let mut records = Vec::new();
        let read = parse_file(&path, &mut |r| records.push(r))?;
        // Zeros at the end are damage here: who asks for this was told so ([`Journal::zeros_at`]).
        if read.bad.is_empty() && !read.cut.contains(&0) {
            drop((lock, records));
            return Journal::open(dir, each);
        }
        let kept = keep(dir, "journal.damaged-", ".jsonl", &fs::read(&path)?)?;
        if !matches!(records.first(), Some(Record::Header { .. })) {
            records.insert(0, Record::Header { format: FORMAT });
        }
        records.push(Record::Damaged {
            time,
            lines: read.bad.len().max(1),
            kept: kept
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        });
        let mut journal = Journal {
            file: OpenOptions::new().append(true).open(&path)?,
            path,
            next: 1,
            cut: None,
            _lock: lock,
        };
        journal.rewrite(&records)?;
        records.into_iter().for_each(each);
        Ok(journal)
    }

    /// The folder's lock, held while the journal is open.
    fn lock(dir: &Path) -> Result<File, JournalError> {
        fs::create_dir_all(dir)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(LOCK))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(JournalError::Busy),
            Err(TryLockError::Error(e)) => return Err(e.into()),
        }
        // A rewrite cut by a crash before it took the journal's place: the journal is whole.
        match fs::remove_file(dir.join(NEW)) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        Ok(lock)
    }

    /// Replaces the journal with these records: written whole and flushed beside it, then put in
    /// its place with one rename. A crash before the rename leaves the old journal; after, the
    /// new one. An error says whether the old journal is still the one in use.
    pub(crate) fn rewrite(&mut self, records: &[Record]) -> Result<(), NotRewritten> {
        let file = self
            .written_beside(records)
            .map_err(|error| NotRewritten { error, whole: true })?;
        // The old journal's handle goes first; the new file is appended to from here on.
        self.file = file;
        self.next = records.len() as u64 + 1;
        let new = self.path.with_file_name(NEW);
        // Its new name is on the disk too before anything counts on it.
        fs::rename(&new, &self.path)
            .and_then(|()| sync(&self.file, Synced::Journal))
            .map_err(|error| NotRewritten {
                error,
                whole: false,
            })?;
        Ok(())
    }

    /// The new journal, written and flushed beside the old one, which nothing of this touches.
    fn written_beside(&self, records: &[Record]) -> io::Result<File> {
        let new = self.path.with_file_name(NEW);
        let lines = to_lines(1, records)?;
        {
            // Always a file of its own: never one that another program put there meanwhile.
            match fs::remove_file(&new) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                _ => {}
            }
            let mut f = OpenOptions::new().write(true).create_new(true).open(&new)?;
            if let Err(e) = put(&mut f, &lines).and_then(|()| sync(&f, Synced::NewJournal)) {
                drop(f);
                let _ = fs::remove_file(&new);
                return Err(e);
            }
        }
        OpenOptions::new().append(true).open(&new)
    }

    /// Appends records in one write and flushes them to the disk. On a full drive what a cut write left
    /// is taken off again, and with `spare` they get of the room kept for this what they need: their
    /// length, then more, until they fit or nothing is left of it.
    pub(crate) fn append_all(&mut self, records: &[Record], spare: bool) -> Result<(), Unwritten> {
        if records.is_empty() {
            return Ok(());
        }
        let lines = to_lines(self.next, records)?;
        // Nobody else writes it: the lock is ours.
        let end = self.file.metadata()?.len();
        let mut wrote = self.write(&lines, end);
        let mut more = lines.len() as u64;
        while spare && matches!(&wrote, Err(e) if e.full) && self.give_spare(more) {
            tracing::warn!("the drive is full: the change journal uses its spare room");
            wrote = self.write(&lines, end);
            more = (2 * more).max(4096);
        }
        wrote?;
        self.next += records.len() as u64;
        Ok(())
    }

    /// Writes lines at the journal's end, `end`, and takes them off again when the drive is full.
    fn write(&mut self, lines: &[u8], end: u64) -> Result<(), Unwritten> {
        let wrote = put(&mut self.file, lines).and_then(|()| sync(&self.file, Synced::Journal));
        let Err(error) = wrote else {
            return Ok(());
        };
        let full = is_full(&error) && self.cut_to(end).is_ok();
        Err(Unwritten { error, full })
    }

    fn cut_to(&self, end: u64) -> io::Result<()> {
        // The journal's own handle can only append.
        let f = OpenOptions::new().write(true).open(&self.path)?;
        #[cfg(test)]
        room::give(f.metadata()?.len() - end);
        f.set_len(end)?;
        f.sync_all()
    }

    fn spare(&self) -> std::path::PathBuf {
        self.path.with_file_name(SPARE)
    }

    /// Keeps the spare room that putting `changes` changes back takes, or deleting them for good: what is
    /// missing of it is added, what is too much goes. On a nearly full drive it is what there is room for;
    /// whether it is all there.
    pub(crate) fn keep_spare(&self, changes: usize) -> io::Result<bool> {
        let wanted = SPARE_SIZE + SPARE_EACH * changes as u64;
        let path = self.spare();
        let there = match fs::symlink_metadata(&path) {
            Ok(m) if m.is_file() => m.len(),
            Ok(_) => {
                // Not the journal's file: a link is never followed.
                fs::remove_file(&path)?;
                0
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => 0,
            Err(e) => return Err(e),
        };
        if there >= wanted {
            if there > wanted {
                self.give_spare(there - wanted);
            }
            return Ok(true);
        }
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        let missing = wanted - there;
        let mut more = missing;
        loop {
            match grow(&mut f, there, more) {
                Ok(()) => return Ok(more == missing),
                Err(e) if !is_full(&e) => return Err(e),
                Err(_) => {}
            }
            more /= 2;
            if more < SPARE_SIZE / 16 {
                return Ok(false);
            }
        }
    }

    /// Gives this much of the spare room back to the drive, or what there is of it; false without any.
    fn give_spare(&self, bytes: u64) -> bool {
        let path = self.spare();
        let Some(there) = fs::symlink_metadata(&path)
            .ok()
            .filter(|m| m.is_file() && m.len() > 0)
            .map(|m| m.len())
        else {
            return false;
        };
        let left = there.saturating_sub(bytes);
        let cut = OpenOptions::new()
            .write(true)
            .open(&path)
            .and_then(|f| f.set_len(left));
        #[cfg(test)]
        if cut.is_ok() {
            room::give(there - left);
        }
        cut.is_ok()
    }
}

/// Makes the spare room `more` bytes longer, or leaves it as it is. Its bytes are written, and are ones that
/// can't be packed: in a compressed folder a file of nothing takes next to no room.
fn grow(f: &mut File, there: u64, more: u64) -> io::Result<()> {
    // The length first: Windows refuses it at once when the drive hasn't that much.
    #[cfg(test)]
    room::grow(more)?;
    let grown = f.set_len(there + more).and_then(|()| {
        f.seek(SeekFrom::Start(there))?;
        let mut noise = there | 1;
        let mut block = Vec::with_capacity(BLOCK);
        let mut left = more as usize;
        while left > 0 {
            block.clear();
            while block.len() < BLOCK {
                // Marsaglia's xorshift.
                noise ^= noise << 13;
                noise ^= noise >> 7;
                noise ^= noise << 17;
                block.extend(noise.to_le_bytes());
            }
            let n = left.min(BLOCK);
            f.write_all(&block[..n])?;
            left -= n;
        }
        f.sync_all()
    });
    if grown.is_err() {
        let _ = f.set_len(there);
        #[cfg(test)]
        room::give(more);
    }
    grown
}

/// Sets a journal that can't be opened (damaged, [`JournalError::Corrupt`]) aside, untouched, as
/// `journal.damaged-<n>.jsonl` in the same folder, so a new one can start; returns where it went.
/// The holding area stays as it is: its items keep their batch folders, and new batches are
/// numbered after them. Refused while an engine holds the journal ([`JournalError::Busy`]).
pub fn set_aside(dir: &Path) -> Result<std::path::PathBuf, JournalError> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(LOCK))?;
    match lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Err(JournalError::Busy),
        Err(TryLockError::Error(e)) => return Err(e.into()),
    }
    let mut n = 1;
    let to = loop {
        let to = dir.join(format!("journal.damaged-{n}.jsonl"));
        if fs::symlink_metadata(&to).is_err() {
            break to;
        }
        n += 1;
    };
    fs::rename(dir.join(FILE), &to)?;
    Ok(to)
}

/// Saves bytes in a new file of `dir`, `<name><n><ending>`, flushed to the disk; where it is.
fn keep(dir: &Path, name: &str, ending: &str, bytes: &[u8]) -> io::Result<std::path::PathBuf> {
    let mut n = 1;
    loop {
        let to = dir.join(format!("{name}{n}{ending}"));
        match OpenOptions::new().write(true).create_new(true).open(&to) {
            Ok(mut f) => {
                if let Err(e) = put(&mut f, bytes).and_then(|()| f.sync_all()) {
                    // Each start would leave one more.
                    drop(f);
                    let _ = fs::remove_file(&to);
                    return Err(e);
                }
                return Ok(to);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// Reads a journal without opening it for writing (a support tool, a test): its records, what a
/// cut write left at the end left out.
pub fn read(path: &Path) -> Result<Vec<Record>, JournalError> {
    let mut records = Vec::new();
    let read = parse_file(path, &mut |r| records.push(r))?;
    match read.bad.first() {
        Some(&line) => Err(JournalError::Corrupt { line }),
        None => Ok(records),
    }
}

/// A journal's file, read.
#[derive(Default)]
struct Lines {
    /// How many good lines it has.
    good: u64,
    /// The lines that are damaged, missing before this one, or there twice.
    bad: Vec<usize>,
    /// What a cut write left at the end, and the length of the file without it.
    cut: Vec<u8>,
    good_len: u64,
}

/// Reads the journal line by line, each good one's record given to `each` before the next is read.
fn parse_file(path: &Path, each: &mut dyn FnMut(Record)) -> Result<Lines, JournalError> {
    let mut file = match File::open(path) {
        Ok(f) => BufReader::new(f),
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Lines::default()),
        Err(e) => return Err(e.into()),
    };
    let mut read = Lines::default();
    let mut next = 1u64;
    let mut started = std::collections::HashSet::new();
    // The first lines, as long as none of them is ours.
    let mut foreign = Vec::new();
    let mut lines = 0;
    let mut bytes = Vec::new();
    loop {
        bytes.clear();
        file.read_until(b'\n', &mut bytes)?;
        // Every write ends with a line end: what comes after the last one was cut.
        let Some(line) = bytes.strip_suffix(b"\n") else {
            read.cut = bytes;
            break;
        };
        let at = lines;
        lines += 1;
        read.good_len += bytes.len() as u64;
        if at == 0
            && let Some(format) = format_of(line)
        {
            if format > FORMAT {
                return Err(JournalError::NewerFormat(format));
            } else if format < FORMAT {
                return Err(JournalError::OldFormat(format));
            }
        }
        if read.good == 0 && at < NEWER_WITHIN {
            foreign.extend_from_slice(&bytes);
        }
        let Some((n, record)) = read_line(line).filter(|(n, _)| *n >= next) else {
            read.bad.push(at + 1);
            continue;
        };
        // A batch number started twice: the engine never writes one (it numbers each batch
        // after the last), so the journal was edited or pieced together.
        let twice = matches!(&record, Record::Batch { batch, .. } if !started.insert(*batch));
        // The first line is the header, and only it.
        let odd = matches!(record, Record::Header { .. }) != (n == 1);
        if twice || odd {
            read.bad.push(at + 1);
            continue;
        }
        // One that is missing before it is told by the first line after the gap, unless a damaged
        // one there was told already.
        if n != next && read.bad.last() != Some(&at) {
            read.bad.push(at + 1);
        }
        next = n.saturating_add(1);
        read.good += 1;
        each(record);
    }
    // Not one line of ours: perhaps a newer format's, whose first line was lost.
    if read.good == 0
        && let Some(format) = newer_lines(&foreign)
    {
        return Err(JournalError::NewerFormat(format));
    }
    // Only zeros to the very end are a write that was cut (its room was made, its bytes never
    // arrived), and a file without one whole line isn't a new journal.
    let end = read.cut.iter().rposition(|b| *b != 0).map_or(0, |i| i + 1);
    if !read.cut.is_empty() && (read.cut[..end].contains(&0) || lines == 0) {
        read.bad.push(lines + 1);
    }
    Ok(read)
}

/// The format a journal's first line names, when it can be believed: its checksum is right, or it
/// is the bare record that formats 1 and 2 began with.
fn format_of(line: &[u8]) -> Option<u32> {
    if line.starts_with(b"{") {
        return format_named(std::str::from_utf8(line).ok()?);
    }
    let (n, given, json) = parts(line)?;
    let format = format_named(json)?;
    (n == "1" && sum(format, n, json) == given).then_some(format)
}

fn format_named(json: &str) -> Option<u32> {
    match serde_json::from_str(json).ok()? {
        Record::Header { format } => Some(format),
        _ => None,
    }
}

/// How many lines at the start are asked whether they are a newer format's.
const NEWER_WITHIN: usize = 100;

/// The newer format whose checksum one of these lines has: the next few formats are tried, on the
/// first lines.
fn newer_lines(bytes: &[u8]) -> Option<u32> {
    let lines = bytes.split(|&b| b == b'\n').take(NEWER_WITHIN);
    lines.filter_map(parts).find_map(|(n, given, json)| {
        (FORMAT + 1..=FORMAT + 20).find(|&format| sum(format, n, json) == given)
    })
}

impl Record {
    /// The batch a record is about; none for the header.
    pub fn batch(&self) -> Option<u64> {
        match self {
            Record::Header { .. } | Record::Damaged { .. } | Record::DamageSeen { .. } => None,
            Record::Batch { batch, .. }
            | Record::RestorePoint { batch, .. }
            | Record::Intent { batch, .. }
            | Record::Done { batch, .. }
            | Record::Failed { batch, .. }
            | Record::Skipped { batch, .. }
            | Record::Lock { batch, .. }
            | Record::End { batch, .. }
            | Record::UndoIntent { batch, .. }
            | Record::Undone { batch, .. }
            | Record::UndoFailed { batch, .. }
            | Record::PurgeIntent { batch, .. }
            | Record::Purged { batch, .. }
            | Record::Recovered { batch, .. } => Some(*batch),
        }
    }
}

/// Where a change stands, from its records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// Its intent is written, its outcome isn't (a crash cut it, until the engine recovers it).
    Pending,
    Done,
    /// It failed; `partial` when it changed something before failing (undo can put it back).
    Failed {
        partial: bool,
    },
    /// Its undo's intent is written, the outcome isn't.
    Undoing,
    Undone,
    /// Its holding item is being deleted: it can no longer be undone.
    Purging,
    Purged,
    /// The system is neither as before nor as after; undo needs `force`.
    Unknown(String),
}

/// One change of a batch, as the journal tells it.
#[derive(Clone, Debug)]
pub struct StepView {
    pub seq: u32,
    pub time: u64,
    pub step: Step,
    pub status: Status,
    /// The last failed undo's error, if any.
    pub last_error: Option<String>,
    /// Its undo was tried and failed, and it wasn't undone since.
    pub undo_failed: bool,
    /// Its held item isn't for administrators only yet: tried again at each start.
    pub unlocked: bool,
    /// Nothing told its outcome: it was found by looking later, so another program or the person
    /// may have done it. A page says "it is gone", never that it was removed here.
    pub looked: bool,
    /// Its undo was begun and hasn't ended: a [`Status::Unknown`] is about the undo then, not about
    /// the change.
    pub undoing: bool,
    /// When it was first noted that its outcome isn't known; none when it is known.
    pub(crate) unknown_since: Option<u64>,
    /// Lines of the journal were lost after it was written: its status may not be the last word.
    pub(crate) doubtful: bool,
}

/// One batch, as the journal tells it.
#[derive(Clone, Debug)]
pub struct BatchView {
    pub id: u64,
    pub time: u64,
    pub title: String,
    pub changes: usize,
    /// What made it.
    pub kind: BatchKind,
    /// The SID of the account it was made for; none when the line that says so was lost (with its
    /// title and what made it).
    pub account: Option<String>,
    /// The number it shares with the other side's batch of the same run ([`crate::Side`]).
    pub run: Option<u64>,
    /// Its files were to be deleted for good at once. One that is still held (a crash came
    /// between) can still be put back.
    pub at_once: bool,
    /// What the batch left alone; its undos leave it alone too.
    pub exclusions: Exclusions,
    pub restore_point: Option<RestorePointRecord>,
    pub end: Option<End>,
    pub steps: BTreeMap<u32, StepView>,
    /// Changes not made, with why.
    pub skipped: Vec<(u32, String)>,
    /// Those of `skipped` that say why in one word: files and folders to clean, apps, and whatever
    /// another program changed right before it was to be made.
    pub left: Vec<(u32, Left)>,
}

/// Folds records into batches, in order.
pub(crate) fn fold(batches: &mut BTreeMap<u64, BatchView>, record: &Record) {
    fn set(
        batches: &mut BTreeMap<u64, BatchView>,
        batch: u64,
        seq: u32,
        f: impl FnOnce(&mut StepView),
    ) {
        if let Some(s) = batches.get_mut(&batch).and_then(|b| b.steps.get_mut(&seq)) {
            s.doubtful = false;
            f(s);
        }
    }
    match record {
        Record::Header { .. } | Record::DamageSeen { .. } => {}
        Record::Damaged { .. } => {
            for s in batches.values_mut().flat_map(|b| b.steps.values_mut()) {
                s.doubtful = true;
            }
        }
        Record::Batch {
            batch,
            time,
            title,
            changes,
            exclusions,
            kind,
            account,
            run,
            at_once,
        } => {
            batches.insert(
                *batch,
                BatchView {
                    id: *batch,
                    time: *time,
                    title: title.clone(),
                    changes: *changes,
                    kind: *kind,
                    account: Some(account.clone()),
                    run: *run,
                    at_once: *at_once,
                    exclusions: exclusions.clone(),
                    restore_point: None,
                    end: None,
                    steps: BTreeMap::new(),
                    skipped: Vec::new(),
                    left: Vec::new(),
                },
            );
        }
        Record::RestorePoint { batch, result, .. } => {
            if let Some(b) = batches.get_mut(batch) {
                b.restore_point = Some(result.clone());
            }
        }
        Record::Intent {
            batch,
            seq,
            time,
            step,
        } => {
            // The line that started its batch may be lost: what is known of it is kept.
            let b = batches.entry(*batch).or_insert_with(|| BatchView {
                id: *batch,
                time: *time,
                title: String::new(),
                changes: 0,
                kind: BatchKind::Other,
                account: None,
                run: None,
                at_once: false,
                exclusions: Exclusions::default(),
                restore_point: None,
                end: None,
                steps: BTreeMap::new(),
                skipped: Vec::new(),
                left: Vec::new(),
            });
            b.steps.insert(
                *seq,
                StepView {
                    seq: *seq,
                    time: *time,
                    step: (**step).clone(),
                    status: Status::Pending,
                    last_error: None,
                    undo_failed: false,
                    unlocked: false,
                    looked: false,
                    undoing: false,
                    unknown_since: None,
                    doubtful: false,
                },
            );
        }
        Record::Done { batch, seq, .. } => set(batches, *batch, *seq, |s| s.status = Status::Done),
        Record::Failed {
            batch,
            seq,
            error,
            partial,
            ..
        } => set(batches, *batch, *seq, |s| {
            s.status = Status::Failed { partial: *partial };
            s.last_error = Some(error.clone());
        }),
        Record::Skipped {
            batch,
            seq,
            reason,
            left,
            ..
        } => {
            if let Some(b) = batches.get_mut(batch) {
                // A change whose intent was written with its chunk's, never made.
                b.steps.remove(seq);
                b.skipped.push((*seq, reason.clone()));
                b.left.extend(left.map(|l| (*seq, l)));
            }
        }
        Record::Lock {
            batch, seq, locked, ..
        } => set(batches, *batch, *seq, |s| s.unlocked = !*locked),
        Record::End { batch, end, .. } => {
            if let Some(b) = batches.get_mut(batch) {
                b.end = Some(end.clone());
            }
        }
        Record::UndoIntent { batch, seq, .. } => set(batches, *batch, *seq, |s| {
            // One that was undone, or not made, is an app that was found gone: whoever removed it.
            s.looked |= matches!(s.status, Status::Undone | Status::Failed { partial: false });
            s.status = Status::Undoing;
            s.undoing = true;
            s.undo_failed = false;
        }),
        Record::Undone { batch, seq, .. } => set(batches, *batch, *seq, |s| {
            s.status = Status::Undone;
            s.undoing = false;
        }),
        Record::UndoFailed {
            batch,
            seq,
            error,
            partial,
            ..
        } => set(batches, *batch, *seq, |s| {
            // The change stands; or, partly undone, neither stands nor is undone: what the undo
            // needs is kept, and the next undo needs `force`.
            s.status = if *partial {
                Status::Unknown(format!("partly undone: {error}"))
            } else {
                Status::Done
            };
            s.last_error = Some(error.clone());
            s.undo_failed = true;
            s.undoing = false;
        }),
        Record::PurgeIntent { batch, seq, .. } => {
            set(batches, *batch, *seq, |s| s.status = Status::Purging)
        }
        Record::Purged { batch, seq, .. } => {
            set(batches, *batch, *seq, |s| s.status = Status::Purged)
        }
        Record::Recovered {
            batch,
            seq,
            time,
            found,
        } => set(batches, *batch, *seq, |s| {
            // The first look counts: a later one doesn't begin the wait anew.
            s.unknown_since = match found {
                Found::Unknown(_) => s.unknown_since.or(Some(*time)),
                _ => None,
            };
            // An undo that a crash cut doesn't tell who made the change.
            s.undoing &= matches!(found, Found::Unknown(_));
            s.looked =
                *found == Found::Applied || s.looked && (s.undoing || *found == Found::NotUndone);
            s.status = match found {
                Found::Applied | Found::NotUndone => Status::Done,
                Found::NotApplied => Status::Failed { partial: false },
                Found::Partial => Status::Failed { partial: true },
                Found::Undone => Status::Undone,
                Found::Purged => Status::Purged,
                Found::Unknown(why) => Status::Unknown(why.clone()),
            }
        }),
    }
}
