//! Every call the engine makes into Windows, behind one trait. The real implementation lives in
//! the app's `win32/changes.rs` (`Win32System`, part of `win32.rs`, the only module allowed
//! `unsafe`); this crate's tests use [`FakeSystem`](crate::fake::FakeSystem).
//!
//! # The contract an implementation keeps
//!
//! The engine's promises (an exact undo, a journal that can be replayed after a crash) rest on
//! these. Each method says its own; these hold for all of them:
//!
//! 1. **Exact targets only.** Every method acts on the one key, value, path, service, task or
//!    package it is given. Nothing is matched by pattern, nothing is expanded
//!    (`%TEMP%`, `*`, `~`), nothing follows a link to somewhere else unless the method says so.
//!    A path is absolute; a relative one is an [`ErrorKind::Invalid`] error.
//! 2. **All or nothing where it can be.** A method that fails leaves its target as it found it,
//!    except where it says otherwise ([`System::reg_delete_key`] and [`System::delete_tree`] may
//!    stop partway; the engine checks what is left).
//! 3. **Reads say "missing" with `Ok(None)`**, never with an error: [`ErrorKind::NotFound`] is
//!    for a method that needs its target to exist.
//! 4. **Errors carry the Windows error code** (`GetLastError`, `HRESULT`, or the registry call's
//!    return) in [`SysError::code`], and a [`SysError::kind`] the engine decides by. Their
//!    [`SysError::detail`] may name the target for the person reading the result; the engine
//!    never logs it.
//! 5. **No elevation of its own.** The engine works with the rights its process has. Mister
//!    Cleaner starts with the person's own; the changes that need an administrator are made by an
//!    engine in a process started for them ([`crate::Side`]). An implementation never gets itself
//!    more rights (no `TrustedInstaller`, no taking ownership): access denied is an answer,
//!    [`ErrorKind::AccessDenied`].
//! 6. **Links are never followed to the target of a change.** Every path a mutating method
//!    acts on is opened without following a link (`FILE_FLAG_OPEN_REPARSE_POINT`). Every
//!    registry key, read or written, is opened one part at a time from its hive, each part
//!    relative to the one above with `REG_OPTION_OPEN_LINK` and checked: a link key anywhere on
//!    the way, the key itself included, is [`ErrorKind::Changed`] and nothing is read or written
//!    (`RegCreateKeyExW` and `RegOpenKeyExW` follow a link in the middle of a path;
//!    `REG_OPTION_OPEN_LINK` covers only the last part). The engine hands only real keys (under
//!    `HKLM` or `HKU`, native view, `HKU\<SID>_Classes` and `ControlSet###` named as such), so
//!    no link of Windows' own is on their way; a link key met inside a key being exported or
//!    imported is [`ErrorKind::AccessDenied`]. The engine checks
//!    [`System::link_on_path`] and [`System::file_id`] right before it makes each change, and
//!    passes the file id it read to the method that makes it: the method opens the target by
//!    handle, compares id, volume and final path on that handle, and acts through it, so a
//!    folder swapped for a junction after the preview, or between the check and the call, is
//!    never entered ([`ErrorKind::Changed`]).
//! 7. **Unicode only.** A name or path that isn't valid UTF-16 (an unpaired surrogate) is
//!    [`ErrorKind::Invalid`]; the engine never records what it couldn't write back.
//!
//! # The checklist `win32/changes.rs` is reviewed against
//!
//! The fake keeps the contract in this crate's tests; the real implementation can only be
//! checked by reading it and by running it in a VM. Its review goes through these, one by one,
//! each with a VM test that shows it:
//!
//! 1. [`System::secure_dir`]: the folder and every folder above it up to `%ProgramData%`
//!    checked (owner and DACL), no reparse point anywhere on the path, the held-items policy
//!    (an item moved to the holding area gets [`HELD_SECURITY`], its own descriptor kept in
//!    the step for the undo), and the folder and its parents held open for the engine's life.
//! 2. [`System::file_id`] is `Ok(None)` where ids aren't stable (FAT, exFAT, a network share,
//!    an all-zero `FILE_ID_INFO`), gives a file's 8.3 spelling the same id as its long name,
//!    and never reads a stream's spelling (`name:stream`, `name::$DATA`) as the file.
//! 3. [`System::link_on_path`] and [`System::reg_link_on_path`] open each part without
//!    following it and stop at the first part that doesn't exist.
//! 4. [`System::move_path`], [`System::copy_file`], [`System::truncate_file`] and
//!    [`System::write_back`] open with `FILE_FLAG_OPEN_REPARSE_POINT`; compare id, volume,
//!    final path and the link count, all read from that one handle; and act through it.
//!    [`System::move_path`] also checks the destination's chain without following a link,
//!    renames by handle without replacing, on one volume only, and lists an empty folder on
//!    its own handle ([`System::folder_is_empty`]).
//! 5. [`System::delete_tree`] goes parent-relative, follows no link, deletes by handle, and
//!    checks the top against the id it is given.
//! 6. The registry: each part of a key opened with `REG_OPTION_OPEN_LINK` and a link refused;
//!    [`System::reg_export_key`] fails whole on anything it can't read and records class,
//!    volatile flag and SDDL; [`System::reg_delete_key`] is recursive, deepest first, never
//!    `RegDeleteTreeW`; [`System::reg_import_key`] restores class, volatile flag and SDDL.
//! 7. [`System::remove_package`] runs only an `HKLM` `QuietUninstallString`, split by
//!    `CommandLineToArgvW`, whose program is an absolute path that exists, never through a
//!    shell.
//! 8. [`System::create_restore_point`] never reports a point it didn't make.
//! 9. [`System::user_sid`] is the token's user; [`System::canonical_path`] gives
//!    `GetFinalPathNameByHandleW`'s answer without its `\\?\`.

use std::fmt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::model::{PackageId, PackageInfo, PathInfo, RegKey, RegTree, RegValue, StartType};
use crate::names::{Entry, Names};
use crate::progress::{RestorePointResult, RunProgress};

/// What kind of failure, as the engine decides by it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// The target a method needs isn't there.
    NotFound,
    /// Where something is to be created, something already is.
    AlreadyExists,
    /// Windows refused (`ERROR_ACCESS_DENIED`, a protected service, a system app).
    AccessDenied,
    /// A file is open in another program, or a service is marked for deletion.
    InUse,
    /// System Restore is off for the system drive, or turned off by policy.
    Disabled,
    /// Not possible on this Windows (a Store app on Windows 7).
    Unsupported,
    /// An argument the method can't take: a relative path, a name that isn't Unicode.
    Invalid,
    /// The target isn't the one the engine checked: another file id, a link on its path, a
    /// final path that differs (it was swapped since). Nothing was done.
    Changed,
    /// Windows was asked and hasn't answered in time: it may still do it.
    NoAnswer,
    /// Anything else, with its code.
    Other,
}

/// A failed system call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SysError {
    pub kind: ErrorKind,
    /// The Windows error code, if there was one.
    pub code: Option<i64>,
    /// What happened, for the person; may name the target. Never logged.
    pub detail: String,
}

impl SysError {
    pub fn new(kind: ErrorKind, detail: impl Into<String>) -> SysError {
        SysError {
            kind,
            code: None,
            detail: detail.into(),
        }
    }

    pub fn with_code(mut self, code: i64) -> SysError {
        self.code = Some(code);
        self
    }

    /// The kind and code only, for the log.
    pub fn log_form(&self) -> String {
        match self.code {
            Some(code) => format!("{:?} ({code:#x})", self.kind),
            None => format!("{:?}", self.kind),
        }
    }
}

impl fmt::Display for SysError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.detail)?;
        if let Some(code) = self.code {
            write!(f, " (error {code:#x})")?;
        }
        Ok(())
    }
}

impl std::error::Error for SysError {}

pub type SysResult<T> = Result<T, SysError>;

/// The registry key's size: values and subkeys directly in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyInfo {
    pub values: usize,
    pub subkeys: usize,
}

/// A file or folder's identity: what two spellings of one path share (a short name, a trailing
/// dot, `\\?\`), and what two hard links of one file share. The journal keeps the one the
/// preview read, so a change is made, and undone, only on that file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct FileId {
    /// The volume's serial number.
    pub volume: u64,
    /// The file's id on it (`FILE_ID_INFO`, 128 bits; the 64-bit index on FAT and Windows 7).
    #[serde(with = "hex128")]
    pub id: u128,
    /// Its hard links (`nNumberOfLinks`); 1 for a folder.
    pub links: u32,
}

/// What an entry of a folder is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Folder,
    /// A junction, a symbolic link or another reparse point that isn't a file kept in the cloud.
    Link,
}

/// All that is known of a file from one handle: what the preview saw, and what must be there still
/// when the file is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OnDisk {
    pub id: FileId,
    pub kind: EntryKind,
    pub size: u64,
    /// When it was made, last written, and last changed in any way (its name, its rights, its
    /// attributes: the file system's own time), 100 ns since 1601.
    pub created: u64,
    pub modified: u64,
    pub changed: u64,
    pub read_only: bool,
    /// Kept in the cloud, with its content here or not.
    pub cloud: bool,
}

/// How a file was taken ([`System::take_file`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Taken {
    Held,
    /// Held, but open to those it was open to before: it could be neither locked nor put back.
    Unlocked,
}

/// One file of a set to take ([`System::take_set`]), as [`System::take_file`] is given one.
#[derive(Clone, Copy, Debug)]
pub struct Going<'a> {
    pub from: &'a Path,
    pub to: &'a Path,
    pub seen: &'a OnDisk,
    pub security: Option<&'a str>,
    pub lock: Option<&'a str>,
    pub database: bool,
}

/// One file of a set to put back ([`System::put_back_set`]).
#[derive(Clone, Copy, Debug)]
pub struct Coming<'a> {
    /// Where it is held, and its place.
    pub from: &'a Path,
    pub to: &'a Path,
    /// The identity it is held with.
    pub id: FileId,
    /// The nearest folder above its place that is there.
    pub into: FileId,
    /// The rights it gets before it moves, and the ones it gets again if it has to stay held.
    pub security: Option<&'a str>,
    pub lock: Option<&'a str>,
}

/// A file of a set that lies at its place already ([`System::put_back_set`]).
#[derive(Clone, Copy, Debug)]
pub struct Staying<'a> {
    pub path: &'a Path,
    pub id: FileId,
}

/// Why a set didn't move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetError {
    pub error: SysError,
    /// The file it failed at, by its place in the set.
    pub at: usize,
    /// A file that belongs to the set by its name and isn't one of its files, when that is why.
    pub other: Option<PathBuf>,
    /// Those that had moved and couldn't go back: the set is in two halves. Empty: all are where they
    /// were, with the rights they had.
    pub apart: Vec<usize>,
}

impl SetError {
    /// Failed at file `at`, before any had moved.
    pub fn at(at: usize, error: SysError) -> SetError {
        SetError {
            error,
            at,
            other: None,
            apart: Vec::new(),
        }
    }

    /// Something that belongs to the set by its name is there and isn't one of its files.
    pub fn other(found: PathBuf) -> SetError {
        let what = "a file that belongs to it came since";
        SetError {
            other: Some(found),
            ..SetError::at(0, SysError::new(ErrorKind::Changed, what))
        }
    }
}

/// A 128-bit number as hex text in the journal (JSON numbers don't hold it exactly).
mod hex128 {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(n: &u128, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&format!("{n:032x}"))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<u128, D::Error> {
        let text = String::deserialize(d)?;
        u128::from_str_radix(&text, 16).map_err(serde::de::Error::custom)
    }
}

/// The security of an item held in the holding area: owned by `BUILTIN\Administrators`, a
/// protected DACL (nothing inherited) granting full control to `Administrators` and `SYSTEM`
/// only. (SIDs written out: `S-1-5-32-544` is Administrators, `S-1-5-18` SYSTEM.)
pub const HELD_SECURITY: &str =
    "O:S-1-5-32-544G:S-1-5-18D:P(A;OICI;FA;;;S-1-5-32-544)(A;OICI;FA;;;S-1-5-18)";

/// A restore point Windows made.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RestorePoint {
    /// Its sequence number, as System Restore lists it.
    pub sequence: u64,
}

/// Windows, as the change engine sees it. See the module's documentation for the contract every
/// method keeps.
pub trait System {
    /// The time now (the journal's clock; a fake moves it by hand).
    fn now(&self) -> SystemTime;

    // ---- Registry ----

    /// The SID of the account whose hive `HKEY_CURRENT_USER` opens in this process (the token's
    /// user, `GetTokenInformation(TokenUser)`), as text (`S-1-5-21-…`). The engine compares
    /// `HKCU\…` with `HKU\<SID>\…` by it: one key, two spellings.
    fn user_sid(&self) -> SysResult<String>;

    /// Whether the registry has a 32-bit programs' view of its own: 64-bit Windows, where WOW64
    /// keeps it under `WOW6432Node`. On 32-bit Windows the 32-bit view is the registry itself,
    /// so the engine hands a [`Bits32`](crate::model::RegView::Bits32) key over at its native
    /// path, unchanged. Asked of Windows, never guessed from how the program was built.
    fn two_registry_views(&self) -> SysResult<bool>;

    /// A value; `Ok(None)` when the value or its key is missing. Raw type and bytes exactly
    /// (`NtQueryValueKey`: `RegQueryValueExW` drops the last byte of a string of odd length),
    /// with no expansion of `REG_EXPAND_SZ`.
    fn reg_value(&self, key: &RegKey, name: &str) -> SysResult<Option<RegValue>>;

    /// Whether a link key (`REG_LINK`, made with `REG_OPTION_CREATE_LINK`) is on the key's way,
    /// the key itself included: each part opened from the hive with `REG_OPTION_OPEN_LINK` and
    /// checked (`NtQueryKey(KeyFlagsInformation)`, or its `SymbolicLinkValue`). Parts that
    /// don't exist end the walk. Like [`System::link_on_path`] for files: the engine refuses a
    /// key with one in the preview, and each method refuses one again on its own handles.
    fn reg_link_on_path(&self, key: &RegKey) -> SysResult<bool>;

    /// Whether a key exists and how much is directly in it; `Ok(None)` when missing.
    fn reg_key(&self, key: &RegKey) -> SysResult<Option<KeyInfo>>;

    /// Writes a value (`NtSetValueKey`, the type and bytes as given: `RegSetValueExW` may add a
    /// NUL to a string that has none), creating the key and any missing keys above it
    /// (`RegCreateKeyExW`, default security).
    fn reg_set_value(&mut self, key: &RegKey, name: &str, value: &RegValue) -> SysResult<()>;

    /// Removes a value. A missing value or key is [`ErrorKind::NotFound`].
    fn reg_delete_value(&mut self, key: &RegKey, name: &str) -> SysResult<()>;

    /// Removes an empty key (no values, no subkeys). A key that isn't empty is
    /// [`ErrorKind::AlreadyExists`] and stays; a missing one is [`ErrorKind::NotFound`]. The
    /// engine uses it to take away keys a [`System::reg_set_value`] created.
    fn reg_delete_empty_key(&mut self, key: &RegKey) -> SysResult<()>;

    /// The key with every value and subkey under it; `Ok(None)` when missing. Values are raw, as
    /// [`System::reg_value`] reads them. For each key: its security descriptor as SDDL (owner,
    /// group, DACL; `RegGetKeySecurity`), its class (`RegQueryInfoKeyW`) and whether it is
    /// volatile (`NtQueryKey(KeyFlagsInformation)`). A subkey that can't be opened, or a
    /// security descriptor that can't be read, makes the whole export fail
    /// ([`ErrorKind::AccessDenied`]): a key is removed only when all of it can come back
    /// exactly.
    fn reg_export_key(&self, key: &RegKey) -> SysResult<Option<RegTree>>;

    /// Removes a key and everything under it, in the key's view: a recursive delete that opens
    /// each subkey with `REG_OPTION_OPEN_LINK` (`RegOpenKeyExW` with `DELETE` access, then
    /// `NtDeleteKey` on that handle, deepest first), so a symbolic link subkey is removed as a
    /// link and its target is never entered.
    /// Not `RegDeleteTreeW`, which follows link subkeys. It may stop partway on an error; the
    /// engine compares what is left with the export.
    fn reg_delete_key(&mut self, key: &RegKey) -> SysResult<()>;

    /// Writes an exported tree back at `key`: creates each key that is missing (`RegCreateKeyExW`
    /// with the tree's class, `REG_OPTION_VOLATILE` for a volatile one, and its security
    /// descriptor), writes each value of the tree over what is there.
    /// Values and keys that are there but not in the tree are left. A key of the tree that is
    /// already there (left by an earlier try that stopped partway) is given the tree's security
    /// descriptor too, where it differs; its class and volatility can't change. After an import of
    /// an export into a key that is missing, the key is exactly the export; after a retry of one
    /// that stopped partway, too, but for those two.
    ///
    /// With `new` the key has to be made: when one is there (`RegCreateKeyExW` says whether it made
    /// it), it is [`ErrorKind::AlreadyExists`] and nothing is written in it.
    fn reg_import_key(&mut self, key: &RegKey, tree: &RegTree, new: bool) -> SysResult<()>;

    /// Puts on the disk what was written at `key` or removed there (`RegFlushKey`, which writes the
    /// hive the key is in; where the key is gone, on the nearest one above it). Windows does it by
    /// itself only some seconds later, and a power cut before that takes the write back.
    fn reg_flush(&mut self, key: &RegKey) -> SysResult<()>;

    // ---- Files and folders ----

    /// Makes sure the engine's own folder (the journal and the holding area) can be written only
    /// by administrators, and stays where it is, before the engine reads anything in it.
    /// This engine's process runs elevated and acts on what the journal says (an undo moves files,
    /// a purge deletes them), so a folder a standard program could write, or swap, would let it
    /// steer those. An implementation:
    ///
    /// 1. Walks from the volume's root to `path`, opening each folder relative to the one above
    ///    without following a link (`FILE_OPEN_REPARSE_POINT`): a reparse point anywhere on the
    ///    way, `path` included, is [`ErrorKind::AccessDenied`].
    /// 2. Checks `%ProgramData%` and every folder below it down to `path`. `%ProgramData%`
    ///    itself, where standard accounts may make files and folders on every Windows: owner
    ///    `SYSTEM`, `Administrators` or `TrustedInstaller`, and no entry granting anyone else
    ///    the right to rename or delete it, remove what it holds, change its permissions or
    ///    take ownership. Each folder below it: the same owners, and no entry (inherit-only
    ///    ones included) granting anyone else a right to write, add, delete, change
    ///    permissions or take ownership (a `Mister Cleaner` folder a standard program made
    ///    first under `ProgramData` is its owner's). A missing folder below it is created on
    ///    that handle, owned by `BUILTIN\Administrators`, with a protected DACL granting full
    ///    control to `SYSTEM` and `Administrators` only. For `path` itself, the same for every
    ///    folder and file directly in it that doesn't only inherit its rule. Anything else is
    ///    [`ErrorKind::AccessDenied`] and nothing is changed: the engine doesn't open, and a
    ///    person looks.
    /// 3. Keeps the handles of `path` and of every folder above it open, without
    ///    `FILE_SHARE_DELETE`, for as long as the implementation lives (one per engine): none of
    ///    them can be renamed, removed or replaced by a junction while the engine works. With
    ///    that, and only administrators able to write inside, the engine's own reads and writes
    ///    by path in the folder (the journal, the key exports, the batch folders) reach only
    ///    what it made.
    fn secure_dir(&mut self, path: &Path) -> SysResult<()>;

    /// The same for the folder of the person's own engine ([`crate::Side::Person`]), which their
    /// other programs can write as they can everything of theirs: made where it is missing, no
    /// link on its way, owned by the account, not writable by other people, and held open.
    fn own_dir(&mut self, path: &Path) -> SysResult<()>;

    /// Whether this process has more rights than the account's other programs: started as
    /// administrator by an account that also has programs that aren't. When that can't be told,
    /// `true`.
    fn raised(&self) -> SysResult<bool>;

    /// The file or folder at this exact path (not following a final link); `Ok(None)` when
    /// missing.
    fn path_info(&self, path: &Path) -> SysResult<Option<PathInfo>>;

    /// The path with every link, junction and short (8.3) name resolved
    /// (`GetFinalPathNameByHandleW`, without its `\\?\`), for the engine's check that it never
    /// touches its own folders. A missing path is [`ErrorKind::NotFound`].
    fn canonical_path(&self, path: &Path) -> SysResult<PathBuf>;

    /// The identity of the file or folder at this path, opened without following a final link
    /// (`CreateFileW` with `FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS`, no access
    /// beyond attributes, every share mode; `GetFileInformationByHandleEx(FileIdInfo)` and
    /// `GetFileInformationByHandle` for the links); `Ok(None)` when missing. Also `Ok(None)` when
    /// the file system gives no stable id (`FILE_ID_INFO` all zero, FAT and exFAT whose ids
    /// change as a folder changes, a network share, `FILE_SUPPORTS_OPEN_BY_FILE_ID` not set):
    /// an id that might match another file would let every identity check pass. The engine
    /// refuses a target that is there without an id.
    fn file_id(&self, path: &Path) -> SysResult<Option<FileId>>;

    /// The first part of the path, from its root down to the path itself, that is a reparse point
    /// (junction, symbolic link, mount point, anything with `FILE_ATTRIBUTE_REPARSE_POINT`), each
    /// part opened without following it; `Ok(None)` when there is none. Parts that don't exist
    /// end the walk.
    fn link_on_path(&self, path: &Path) -> SysResult<Option<PathBuf>>;

    /// Whether a folder has nothing in it (hidden and system files count), listed on a handle
    /// opened and checked against `expected` as [`System::move_path`] says
    /// (`NtQueryDirectoryFile` on it, never a second lookup of the path). A missing folder is
    /// [`ErrorKind::NotFound`], a file [`ErrorKind::Invalid`]. The engine asks again once the
    /// folder is in the holding area and only administrators can add to it: a file made in it
    /// between the first answer and the move is found then, and the folder goes back.
    fn folder_is_empty(&self, path: &Path, expected: FileId) -> SysResult<bool>;

    /// The security descriptor of the file or folder at `path` as SDDL: owner, group, and the
    /// DACL with its protected or inherited flags (`GetSecurityInfo` on a handle opened and
    /// checked against `expected` as [`System::move_path`] says). The engine keeps it in the
    /// step of an item it moves to the holding area, to put back with it.
    fn file_security(&self, path: &Path, expected: FileId) -> SysResult<String>;

    /// Sets the security descriptor of the file or folder at `path` to `sddl` exactly (owner,
    /// group, DACL, protected and auto-inherited as `sddl` says, its inherited entries as
    /// given), on that item alone: `SetKernelObjectSecurity` (`NtSetSecurityObject`) on a
    /// handle opened and checked against `expected`, with `WRITE_DAC | WRITE_OWNER`. Never
    /// `SetSecurityInfo`, which passes inheritable entries down to what a folder holds and
    /// takes them again from the folder it is in now (the holding area's). An owner Windows
    /// refuses to an administrator (the system, TrustedInstaller, another account) is given
    /// back with the right to restore (`SeRestorePrivilege`), as a backup program does. The
    /// engine sets a held item's to [`HELD_SECURITY`] right after it moves it into the holding
    /// area, and puts its own back before it moves it back. Only the item's own: what is
    /// inside a held folder keeps its rights, and the engine acts on it only through
    /// [`System::delete_tree`]'s walk and the folder's move back.
    ///
    /// The limit of a held item's lock: a program that opened the item, or something in it,
    /// before it was locked keeps its handle; and what is inside a held folder with rights of
    /// its own stays openable by its full path (Windows lets anyone pass through folders they
    /// can't open). Neither lets a program steer the engine: a purge is anchored on the item's
    /// identity and goes by handle, and an undo moves only the top item back.
    fn set_file_security(&mut self, path: &Path, expected: FileId, sddl: &str) -> SysResult<()>;

    /// Whether a file's or folder's security descriptor is [`HELD_SECURITY`], however the system
    /// spells it when it is read. Checked as [`System::file_security`] does.
    fn has_held_security(&self, path: &Path, expected: FileId) -> SysResult<bool>;

    /// Moves the file or folder at `from` (with everything in it) to `to`, which must not exist,
    /// creating the folders between `to` and the folder `into` names. Both ends must be the
    /// ones the engine checked:
    ///
    /// 1. `from` is opened by handle without following a link (`CreateFileW` with
    ///    `FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS`, `DELETE` access). A
    ///    junction in the middle of a path is still followed by Windows, so then the handle's
    ///    file id and volume are compared with `expected`, and its final path
    ///    (`GetFinalPathNameByHandleW`) with `from`'s normal form.
    /// 2. `into` is the identity of the nearest folder above `to` that was there when the
    ///    engine checked. That folder is opened without following a link and its id, volume
    ///    and final path compared the same way; then each folder from it down to `to`'s is
    ///    opened, or created, one part at a time relative to the handle above (`NtCreateFile`
    ///    with `RootDirectory` and `FILE_OPEN_REPARSE_POINT`), and one that is a reparse point
    ///    is refused; the last one's final path is compared with `to`'s folder's normal form.
    /// 3. The rename is made on `from`'s handle into the last folder's handle
    ///    (`SetFileInformationByHandle(FileRenameInfoEx)` with that `RootDirectory`, never
    ///    `FILE_RENAME_FLAG_REPLACE_IF_EXISTS`), never by a second lookup of either path
    ///    (`MoveFileExW` would follow a junction swapped in between).
    ///
    /// Any difference (a part swapped for a junction, another file, another folder) is
    /// [`ErrorKind::Changed`], nothing moved. Only within one volume: the engine never asks to
    /// move across volumes, and an implementation that is asked says
    /// [`ErrorKind::Unsupported`]. A rename keeps everything the file or folder has (rights,
    /// owner, attributes, times, alternate streams, sparse and encrypted data, hard links).
    /// Links and junctions inside a moved folder move as links: their targets are never
    /// entered.
    fn move_path(
        &mut self,
        from: &Path,
        to: &Path,
        expected: FileId,
        into: FileId,
    ) -> SysResult<()>;

    /// What the file system says of the entry at this path, from one handle that follows no link;
    /// `Ok(None)` when missing, except in a synced folder, where nothing is looked at and all is
    /// said to be in the cloud. It never fetches a file from the cloud. One without a stable
    /// identity is [`ErrorKind::Changed`].
    fn look(&self, path: &Path) -> SysResult<Option<OnDisk>>;

    /// Moves one file to clean from `from` to `to`, with everything done through one handle:
    ///
    /// 1. The file is opened alone: no sharing at all, for deletion, reading and writing (neither
    ///    is done; asking for it finds a running program and a loaded library), and never waiting
    ///    for a program that holds a lock on it (`FILE_COMPLETE_IF_OPLOCKED`). Anyone who has it
    ///    open is [`ErrorKind::InUse`].
    /// 2. It must be what the preview saw in everything an [`OnDisk`] holds, at its place by its real path,
    ///    and its rights the ones in the journal (`security`, when given). Anything else is
    ///    [`ErrorKind::Changed`].
    ///    Its extra streams are opened alone too, until it has moved: one that a program has open is
    ///    [`ErrorKind::InUse`], and a list of them that can't be read is an error.
    ///    Without `database`, its first bytes are read on the same handle, and one that starts like a
    ///    database is [`ErrorKind::Changed`]: it may have files beside it that belong to it. One whose
    ///    first bytes can't be read is an error.
    /// 3. It is moved into the folder of `to` as [`System::move_path`] says (`into`, no link on
    ///    the way, nothing written over).
    /// 4. With `lock`, it gets these rights; then its names are counted again, and one that has
    ///    more now gets `security` back: another name's rights aren't ours to change. If the lock
    ///    fails it goes back to its place, and if that fails too it is held [`Taken::Unlocked`].
    ///
    /// Nothing slow happens while the file is open: no flush, no content read but those first bytes,
    /// no path walked that could be walked before.
    #[allow(clippy::too_many_arguments)]
    fn take_file(
        &mut self,
        from: &Path,
        to: &Path,
        seen: &OnDisk,
        security: Option<&str>,
        into: FileId,
        lock: Option<&str>,
        database: bool,
    ) -> SysResult<Taken>;

    /// Moves the files of one set, all or none:
    ///
    /// 1. Each is opened and compared as [`System::take_file`] says, and **all stay open, alone**, until
    ///    the call ends: no other program can open one of them in between.
    /// 2. `names` are looked for ([`crate::in_the_way`]), now that nobody can open the set any more: one
    ///    that isn't a file of `set` means that nothing moves ([`SetError::other`]).
    /// 3. They move in the order given, each locked right after its move as [`System::take_file`] does.
    ///    When one can't be moved or locked, those that moved go back by the handles they are held with,
    ///    the last first, with their own rights. One that can't go back is in [`SetError::apart`].
    ///
    /// `into` is the folder all go into, as for [`System::move_path`].
    fn take_set(
        &mut self,
        set: &[Going<'_>],
        into: FileId,
        names: &[Names],
    ) -> Result<(), SetError>;

    /// Moves the held files of one set back to their places, all or none: the other way round of
    /// [`System::take_set`], in the order given.
    ///
    /// 1. The files in `own`, those of the set that never went, are opened alone first and compared with
    ///    their ids: while a program has one open, nothing is put beside it ([`ErrorKind::InUse`]). Then
    ///    each held one, as [`System::move_path`] says. All stay open until the call ends.
    /// 2. All places must be free: [`ErrorKind::AlreadyExists`], nothing moved. `names` are looked for,
    ///    but for the places of the set and `own`.
    /// 3. Each gets its rights and moves, never onto another file. When one can't, those that moved are
    ///    taken again, by the same handles; one that can't be is in [`SetError::apart`].
    fn put_back_set(
        &mut self,
        set: &[Coming<'_>],
        names: &[Names],
        own: &[Staying<'_>],
    ) -> Result<(), SetError>;

    /// Whether the program with these lock files is closed: each is opened alone, no link followed and
    /// nothing made or written, and what comes back keeps them so until it is dropped. One that isn't
    /// there counts as free. [`ErrorKind::InUse`] when one is open in a program, and any other error when
    /// it can't be told: both mean that the program may be running.
    fn closed(&self, locks: &[PathBuf]) -> SysResult<Box<dyn std::any::Any>>;

    /// What is in this folder, and with `below` in the folders in it too (no link followed), each with
    /// its path as `folder` is spelled. Nothing in it is opened. A folder that isn't there has nothing
    /// in it; one behind a link is [`ErrorKind::Changed`].
    fn entries(&self, folder: &Path, below: bool) -> SysResult<Vec<Entry>>;

    /// Deletes a file or folder and everything in it, for good. The engine calls it only on items
    /// in its own holding area, with the identity the item was held with. Race-free, whatever
    /// another program does while it runs:
    ///
    /// 1. `path` is opened by handle without following a link and checked against `expected`
    ///    as [`System::move_path`] says (id, volume, final path): a difference is
    ///    [`ErrorKind::Changed`], nothing deleted.
    /// 2. Each item inside is listed on its folder's handle and opened relative to it
    ///    (`NtCreateFile` with `RootDirectory` and `FILE_OPEN_REPARSE_POINT`, `DELETE` access),
    ///    never by a path from the top: a folder swapped for a junction during the walk is
    ///    opened as the junction.
    /// 3. A link or junction is deleted as itself, its target never entered; everything is
    ///    deleted by handle (`FileDispositionInfoEx` with `FILE_DISPOSITION_FLAG_DELETE`, and
    ///    `POSIX_SEMANTICS` where the system has it), deepest first, the top last.
    ///
    /// May stop partway (an item in use); the next purge goes on.
    fn delete_tree(&mut self, path: &Path, expected: FileId) -> SysResult<()>;

    /// Deletes a held folder for good, itself and nothing in it: [`ErrorKind::AlreadyExists`],
    /// nothing deleted, when something is in it. The deletion says so, not a look before it (a
    /// program with the folder open can make a file in it at any moment). Opened and checked as
    /// [`System::delete_tree`] does.
    fn delete_empty_folder(&mut self, path: &Path, expected: FileId) -> SysResult<()>;

    /// Copies a file's content, attributes and times to `to`, which must not exist (folders
    /// above it are created): the copy a truncation keeps. `from` is opened by handle and
    /// checked against `expected` as [`System::move_path`] says, and read from that handle. The
    /// copy is a new file with the security its folder in the holding area gives it
    /// (administrators only), never the source's. All or nothing: on an error no copy is left.
    fn copy_file(&mut self, from: &Path, to: &Path, expected: FileId) -> SysResult<()>;

    /// Sets a file's length to 0 (`SetFileInformationByHandle(FileEndOfFileInfo)`) on a handle
    /// opened and checked against `expected` as [`System::move_path`] says, its link count read
    /// from the same handle: more than one is [`ErrorKind::Changed`] (emptying it would empty
    /// the others). The file, its identity, rights and attributes stay.
    ///
    /// Its size and last write time, read from the same handle, must be `copied`'s, else it is
    /// [`ErrorKind::Changed`]: what was written since its copy is in no copy. No other program can
    /// write it meanwhile, but for one that has it open for writing already (a program's own log):
    /// what that one writes between this look and the emptying is lost.
    fn truncate_file(&mut self, path: &Path, expected: FileId, copied: &PathInfo) -> SysResult<()>;

    /// Writes a copy's content back into the file at `to` (the same file: identity, rights and
    /// links stay), then sets its length and last write time to the copy's: the undo of a
    /// truncation. `to` is opened and checked against `expected` as [`System::move_path`]
    /// says, its link count too, and written through that handle.
    ///
    /// With `empty` it must still be empty, else it is [`ErrorKind::Changed`] and nothing is written.
    /// The handle lets no other program write; a file that one has open for writing is
    /// [`ErrorKind::InUse`], and so is one of which another program locked a part: then some of the
    /// content may be written already. [`ErrorKind::Changed`] is said only before the first write.
    fn write_back(
        &mut self,
        from: &Path,
        to: &Path,
        expected: FileId,
        empty: bool,
    ) -> SysResult<()>;

    // ---- Services ----

    /// A service's start type (`QueryServiceConfigW`, with `SERVICE_CONFIG_DELAYED_AUTO_START_INFO`
    /// for the delayed flag); `Ok(None)` when there is no such service.
    fn service_start(&self, service: &str) -> SysResult<Option<StartType>>;

    /// Sets a service's start type (`ChangeServiceConfigW`, then the delayed flag on or off for
    /// automatic starts). Doesn't start or stop the service.
    fn set_service_start(&mut self, service: &str, start: StartType) -> SysResult<()>;

    // ---- Scheduled tasks ----

    /// Whether a task (full path, `\Microsoft\Windows\…\Name`) is on; `Ok(None)` when missing.
    fn task_enabled(&self, task: &str) -> SysResult<Option<bool>>;

    /// Turns a task on or off (`IRegisteredTask::put_Enabled`), nothing else.
    fn set_task_enabled(&mut self, task: &str, enabled: bool) -> SysResult<()>;

    // ---- Apps ----

    /// An installed app; `Ok(None)` when not installed. For [`crate::PackageKind::Desktop`],
    /// from its Uninstall key.
    fn package(&self, package: &PackageId) -> SysResult<Option<PackageInfo>>;

    /// Removes an app: a Store app for this account (`RemovePackageAsync`), a provisioned one
    /// (`DISM`'s remove-provisioned), or a desktop program by its `QuietUninstallString` only (an
    /// uninstaller that needs a person is [`ErrorKind::Unsupported`]), waiting for it to finish.
    /// Only a command registered under `HKLM` (which only administrators can write) is run: one
    /// under `HKCU` could have been written by any program the account ran, and would run here
    /// as administrator, so it is [`ErrorKind::Unsupported`] (the engine refuses it before). The
    /// entry is the one [`PackageId::desktop_app`] reads, and nothing else: an id it reads as
    /// none is [`ErrorKind::Unsupported`]. The command line is split by `CommandLineToArgvW`
    /// rules and its program must be an absolute path that exists; it is never handed to a
    /// shell.
    ///
    /// A Store app that Windows hasn't said it removed in time is [`ErrorKind::NoAnswer`].
    fn remove_package(&mut self, package: &PackageId) -> SysResult<()>;

    /// Whether this account has a Store app in any version, by its family name.
    fn has_app(&self, family: &str) -> SysResult<bool>;

    /// Gives this account a Store app back from the files Windows keeps
    /// (`RegisterPackageByFamilyNameAsync`), waiting for it to finish; [`ErrorKind::NotFound`]
    /// when it keeps none.
    fn register_app(&mut self, family: &str) -> SysResult<()>;

    // ---- Restore points ----

    /// Creates a restore point of the system drive (`SRSetRestorePointW`, type
    /// `MODIFY_SETTINGS`, `BEGIN_SYSTEM_CHANGE` then `END_SYSTEM_CHANGE`) and returns its
    /// sequence number. `SRSetRestorePointW` needs its caller's COM security opened to the
    /// services System Restore calls back (`CoInitializeSecurity`, one setting for a whole
    /// process; without it Windows 10 numbers a point it never makes), so the app asks a helper
    /// copy of itself (`--restore-point`, no window). System Restore off is
    /// [`ErrorKind::Disabled`]. The app never ends a helper that has asked Windows, and the helper
    /// stays for its point even when the caller's process is gone: Windows would drop the point
    /// otherwise, and may have deleted the oldest one for it.
    ///
    /// An implementation never reports a point it didn't make: a point counts only when System
    /// Restore lists it, new, with its description. Windows 8 and later make at most one restore
    /// point a day (unless
    /// `HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion\SystemRestore\SystemRestorePointCreationFrequency`
    /// says otherwise): Windows answers a second request that day with the number of a point
    /// already listed, reported as skipped, [`ErrorKind::Other`] with "restore point skipped:
    /// Windows allows one a day". A new number that System Restore still hasn't listed after
    /// ten minutes is [`ErrorKind::Other`] with "Windows didn't list the restore point in time"
    /// and the number. [`ErrorKind::InUse`] says that Windows wasn't asked, as an earlier point may
    /// not be finished yet, and nothing else. The call blocks all that time on a slow disk: at the
    /// very most, with everything as slow as it is waited for, about fifty minutes. Either way the caller
    /// decides. What the person is told: the restore point is an extra; the engine's journal and
    /// its exact undo are the way back either way.
    ///
    /// It says how far it is in `progress` ([`Asking`](crate::RunStage::Asking),
    /// [`Making`](crate::RunStage::Making), [`Listing`](crate::RunStage::Listing)) and looks there for a Cancel at every step, returning within about
    /// a second of one with what is known of the point ([`CancelledPoint`](crate::CancelledPoint)). A point Windows is
    /// already making is never cut: the helper, which nobody waits for, lets Windows finish it,
    /// then tries to remove it (`SRRemoveRestorePoint`). Only the point this call
    /// made is ever removed: its number was listed neither before the call nor right before Windows
    /// was asked (within Windows' daily limit the number it answers is an older point's), and it is
    /// listed with this description. It stays when Windows deleted an older point to make room for
    /// it: a Cancel never leaves fewer ways back than there were.
    fn create_restore_point(
        &mut self,
        description: &str,
        progress: &RunProgress,
    ) -> RestorePointResult;
}
