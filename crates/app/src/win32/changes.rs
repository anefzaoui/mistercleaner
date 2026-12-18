//! The change engine's Windows side (#18): [`Win32System`], the `mcl_changes::System` trait for
//! real. The contract it keeps is the trait's documentation (`crates/changes/src/system.rs`); its
//! checklist is answered here point by point, each with a test (the ones that change the system
//! run only in the test machines, `vm_*`). In short:
//!
//! - **Registry keys** are opened one part at a time from their hive, each part relative to the
//!   one above with `REG_OPTION_OPEN_LINK` and checked (`NtQueryKey(KeyFlagsInformation)`): a link
//!   anywhere on the way is refused. Keys are deleted by handle (`NtDeleteKey`), deepest first.
//! - **Files and folders** are reached from their volume's root one name at a time, each opened
//!   relative to the folder above without following a link ([`super::open_relative`]): a reparse
//!   point on the way is refused, so a junction swapped in is never entered. Every change is made
//!   through the handle that was checked against the engine's file id (id, volume, final path,
//!   links).
//! - **The engine's folder** is checked from `%ProgramData%` down, made where it is missing, and
//!   held open for the engine's life ([`System::secure_dir`]).
//! - **Restore points** go through `SRSetRestorePointW` (srclient.dll, loaded at run time), and one
//!   is reported only when System Restore's own list has it.
//!
//! Services, scheduled tasks and app removal are not supported yet: they answer
//! [`ErrorKind::Unsupported`], so the engine refuses those changes in the preview. Their own
//! steps come after Run Cleaner (#19), which needs files and the registry only.
#![allow(
    dead_code,
    reason = "Run Cleaner (#19) is the first caller; its tests and the test machines' use it now"
)]

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::SystemTime;

use mcl_changes::{
    ErrorKind, FileId, KeyInfo, NamedValue, PackageId, PackageInfo, PathInfo, RegKey, RegRoot,
    RegTree, RegValue, RegView, RestorePoint, StartType, SysError, SysResult, System,
};

/// Windows' error `code` (a Win32 error) as the engine's error; `what` says, for the person,
/// what was being done.
fn win_error(code: u32, what: &str) -> SysError {
    use windows_sys::Win32::Foundation::*;
    let kind = match code {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_INVALID_DRIVE | ERROR_BAD_NETPATH
        | ERROR_BAD_NET_NAME | ERROR_KEY_DELETED => ErrorKind::NotFound,
        ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS => ErrorKind::AlreadyExists,
        ERROR_ACCESS_DENIED | ERROR_PRIVILEGE_NOT_HELD | ERROR_WRITE_PROTECT
        | ERROR_CANT_ACCESS_FILE => ErrorKind::AccessDenied,
        ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION | ERROR_USER_MAPPED_FILE
        | ERROR_SERVICE_MARKED_FOR_DELETE => ErrorKind::InUse,
        ERROR_SERVICE_DISABLED => ErrorKind::Disabled,
        ERROR_NOT_SAME_DEVICE | ERROR_NOT_SUPPORTED | ERROR_CALL_NOT_IMPLEMENTED => {
            ErrorKind::Unsupported
        }
        ERROR_INVALID_NAME | ERROR_BAD_PATHNAME | ERROR_FILENAME_EXCED_RANGE
        | ERROR_INVALID_PARAMETER | ERROR_DIRECTORY => ErrorKind::Invalid,
        _ => ErrorKind::Other,
    };
    SysError::new(kind, what.to_owned()).with_code(i64::from(code))
}

/// [`win_error`] for an error std gives (its Windows code, else `Other`).
fn io_error(e: &std::io::Error, what: &str) -> SysError {
    match e.raw_os_error() {
        Some(code) => win_error(code as u32, what),
        None => SysError::new(ErrorKind::Other, format!("{what}: {e}")),
    }
}

/// The last Windows error of this thread, as the engine's error.
fn last_error(what: &str) -> SysError {
    io_error(&std::io::Error::last_os_error(), what)
}

/// The target isn't the one the engine checked: nothing was done.
fn changed(why: &str) -> SysError {
    SysError::new(ErrorKind::Changed, why.to_owned())
}

/// An argument the method can't take.
fn invalid(why: &str) -> SysError {
    SysError::new(ErrorKind::Invalid, why.to_owned())
}

// ---- Paths: a full path as its volume's root and the names below it ----

/// A full path as the walks use it: its volume's root (`C:\`, `\\server\share\`,
/// `\\?\Volume{…}\`), opened by its text, and each name below it, looked up one at a time.
#[derive(Debug, Clone, PartialEq)]
struct Parts {
    root: PathBuf,
    /// The root as a `\\?\` path's start (`\\?\C:\`, `\\?\UNC\server\share\`): paths written
    /// out from the parts are taken as they are, never shortened or rewritten again.
    verbatim_root: String,
    names: Vec<OsString>,
}

impl Parts {
