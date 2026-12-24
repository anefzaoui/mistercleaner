//! The file on disk: reading it (or its newest good backup), setting damaged copies aside, the
//! backups kept before each save, and the atomic write. Adapted from Mister Download Manager's
//! `crates/app/src/store.rs` (GPL-3.0-or-later).

use std::borrow::Cow;
use std::cmp::Ordering;
use std::ffi::OsString;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::{Document, LoadReport, Object, Source, Unfit};

/// How often an older backup (`.1.bak`, then `.2.bak`) is kept.
pub const GENERATION_EVERY: Duration = Duration::from_secs(10 * 60);

/// The most a settings file may hold, in bytes: many times what one has. A larger one counts as
/// damaged, and is never read whole.
pub(crate) const MOST: u64 = 8 * 1024 * 1024;

/// The bytes of the file at `p`; of one larger than [`MOST`], one byte more than that.
fn read_most(p: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(p)?
        .take(MOST + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// What the writer thread knows of the file without reading it again.
pub(crate) struct Disk {
    /// The bytes the file last held, as written here or read at start from the file itself:
    /// what the next save's backup is made from, so the file isn't read just before it is
    /// replaced, and what tells a save that changes nothing.
    pub(crate) last: Option<Vec<u8>>,
    /// A hash of what this process last wrote to `.1.bak`: whether the file changed since is told
    /// from it, so `.1.bak` isn't read just before it becomes `.2.bak`.
    pub(crate) first_gen: Option<u64>,
    /// The file couldn't be read at start, or not as a whole: never written over.
    pub(crate) read_only: bool,
    /// Whether bytes read from the disk are a good file (the document's decoder).
    pub(crate) valid: fn(&[u8]) -> bool,
    /// Writes go through it (tests inject faults).
    pub(crate) fs: Box<dyn craft_atomic::AtomicFs + Send + Sync>,
    /// Tests: runs before each write.
    pub(crate) hold: Option<Hold>,
}

pub(crate) type Hold = Box<dyn Fn() + Send + Sync>;

impl Disk {
    pub(crate) fn new<T: Document>(
        last: Option<Vec<u8>>,
        read_only: bool,
        fs: Box<dyn craft_atomic::AtomicFs + Send + Sync>,
    ) -> Disk {
        Disk {
            last,
            first_gen: None,
            read_only,
            valid: |b| decode::<T>(b).is_some(),
            fs,
            hold: None,
        }
    }
}

/// What [`load`] found besides the values.
pub(crate) struct Loaded {
    pub(crate) report: LoadReport,
    /// The file's bytes, when the values came from the file itself.
    pub(crate) remembered: Option<Vec<u8>>,
}

/// `p` with `suffix` added to its name (`settings.json` → `settings.json.bak`).
fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut name: OsString = p.file_name().map(|n| n.to_owned()).unwrap_or_default();
    name.push(suffix);
    p.with_file_name(name)
}

/// The file before the last save.
pub(crate) fn backup_path(p: &Path) -> PathBuf {
    with_suffix(p, ".bak")
}

/// Older backups: `.1.bak` (at least [`GENERATION_EVERY`] old when replaced), `.2.bak`.
pub(crate) fn generation_path(p: &Path, n: u32) -> PathBuf {
    with_suffix(p, &format!(".{n}.bak"))
}

/// The backups, newest first.
fn generations(p: &Path) -> [PathBuf; 3] {
    [backup_path(p), generation_path(p, 1), generation_path(p, 2)]
}

/// Empty, and beside `p` from before a save begins until the file is whole: a start that finds it
/// knows that the last change was never saved, whether the disk was too slow for the end of the
/// program, refused the save, or the program was ended in the middle of it.
fn unsaved_path(p: &Path) -> PathBuf {
    with_suffix(p, ".unsaved")
}

/// Puts [`unsaved_path`] there. A save goes on without it.
fn mark_unsaved(p: &Path) {
    // Never through a link, nor over anything: only a new file.
    let made = std::fs::File::options()
        .write(true)
        .create_new(true)
        .open(unsaved_path(p));
    match made {
        Err(e) if e.kind() != io::ErrorKind::AlreadyExists => {
            tracing::warn!("settings: a save begins without its mark ({e})");
        }
        _ => {}
    }
}

/// Takes [`unsaved_path`] away; whether it was there.
fn unmark(p: &Path) -> bool {
    let mark = unsaved_path(p);
    match craft_atomic::retry_rename(READ_RETRY, || std::fs::remove_file(&mark)) {
        Ok(()) => true,
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => {
            tracing::warn!("settings: the mark of a save stays ({e})");
            true
        }
    }
}

/// Where a copy of `p` that doesn't read is set aside: `<its name>.corrupt-<rest>`, with `-1`,
/// `-2`… before `.bak` when that name is taken (two starts in the same second): an earlier copy
/// is never written over.
pub(crate) fn aside_path(p: &Path, stamp: u64, generation: Option<usize>) -> PathBuf {
    free_name(p, "corrupt", stamp, generation)
}

/// `<p's name>.<word>-<stamp>[.gen<n>].bak`, or the first such name nothing has.
fn free_name(p: &Path, word: &str, stamp: u64, generation: Option<usize>) -> PathBuf {
    let rest = generation.map_or(String::new(), |n| format!(".gen{n}"));
    let mut candidate = with_suffix(p, &format!(".{word}-{stamp}{rest}.bak"));
    let mut n = 1;
    while std::fs::symlink_metadata(&candidate).is_ok() {
        candidate = with_suffix(p, &format!(".{word}-{stamp}{rest}-{n}.bak"));
        n += 1;
    }
    candidate
}

/// The newest file a new start renamed ([`start_fresh`]), the settings file itself before its
/// backups: what is left of the settings when `p` is missing because the start was cut short, or
/// couldn't be undone.
pub(crate) fn newest_old(p: &Path) -> Option<PathBuf> {
    let (dir, name) = (p.parent()?, p.file_name()?.to_str()?);
    let old = |e: std::fs::DirEntry| {
        let found = e.file_name();
        let rest = found.to_str()?.strip_prefix(name)?.strip_prefix(".old-")?;
        let rest = rest.strip_suffix(".bak")?;
        let digits = rest.find(|c: char| !c.is_ascii_digit());
        let stamp: u64 = rest[..digits.unwrap_or(rest.len())].parse().ok()?;
        // Of one start: the file, then the newest backup.
        let order = std::cmp::Reverse(rest.to_owned());
        Some(((stamp, !rest.contains(".gen"), order), e.path()))
    };
    let all = std::fs::read_dir(dir).ok()?.flatten().filter_map(old);
    all.max().map(|(_, path)| path)
}

/// Whether Windows has `p` marked read-only: nothing can be saved over it. (Elsewhere a rename
/// replaces such a file.)
fn marked_read_only(p: &Path) -> bool {
    cfg!(windows) && std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().readonly())
}

/// Seconds since 1970: what a copy set aside is named after.
fn now_stamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// What a file's bytes are to a `T`.
enum Read<T> {
    /// A `T`.
    Fits(T),
    /// A JSON object that isn't a `T` as a whole, though nothing says it is damaged: a newer
    /// version's, or what its migration made of an older one's. It is never set aside nor
    /// written over ([`fitting`] takes what can be read of it).
    Unfit(Object, Unfit),
    /// Too large ([`MOST`]), not a JSON object, or one in this version's own format that isn't a `T`.
    Damaged,
}

/// Read `bytes` as a `T`: a UTF-8 byte-order mark is tolerated (editors and PowerShell add one);
/// an older format is migrated first.
fn read<T: Document>(bytes: &[u8]) -> Read<T> {
    if bytes.len() as u64 > MOST {
        return Read::Damaged;
    }
    let json = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let Ok(mut object) = serde_json::from_slice::<Object>(json) else {
        return Read::Damaged;
    };
    let numbered = object.contains_key("version");
    let from = match object.get("version").map(serde_json::Value::as_u64) {
        None => 0,
        Some(Some(v)) => v,
        Some(None) => return Read::Damaged,
    };
    // A number too large for a version is a newer one's, whose number can't be kept.
    let Ok(from) = u32::try_from(from) else {
        object.insert("version".into(), u32::MAX.into());
        return Read::Unfit(object, Unfit::Newer);
    };
    if from < T::VERSION {
        T::migrate(&mut object, from);
    }
    // Brought up to date, or a newer Mister Cleaner's: its number stays, so that version doesn't
    // migrate again what is already in its format.
    object.insert("version".into(), from.max(T::VERSION).into());
    let json = serde_json::Value::Object(object);
    if let Ok(value) = T::deserialize(&json) {
        return Read::Fits(value);
    }
    match (json, from.cmp(&T::VERSION)) {
        (serde_json::Value::Object(object), Ordering::Greater) => Read::Unfit(object, Unfit::Newer),
        (serde_json::Value::Object(object), Ordering::Less) => {
            let why = if numbered {
                Unfit::Migration
            } else {
                Unfit::Unversioned
            };
            Read::Unfit(object, why)
        }
        _ => Read::Damaged,
    }
}

/// `bytes` as a `T`; `None` when they don't fit one as a whole.
pub(crate) fn decode<T: Document>(bytes: &[u8]) -> Option<T> {
    match read(bytes) {
        Read::Fits(value) => Some(value),
        Read::Unfit(..) | Read::Damaged => None,
    }
}

/// What a `T` can take of `object`, which doesn't fit it as a whole: each key that fits, over the
/// defaults. The keys that don't are named in the log (never their values).
fn fitting<T: Document>(object: Object) -> T {
    let mut value = T::default();
    let Ok(mut json) = serde_json::to_value(&value) else {
        return value;
    };
    for (key, new) in object {
        let Some(keys) = json.as_object_mut() else {
            break;
        };
        let default = keys.insert(key.clone(), new);
        match T::deserialize(&json) {
            Ok(with_it) => value = with_it,
            Err(_) => {
                // Not the error: it quotes the value.
                tracing::warn!("settings: \"{key}\" can't be read by this version");
                if let Some(keys) = json.as_object_mut() {
                    match default {
                        Some(default) => keys.insert(key, default),
                        None => keys.remove(&key),
                    };
                }
            }
        }
    }
    value
}

/// The values to use of the copy at `p`, which doesn't fit, and where they came from.
fn partly<T: Document>(object: Object, p: &Path, why: Unfit) -> (T, Source) {
    let path = p.to_path_buf();
    (fitting(object), Source::Partly { path, why })
}

/// `value` as it is written: pretty JSON, its `version` key added when the type has none.
pub(crate) fn encode<T: Document>(value: &T) -> io::Result<Vec<u8>> {
    let mut json = serde_json::to_value(value).map_err(io::Error::other)?;
    let Some(object) = json.as_object_mut() else {
        return Err(io::Error::other("settings: not a JSON object"));
    };
    object.entry("version").or_insert_with(|| T::VERSION.into());
    serde_json::to_vec_pretty(&json).map_err(io::Error::other)
}

/// Read the file at `p`: the file itself, else its newest backup that reads, else the defaults.
/// A damaged copy is set aside; a file that is there but can't be read, or is damaged and can't be
/// set aside, is marked read-only. So is one that doesn't fit ([`Read::Unfit`]), the file or the
/// backup used in its place: it and the backups after it stay as they are. And so is a run that
/// needed a backup and found one it couldn't read: a later save would write over it.
pub(crate) fn load<T: Document>(p: &Path) -> (T, Loaded) {
    let there = |q: &Path| {
        !matches!(std::fs::symlink_metadata(q),
            Err(e) if e.kind() == io::ErrorKind::NotFound)
    };
    let missing = !there(p);
    let renamed = if missing { newest_old(p) } else { None };
    let first_start = missing && renamed.is_none() && !generations(p).iter().any(|g| there(g));
    let mut report = LoadReport {
        source: Source::Defaults,
        set_aside: Vec::new(),
        read_only: false,
        marked_read_only: false,
        renamed,
        first_start,
        unsaved: unmark(p),
    };
    let mut remembered = None;
    let stamp = now_stamp();
    let found = match read_retrying(p, READ_RETRY) {
        Ok(bytes) => match read::<T>(&bytes) {
            Read::Fits(value) => {
                remembered = Some(bytes);
                report.marked_read_only = marked_read_only(p);
                report.read_only = report.marked_read_only;
                Some((value, Source::File))
            }
            Read::Unfit(object, why) => Some(partly(object, p, why)),
            Read::Damaged => {
                // Damaged: kept aside (never over an earlier copy), and a backup used.
                let to = aside_path(p, stamp, None);
                if keep_aside(p, &to) {
                    report.set_aside.push(to);
                } else {
                    // The only copy, still in its place: not saved over.
                    report.read_only = true;
                }
                generation_or_aside::<T>(p, stamp, &mut report)
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            generation_or_aside::<T>(p, stamp, &mut report)
        }
        // There but unreadable (no access, a lock, a folder): work from a backup, and never
        // save over the real file.
        Err(e) => {
            tracing::warn!("settings: {} can't be read ({e})", p.display());
            report.read_only = true;
            newest_generation::<T>(p)
        }
    };
    let value = match found {
        Some((value, source)) => {
            report.source = source;
            value
        }
        None => T::default(),
    };
    if matches!(report.source, Source::Partly { .. }) {
        report.read_only = true;
    }
    if let Some(words) = report.notice(p) {
        tracing::warn!("settings: {words}");
    }
    (value, Loaded { report, remembered })
}

/// The values of the file at `p`, or of its newest backup that isn't damaged; what can be read of
/// one that doesn't fit. Nothing is changed ([`crate::Store::look`]).
pub(crate) fn look<T: Document>(p: &Path) -> Option<(T, Source)> {
    match read_retrying(p, READ_RETRY).map(|bytes| read::<T>(&bytes)) {
        Ok(Read::Fits(value)) => Some((value, Source::File)),
        Ok(Read::Unfit(object, why)) => Some(partly(object, p, why)),
        Ok(Read::Damaged) | Err(_) => newest_generation(p),
    }
}

/// How often a read that another program's lock refuses is tried again at start, and the first
/// pause (doubled each time, 200 ms at most): about 0.9 s in all, as craft-atomic's rename retry.
pub(crate) const READ_RETRY: craft_atomic::RenameRetry = craft_atomic::RenameRetry {
    attempts: 8,
    first_delay_ms: 10,
};

/// Read `p`, trying again while another program holds it (an antivirus scanner, an indexer, a
/// backup tool): a sharing or lock violation, or access denied (which a file being deleted or
/// replaced also gives). Only then, still refused, is the file taken as unreadable.
pub(crate) fn read_retrying(p: &Path, retry: craft_atomic::RenameRetry) -> io::Result<Vec<u8>> {
    let mut bytes = None;
    craft_atomic::retry_rename(retry, || {
        bytes = Some(read_most(p)?);
        Ok(())
    })?;
    bytes.ok_or_else(|| io::Error::other("settings: nothing read"))
}

/// Write a backup copy atomically (beside it, flushed, renamed over it): a full disk or a crash
/// leaves the earlier backup whole instead of a cut-off one.
fn write_copy(to: &Path, bytes: &[u8]) -> io::Result<()> {
    craft_atomic::WriteOptions::default()
        .with_new_file_permissions(craft_atomic::NewFilePermissions::Private)
        .atomic_write(to, bytes)
}

/// Set `file`, which doesn't read, aside as `to`: renamed, or copied when another program holds
/// it open and Windows won't rename it. False when neither could be.
fn keep_aside(file: &Path, to: &Path) -> bool {
    let kept = std::fs::rename(file, to).or_else(|_| std::fs::copy(file, to).map(drop));
    if let Err(e) = &kept {
        tracing::warn!("settings: {} can't be set aside ({e})", file.display());
    }
    kept.is_ok()
}

/// The newest backup of `p` that isn't damaged. One that is gets set aside under `stamp`, as the
/// file itself is: the saves that follow rotate the backups, and would write over what may be the
/// only other copy of it. One that doesn't fit is set aside too when a newer backup does. When it
/// is itself the newest, nothing is saved in this run, and it and the older ones stay as they are.
/// Nor is anything saved when one is there but can't be read, even after a few tries.
fn generation_or_aside<T: Document>(
    p: &Path,
    stamp: u64,
    report: &mut LoadReport,
) -> Option<(T, Source)> {
    let mut newest = None;
    for (n, g) in generations(p).iter().enumerate() {
        let bytes = match read_retrying(g, READ_RETRY) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => {
                tracing::warn!("settings: {} can't be read ({e})", g.display());
                report.read_only = true;
                continue;
            }
        };
        match read::<T>(&bytes) {
            Read::Fits(value) => {
                if newest.is_none() {
                    newest = Some((value, Source::Backup(g.clone())));
                }
            }
            Read::Unfit(object, why) if newest.is_none() => {
                return Some(partly(object, g, why));
            }
            Read::Unfit(..) | Read::Damaged => {
                let to = aside_path(p, stamp, Some(n));
                if keep_aside(g, &to) {
                    report.set_aside.push(to);
                }
            }
        }
    }
    newest
}

/// The newest backup of `p` that isn't damaged, every one left where it is.
fn newest_generation<T: Document>(p: &Path) -> Option<(T, Source)> {
    generations(p)
        .iter()
        .find_map(|g| match read::<T>(&read_retrying(g, READ_RETRY).ok()?) {
            Read::Fits(value) => Some((value, Source::Backup(g.clone()))),
            Read::Unfit(object, why) => Some(partly(object, g, why)),
            Read::Damaged => None,
        })
}

fn hash_of(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

/// Before a save: the current file becomes `.bak`, and every [`GENERATION_EVERY`] (when it
/// changed) also `.1.bak`, the old `.1.bak` moving to `.2.bak`. Only a file that reads is kept:
/// a damaged file never replaces a good backup.
///
/// `disk.last` is the file as last written or read (it was good then): the file isn't read again,
/// which some ransomware shields count as the first half of "read, then replace". Without it, the
/// file is read and must read as a good file.
fn keep_generations(p: &Path, disk: &mut Disk) {
    let current: Cow<[u8]> = match &disk.last {
        Some(bytes) => Cow::Borrowed(bytes),
        None => {
            let Ok(bytes) = read_most(p) else {
                return;
            };
            if !(disk.valid)(&bytes) {
                return;
            }
            Cow::Owned(bytes)
        }
    };
    let current = &*current;
    let hash = hash_of(current);
    let _ = write_copy(&backup_path(p), current);
    let (g1, g2) = (generation_path(p, 1), generation_path(p, 2));
    let g1_age = std::fs::metadata(&g1)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok());
    // Changed since `.1.bak` was written: by what this process wrote there, else (after a start,
    // before it has) by reading it.
    let changed = || match disk.first_gen {
        Some(h) => h != hash,
        None => read_most(&g1).ok().as_deref() != Some(current),
    };
    let due = match g1_age {
        None => true,
        Some(age) => age >= GENERATION_EVERY && changed(),
    };
    if due {
        if g1.exists() {
            let _ = std::fs::rename(&g1, &g2);
        }
        if write_copy(&g1, current).is_ok() {
            disk.first_gen = Some(hash);
        }
    }
}

/// Write `bytes` as the file at `p`: the earlier file kept as a backup, the new one atomically
/// (written beside it, flushed, renamed over it). Nothing is written when the file already holds
/// `bytes`. `Ok(true)` when the file was written. Until it is, and after a save that failed, a mark
/// says so to the next start ([`unsaved_path`]).
pub(crate) fn write(p: &Path, bytes: &[u8], disk: &mut Disk) -> io::Result<bool> {
    if disk.read_only {
        return Err(crate::read_only());
    }
    if disk.last.as_deref() == Some(bytes) {
        // Also when a change that couldn't be saved was taken back.
        unmark(p);
        return Ok(false);
    }
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    mark_unsaved(p);
    if let Some(hold) = &disk.hold {
        hold();
    }
    keep_generations(p, disk);
    craft_atomic::WriteOptions::default()
        .with_new_file_permissions(craft_atomic::NewFilePermissions::Private)
        .atomic_write_custom(&*disk.fs, craft_atomic::RenameRetry::platform(), p, bytes)?;
    disk.last = Some(bytes.to_vec());
    unmark(p);
    Ok(true)
}

/// Write `bytes` as a new file at `p` in place of one that is never saved over
/// ([`LoadReport::read_only`]): the old file and its backups are renamed first, to
/// `<name>.old-<unix time>[.gen<n>].bak`, and saves work from then on. The names they have now. All
/// or nothing: when one can't be renamed, or the new file can't be written, what was renamed gets
/// its name back and nothing is saved over, as before. The error names what couldn't get its name
/// back; that, and a start cut short before the new file, are found at the next start
/// ([`newest_old`]).
pub(crate) fn start_fresh(p: &Path, bytes: &[u8], disk: &mut Disk) -> io::Result<Vec<PathBuf>> {
    let stamp = now_stamp();
    let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
    // The file last: until it is renamed, a run cut short here still finds it.
    let backups = generations(p).into_iter().enumerate().rev();
    let files = backups
        .map(|(n, g)| (g, Some(n)))
        .chain([(p.to_path_buf(), None)]);
    let mut done = Ok(());
    for (from, generation) in files {
        let to = free_name(p, "old", stamp, generation);
        done = match craft_atomic::retry_rename(READ_RETRY, || std::fs::rename(&from, &to)) {
            Ok(()) => {
                moved.push((from, to));
                Ok(())
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        };
        if done.is_err() {
            break;
        }
    }
    if done.is_ok() {
        (disk.read_only, disk.last, disk.first_gen) = (false, None, None);
        done = write(p, bytes, disk).map(drop);
    }
    if let Err(e) = done {
        disk.read_only = true;
        // The window says that nothing is saved in this run; the next one has nothing to add.
        unmark(p);
        let mut stuck = Vec::new();
        for (from, to) in moved.iter().rev() {
            if let Err(e) = craft_atomic::retry_rename(READ_RETRY, || std::fs::rename(to, from)) {
                tracing::warn!("settings: {} keeps its new name ({e})", to.display());
                stuck.push(to.display().to_string());
            }
        }
        if stuck.is_empty() {
            return Err(e);
        }
        let stuck = stuck.join(", ");
        return Err(io::Error::other(format!(
            "{e}; these old files keep their new names: {stuck}"
        )));
    }
    Ok(moved.into_iter().rev().map(|(_, to)| to).collect())
}
