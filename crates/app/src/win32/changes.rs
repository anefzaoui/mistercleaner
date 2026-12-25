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
//! - **Restore points** are asked of a helper run of the app itself (`--restore-point`, no
//!   window), which calls `SRSetRestorePointW` with the COM security it needs; one is reported
//!   only when System Restore's own list (WMI) has it, new, with its description.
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

use self::start::Started;
use super::apps::removal;
use super::own::Program;
use mcl_changes::{
    CancelledPoint, NoRestorePoint, OnDisk, RestorePointResult, RunProgress, RunStage, Taken,
};
use mcl_changes::{
    ErrorKind, FileId, KeyInfo, NamedValue, PackageId, PackageInfo, PackageKind, PathInfo, RegKey,
    RegRoot, RegTree, RegValue, RegView, RestorePoint, StartType, SysError, SysResult, System,
};

mod cancel;
mod start;
mod take;

/// Windows' error `code` (a Win32 error) as the engine's error; `what` says, for the person,
/// what was being done.
fn win_error(code: u32, what: &str) -> SysError {
    use windows_sys::Win32::Foundation::*;
    let kind = match code {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_INVALID_DRIVE | ERROR_BAD_NETPATH
        | ERROR_BAD_NET_NAME | ERROR_KEY_DELETED => ErrorKind::NotFound,
        ERROR_ALREADY_EXISTS | ERROR_FILE_EXISTS => ErrorKind::AlreadyExists,
        ERROR_ACCESS_DENIED
        | ERROR_PRIVILEGE_NOT_HELD
        | ERROR_WRITE_PROTECT
        | ERROR_CANT_ACCESS_FILE => ErrorKind::AccessDenied,
        ERROR_SHARING_VIOLATION
        | ERROR_OPLOCK_BREAK_IN_PROGRESS
        | ERROR_LOCK_VIOLATION
        | ERROR_USER_MAPPED_FILE
        | ERROR_SERVICE_MARKED_FOR_DELETE => ErrorKind::InUse,
        ERROR_SERVICE_DISABLED => ErrorKind::Disabled,
        ERROR_NOT_SAME_DEVICE | ERROR_NOT_SUPPORTED | ERROR_CALL_NOT_IMPLEMENTED => {
            ErrorKind::Unsupported
        }
        ERROR_INVALID_NAME
        | ERROR_BAD_PATHNAME
        | ERROR_FILENAME_EXCED_RANGE
        | ERROR_INVALID_PARAMETER
        | ERROR_DIRECTORY => ErrorKind::Invalid,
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
    /// `path`'s parts, as Windows reads the path: a `\\?\` path as it is written; any other with
    /// `/` as `\` and each name's trailing dots and spaces dropped, as Windows drops them.
    /// Refused ([`ErrorKind::Invalid`]): a path that isn't full or isn't valid Unicode (an unpaired
    /// surrogate), a `.` or `..` part, a device's name (`\\.\…`), an empty name, a NUL (Windows
    /// would read the name only up to it), and a `:` in a name: a stream's spelling
    /// (`name:stream`, `name::$DATA`) is never taken for the file.
    fn of(path: &Path) -> SysResult<Parts> {
        if path.to_str().is_none() {
            return Err(invalid("a path that isn't valid Unicode"));
        }
        if !path.is_absolute() {
            return Err(invalid("not a full path"));
        }
        let text = |s: &OsStr| s.to_string_lossy().into_owned();
        let mut parts = path.components();
        let (root, verbatim_root, verbatim) = match parts.next() {
            Some(Component::Prefix(p)) => match p.kind() {
                Prefix::Disk(d) | Prefix::VerbatimDisk(d) => {
                    let d = char::from(d).to_ascii_uppercase();
                    (
                        format!("{d}:\\"),
                        format!(r"\\?\{d}:\"),
                        matches!(p.kind(), Prefix::VerbatimDisk(_)),
                    )
                }
                Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => (
                    format!(r"\\{}\{}\", text(server), text(share)),
                    format!(r"\\?\UNC\{}\{}\", text(server), text(share)),
                    matches!(p.kind(), Prefix::VerbatimUNC(..)),
                ),
                Prefix::Verbatim(name) => (
                    format!(r"\\?\{}\", text(name)),
                    format!(r"\\?\{}\", text(name)),
                    true,
                ),
                Prefix::DeviceNS(_) => return Err(invalid("a device's name, not a file's path")),
            },
            _ => return Err(invalid("not a full path")),
        };
        if parts.next() != Some(Component::RootDir) {
            return Err(invalid("not a full path"));
        }
        let mut names = Vec::new();
        for part in parts {
            let Component::Normal(name) = part else {
                return Err(invalid("a `.` or `..` part in the path"));
            };
            let name = text(name);
            let name = if verbatim {
                name.as_str()
            } else {
                name.trim_end_matches(['.', ' '])
            };
            if name.is_empty() || name == "." || name == ".." {
                return Err(invalid("an empty, `.` or `..` name in the path"));
            }
            if name.contains(':') {
                return Err(invalid("a stream's name, not a file's"));
            }
            if name.contains('\0') {
                return Err(invalid("a name with a NUL in it"));
            }
            names.push(OsString::from(name));
        }
        Ok(Parts {
            root: PathBuf::from(root),
            verbatim_root,
            names,
        })
    }

    /// The path of the root and the first `n` names, written out (`C:\Windows\…`).
    fn joined(&self, n: usize) -> PathBuf {
        let mut p = self.root.clone();
        p.extend(&self.names[..n]);
        p
    }

    /// The whole path as a `\\?\` path, for the calls that open by text (no length limit, nothing
    /// rewritten again).
    fn verbatim(&self) -> PathBuf {
        let mut p = PathBuf::from(&self.verbatim_root);
        p.extend(&self.names);
        p
    }

    /// The parts of the folder this one is in; none for a volume's root.
    fn parent(&self) -> Option<Parts> {
        let mut up = self.clone();
        up.names.pop()?;
        Some(up)
    }

    /// The last name; none for a volume's root.
    fn name(&self) -> Option<&OsStr> {
        self.names.last().map(OsString::as_os_str)
    }
}

// ---- Walks: each name opened relative to the folder above, no link followed ----

use super::{Kind, Relative};

/// How a walk opens the folders on its way: to read their attributes only, every share mode.
/// Nothing is held by them: what is changed is checked on its own handle, and a folder above an
/// open entry can't be renamed meanwhile.
const STEP: Relative<'static> = Relative {
    access: windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES,
    share: super::SHARE_ALL,
    options: 0,
    disposition: windows_sys::Wdk::Storage::FileSystem::FILE_OPEN,
    attributes: 0,
    sd: None,
};

/// A volume's root folder, opened for names to be opened relative to it.
fn open_root(root: &Path) -> SysResult<OwnedHandle> {
    super::open_path(
        root,
        windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES,
        super::SHARE_ALL,
        true,
    )
    .map_err(|e| io_error(&e, "its drive couldn't be opened"))
}

/// `name` opened in the folder open as `here`, as `how` says, without following a link at it;
/// then `here` is checked to be a plain folder still: one made a link while it was empty is
/// caught once something is open in it (a folder that holds something can't be made one).
fn open_in(here: &OwnedHandle, name: &OsStr, how: &Relative<'_>) -> SysResult<OwnedHandle> {
    let opened = super::open_relative(here, name, how);
    if super::entry_kind(here).ok() != Some(Kind::Folder) {
        return Err(changed(
            "a folder on its way was made a link while it was walked",
        ));
    }
    opened.map_err(|e| io_error(&e, "it couldn't be opened"))
}

/// The folder of the root and the first `n` names of `parts`, reached from the root one name at
/// a time, each opened relative to the folder before it without following a link: a link on the
/// way is [`ErrorKind::Changed`] (a junction swapped in is never entered), a file or a missing
/// folder [`ErrorKind::NotFound`].
fn through(parts: &Parts, n: usize) -> SysResult<OwnedHandle> {
    let mut here = open_root(&parts.root)?;
    for name in &parts.names[..n] {
        let next = open_in(&here, name, &STEP)?;
        here = match super::entry_kind(&next) {
            Ok(Kind::Folder) => next,
            Ok(Kind::Link) => {
                return Err(changed(
                    "a link (junction, symbolic link or mount point) is on its way",
                ));
            }
            Ok(Kind::File) => {
                return Err(win_error(
                    windows_sys::Win32::Foundation::ERROR_PATH_NOT_FOUND,
                    "a file is where its path has a folder",
                ));
            }
            Err(e) => return Err(io_error(&e, "a folder on its way couldn't be read")),
        };
    }
    Ok(here)
}

/// The entry at `parts` itself, reached as [`through`] reaches its folder and opened in it as
/// `last` says (a link at it opened as the link).
fn reach(parts: &Parts, last: &Relative<'_>) -> SysResult<OwnedHandle> {
    let name = parts
        .name()
        .ok_or_else(|| invalid("a drive's own folder"))?;
    let folder = through(parts, parts.names.len() - 1)?;
    open_in(&folder, name, last)
}

// ---- Identity: what the engine compares a handle with ----

/// How many names the file at `path` has, for Analyze ([`mcl_cleaners::HardLinks`]): opened as it
/// is, a link not followed, for its attributes only.
pub(super) fn names_of(path: &Path) -> mcl_cleaners::Links {
    use mcl_cleaners::Links;
    use windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES;
    let Ok(h) = super::open_path(path, FILE_READ_ATTRIBUTES, super::SHARE_ALL, false) else {
        return Links::Unknown;
    };
    match by_handle(&h) {
        Ok(info) if info.nNumberOfLinks == 1 => Links::One,
        Ok(_) => match identity(&h) {
            Ok(Some(id)) => Links::Several {
                volume: id.volume,
                id: id.id,
            },
            _ => Links::Unknown,
        },
        Err(_) => Links::Unknown,
    }
}

/// What `GetFileInformationByHandle` says of the entry open as `h`.
fn by_handle(
    h: &OwnedHandle,
) -> SysResult<windows_sys::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION> {
    use windows_sys::Win32::Storage::FileSystem::GetFileInformationByHandle;
    // SAFETY: a plain structure, all zeros until the call fills it.
    let mut info = unsafe { std::mem::zeroed() };
    // SAFETY: an open handle; `info` outlives the call.
    if unsafe { GetFileInformationByHandle(h.as_raw_handle(), &mut info) } == 0 {
        return Err(last_error("its information couldn't be read"));
    }
    Ok(info)
}

/// Whether the entry open as `h` is on another computer (a network share): its ids aren't
/// stable there.
fn remote(h: &OwnedHandle) -> bool {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_REMOTE_PROTOCOL_INFO, FileRemoteProtocolInfo, GetFileInformationByHandleEx,
    };
    // SAFETY: a plain structure, all zeros until the call fills it.
    let mut info: FILE_REMOTE_PROTOCOL_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: an open handle; `info` is the class's structure and outlives the call. Windows
    // answers only for a file on a network share.
    unsafe {
        GetFileInformationByHandleEx(
            h.as_raw_handle(),
            FileRemoteProtocolInfo,
            (&raw mut info).cast(),
            std::mem::size_of::<FILE_REMOTE_PROTOCOL_INFO>() as u32,
        ) != 0
    }
}

/// What the volume of the entry open as `h` can do (`FILE_SUPPORTS_...`, winnt.h), and its file
/// system's name in capitals.
fn volume_of(h: &OwnedHandle) -> SysResult<(u32, String)> {
    use windows_sys::Win32::Storage::FileSystem::GetVolumeInformationByHandleW;
    let mut flags = 0u32;
    let mut name = [0u16; 64];
    // SAFETY: an open handle; `name` holds its length in characters; the rest aren't asked for.
    let ok = unsafe {
        GetVolumeInformationByHandleW(
            h.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut flags,
            name.as_mut_ptr(),
            name.len() as u32,
        )
    };
    if ok == 0 {
        return Err(last_error("its volume couldn't be read"));
    }
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    let fs = String::from_utf16_lossy(&name[..end]).to_ascii_uppercase();
    Ok((flags, fs))
}

/// Whether the volume of the entry open as `h` keeps stable file ids: it can open a file by its
/// id (`FILE_SUPPORTS_OPEN_BY_FILE_ID`) and isn't FAT or exFAT (whose ids change as a folder
/// changes).
fn stable_ids(h: &OwnedHandle) -> SysResult<bool> {
    /// FILE_SUPPORTS_OPEN_BY_FILE_ID (winnt.h).
    const OPEN_BY_FILE_ID: u32 = 0x0100_0000;
    let (flags, fs) = volume_of(h)?;
    Ok(flags & OPEN_BY_FILE_ID != 0 && !fs.starts_with("FAT") && fs != "EXFAT")
}

/// The identity of the entry open as `h`, as [`System::file_id`] gives it: `FILE_ID_INFO`
/// (Windows 8 and later), else the 64-bit index and the volume's 32-bit serial (Windows 7);
/// none where the file system gives no stable id (FAT, exFAT, a network share, an id of zero).
fn identity(h: &OwnedHandle) -> SysResult<Option<FileId>> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx,
    };
    let info = by_handle(h)?;
    if remote(h) || !stable_ids(h)? {
        return Ok(None);
    }
    // SAFETY: a plain structure, all zeros until the call fills it.
    let mut ids: FILE_ID_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: an open handle; `ids` is the class's structure and outlives the call. Windows 7
    // doesn't know the class and fails.
    let got = unsafe {
        GetFileInformationByHandleEx(
            h.as_raw_handle(),
            FileIdInfo,
            (&raw mut ids).cast(),
            std::mem::size_of::<FILE_ID_INFO>() as u32,
        )
    } != 0;
    let (volume, id) = if got {
        (
            ids.VolumeSerialNumber,
            u128::from_le_bytes(ids.FileId.Identifier),
        )
    } else {
        (
            u64::from(info.dwVolumeSerialNumber),
            (u128::from(info.nFileIndexHigh) << 32) | u128::from(info.nFileIndexLow),
        )
    };
    if id == 0 {
        return Ok(None);
    }
    Ok(Some(FileId {
        volume,
        id,
        links: info.nNumberOfLinks,
    }))
}

/// `path` with its short (8.3) names made long (`GetLongPathNameW`), or as it is when Windows
/// can't (a part missing).
fn long_form(path: &Path) -> PathBuf {
    use windows_sys::Win32::Storage::FileSystem::GetLongPathNameW;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut buf = vec![0u16; 512];
    loop {
        // SAFETY: a NUL-terminated path; `buf` holds `buf.len()` characters.
        let n =
            unsafe { GetLongPathNameW(wide.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if n == 0 {
            return path.to_owned();
        }
        if n < buf.len() {
            return PathBuf::from(OsString::from_wide(&buf[..n]));
        }
        buf.resize(n, 0);
    }
}

/// Text compared as Windows compares names: without case.
fn fold(p: &Path) -> String {
    p.to_string_lossy().to_lowercase()
}

/// Whether the entry open as `h` is at `parts`' place: the path Windows gives the handle (its
/// final path, `\\?\` taken off) and the path's own, short names made long, compared without
/// case. A junction followed in the middle of a path shows here as another place.
fn at_place(h: &OwnedHandle, parts: &Parts) -> bool {
    let Ok(real) = super::final_path(h) else {
        return false;
    };
    let given = long_form(&parts.verbatim());
    let plain = |p: &Path| {
        let wide: Vec<u16> = p.as_os_str().encode_wide().collect();
        PathBuf::from(OsString::from_wide(&super::plain(&wide)))
    };
    fold(&real) == fold(&plain(&given))
}

/// The entry open as `h` checked to be the one the engine checked: the same id on the same
/// volume as `expected`, at `parts`' place, and, when `single`, a file without another hard
/// link (emptying it would empty the others). All read from that one handle; any difference is
/// [`ErrorKind::Changed`] and nothing is done. Its information on success.
fn verify(
    h: &OwnedHandle,
    parts: &Parts,
    expected: FileId,
    single: bool,
) -> SysResult<windows_sys::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION> {
    let Some(id) = identity(h)? else {
        return Err(changed("its file system gives no stable identity"));
    };
    if !id.same(&expected) {
        return Err(changed("another file or folder is there now"));
    }
    if single && id.links > 1 {
        return Err(changed("the file has other hard links"));
    }
    if !at_place(h, parts) {
        return Err(changed("it isn't where its path says"));
    }
    by_handle(h)
}

/// What the engine compares of a file or folder, from what its handle said.
fn path_info_of(
    info: &windows_sys::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION,
) -> PathInfo {
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY;
    let dir = info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0;
    let size = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
    PathInfo {
        dir,
        size: if dir { 0 } else { size },
        modified: time(info.ftLastWriteTime) as u64,
    }
}

// ---- The right to restore: an owner put back as it was ----

/// `f` run with the right to restore (`SeRestorePrivilege`, which administrators have, turned
/// off) turned on for this thread only, then off again: Windows lets a file or key be given back
/// an owner other than the account itself or the Administrators (the system, TrustedInstaller,
/// another account) only with it, as a backup program restoring them does. Nothing is taken: the
/// owner put back is the one the item had. Refused ([`ErrorKind::AccessDenied`]) where the
/// process doesn't have the right.
fn restoring<T>(f: impl FnOnce() -> T) -> SysResult<T> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{ERROR_NOT_ALL_ASSIGNED, GetLastError, LUID};
    use windows_sys::Win32::Security::{
        AdjustTokenPrivileges, DuplicateTokenEx, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW,
        RevertToSelf, SE_PRIVILEGE_ENABLED, SecurityImpersonation, TOKEN_ADJUST_PRIVILEGES,
        TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_PRIVILEGES, TOKEN_QUERY, TokenImpersonation,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcessToken, SetThreadToken,
    };
    /// Back to the process's own token when dropped, however `f` ends.
    struct Reverted;
    impl Drop for Reverted {
        fn drop(&mut self) {
            // SAFETY: ends this thread's impersonation, set below.
            unsafe { RevertToSelf() };
        }
    }
    let mut raw = std::ptr::null_mut();
    // SAFETY: this process's pseudo-handle; `raw` receives a handle, owned right after.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE, &mut raw) } == 0 {
        return Err(last_error("this program's token couldn't be opened"));
    }
    // SAFETY: a handle just opened, owned once.
    let process = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut raw = std::ptr::null_mut();
    // SAFETY: the process token; `raw` receives a handle, owned right after.
    if unsafe {
        DuplicateTokenEx(
            process.as_raw_handle(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_IMPERSONATE | TOKEN_QUERY,
            std::ptr::null(),
            SecurityImpersonation,
            TokenImpersonation,
            &mut raw,
        )
    } == 0
    {
        return Err(last_error("this program's token couldn't be copied"));
    }
    // SAFETY: a handle just made, owned once.
    let token = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut luid = LUID {
        LowPart: 0,
        HighPart: 0,
    };
    let name = super::wide("SeRestorePrivilege");
    // SAFETY: a NUL-terminated name; `luid` receives its number.
    if unsafe { LookupPrivilegeValueW(std::ptr::null(), name.as_ptr(), &mut luid) } == 0 {
        return Err(last_error("the right to restore isn't known"));
    }
    let privileges = TOKEN_PRIVILEGES {
        PrivilegeCount: 1,
        Privileges: [LUID_AND_ATTRIBUTES {
            Luid: luid,
            Attributes: SE_PRIVILEGE_ENABLED,
        }],
    };
    // SAFETY: the copy, opened to adjust; `privileges` outlives the call. A token without the
    // right "succeeds" with ERROR_NOT_ALL_ASSIGNED, checked right after.
    let adjusted = unsafe {
        AdjustTokenPrivileges(
            token.as_raw_handle(),
            0,
            &privileges,
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } != 0;
    // SAFETY: reads this thread's last error, nothing else.
    let error = unsafe { GetLastError() };
    if !adjusted || error == ERROR_NOT_ALL_ASSIGNED {
        return Err(win_error(
            if adjusted { error } else { 5 },
            "this program doesn't have the right to restore",
        ));
    }
    // SAFETY: an impersonation token for this thread only, reverted when `_back` drops.
    if unsafe { SetThreadToken(std::ptr::null(), token.as_raw_handle()) } == 0 {
        return Err(last_error("the right to restore couldn't be taken up"));
    }
    let _back = Reverted;
    Ok(f())
}

/// Whether `code` is Windows' answer to an owner the account may not give (`ERROR_INVALID_OWNER`):
/// tried again with the right to restore ([`restoring`]).
fn owner_refused(code: u32) -> bool {
    code == windows_sys::Win32::Foundation::ERROR_INVALID_OWNER
}

// ---- Registry: each part of a key opened from its hive, with REG_OPTION_OPEN_LINK ----

use super::RegKeyHandle;
use windows_sys::Win32::System::Registry::{HKEY, REG_OPTION_OPEN_LINK, RegOpenKeyExW};

/// The predefined key a hive is opened from: `HKLM`, `HKU`, or this process's `HKCU`. `HKCR` and
/// `HKCC` are views of other keys, whose writes may land in another hive than the one read:
/// [`ErrorKind::Invalid`] (the engine never hands them).
fn hive(root: RegRoot) -> SysResult<HKEY> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, HKEY_USERS};
    match root {
        RegRoot::LocalMachine => Ok(HKEY_LOCAL_MACHINE),
        RegRoot::Users => Ok(HKEY_USERS),
        RegRoot::CurrentUser => Ok(HKEY_CURRENT_USER),
        RegRoot::ClassesRoot | RegRoot::CurrentConfig => Err(invalid(
            "HKCR and HKCC are views of other keys: a key is named in its hive",
        )),
    }
}

/// Whether this Windows is 64-bit, so its registry has a 32-bit view of its own.
pub(super) fn two_registry_views() -> SysResult<bool> {
    super::windows_is_64_bit()
        .map_err(|e| io_error(&e, "whether this Windows is 64-bit couldn't be read"))
}

/// The view every open of a key in `view` asks for, explicitly: the 64-bit one
/// (`KEY_WOW64_64KEY`, the system's own) or the 32-bit programs' (`KEY_WOW64_32KEY`). 32-bit
/// Windows has one view and ignores both.
pub(super) fn view_flag(view: RegView) -> u32 {
    use windows_sys::Win32::System::Registry::{KEY_WOW64_32KEY, KEY_WOW64_64KEY};
    match view {
        RegView::Native => KEY_WOW64_64KEY,
        RegView::Bits32 => KEY_WOW64_32KEY,
    }
}

/// A key's or value's name, NUL-terminated for Windows; a name with a NUL in it would name
/// another one: [`ErrorKind::Invalid`].
fn reg_name(name: &str) -> SysResult<Vec<u16>> {
    if name.contains('\0') {
        return Err(invalid("a registry name with a NUL in it"));
    }
    Ok(name.encode_utf16().chain(Some(0)).collect())
}

/// The subkey `name` of the key open as `parent`, opened itself even when it is a link
/// (`REG_OPTION_OPEN_LINK`), in the view `view`, for `access`; else Windows' error code.
fn open_part(parent: HKEY, name: &[u16], access: u32, view: u32) -> Result<RegKeyHandle, u32> {
    let mut h = std::ptr::null_mut();
    // SAFETY: a key open as `parent` (or a predefined one), a NUL-terminated name; `h` receives a
    // key, owned right after.
    let r = unsafe {
        RegOpenKeyExW(
            parent,
            name.as_ptr(),
            REG_OPTION_OPEN_LINK,
            access | view,
            &mut h,
        )
    };
    if r != 0 {
        return Err(r);
    }
    Ok(RegKeyHandle(h))
}

/// The flags of the key open as `h` (`NtQueryKey(KeyFlagsInformation)`): `REG_FLAG_VOLATILE`,
/// `REG_FLAG_LINK`. The key must be open for `KEY_QUERY_VALUE`.
fn key_flags(h: &RegKeyHandle) -> SysResult<u32> {
    use windows_sys::Wdk::System::Registry::{KeyFlagsInformation, NtQueryKey};
    use windows_sys::Win32::Foundation::RtlNtStatusToDosError;
    // KEY_FLAGS_INFORMATION: Wow64Flags, KeyFlags, ControlFlags.
    let mut info = [0u32; 3];
    let mut len = 0u32;
    // SAFETY: an open key; `info` holds the class's 12 bytes and outlives the call.
    let status = unsafe {
        NtQueryKey(
            h.0,
            KeyFlagsInformation,
            info.as_mut_ptr().cast(),
            std::mem::size_of_val(&info) as u32,
            &mut len,
        )
    };
    if status < 0 {
        // SAFETY: converts a status code, nothing else.
        let code = unsafe { RtlNtStatusToDosError(status) };
        return Err(win_error(code, "a key's flags couldn't be read"));
    }
    Ok(info[1])
}

/// REG_FLAG_VOLATILE: the key lives in memory only.
const KEY_VOLATILE: u32 = 1;
/// REG_FLAG_LINK: the key is a symbolic link to another.
const KEY_LINK: u32 = 2;

/// What walking to a key found.
enum KeyWalk {
    /// The key, open for the rights asked.
    Key(RegKeyHandle),
    /// This part of its path isn't there (none below it is either).
    Missing,
    /// A link key is on its way, the key itself included: nothing was opened through it.
    Link,
}

/// `key` opened one part at a time from its hive, each part relative to the one above, opened
/// itself even when it is a link (`REG_OPTION_OPEN_LINK`) and checked: a link ends the walk
/// ([`KeyWalk::Link`]) before anything is read or written through it. `RegOpenKeyExW` with a
/// whole path would follow a link in the middle of it. Each part is opened to read its flags;
/// `key` itself for `access` too.
fn walk_key(key: &RegKey, access: u32) -> SysResult<KeyWalk> {
    use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows_sys::Win32::System::Registry::KEY_QUERY_VALUE;
    let view = view_flag(key.view);
    let names: Vec<&str> = key.path.split('\\').filter(|p| !p.is_empty()).collect();
    let top_access = KEY_QUERY_VALUE | if names.is_empty() { access } else { 0 };
    let mut here = open_part(hive(key.root)?, &[0], top_access, view)
        .map_err(|c| win_error(c, "its hive couldn't be opened"))?;
    for (i, name) in names.iter().enumerate() {
        let wanted = KEY_QUERY_VALUE | if i + 1 == names.len() { access } else { 0 };
        here = match open_part(here.0, &reg_name(name)?, wanted, view) {
            Ok(h) => h,
            Err(ERROR_FILE_NOT_FOUND) => return Ok(KeyWalk::Missing),
            Err(c) => return Err(win_error(c, "a key on its way couldn't be opened")),
        };
        if key_flags(&here)? & KEY_LINK != 0 {
            return Ok(KeyWalk::Link);
        }
    }
    Ok(KeyWalk::Key(here))
}

/// [`walk_key`] for a method that acts on the key: a link on the way is
/// [`ErrorKind::Changed`]; a missing key `None`.
pub(super) fn open_key(key: &RegKey, access: u32) -> SysResult<Option<RegKeyHandle>> {
    match walk_key(key, access)? {
        KeyWalk::Key(h) => Ok(Some(h)),
        KeyWalk::Missing => Ok(None),
        KeyWalk::Link => Err(changed("a link key is on the key's way")),
    }
}

/// What a key made by an import or a write is given.
#[derive(Default)]
struct NewKey<'a> {
    /// Its class (`RegCreateKeyExW`'s `lpClass`).
    class: Option<&'a str>,
    /// Made `REG_OPTION_VOLATILE`.
    volatile: bool,
    /// Its security descriptor; none: the default one Windows gives.
    sd: Option<&'a super::Descriptor>,
}

/// The subkey `name` of the key open as `parent`: opened as [`open_part`] opens it (for
/// `access`) and checked not to be a link, or made where it is missing (`RegCreateKeyExW`, for
/// `access` and `made`, as `new` says). Made by another program at the same moment: opened and
/// checked as if it had been there. Whether it was made. A link is `link`'s error.
fn create_part(
    parent: HKEY,
    name: &str,
    view: u32,
    rights: (u32, u32),
    new: &NewKey<'_>,
    link: fn() -> SysError,
) -> SysResult<(RegKeyHandle, bool)> {
    use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::System::Registry::{
        KEY_QUERY_VALUE, REG_CREATED_NEW_KEY, REG_OPTION_NON_VOLATILE, REG_OPTION_VOLATILE,
        RegCreateKeyExW,
    };
    let (access, made) = rights;
    let wide = reg_name(name)?;
    let opened = |h: RegKeyHandle| -> SysResult<(RegKeyHandle, bool)> {
        if key_flags(&h)? & KEY_LINK != 0 {
            return Err(link());
        }
        Ok((h, false))
    };
    match open_part(parent, &wide, access | KEY_QUERY_VALUE, view) {
        Ok(h) => return opened(h),
        Err(ERROR_FILE_NOT_FOUND) => {}
        Err(c) => return Err(win_error(c, "a key couldn't be opened")),
    }
    let class = new.class.map(reg_name).transpose()?;
    let sa = new.sd.map(|sd| SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd.0,
        bInheritHandle: 0,
    });
    let options = if new.volatile {
        REG_OPTION_VOLATILE
    } else {
        REG_OPTION_NON_VOLATILE
    };
    let create = || {
        let mut h = std::ptr::null_mut();
        let mut disposition = 0u32;
        // SAFETY: an open key, NUL-terminated name and class; `sa` and its descriptor outlive the
        // call; `h` receives a key, owned right after.
        let r = unsafe {
            RegCreateKeyExW(
                parent,
                wide.as_ptr(),
                0,
                class.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
                options,
                access | made | KEY_QUERY_VALUE | view,
                sa.as_ref()
                    .map_or(std::ptr::null(), |s| s as *const SECURITY_ATTRIBUTES),
                &mut h,
                &mut disposition,
            )
        };
        (r, h, disposition)
    };
    let (mut r, mut h, mut disposition) = create();
    if owner_refused(r) {
        (r, h, disposition) = restoring(create)?;
    }
    if r != 0 {
        return Err(win_error(r, "a key couldn't be made"));
    }
    let h = RegKeyHandle(h);
    if disposition != REG_CREATED_NEW_KEY {
        // Another program made it between the two calls: RegCreateKeyExW followed it if it is a
        // link, so it is opened again as itself and checked.
        drop(h);
        return match open_part(parent, &wide, access | KEY_QUERY_VALUE, view) {
            Ok(h) => opened(h),
            Err(c) => Err(win_error(c, "a key couldn't be opened")),
        };
    }
    Ok((h, true))
}

/// `key` opened as [`open_key`] opens it, each missing part on the way made (default security),
/// the last as `new` says; a link on the way is [`ErrorKind::Changed`]. Whether the last was
/// made. `rights`: what the key itself is opened for, and what more when it is made.
fn create_key(
    key: &RegKey,
    rights: (u32, u32),
    new: &NewKey<'_>,
) -> SysResult<(RegKeyHandle, bool)> {
    use windows_sys::Win32::System::Registry::KEY_QUERY_VALUE;
    let view = view_flag(key.view);
    let names: Vec<&str> = key.path.split('\\').filter(|p| !p.is_empty()).collect();
    let Some((last, above)) = names.split_last() else {
        return Err(invalid("a hive's own key"));
    };
    let link = || changed("a link key is on the key's way");
    let mut here = open_part(hive(key.root)?, &[0], KEY_QUERY_VALUE, view)
        .map_err(|c| win_error(c, "its hive couldn't be opened"))?;
    // The way is only read. Whether a key may be made in another Windows asks of that key's own rule as it
    // is made, not of the handle: only where one is missing, and never of the keys further up.
    for name in above {
        here = create_part(here.0, name, view, (0, 0), &NewKey::default(), link)?.0;
    }
    create_part(here.0, last, view, rights, new, link)
}

// ---- Registry: values, sizes, exports ----

/// The value `name` of the key open as `h`, raw (`NtQueryValueKey`: type and bytes as stored,
/// nothing expanded, added or cut; `RegQueryValueExW` drops the last byte of a string of odd
/// length); `None` when there is no such value.
fn query_value(h: &RegKeyHandle, name: &str) -> SysResult<Option<RegValue>> {
    use windows_sys::Wdk::System::Registry::{KeyValuePartialInformation, NtQueryValueKey};
    use windows_sys::Win32::Foundation::{RtlNtStatusToDosError, UNICODE_STRING};
    const NOT_FOUND: i32 = 0xC000_0034_u32 as i32;
    const OVERFLOW: i32 = 0x8000_0005_u32 as i32;
    const TOO_SMALL: i32 = 0xC000_0023_u32 as i32;
    let mut wide = reg_name(name)?;
    wide.pop();
    let bytes = u16::try_from(wide.len() * 2).map_err(|_| invalid("a value's name too long"))?;
    let unicode = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: wide.as_mut_ptr(),
    };
    // KEY_VALUE_PARTIAL_INFORMATION: TitleIndex, Type, DataLength, Data.
    let mut buf = vec![0u64; 64];
    loop {
        let mut len = 0u32;
        // SAFETY: an open key; `unicode` points into `wide`, alive for the call; `buf` holds its
        // length in bytes.
        let status = unsafe {
            NtQueryValueKey(
                h.0,
                &unicode,
                KeyValuePartialInformation,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
                &mut len,
            )
        };
        match status {
            NOT_FOUND => return Ok(None),
            OVERFLOW | TOO_SMALL => buf.resize((len as usize).div_ceil(8).max(buf.len() * 2), 0),
            s if s < 0 => {
                // SAFETY: converts a status code, nothing else.
                let code = unsafe { RtlNtStatusToDosError(s) };
                return Err(win_error(code, "a value couldn't be read"));
            }
            _ => {
                let bytes: Vec<u8> = buf.iter().flat_map(|w| w.to_le_bytes()).collect();
                let word = |i: usize| {
                    u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]])
                };
                let (kind, n) = (word(4), word(8) as usize);
                let data = bytes
                    .get(12..12 + n)
                    .ok_or_else(|| invalid("a value's data was cut short"))?
                    .to_vec();
                return Ok(Some(RegValue { kind, data }));
            }
        }
    }
}

/// The value `name` of the key open as `h` set to `value`'s type and bytes exactly
/// (`NtSetValueKey`: `RegSetValueExW` may add a NUL to a string that has none, reading past the
/// data to decide).
fn set_value(h: &RegKeyHandle, name: &str, value: &RegValue) -> SysResult<()> {
    use windows_sys::Wdk::System::Registry::NtSetValueKey;
    use windows_sys::Win32::Foundation::{RtlNtStatusToDosError, UNICODE_STRING};
    let mut wide = reg_name(name)?;
    wide.pop();
    let bytes = u16::try_from(wide.len() * 2).map_err(|_| invalid("a value's name too long"))?;
    let unicode = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: wide.as_mut_ptr(),
    };
    let len = u32::try_from(value.data.len()).map_err(|_| invalid("a value too large"))?;
    // SAFETY: an open key; `unicode` points into `wide`, alive for the call; the data is `len`
    // bytes.
    let status = unsafe {
        NtSetValueKey(
            h.0,
            &unicode,
            0,
            value.kind,
            value.data.as_ptr().cast(),
            len,
        )
    };
    if status < 0 {
        // SAFETY: converts a status code, nothing else.
        let code = unsafe { RtlNtStatusToDosError(status) };
        return Err(win_error(code, "a value couldn't be written"));
    }
    Ok(())
}

/// What `RegQueryInfoKeyW` says of the key open as `h`: its class (none when empty), and how
/// many subkeys and values are directly in it.
fn key_info(h: &RegKeyHandle) -> SysResult<(Option<String>, KeyInfo)> {
    use windows_sys::Win32::Foundation::ERROR_MORE_DATA;
    use windows_sys::Win32::System::Registry::RegQueryInfoKeyW;
    let mut class = vec![0u16; 256];
    loop {
        let mut class_len = class.len() as u32;
        let (mut subkeys, mut values) = (0u32, 0u32);
        let null = std::ptr::null_mut();
        // SAFETY: an open key; `class` holds `class_len` characters; the counts are locals.
        let r = unsafe {
            RegQueryInfoKeyW(
                h.0,
                class.as_mut_ptr(),
                &mut class_len,
                null,
                &mut subkeys,
                null,
                null,
                &mut values,
                null,
                null,
                null,
                std::ptr::null_mut(),
            )
        };
        match r {
            0 => {
                let name = String::from_utf16(&class[..class_len as usize])
                    .map_err(|_| invalid("a key's class isn't valid Unicode"))?;
                let info = KeyInfo {
                    values: values as usize,
                    subkeys: subkeys as usize,
                };
                return Ok(((!name.is_empty()).then_some(name), info));
            }
            ERROR_MORE_DATA if class.len() < 1 << 16 => class.resize(class.len() * 4, 0),
            c => return Err(win_error(c, "a key couldn't be read")),
        }
    }
}

/// What is directly in a key, as far as it was read.
pub(super) struct Listing<T> {
    pub items: Vec<T>,
    /// How many were left out since their name isn't valid Unicode.
    pub odd: usize,
    /// There are more than were asked for.
    pub cut: bool,
}

/// Every value of the key open as `h` ([`values_up_to`]). A name that isn't valid Unicode is
/// [`ErrorKind::Invalid`]: what couldn't be written back is never recorded.
fn all_values(h: &RegKeyHandle) -> SysResult<Vec<NamedValue>> {
    let listing = values_up_to(h, usize::MAX)?;
    if listing.odd > 0 {
        return Err(invalid("a value's name isn't valid Unicode"));
    }
    Ok(listing.items)
}

/// The values of the key open as `h`, `most` at most, raw as [`query_value`] reads them, in the
/// order Windows lists them (`NtEnumerateValueKey`).
pub(super) fn values_up_to(h: &RegKeyHandle, most: usize) -> SysResult<Listing<NamedValue>> {
    use windows_sys::Wdk::System::Registry::{KeyValueFullInformation, NtEnumerateValueKey};
    use windows_sys::Win32::Foundation::RtlNtStatusToDosError;
    const NO_MORE: i32 = 0x8000_001A_u32 as i32;
    const OVERFLOW: i32 = 0x8000_0005_u32 as i32;
    const TOO_SMALL: i32 = 0xC000_0023_u32 as i32;
    let mut out = Listing {
        items: Vec::new(),
        odd: 0,
        cut: false,
    };
    // KEY_VALUE_FULL_INFORMATION: TitleIndex, Type, DataOffset, DataLength, NameLength, Name;
    // the data at DataOffset.
    let mut buf = vec![0u64; 512];
    let mut i = 0u32;
    loop {
        let mut len = 0u32;
        // SAFETY: an open key; `buf` holds its length in bytes and outlives the call.
        let status = unsafe {
            NtEnumerateValueKey(
                h.0,
                i,
                KeyValueFullInformation,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
                &mut len,
            )
        };
        match status {
            NO_MORE => return Ok(out),
            OVERFLOW | TOO_SMALL => {
                buf.resize((len as usize).div_ceil(8).max(buf.len() * 2), 0);
                continue;
            }
            s if s < 0 => {
                // SAFETY: converts a status code, nothing else.
                let code = unsafe { RtlNtStatusToDosError(s) };
                return Err(win_error(code, "a key's values couldn't be listed"));
            }
            _ => {}
        }
        if i as usize >= most {
            out.cut = true;
            return Ok(out);
        }
        i += 1;
        let bytes: Vec<u8> = buf.iter().flat_map(|w| w.to_le_bytes()).collect();
        let word = |at: usize| {
            u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize
        };
        let (kind, offset, n, name_len) = (word(4) as u32, word(8), word(12), word(16));
        let units: Vec<u16> = bytes
            .get(20..20 + name_len)
            .ok_or_else(|| invalid("a value's name was cut short"))?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        let Ok(name) = String::from_utf16(&units) else {
            out.odd += 1;
            continue;
        };
        // Without data the offset leads nowhere (Windows gives -1).
        let data = match n {
            0 => Vec::new(),
            _ => bytes
                .get(offset..offset + n)
                .ok_or_else(|| invalid("a value's data was cut short"))?
                .to_vec(),
        };
        out.items.push(NamedValue {
            name,
            value: RegValue { kind, data },
        });
    }
}

/// The names of a key's subkeys; none when the key isn't there.
pub(super) fn subkeys(key: &RegKey) -> SysResult<Vec<String>> {
    use windows_sys::Win32::System::Registry::KEY_READ;
    match open_key(key, KEY_READ)? {
        Some(h) => subkey_names(&h),
        None => Ok(Vec::new()),
    }
}

/// The names of all subkeys of the key open as `h` ([`keys_up_to`]); one that isn't valid
/// Unicode is [`ErrorKind::Invalid`].
fn subkey_names(h: &RegKeyHandle) -> SysResult<Vec<String>> {
    let listing = keys_up_to(h, usize::MAX)?;
    if listing.odd > 0 {
        return Err(invalid("a key's name isn't valid Unicode"));
    }
    Ok(listing.items)
}

/// The names of the subkeys of the key open as `h` (`RegEnumKeyExW`), `most` at most, each in
/// its case.
pub(super) fn keys_up_to(h: &RegKeyHandle, most: usize) -> SysResult<Listing<String>> {
    use windows_sys::Win32::Foundation::ERROR_NO_MORE_ITEMS;
    use windows_sys::Win32::System::Registry::RegEnumKeyExW;
    let mut out = Listing {
        items: Vec::new(),
        odd: 0,
        cut: false,
    };
    // A key's name has 255 characters at most.
    let mut name = [0u16; 512];
    for i in 0.. {
        let mut len = name.len() as u32;
        // SAFETY: an open key; `name` holds `len` characters; the rest aren't asked for.
        let r = unsafe {
            RegEnumKeyExW(
                h.0,
                i,
                name.as_mut_ptr(),
                &mut len,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        match r {
            0 if i as usize >= most => {
                out.cut = true;
                break;
            }
            0 => match String::from_utf16(&name[..len as usize]) {
                Ok(name) => out.items.push(name),
                Err(_) => out.odd += 1,
            },
            ERROR_NO_MORE_ITEMS => break,
            c => return Err(win_error(c, "a key's subkeys couldn't be listed")),
        }
    }
    Ok(out)
}

/// The owner, group and access rule of a security descriptor, as SDDL.
///
/// # Safety
/// `sd` is a valid security descriptor, alive for the call.
unsafe fn sddl_of(sd: windows_sys::Win32::Security::PSECURITY_DESCRIPTOR) -> SysResult<String> {
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW, SDDL_REVISION_1,
    };
    let mut s = std::ptr::null_mut();
    // SAFETY: as the caller promises; `s` receives a LocalAlloc'd string.
    let ok = unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            sd,
            SDDL_REVISION_1,
            WHOLE_SD,
            &mut s,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(last_error(
            "a security descriptor couldn't be written as text",
        ));
    }
    // SAFETY: the string just allocated, used only here.
    Ok(unsafe { super::take_local_string(s) })
}

/// What of a security descriptor the engine reads and sets: owner, group, access rule (DACL).
const WHOLE_SD: u32 = {
    use windows_sys::Win32::Security::{
        DACL_SECURITY_INFORMATION, GROUP_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
    };
    OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION
};

/// The security descriptor of the key open as `h` (`RegGetKeySecurity`), as SDDL.
fn key_sddl(h: &RegKeyHandle) -> SysResult<String> {
    use windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
    use windows_sys::Win32::System::Registry::RegGetKeySecurity;
    let mut len = 0u32;
    // SAFETY: asks for the size only (no buffer).
    let r = unsafe { RegGetKeySecurity(h.0, WHOLE_SD, std::ptr::null_mut(), &mut len) };
    if r != ERROR_INSUFFICIENT_BUFFER {
        return Err(win_error(r, "a key's security couldn't be read"));
    }
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    // SAFETY: `buf` holds `len` bytes, 8-byte aligned.
    let r = unsafe { RegGetKeySecurity(h.0, WHOLE_SD, buf.as_mut_ptr().cast(), &mut len) };
    if r != 0 {
        return Err(win_error(r, "a key's security couldn't be read"));
    }
    // SAFETY: the descriptor Windows just wrote in `buf`, alive for the call.
    unsafe { sddl_of(buf.as_mut_ptr().cast()) }
}

/// The key's own name as Windows keeps it (`NtQueryKey(KeyBasicInformation)`), or `given`
/// when it can't be read.
fn stored_name(h: &RegKeyHandle, given: &str) -> String {
    use windows_sys::Wdk::System::Registry::{KeyBasicInformation, NtQueryKey};
    // KEY_BASIC_INFORMATION: LastWriteTime (8), TitleIndex (4), NameLength (4), Name.
    let mut buf = [0u64; 80];
    let mut len = 0u32;
    // SAFETY: an open key; `buf` holds 640 bytes (a name of 255 characters fits) and outlives
    // the call.
    let status = unsafe {
        NtQueryKey(
            h.0,
            KeyBasicInformation,
            buf.as_mut_ptr().cast(),
            std::mem::size_of_val(&buf) as u32,
            &mut len,
        )
    };
    if status < 0 {
        return given.to_owned();
    }
    let bytes: &[u8] = &buf
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect::<Vec<u8>>();
    let n = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
    let units: Vec<u16> = bytes
        .get(16..16 + n)
        .unwrap_or_default()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    String::from_utf16(&units).unwrap_or_else(|_| given.to_owned())
}

/// The key open as `h` (named `name`) with every value and subkey under it, each subkey opened
/// relative to its key as itself (`REG_OPTION_OPEN_LINK`): its values raw, its SDDL, class and
/// volatile flag. Anything that can't be read whole, and a link key met inside, make the whole
/// export fail ([`ErrorKind::AccessDenied`]): a key is removed only when all of it can come back.
pub(super) fn export_tree(h: &RegKeyHandle, name: String, view: u32) -> SysResult<RegTree> {
    use windows_sys::Win32::System::Registry::KEY_READ;
    let denied = |e: SysError| {
        let mut d = SysError::new(ErrorKind::AccessDenied, format!("{name}: {}", e.detail));
        d.code = e.code;
        d
    };
    let flags = key_flags(h).map_err(denied)?;
    let (class, _) = key_info(h).map_err(denied)?;
    let values = all_values(h)?;
    let security = key_sddl(h).map_err(denied)?;
    let mut subkeys = Vec::new();
    for sub in subkey_names(h).map_err(denied)? {
        let s = open_part(h.0, &reg_name(&sub)?, KEY_READ, view)
            .map_err(|c| denied(win_error(c, "a subkey couldn't be opened")))?;
        if key_flags(&s).map_err(denied)? & KEY_LINK != 0 {
            return Err(SysError::new(
                ErrorKind::AccessDenied,
                format!("{sub}: a link key inside the key"),
            ));
        }
        subkeys.push(export_tree(&s, sub, view)?);
    }
    Ok(RegTree {
        name,
        values,
        subkeys,
        security: Some(security),
        class,
        volatile: flags & KEY_VOLATILE != 0,
    })
}

/// The key open as `h` deleted by its handle (`NtDeleteKey`): a link key opened as itself goes as
/// the link, never what it leads to. It must have no subkeys left.
fn delete_key_handle(h: &RegKeyHandle) -> SysResult<()> {
    use windows_sys::Wdk::System::Registry::NtDeleteKey;
    use windows_sys::Win32::Foundation::RtlNtStatusToDosError;
    // SAFETY: an open key, opened with DELETE.
    let status = unsafe { NtDeleteKey(h.0) };
    if status < 0 {
        // SAFETY: converts a status code, nothing else.
        let code = unsafe { RtlNtStatusToDosError(status) };
        return Err(win_error(code, "a key couldn't be removed"));
    }
    Ok(())
}

/// Tests: the key open as `h` and everything under it deleted, deepest first, each subkey opened
/// relative to its key as itself (`REG_OPTION_OPEN_LINK`) and deleted by handle: a link subkey
/// goes as a link, its target never entered (`RegDeleteTreeW` would follow it). May stop partway.
#[cfg(test)]
fn delete_key_tree(h: &RegKeyHandle, view: u32) -> SysResult<()> {
    use windows_sys::Win32::Storage::FileSystem::DELETE;
    use windows_sys::Win32::System::Registry::{KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE};
    for sub in subkey_names(h)? {
        let s = open_part(
            h.0,
            &reg_name(&sub)?,
            DELETE | KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE,
            view,
        )
        .map_err(|c| win_error(c, "a subkey couldn't be opened"))?;
        if key_flags(&s)? & KEY_LINK != 0 {
            delete_key_handle(&s)?;
        } else {
            delete_key_tree(&s, view)?;
        }
    }
    delete_key_handle(h)
}

/// As [`delete_key_tree`], but only what `saved`, the key's export, has: each key's subkeys are listed
/// first, and its values are read again right before it goes. `gone`: whether anything went.
fn delete_key_as(h: &RegKeyHandle, view: u32, saved: &RegTree, gone: &mut bool) -> SysResult<()> {
    use windows_sys::Win32::Storage::FileSystem::DELETE;
    use windows_sys::Win32::System::Registry::{KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE};
    let theirs = |gone: bool| {
        let kind = match gone {
            false => ErrorKind::Changed,
            true => ErrorKind::Other,
        };
        SysError::new(kind, "another program wrote into the key as it was removed")
    };
    for name in subkey_names(h)? {
        let copy = saved.subkey(&name).ok_or_else(|| theirs(*gone))?;
        let rights = DELETE | KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE;
        let s = open_part(h.0, &reg_name(&name)?, rights, view)
            .map_err(|c| win_error(c, "a subkey couldn't be opened"))?;
        // An export never has a link in it: one that is there was made since.
        if key_flags(&s)? & KEY_LINK != 0 {
            return Err(theirs(*gone));
        }
        delete_key_as(&s, view, copy, gone)?;
    }
    #[cfg(test)]
    KEY_GOES.with(|hook| {
        if let Some(f) = hook.borrow_mut().as_mut() {
            f(&saved.name);
        }
    });
    if !saved.same_values(&all_values(h)?) {
        return Err(theirs(*gone));
    }
    // Windows itself refuses while a subkey is in it.
    delete_key_handle(h)?;
    *gone = true;
    Ok(())
}

/// Tests: what a key's removal calls right before it looks at a key for the last time ([`KEY_GOES`]).
#[cfg(test)]
type KeyGoes = Box<dyn FnMut(&str)>;

#[cfg(test)]
thread_local! {
    /// Tests: called with a key's name (another program's step in between).
    static KEY_GOES: std::cell::RefCell<Option<KeyGoes>> = const { std::cell::RefCell::new(None) };
    /// The same right before an import makes a subkey.
    static KEY_COMES: std::cell::RefCell<Option<KeyGoes>> = const { std::cell::RefCell::new(None) };
}

/// The security descriptor `sddl`, made to be set on a key, file or folder as it is. A rule marked
/// auto-inherited (`D:AI`) keeps the mark only when it is set with `SE_DACL_AUTO_INHERIT_REQ`
/// (Windows clears it otherwise); its entries are still the ones given, those marked inherited
/// included: nothing is taken from the parent.
fn descriptor_to_set(sddl: &str) -> SysResult<super::Descriptor> {
    use windows_sys::Win32::Security::{
        GetSecurityDescriptorControl, SE_DACL_AUTO_INHERIT_REQ, SE_DACL_AUTO_INHERITED,
        SetSecurityDescriptorControl,
    };
    let sd = super::Descriptor::of(sddl)
        .map_err(|e| io_error(&e, "a security descriptor that isn't valid"))?;
    let (mut control, mut revision) = (0u16, 0u32);
    // SAFETY: the descriptor just made, owned by `sd`.
    unsafe {
        GetSecurityDescriptorControl(sd.0, &mut control, &mut revision);
        if control & SE_DACL_AUTO_INHERITED != 0 {
            SetSecurityDescriptorControl(sd.0, SE_DACL_AUTO_INHERIT_REQ, SE_DACL_AUTO_INHERIT_REQ);
        }
    }
    Ok(sd)
}

/// The key open as `h` given the security descriptor `sddl` exactly (`RegSetKeySecurity`:
/// owner, group, access rule, set on that key only), the owner with the right to restore when
/// Windows asks for it.
fn set_key_sddl(h: &RegKeyHandle, sddl: &str) -> SysResult<()> {
    use windows_sys::Win32::System::Registry::RegSetKeySecurity;
    let sd = descriptor_to_set(sddl)?;
    // SAFETY: an open key with WRITE_DAC and WRITE_OWNER; `sd` lives until the end.
    let set = || unsafe { RegSetKeySecurity(h.0, WHOLE_SD, sd.0) };
    let mut r = set();
    if owner_refused(r) {
        r = restoring(set)?;
    }
    if r != 0 {
        return Err(win_error(r, "a key's security couldn't be set"));
    }
    Ok(())
}

/// `tree` written into the key open as `h` (which `made` says this import made): each value over
/// what is there, each subkey opened or made (its class, volatility and security descriptor; with
/// `must_make` only made), a link met inside refused ([`ErrorKind::AccessDenied`]). Each key is given its security
/// descriptor exactly at the end, once everything in it is written: one this import made on its
/// handle; one that was there (an earlier try's) only where its own differs, opened again for it
/// by `reopen`.
fn import_tree(
    h: &RegKeyHandle,
    (made, must_make): (bool, bool),
    tree: &RegTree,
    view: u32,
    reopen: &dyn Fn(u32) -> SysResult<RegKeyHandle>,
) -> SysResult<()> {
    for v in &tree.values {
        set_value(h, &v.name, &v.value)?;
    }
    for sub in &tree.subkeys {
        let sd = sub
            .security
            .as_deref()
            .map(super::Descriptor::of)
            .transpose()
            .map_err(|e| io_error(&e, "a security descriptor that isn't valid"))?;
        let new = NewKey {
            class: sub.class.as_deref(),
            volatile: sub.volatile,
            sd: sd.as_ref(),
        };
        #[cfg(test)]
        KEY_COMES.with(|hook| {
            if let Some(f) = hook.borrow_mut().as_mut() {
                f(&sub.name);
            }
        });
        let (s, made) = create_part(h.0, &sub.name, view, IMPORT_RIGHTS, &new, || {
            SysError::new(ErrorKind::AccessDenied, "a link key inside the key")
        })?;
        if must_make && !made {
            return Err(changed("another program made a subkey there meanwhile"));
        }
        let name = reg_name(&sub.name)?;
        let reopen = |access: u32| {
            open_part(h.0, &name, access, view)
                .map_err(|c| win_error(c, "a key couldn't be opened to set its security"))
        };
        import_tree(&s, (made, must_make), sub, view, &reopen)?;
    }
    if let Some(sddl) = &tree.security {
        if made {
            set_key_sddl(h, sddl)?;
        } else {
            give_security(h, sddl, reopen)?;
        }
    }
    Ok(())
}

/// The key open as `h` (opened by an import, not made by it) given `sddl` exactly where its own
/// security differs: opened again by `reopen` for that, checked to be no link, and set.
fn give_security(
    h: &RegKeyHandle,
    sddl: &str,
    reopen: &dyn Fn(u32) -> SysResult<RegKeyHandle>,
) -> SysResult<()> {
    use windows_sys::Win32::Storage::FileSystem::{READ_CONTROL, WRITE_DAC, WRITE_OWNER};
    use windows_sys::Win32::System::Registry::KEY_QUERY_VALUE;
    let wanted = super::Descriptor::of(sddl)
        .map_err(|e| io_error(&e, "a security descriptor that isn't valid"))?;
    // SAFETY: the descriptor just made, owned by `wanted`.
    if key_sddl(h)? == unsafe { sddl_of(wanted.0) }? {
        return Ok(());
    }
    let w = reopen(READ_CONTROL | WRITE_DAC | WRITE_OWNER | KEY_QUERY_VALUE)?;
    if key_flags(&w)? & KEY_LINK != 0 {
        return Err(changed("the key became a link key"));
    }
    set_key_sddl(&w, sddl)
}

/// What this program may give the keys it makes, asked of its own token; nothing is written.
struct Maker {
    /// `TOKEN_USER` and `TOKEN_GROUPS`, whose SIDs point into the same buffers.
    user: Vec<u64>,
    groups: Vec<u64>,
    /// A copy of the token to ask what a rule allows it.
    token: OwnedHandle,
    /// Whether it has the right to restore, and so may give any owner ([`restoring`]).
    restores: bool,
}

impl Maker {
    fn this_program() -> SysResult<Maker> {
        use std::os::windows::io::FromRawHandle;
        use windows_sys::Win32::Security::{
            DuplicateToken, SecurityIdentification, TOKEN_DUPLICATE, TokenGroups, TokenUser,
        };
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
        let unread = || last_error("this program's token couldn't be read");
        let own = super::Token::open().ok_or_else(unread)?;
        let user = own.info(TokenUser).ok_or_else(unread)?;
        let groups = own.info(TokenGroups).ok_or_else(unread)?;
        let mut raw = std::ptr::null_mut();
        // SAFETY: this process's pseudo-handle; `raw` receives a handle, owned right after.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_DUPLICATE, &mut raw) } == 0 {
            return Err(unread());
        }
        // SAFETY: a handle just opened, owned once.
        let process = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut raw = std::ptr::null_mut();
        // SAFETY: the process token; `raw` receives a handle, owned right after.
        let made =
            unsafe { DuplicateToken(process.as_raw_handle(), SecurityIdentification, &mut raw) };
        if made == 0 {
            return Err(unread());
        }
        Ok(Maker {
            user,
            groups,
            // SAFETY: a handle just made, owned once.
            token: unsafe { OwnedHandle::from_raw_handle(raw) },
            restores: restoring(|| ()).is_ok(),
        })
    }

    /// Whether each key of `tree` could be made with its owner, and written into under its own
    /// permissions: Windows asks them for each subkey, also where this program has just made the key, and
    /// for all of it at the next try after an import that was cut.
    fn could_make(&self, tree: &RegTree) -> SysResult<bool> {
        if let Some(sddl) = &tree.security {
            let sd = super::Descriptor::of(sddl)
                .map_err(|e| io_error(&e, "a security descriptor that isn't valid"))?;
            if !(self.restores || self.may_own(&sd)?) || !self.may_go_on(&sd)? {
                return Ok(false);
            }
        }
        for sub in &tree.subkeys {
            if !self.could_make(sub)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Whether the descriptor's owner is one that Windows lets this program give without the right to
    /// restore: the account, or a group of its token marked as an owner (the Administrators, elevated).
    fn may_own(&self, sd: &super::Descriptor) -> SysResult<bool> {
        use windows_sys::Win32::Security::{
            EqualSid, GetSecurityDescriptorOwner, TOKEN_GROUPS, TOKEN_USER,
        };
        const SE_GROUP_OWNER: u32 = 8;
        let (mut owner, mut defaulted) = (std::ptr::null_mut(), 0);
        // SAFETY: a valid descriptor; `owner` receives a pointer into it.
        if unsafe { GetSecurityDescriptorOwner(sd.0, &mut owner, &mut defaulted) } == 0 {
            return Err(last_error("a key's owner couldn't be read"));
        }
        if owner.is_null() {
            return Ok(false);
        }
        // SAFETY: GetTokenInformation wrote a TOKEN_USER at the buffer's start, its SID in the buffer.
        let user = unsafe { &*(self.user.as_ptr() as *const TOKEN_USER) };
        // SAFETY: two valid SIDs, alive for the call.
        if unsafe { EqualSid(owner, user.User.Sid) } != 0 {
            return Ok(true);
        }
        let groups = self.groups.as_ptr() as *const TOKEN_GROUPS;
        // SAFETY: GetTokenInformation wrote a TOKEN_GROUPS at the buffer's start, with as many entries as
        // it says and their SIDs in the same buffer.
        let groups = unsafe {
            std::slice::from_raw_parts(
                (&raw const (*groups).Groups)
                    .cast::<windows_sys::Win32::Security::SID_AND_ATTRIBUTES>(),
                (*groups).GroupCount as usize,
            )
        };
        // SAFETY: two valid SIDs, alive for the call.
        let is_owner = |sid| unsafe { EqualSid(owner, sid) } != 0;
        Ok(groups
            .iter()
            .any(|g| g.Attributes & SE_GROUP_OWNER != 0 && is_owner(g.Sid)))
    }

    /// Whether a key with this descriptor lets this program do all that an import and its check do.
    fn may_go_on(&self, sd: &super::Descriptor) -> SysResult<bool> {
        use windows_sys::Win32::Security::{AccessCheck, GENERIC_MAPPING};
        use windows_sys::Win32::System::Registry::{
            KEY_ALL_ACCESS, KEY_EXECUTE, KEY_READ, KEY_WRITE,
        };
        let mapping = GENERIC_MAPPING {
            GenericRead: KEY_READ,
            GenericWrite: KEY_WRITE,
            GenericExecute: KEY_EXECUTE,
            GenericAll: KEY_ALL_ACCESS,
        };
        let mut privileges = [0u64; 16];
        let mut privileges_len = std::mem::size_of_val(&privileges) as u32;
        let (mut granted, mut allowed) = (0u32, 0);
        // SAFETY: a valid descriptor with owner and group, an identification token, buffers that outlive
        // the call.
        let ok = unsafe {
            AccessCheck(
                sd.0,
                self.token.as_raw_handle(),
                IMPORT_RIGHTS.0 | IMPORT_RIGHTS.1 | KEY_READ,
                &mapping,
                privileges.as_mut_ptr().cast(),
                &mut privileges_len,
                &mut granted,
                &mut allowed,
            )
        };
        if ok == 0 {
            return Err(last_error("a key's permissions couldn't be asked"));
        }
        Ok(allowed != 0)
    }
}

/// What an import opens a key for: to write values, make subkeys and read its security
/// descriptor; and, for a key it makes, to set it.
const IMPORT_RIGHTS: (u32, u32) = {
    use windows_sys::Win32::Storage::FileSystem::{READ_CONTROL, WRITE_DAC, WRITE_OWNER};
    use windows_sys::Win32::System::Registry::{KEY_CREATE_SUB_KEY, KEY_SET_VALUE};
    (
        KEY_SET_VALUE | KEY_CREATE_SUB_KEY | READ_CONTROL,
        WRITE_DAC | WRITE_OWNER,
    )
};

// ---- Files: listing, deleting, renaming and copying through handles ----

/// The names in the folder open as `h` (`NtQueryDirectoryFile` on that handle, never a second
/// lookup of its path), `.` and `..` left out. The handle is open to list (`FILE_LIST_DIRECTORY`).
fn list(h: &OwnedHandle) -> SysResult<Vec<OsString>> {
    use windows_sys::Wdk::Storage::FileSystem::{FileNamesInformation, NtQueryDirectoryFile};
    use windows_sys::Win32::Foundation::RtlNtStatusToDosError;
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;
    const NO_MORE_FILES: i32 = 0x8000_0006_u32 as i32;
    const NO_SUCH_FILE: i32 = 0xC000_000F_u32 as i32;
    let mut buf = vec![0u64; 8 * 1024];
    let mut out = Vec::new();
    let mut first = true;
    loop {
        // SAFETY: a plain structure, all zeros until the call fills it.
        let mut status_block: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
        // SAFETY: a folder open to list, synchronously; `buf` holds its length in bytes and
        // outlives the call; no event, routine or name pattern.
        let status = unsafe {
            NtQueryDirectoryFile(
                h.as_raw_handle(),
                std::ptr::null_mut(),
                None,
                std::ptr::null(),
                &mut status_block,
                buf.as_mut_ptr().cast(),
                (buf.len() * 8) as u32,
                FileNamesInformation,
                false,
                std::ptr::null(),
                first,
            )
        };
        first = false;
        if status == NO_MORE_FILES || status == NO_SUCH_FILE {
            return Ok(out);
        }
        if status < 0 {
            // SAFETY: converts a status code, nothing else.
            let code = unsafe { RtlNtStatusToDosError(status) };
            return Err(win_error(code, "a folder couldn't be listed"));
        }
        // FILE_NAMES_INFORMATION entries: NextEntryOffset, FileIndex, FileNameLength, FileName.
        let bytes: Vec<u8> = buf.iter().flat_map(|w| w.to_le_bytes()).collect();
        let at = |i: usize| {
            bytes
                .get(i..i + 4)
                .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])) as usize
        };
        let mut off = 0;
        loop {
            let (next, len) = (at(off), at(off + 8));
            let units: Vec<u16> = bytes
                .get(off + 12..off + 12 + len)
                .ok_or_else(|| invalid("a folder's list was cut short"))?
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            if units != [u16::from(b'.')] && units != [u16::from(b'.'); 2] {
                out.push(OsString::from_wide(&units));
            }
            if next == 0 {
                break;
            }
            off += next;
        }
    }
}

/// The entry open as `h` (with `DELETE`, and `FILE_WRITE_ATTRIBUTES`) marked to go when its
/// handle closes, by that handle: `FileDispositionInfoEx` with `FILE_DISPOSITION_FLAG_DELETE`,
/// `POSIX_SEMANTICS` and `IGNORE_READONLY_ATTRIBUTE` where Windows has them (10, 1809 and
/// later: the name goes at once, even while another program keeps the file open); else
/// `FileDispositionInfo`, a read-only attribute taken off first (Windows refuses to delete a
/// read-only file that way).
fn mark_deleted(h: &OwnedHandle) -> SysResult<()> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_DISPOSITION_FLAG_DELETE, FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
        FILE_DISPOSITION_FLAG_POSIX_SEMANTICS, FILE_DISPOSITION_INFO_EX, FileDispositionInfoEx,
        SetFileInformationByHandle,
    };
    let ex = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE
            | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS
            | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    };
    // SAFETY: an open handle; `ex` is the class's structure and outlives the call.
    if unsafe {
        SetFileInformationByHandle(
            h.as_raw_handle(),
            FileDispositionInfoEx,
            (&raw const ex).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    } != 0
    {
        return Ok(());
    }
    mark_deleted_plainly(h)
}

/// [`mark_deleted`] where Windows doesn't have the newer way: a read-only mark is put back when
/// Windows refuses the deletion (a folder that isn't empty).
fn mark_deleted_plainly(h: &OwnedHandle) -> SysResult<()> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY, FILE_DISPOSITION_INFO, FileDispositionInfo,
        SetFileInformationByHandle,
    };
    let info = by_handle(h)?;
    if info.dwFileAttributes & FILE_ATTRIBUTE_READONLY != 0 {
        let left = info.dwFileAttributes & !FILE_ATTRIBUTE_READONLY;
        set_basic(
            h,
            Basic {
                attributes: if left == 0 {
                    FILE_ATTRIBUTE_NORMAL
                } else {
                    left
                },
                ..Basic::default()
            },
        )?;
    }
    let plain = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: an open handle; `plain` is the class's structure and outlives the call.
    if unsafe {
        SetFileInformationByHandle(
            h.as_raw_handle(),
            FileDispositionInfo,
            (&raw const plain).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    } == 0
    {
        let refused = last_error("it couldn't be deleted");
        if info.dwFileAttributes & FILE_ATTRIBUTE_READONLY != 0 {
            let _ = set_basic(
                h,
                Basic {
                    attributes: info.dwFileAttributes,
                    ..Basic::default()
                },
            );
        }
        return Err(refused);
    }
    Ok(())
}

/// Times and attributes set on an open entry (`FileBasicInfo`); a zero leaves that one as it is.
#[derive(Default, Clone, Copy)]
struct Basic {
    created: i64,
    accessed: i64,
    written: i64,
    attributes: u32,
}

/// The entry open as `h` (with `FILE_WRITE_ATTRIBUTES`) given `basic`'s times and attributes.
fn set_basic(h: &OwnedHandle, basic: Basic) -> SysResult<()> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FileBasicInfo, SetFileInformationByHandle,
    };
    let info = FILE_BASIC_INFO {
        CreationTime: basic.created,
        LastAccessTime: basic.accessed,
        LastWriteTime: basic.written,
        ChangeTime: 0,
        FileAttributes: basic.attributes,
    };
    // SAFETY: an open handle; `info` is the class's structure and outlives the call.
    if unsafe {
        SetFileInformationByHandle(
            h.as_raw_handle(),
            FileBasicInfo,
            (&raw const info).cast(),
            std::mem::size_of::<FILE_BASIC_INFO>() as u32,
        )
    } == 0
    {
        return Err(last_error("its times or attributes couldn't be set"));
    }
    Ok(())
}

/// A `FILETIME` as one number (100 ns since 1601).
fn time(t: windows_sys::Win32::Foundation::FILETIME) -> i64 {
    ((i64::from(t.dwHighDateTime)) << 32) | i64::from(t.dwLowDateTime)
}

/// The entry open as `h` (with `DELETE`) renamed `name` in the folder open as `into`, by its
/// handle: `NtSetInformationFile(FileRenameInformation)` with that folder as the root directory
/// and never replacing what is there (`ReplaceIfExists` false: an entry with that name is
/// [`ErrorKind::AlreadyExists`]). Neither path is looked up again, so a junction swapped in on
/// either side since is never followed. Another volume is [`ErrorKind::Unsupported`].
fn rename_into(h: &OwnedHandle, into: &OwnedHandle, name: &OsStr) -> SysResult<()> {
    use windows_sys::Wdk::Storage::FileSystem::{
        FILE_RENAME_INFORMATION, FileRenameInformation, NtSetInformationFile,
    };
    use windows_sys::Win32::Foundation::RtlNtStatusToDosError;
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;
    let wide: Vec<u16> = name.encode_wide().collect();
    let names_at = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
    // The structure, the name in place of its one-character array.
    let size = (names_at + wide.len() * 2).max(std::mem::size_of::<FILE_RENAME_INFORMATION>());
    let mut buf = vec![0u64; size.div_ceil(8)];
    let info = buf.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
    // SAFETY: a plain structure, all zeros until the call fills it.
    let mut status_block: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    // SAFETY: `buf` is zeroed, 8-byte aligned and holds `size` bytes: the structure, then the
    // name from its `FileName` on (written by bytes, within `buf`). `ReplaceIfExists` false.
    let status = unsafe {
        (*info).Anonymous.ReplaceIfExists = false;
        (*info).RootDirectory = into.as_raw_handle();
        (*info).FileNameLength = (wide.len() * 2) as u32;
        std::ptr::copy_nonoverlapping(
            wide.as_ptr().cast::<u8>(),
            buf.as_mut_ptr().cast::<u8>().add(names_at),
            wide.len() * 2,
        );
        NtSetInformationFile(
            h.as_raw_handle(),
            &mut status_block,
            buf.as_ptr().cast(),
            size as u32,
            FileRenameInformation,
        )
    };
    if status < 0 {
        // SAFETY: converts a status code, nothing else.
        let code = unsafe { RtlNtStatusToDosError(status) };
        return Err(win_error(code, "it couldn't be moved"));
    }
    Ok(())
}

/// The security descriptor of the entry open as `h` (with `READ_CONTROL`), as SDDL: owner, group,
/// and the DACL with its protected and inherited flags (`GetSecurityInfo`).
fn file_sddl(h: &OwnedHandle) -> SysResult<String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
    let mut sd = std::ptr::null_mut();
    // SAFETY: an open handle; `sd` is LocalAlloc'd, freed below.
    let r = unsafe {
        GetSecurityInfo(
            h.as_raw_handle(),
            SE_FILE_OBJECT,
            WHOLE_SD,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut sd,
        )
    };
    if r != 0 {
        return Err(win_error(r, "its security couldn't be read"));
    }
    // SAFETY: the descriptor just read, alive until it is freed right after.
    let sddl = unsafe { sddl_of(sd) };
    // SAFETY: the descriptor GetSecurityInfo allocated, no longer used.
    unsafe { LocalFree(sd) };
    sddl
}

/// The entry open as `h` (with `WRITE_DAC | WRITE_OWNER`) given the security descriptor `sddl`
/// exactly, on that entry only: `SetKernelObjectSecurity` (`NtSetSecurityObject`), which passes
/// nothing on to what a folder holds and takes nothing from the folder above, unlike
/// `SetSecurityInfo`. An owner Windows refuses (the system, TrustedInstaller, another account) is
/// given back with the right to restore ([`restoring`]).
fn set_file_sddl(h: &OwnedHandle, sddl: &str) -> SysResult<()> {
    set_descriptor(h, &descriptor_to_set(sddl)?)
}

/// [`set_file_sddl`] with the descriptor already read from its text.
fn set_descriptor(h: &OwnedHandle, sd: &super::Descriptor) -> SysResult<()> {
    use windows_sys::Win32::Foundation::GetLastError;
    use windows_sys::Win32::Security::SetKernelObjectSecurity;
    let set = || {
        // SAFETY: an open handle; `sd` lives until the end.
        let ok = unsafe { SetKernelObjectSecurity(h.as_raw_handle(), WHOLE_SD, sd.0) } != 0;
        // SAFETY: reads this thread's last error, nothing else.
        if ok { 0 } else { unsafe { GetLastError() } }
    };
    let mut r = set();
    if owner_refused(r) {
        r = restoring(set)?;
    }
    if r != 0 {
        return Err(win_error(r, "its security couldn't be set"));
    }
    Ok(())
}

/// The content of the file open as `from` (to read) copied into the one open as `to` (to write)
/// from their starts, and `to` cut at the content's end; the bytes copied.
fn copy_content(from: &OwnedHandle, to: &OwnedHandle) -> SysResult<u64> {
    use std::io::{Seek, SeekFrom};
    let fail = |e: std::io::Error| io_error(&e, "its content couldn't be copied");
    let mut source = std::fs::File::from(from.try_clone().map_err(fail)?);
    let mut target = std::fs::File::from(to.try_clone().map_err(fail)?);
    source.seek(SeekFrom::Start(0)).map_err(fail)?;
    target.seek(SeekFrom::Start(0)).map_err(fail)?;
    let n = std::io::copy(&mut source, &mut target).map_err(fail)?;
    target.set_len(n).map_err(fail)?;
    // On the disk before anything counts on it: the original is emptied next, and a power cut can
    // leave a file of the right size that holds only zeros.
    to_disk(&target).map_err(fail)?;
    Ok(n)
}

#[cfg(test)]
thread_local! {
    /// How often this thread put a copied content on the disk: a flush taken out is a count that is missing.
    static TO_DISK: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn to_disk(file: &std::fs::File) -> std::io::Result<()> {
    file.sync_all()?;
    #[cfg(test)]
    TO_DISK.set(TO_DISK.get() + 1);
    Ok(())
}

/// The folders a move or a copy made on its way to its destination, removed again if it fails:
/// a method that fails leaves things as it found them. Each is kept as the folder above it (a
/// handle), its name and its identity, never as a handle that could delete it: Windows 10 and
/// earlier refuse to rename anything into a folder held open that way (a sharing violation).
#[derive(Default)]
struct Made(Vec<MadeFolder>);

/// A folder [`Made`] keeps: the folder above it, its name, its identity.
struct MadeFolder {
    above: OwnedHandle,
    name: OsString,
    id: Option<FileId>,
}

impl Made {
    /// What was made removed again, deepest first, each only if it is still the folder that was
    /// made (best effort: a folder something was put in meanwhile stays).
    fn undo(self) {
        for m in self.0.into_iter().rev() {
            let Ok(h) = open_in(&m.above, &m.name, &DOOMED_FOLDER) else {
                continue;
            };
            let same = |id: Option<FileId>| match (id, m.id) {
                (Some(a), Some(b)) => a.volume == b.volume && a.id == b.id,
                (None, None) => true,
                _ => false,
            };
            if super::entry_kind(&h).ok() == Some(Kind::Folder) && identity(&h).is_ok_and(same) {
                let _ = mark_deleted(&h);
            }
        }
    }
}

/// How a missing folder on the way to a destination is made: by name, relative to the folder
/// above, with the security that folder passes on ([`Made`]).
const MAKE_FOLDER: Relative<'static> = Relative {
    access: windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES,
    share: super::SHARE_ALL,
    options: windows_sys::Wdk::Storage::FileSystem::FILE_DIRECTORY_FILE,
    disposition: windows_sys::Wdk::Storage::FileSystem::FILE_CREATE,
    attributes: windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY,
    sd: None,
};

/// The folder `to` goes into, reached from its volume's root as [`through`] reaches one (no link
/// followed), the missing folders made one at a time relative to the one above. `into`: the
/// identity the nearest folder that was there must have (the one the engine checked), compared
/// on its handle. The folder's own final path is compared with `to`'s folder's. Its handle and
/// what was made; any difference is [`ErrorKind::Changed`], nothing made left behind.
fn destination(to: &Parts, into: Option<FileId>) -> SysResult<(OwnedHandle, Made)> {
    let folder = to.parent().ok_or_else(|| invalid("a drive's own folder"))?;
    let mut here = open_root(&folder.root)?;
    let mut made = Made::default();
    let checked = |h: &OwnedHandle| -> SysResult<()> {
        match (into, identity(h)?) {
            (None, _) => Ok(()),
            (Some(want), Some(got)) if want.volume == got.volume && want.id == got.id => Ok(()),
            _ => Err(changed("the destination's folder isn't the one checked")),
        }
    };
    let mut there = true;
    for name in &folder.names {
        if there {
            match open_in(&here, name, &STEP) {
                Ok(next) => {
                    match super::entry_kind(&next) {
                        Ok(Kind::Folder) => {}
                        Ok(Kind::Link) => {
                            return Err(changed(
                                "a link (junction, symbolic link or mount point) is on the \
                                 destination's way",
                            ));
                        }
                        _ => return Err(changed("a file is on the destination's way")),
                    }
                    here = next;
                    continue;
                }
                Err(e) if e.kind == ErrorKind::NotFound => {
                    there = false;
                    checked(&here)?;
                }
                Err(e) => return Err(e),
            }
        }
        let next = match open_in(&here, name, &MAKE_FOLDER) {
            Ok(next) => next,
            Err(e) => {
                made.undo();
                return Err(if e.kind == ErrorKind::AlreadyExists {
                    changed("a folder on the destination's way was made meanwhile")
                } else {
                    e
                });
            }
        };
        let id = match identity(&next) {
            Ok(id) => id,
            Err(e) => {
                drop(next);
                if let Ok(h) = open_in(&here, name, &DOOMED_FOLDER) {
                    let _ = mark_deleted(&h);
                }
                made.undo();
                return Err(e);
            }
        };
        made.0.push(MadeFolder {
            above: here,
            name: name.clone(),
            id,
        });
        here = next;
    }
    let ok = if there { checked(&here) } else { Ok(()) }.and_then(|()| {
        if at_place(&here, &folder) {
            Ok(())
        } else {
            Err(changed(
                "the destination's folder isn't where its path says",
            ))
        }
    });
    match ok {
        Ok(()) => Ok((here, made)),
        Err(e) => {
            made.undo();
            Err(e)
        }
    }
}

/// How a purge opens what it deletes: to delete it and change its attributes (a read-only file),
/// every share mode (a program that lets others delete doesn't stop it); a link as itself.
const DOOMED_FILE: Relative<'static> = Relative {
    access: windows_sys::Win32::Storage::FileSystem::DELETE
        | windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES
        | windows_sys::Win32::Storage::FileSystem::FILE_WRITE_ATTRIBUTES,
    share: super::SHARE_ALL,
    options: windows_sys::Wdk::Storage::FileSystem::FILE_NON_DIRECTORY_FILE,
    disposition: windows_sys::Wdk::Storage::FileSystem::FILE_OPEN,
    attributes: 0,
    sd: None,
};

/// [`DOOMED_FILE`] for a folder (a junction is one too), also to list it.
const DOOMED_FOLDER: Relative<'static> = Relative {
    access: DOOMED_FILE.access | windows_sys::Win32::Storage::FileSystem::FILE_LIST_DIRECTORY,
    share: super::SHARE_ALL,
    options: windows_sys::Wdk::Storage::FileSystem::FILE_DIRECTORY_FILE,
    disposition: windows_sys::Wdk::Storage::FileSystem::FILE_OPEN,
    attributes: 0,
    sd: None,
};

/// `open` tried for a folder first ([`DOOMED_FOLDER`]), then for a file ([`DOOMED_FILE`]) when
/// Windows says it isn't one; what was opened, and what it is.
fn open_doomed(
    open: impl Fn(&Relative<'_>) -> SysResult<OwnedHandle>,
) -> SysResult<(OwnedHandle, Kind)> {
    use windows_sys::Win32::Foundation::ERROR_DIRECTORY;
    let h = match open(&DOOMED_FOLDER) {
        Err(e) if e.code == Some(i64::from(ERROR_DIRECTORY)) => open(&DOOMED_FILE)?,
        other => other?,
    };
    let kind = super::entry_kind(&h).map_err(|e| io_error(&e, "it couldn't be read"))?;
    Ok((h, kind))
}

/// Tests: what a purge calls once it has listed a folder ([`LISTED`]).
#[cfg(test)]
type Listed = Box<dyn FnMut(&Path)>;

#[cfg(test)]
thread_local! {
    /// Tests: called with a folder's path once a purge has listed it, before it opens what is
    /// in it (another program's step in between, a junction swapped in).
    static LISTED: std::cell::RefCell<Option<Listed>> =
        const { std::cell::RefCell::new(None) };
}

/// What is in the plain folder open as `h` (to list) deleted, deepest first: each entry listed on
/// the folder's handle and opened relative to it as itself ([`open_doomed`]), a link deleted as
/// the link, its target never entered; everything by handle ([`mark_deleted`]). May stop partway
/// (an entry in use, or kept from administrators). Answers with the bytes it freed.
fn delete_in(h: &OwnedHandle) -> SysResult<u64> {
    let mut freed = 0;
    let names = list(h)?;
    #[cfg(test)]
    LISTED.with(|hook| {
        if let (Some(f), Ok(here)) = (hook.borrow_mut().as_mut(), super::final_path(h)) {
            f(&here);
        }
    });
    for name in names {
        let (child, kind) = open_doomed(|how| open_in(h, &name, how))?;
        let room = room_of(&child, kind);
        if kind == Kind::Folder {
            freed += delete_in(&child)?;
        }
        mark_deleted(&child)?;
        freed += room;
        drop(child);
    }
    Ok(freed)
}

/// The bytes that go back to the drive when this name goes: a file's size, if it has no other name.
fn room_of(h: &OwnedHandle, kind: Kind) -> u64 {
    match by_handle(h) {
        Ok(info) if kind == Kind::File && info.nNumberOfLinks <= 1 => {
            (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow)
        }
        _ => 0,
    }
}

// ---- The engine's folder: checked, made and held ----

/// Who may own and change the engine's folder, and where its checks start.
#[derive(Clone, Debug)]
pub(super) struct Rules {
    /// The first folder standard accounts can't change: `%ProgramData%`, asked of Windows each
    /// time when none (tests: a folder of their own).
    top: Option<PathBuf>,
    /// Accounts trusted besides the system, the Administrators and TrustedInstaller (tests that
    /// don't run elevated: the account itself).
    trusted: Vec<String>,
    /// The rule (SDDL) a missing folder below `top` is made with.
    make: String,
}

impl Rules {
    /// The folder the checks start at.
    pub(super) fn top(&self) -> SysResult<PathBuf> {
        match &self.top {
            Some(top) => Ok(top.clone()),
            None => program_data(),
        }
    }

    /// The rule a missing folder is made with.
    #[cfg(test)]
    pub(super) fn make(&self) -> &str {
        &self.make
    }
}

impl Default for Rules {
    fn default() -> Rules {
        Rules {
            top: None,
            trusted: Vec::new(),
            make: ADMIN_FOLDER.to_owned(),
        }
    }
}

/// A missing folder of the engine's: owned by the Administrators, with a protected DACL (nothing
/// inherited) granting full control to them and the system only. What is written in it may be the
/// account's own, where Windows makes the account the owner of what it creates as administrator. An
/// owner may always change the rule, so the account's other programs could: the first entry, for the
/// owner whoever that is, leaves an owner only the reading of the rule. (SIDs written out:
/// `S-1-3-4` is the owner's rights, `S-1-5-32-544` the Administrators, `S-1-5-18` the system.)
const ADMIN_FOLDER: &str =
    "O:S-1-5-32-544D:P(A;OICI;RC;;;S-1-3-4)(A;OICI;FA;;;S-1-5-32-544)(A;OICI;FA;;;S-1-5-18)";

/// The engine's holding area in the administrators' folder `home` ([`super::admin_home`]): what
/// cleaning moved away, kept for an undo.
pub fn holding(home: &Path) -> PathBuf {
    home.join("changes").join(mcl_changes::HOLDING)
}

/// `%ProgramData%` as Windows gives it (`SHGetFolderPathW(CSIDL_COMMON_APPDATA)`, read from the
/// machine's settings, never from the environment, which the account's programs can set).
pub(super) fn program_data() -> SysResult<PathBuf> {
    use windows_sys::Win32::UI::Shell::CSIDL_COMMON_APPDATA;
    shell_folder(CSIDL_COMMON_APPDATA, "%ProgramData%")
}

/// The account's `AppData\Local`, from the one function that asks Windows for it: the list of our
/// own places (`own_places.rs`) goes by the same answer.
pub(super) fn local_app_data() -> SysResult<PathBuf> {
    super::local_app_data()
        .ok_or_else(|| SysError::new(ErrorKind::Other, r"AppData\Local wasn't given"))
}

/// One of Windows' own folders by its number; `name` is for the error.
fn shell_folder(number: u32, name: &str) -> SysResult<PathBuf> {
    use windows_sys::Win32::UI::Shell::SHGetFolderPathW;
    let mut buf = [0u16; 260];
    // SAFETY: `buf` holds MAX_PATH characters, as the call needs; no window or token.
    let hr = unsafe {
        SHGetFolderPathW(
            std::ptr::null_mut(),
            number as i32,
            std::ptr::null_mut(),
            0,
            buf.as_mut_ptr(),
        )
    };
    if hr < 0 {
        return Err(
            SysError::new(ErrorKind::Other, format!("{name} wasn't given"))
                .with_code(i64::from(hr)),
        );
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Ok(PathBuf::from(OsString::from_wide(&buf[..n])))
}

/// One entry of an access rule (DACL).
#[derive(Clone, Debug, PartialEq)]
struct Ace {
    /// `ACCESS_ALLOWED_ACE_TYPE` (0), `ACCESS_DENIED_ACE_TYPE` (1), ...
    kind: u8,
    /// `INHERIT_ONLY_ACE`, `INHERITED_ACE`, ...
    flags: u8,
    /// The rights, generic ones mapped to a file's.
    mask: u32,
    sid: String,
}

/// An entry's owner and access rule, as [`System::secure_dir`] judges them.
#[derive(Clone, Debug, PartialEq)]
struct Rule {
    owner: String,
    /// None: no DACL at all (everyone may do anything).
    dacl: Option<Vec<Ace>>,
    /// The DACL is protected: nothing inherited.
    protected: bool,
}

/// INHERIT_ONLY_ACE: the entry is only for what is made inside.
const INHERIT_ONLY: u8 = 0x08;
/// INHERITED_ACE: the entry was passed on by the folder above.
const INHERITED: u8 = 0x10;

/// `mask` with its generic rights as a file's (`FILE_GENERIC_*`, `FILE_ALL_ACCESS`).
fn file_rights(mask: u32) -> u32 {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ALL_ACCESS, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    };
    const GENERIC_ALL: u32 = 0x1000_0000;
    const GENERIC_EXECUTE: u32 = 0x2000_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const GENERIC_READ: u32 = 0x8000_0000;
    let mut out = mask & !(GENERIC_ALL | GENERIC_EXECUTE | GENERIC_WRITE | GENERIC_READ);
    for (bit, rights) in [
        (GENERIC_ALL, FILE_ALL_ACCESS),
        (GENERIC_EXECUTE, FILE_GENERIC_EXECUTE),
        (GENERIC_WRITE, FILE_GENERIC_WRITE),
        (GENERIC_READ, FILE_GENERIC_READ),
    ] {
        if mask & bit != 0 {
            out |= rights;
        }
    }
    out
}

/// A SID as text (`S-1-5-…`).
///
/// # Safety
/// `sid` is a valid SID, alive for the call.
unsafe fn sid_text(sid: windows_sys::Win32::Security::PSID) -> SysResult<String> {
    use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
    let mut s = std::ptr::null_mut();
    // SAFETY: as the caller promises; `s` receives a LocalAlloc'd string.
    if unsafe { ConvertSidToStringSidW(sid, &mut s) } == 0 {
        return Err(last_error("a SID couldn't be read"));
    }
    // SAFETY: the string just allocated, used only here.
    Ok(unsafe { super::take_local_string(s) })
}

/// The owner and access rule of the entry open as `h` (with `READ_CONTROL`).
fn read_rule(h: &OwnedHandle) -> SysResult<Rule> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
    use windows_sys::Win32::Security::{
        ACL, ACL_SIZE_INFORMATION, AclSizeInformation, DACL_SECURITY_INFORMATION, GetAce,
        GetAclInformation, GetSecurityDescriptorControl, OWNER_SECURITY_INFORMATION,
        SE_DACL_PROTECTED,
    };
    let (mut owner, mut dacl, mut sd) = (
        std::ptr::null_mut(),
        std::ptr::null_mut::<ACL>(),
        std::ptr::null_mut(),
    );
    // SAFETY: an open handle; `owner` and `dacl` point into `sd`, LocalAlloc'd, freed below.
    let r = unsafe {
        GetSecurityInfo(
            h.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            &mut dacl,
            std::ptr::null_mut(),
            &mut sd,
        )
    };
    if r != 0 {
        return Err(win_error(r, "its access rule couldn't be read"));
    }
    /// Frees the descriptor however the reading ends.
    struct Freed(windows_sys::Win32::Security::PSECURITY_DESCRIPTOR);
    impl Drop for Freed {
        fn drop(&mut self) {
            // SAFETY: the descriptor GetSecurityInfo allocated, freed once.
            unsafe { LocalFree(self.0) };
        }
    }
    let _freed = Freed(sd);
    let (mut control, mut revision) = (0u16, 0u32);
    // SAFETY: the descriptor just read.
    unsafe { GetSecurityDescriptorControl(sd, &mut control, &mut revision) };
    // SAFETY: the owner SID inside `sd`, alive until it is freed.
    let owner = unsafe { sid_text(owner) }?;
    let protected = control & SE_DACL_PROTECTED != 0;
    if dacl.is_null() {
        return Ok(Rule {
            owner,
            dacl: None,
            protected,
        });
    }
    let mut size = ACL_SIZE_INFORMATION {
        AceCount: 0,
        AclBytesInUse: 0,
        AclBytesFree: 0,
    };
    // SAFETY: the DACL inside `sd`; `size` is the class's structure.
    if unsafe {
        GetAclInformation(
            dacl,
            (&raw mut size).cast(),
            std::mem::size_of::<ACL_SIZE_INFORMATION>() as u32,
            AclSizeInformation,
        )
    } == 0
    {
        return Err(last_error("its access rule couldn't be read"));
    }
    let mut aces = Vec::new();
    for i in 0..size.AceCount {
        let mut p = std::ptr::null_mut();
        // SAFETY: the DACL inside `sd`, an index below its count; `p` points into it.
        if unsafe { GetAce(dacl, i, &mut p) } == 0 {
            return Err(last_error("its access rule couldn't be read"));
        }
        let p = p.cast::<u8>();
        // SAFETY: an ACE starts with its header (type, flags, size), then its mask; the size
        // covers the whole entry, which lies inside the DACL.
        let entry = unsafe {
            let len = u16::from_le_bytes([*p.add(2), *p.add(3)]) as usize;
            std::slice::from_raw_parts(p, len.max(8))
        };
        let (kind, flags) = (entry[0], entry[1]);
        let mask = file_rights(u32::from_le_bytes([entry[4], entry[5], entry[6], entry[7]]));
        // Where the SID starts: after the mask, and for an object entry after its flags and
        // the object types they say are there.
        let sid_at = match kind {
            0x05 | 0x06 | 0x0B | 0x0C => {
                let object_flags = entry
                    .get(8..12)
                    .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
                12 + 16 * (object_flags & 1) as usize + 16 * ((object_flags >> 1) & 1) as usize
            }
            _ => 8,
        };
        if sid_at + 8 > entry.len() {
            return Err(SysError::new(
                ErrorKind::AccessDenied,
                "an access rule entry that can't be read",
            ));
        }
        // SAFETY: the SID inside the entry, which lies inside `sd`.
        let sid = unsafe { sid_text(p.add(sid_at).cast()) }?;
        aces.push(Ace {
            kind,
            flags,
            mask,
            sid,
        });
    }
    Ok(Rule {
        owner,
        dacl: Some(aces),
        protected,
    })
}

/// The system, the Administrators and TrustedInstaller, then CREATOR OWNER and OWNER RIGHTS,
/// which stand for the owner (judged on its own).
fn trusted_sid(sid: &str, more: &[String]) -> bool {
    super::ADMIN_OWNERS.contains(&sid)
        || sid == "S-1-3-0"
        || sid == "S-1-3-4"
        || more.iter().any(|m| m == sid)
}

/// Why `rule` doesn't keep an entry from others, as [`System::secure_dir`] asks; none when it
/// does. Its owner must be trusted; no entry allowing anyone untrusted any of `rights` (an
/// allow entry of a kind that isn't known counts as one); inherit-only entries too when
/// `inheriting` (what is made inside gets them).
fn refusal(rule: &Rule, more: &[String], rights: u32, inheriting: bool) -> Option<String> {
    if !trusted_sid(&rule.owner, more) || rule.owner == "S-1-3-0" || rule.owner == "S-1-3-4" {
        return Some(format!(
            "its owner is {}, not the system or the Administrators",
            rule.owner
        ));
    }
    let Some(dacl) = &rule.dacl else {
        return Some("it has no access rule: everyone may change it".to_owned());
    };
    for ace in dacl {
        let denies = matches!(ace.kind, 0x01 | 0x06 | 0x0A | 0x0C);
        if denies || (!inheriting && ace.flags & INHERIT_ONLY != 0) {
            continue;
        }
        if ace.mask & rights != 0 && !trusted_sid(&ace.sid, more) {
            return Some(format!("its access rule lets {} change it", ace.sid));
        }
    }
    None
}

/// What the account's programs may never be given on a folder below `%ProgramData%`, its files
/// and folders: to write, add, delete, change its rule or take it.
const BELOW_TOP: u32 = super::CHANGE_RIGHTS;

/// What they may never be given on `%ProgramData%` itself (standard accounts may add to it on
/// every Windows): to rename it, remove what it holds, change its rule or take it.
const AT_TOP: u32 = {
    use windows_sys::Win32::Storage::FileSystem::{
        DELETE, FILE_DELETE_CHILD, WRITE_DAC, WRITE_OWNER,
    };
    DELETE | FILE_DELETE_CHILD | WRITE_DAC | WRITE_OWNER
};

// ---- Restore points ----

/// A restore point System Restore lists: its sequence number and description.
type Point = (u32, String);

/// Every restore point System Restore lists (WMI's `SystemRestore` class in `ROOT\DEFAULT`),
/// through the app's one WMI helper (`win32.rs` `wmi`: COM started and ended around it, a time
/// limit, only plain data out of it). Given up on as soon as `stop` says so.
fn restore_points(stop: &dyn Fn() -> bool) -> Result<Vec<Point>, mcl_sysinfo::os::WmiError> {
    points_of(&super::wmi::query_whole(
        r"ROOT\DEFAULT",
        "SELECT SequenceNumber, Description FROM SystemRestore",
        stop,
    )?)
}

/// The points in WMI's answer: all of them, or an error. A point left out of the list from before
/// would pass for a new one, and be reported as made or removed.
fn points_of(rows: &[mcl_sysinfo::os::WmiRow]) -> Result<Vec<Point>, mcl_sysinfo::os::WmiError> {
    use mcl_sysinfo::os::Wmi;
    rows.iter()
        .map(|row| {
            let number = match row.get("SequenceNumber") {
                Some(Wmi::Int(number)) => u32::try_from(*number).ok(),
                _ => None,
            };
            let description = match row.get("Description") {
                Some(Wmi::Text(text)) => text.clone(),
                // One without a description is nobody's match.
                _ => String::new(),
            };
            Ok((number.ok_or(super::wmi::CUT)?, description))
        })
        .collect()
}

/// A Windows without System Restore (Server editions).
fn no_system_restore() -> SysError {
    SysError::new(ErrorKind::Unsupported, "this Windows has no System Restore")
}

/// Why System Restore's list couldn't be read, as the engine reports it.
fn list_error(e: mcl_sysinfo::os::WmiError) -> SysError {
    use mcl_sysinfo::os::WmiError;
    match e {
        WmiError::Missing => no_system_restore(),
        WmiError::Failed(code) => SysError::new(
            ErrorKind::Other,
            format!("System Restore's list {}", e.why()),
        )
        .with_code(i64::from(code)),
        _ => SysError::new(
            ErrorKind::Other,
            format!("System Restore's list: {}", e.why()),
        ),
    }
}

/// Why the list couldn't be read once Windows had numbered the point `sequence`: its number is
/// kept, and it is never said that this Windows has no System Restore.
fn numbered_list_error(sequence: i64, e: mcl_sysinfo::os::WmiError) -> SysError {
    use mcl_sysinfo::os::WmiError;
    let why = match e {
        WmiError::Missing => "it isn't there any more".to_owned(),
        // Its code follows the text (`SysError`'s own).
        WmiError::Failed(_) => "it couldn't be read".to_owned(),
        _ => e.why(),
    };
    let error = SysError::new(
        ErrorKind::Other,
        format!(
            "Windows numbered the restore point {sequence}, but System Restore's list can't say \
             whether it was made: {why}"
        ),
    );
    match e {
        WmiError::Failed(code) => error.with_code(i64::from(code)),
        _ => error,
    }
}

// ---- Restore points: the helper ----
//
// `SRSetRestorePointW` needs its caller's COM security opened to the services System Restore
// calls back (Microsoft's sample calls `CoInitializeSecurity` first); without it Windows 10
// numbers a point and never makes it. `CoInitializeSecurity` is one setting for a whole process,
// made once, so the app never calls it: it starts a copy of itself as the helper
// (`--restore-point <description>`), which does only this and answers on one line.

use windows_sys::Win32::System::Restore::{RESTOREPOINTINFOW, STATEMGRSTATUS};

// The switch that starts Mister Cleaner as the restore point helper: `--restore-point
// <description>`, nothing else on the command line. No window, no console.
use crate::RESTORE_POINT as RESTORE_POINT_ARG;

/// The longest description the helper takes, in UTF-16 units (System Restore keeps 256 with the
/// NUL; the engine's are much shorter).
pub const RESTORE_POINT_TEXT_MAX: usize = 128;

/// A description the helper takes: not empty, at most [`RESTORE_POINT_TEXT_MAX`] units, no NUL.
pub fn restore_point_text_ok(text: &str) -> bool {
    let n = text.encode_utf16().count();
    n > 0 && n <= RESTORE_POINT_TEXT_MAX && !text.contains('\0')
}

/// What the helper did, as it says it on its one line of output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Helper {
    /// This Windows has no System Restore (no srclient.dll or no `SRSetRestorePointW`):
    /// `restore-point missing`.
    Missing,
    /// `BEGIN_SYSTEM_CHANGE` refused, with Windows' status: `restore-point refused <status>`.
    Refused(u32),
    /// `BEGIN_SYSTEM_CHANGE` gave `sequence`; `END_SYSTEM_CHANGE` answered `ended` (0: done,
    /// else Windows' status): `restore-point begun <sequence> ended <status>`.
    Begun { sequence: i64, ended: u32 },
    /// Said right before Windows is asked, the answer following on a line of its own:
    /// `restore-point asking`.
    Asking,
    /// Windows wasn't asked (cancelled before, the app gone, or no turn: an earlier point may not
    /// be finished): `restore-point not-asked`.
    NotAsked,
    /// After its answer, the app gone or waiting no longer: the point is there, and stays:
    /// `restore-point listed <sequence>`.
    Listed(i64),
    /// After its answer: a cancelled point, finished and removed: `restore-point removed
    /// <sequence>`.
    Removed(i64),
    /// After its answer: a cancelled point it couldn't remove (Windows' status), or left alone (0: it
    /// isn't its own, or an older one is gone), or one that never showed (0): `restore-point left
    /// <sequence> status <status>`.
    Left { sequence: i64, status: u32 },
}

impl Helper {
    /// Its line (without the line end).
    fn line(self) -> String {
        match self {
            Helper::Missing => "restore-point missing".to_owned(),
            Helper::Refused(status) => format!("restore-point refused {status}"),
            Helper::Begun { sequence, ended } => {
                format!("restore-point begun {sequence} ended {ended}")
            }
            Helper::Asking => "restore-point asking".to_owned(),
            Helper::NotAsked => "restore-point not-asked".to_owned(),
            Helper::Listed(sequence) => format!("restore-point listed {sequence}"),
            Helper::Removed(sequence) => format!("restore-point removed {sequence}"),
            Helper::Left { sequence, status } => {
                format!("restore-point left {sequence} status {status}")
            }
        }
    }

    /// A line of the helper's read back: exactly one line as [`Helper::line`] writes it
    /// (a `\n` or `\r\n` after it allowed), nothing else. Anything else is no answer.
    fn parse(output: &str) -> Option<Helper> {
        let line = output
            .strip_suffix("\r\n")
            .or_else(|| output.strip_suffix('\n'))
            .unwrap_or(output);
        if line.contains(['\r', '\n']) {
            return None;
        }
        let number = |s: &str| s.bytes().all(|b| b.is_ascii_digit()) && !s.is_empty();
        let words: Vec<&str> = line.split(' ').collect();
        match words.as_slice() {
            ["restore-point", "missing"] => Some(Helper::Missing),
            ["restore-point", "asking"] => Some(Helper::Asking),
            ["restore-point", "not-asked"] => Some(Helper::NotAsked),
            ["restore-point", "listed", sequence] if number(sequence) => {
                sequence.parse().ok().map(Helper::Listed)
            }
            ["restore-point", "removed", sequence] if number(sequence) => {
                sequence.parse().ok().map(Helper::Removed)
            }
            ["restore-point", "left", sequence, "status", status]
                if number(sequence) && number(status) =>
            {
                Some(Helper::Left {
                    sequence: sequence.parse().ok()?,
                    status: status.parse().ok()?,
                })
            }
            ["restore-point", "refused", status] if number(status) => {
                status.parse().ok().map(Helper::Refused)
            }
            ["restore-point", "begun", sequence, "ended", ended]
                if number(sequence) && number(ended) =>
            {
                Some(Helper::Begun {
                    sequence: sequence.parse().ok()?,
                    ended: ended.parse().ok()?,
                })
            }
            _ => None,
        }
    }
}

/// `SRSetRestorePointW`'s signature.
type SetRestorePoint =
    unsafe extern "system" fn(*const RESTOREPOINTINFOW, *mut STATEMGRSTATUS) -> i32;

/// `SRRemoveRestorePoint`'s signature.
type RemoveRestorePoint = unsafe extern "system" fn(u32) -> u32;

/// `SRSetRestorePointW`; none where Windows has no System Restore (Server editions).
fn restore_point_call() -> Option<SetRestorePoint> {
    let f = srclient(c"SRSetRestorePointW")?;
    // SAFETY: SRSetRestorePointW has this signature (srrestoreptapi.h).
    Some(unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, SetRestorePoint>(f) })
}

/// Removes the restore point `number` (`SRRemoveRestorePoint`): Windows' status, 0 for done.
fn remove_restore_point(number: u32) -> u32 {
    let Some(f) = srclient(c"SRRemoveRestorePoint") else {
        return windows_sys::Win32::Foundation::ERROR_PROC_NOT_FOUND;
    };
    // SAFETY: SRRemoveRestorePoint has this signature (srrestoreptapi.h); a plain number.
    unsafe {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, RemoveRestorePoint>(f)(number)
    }
}

/// A function of srclient.dll, loaded at run time from the system's own folder.
fn srclient(name: &std::ffi::CStr) -> Option<unsafe extern "system" fn() -> isize> {
    system_function("srclient.dll", name)
}

/// A function of one of Windows' own libraries, loaded at run time from the system's own folder
/// (by its full path, never searched for); none where this Windows doesn't have it.
pub(super) fn system_function(
    library: &str,
    name: &std::ffi::CStr,
) -> Option<unsafe extern "system" fn() -> isize> {
    use windows_sys::Win32::System::LibraryLoader::GetProcAddress;
    let module = super::first::windows_own(library)?;
    // SAFETY: the module just loaded; the name is NUL-terminated.
    unsafe { GetProcAddress(module, name.as_ptr().cast()) }
}

/// A call of `SRSetRestorePointW`: the event (`BEGIN_SYSTEM_CHANGE`, `END_SYSTEM_CHANGE`), the
/// sequence number it ends, the description. Its answer: whether it succeeded, Windows' status
/// and the sequence number System Restore gave. The structures are packed: their fields are
/// copied out, never borrowed.
fn restore_point_event(
    set: SetRestorePoint,
    event: u32,
    sequence: i64,
    description: &str,
) -> (bool, u32, i64) {
    use windows_sys::Win32::System::Restore::MODIFY_SETTINGS;
    let mut text = [0u16; 256];
    for (to, from) in text.iter_mut().zip(description.encode_utf16().take(255)) {
        *to = from;
    }
    let info = RESTOREPOINTINFOW {
        dwEventType: event,
        dwRestorePtType: MODIFY_SETTINGS,
        llSequenceNumber: sequence,
        szDescription: text,
    };
    let mut status = STATEMGRSTATUS {
        nStatus: 0,
        llSequenceNumber: 0,
    };
    // SAFETY: both structures are locals that outlive the call; the description is
    // NUL-terminated within its 256 characters.
    let ok = unsafe { set(&info, &mut status) } != 0;
    let (code, number) = (status.nStatus, status.llSequenceNumber);
    (ok, code, number)
}

/// Windows' System Restore as the helper works with it, in its own process.
struct SystemRestore(SetRestorePoint);

impl SystemRestore {
    /// COM as Microsoft's sample sets it up (multithreaded, the process's security opened to the
    /// services System Restore calls back, packet privacy, impersonation, dynamic cloaking). None
    /// where Windows has no System Restore.
    fn start() -> Option<SystemRestore> {
        use windows_sys::Win32::System::Com::{
            COINIT_MULTITHREADED, CoInitializeEx, CoInitializeSecurity, EOAC_DYNAMIC_CLOAKING,
            RPC_C_AUTHN_LEVEL_PKT_PRIVACY, RPC_C_IMP_LEVEL_IMPERSONATE,
        };
        let set = restore_point_call()?;
        // SAFETY: no reserved pointers; called once, first thing in this process (the helper does
        // nothing else). COM stays started until the process ends. A failure is left to show in
        // System Restore's own answer.
        unsafe {
            CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED as u32);
            CoInitializeSecurity(
                std::ptr::null_mut(),
                -1,
                std::ptr::null(),
                std::ptr::null(),
                RPC_C_AUTHN_LEVEL_PKT_PRIVACY,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                std::ptr::null(),
                EOAC_DYNAMIC_CLOAKING as u32,
                std::ptr::null(),
            );
        }
        Some(SystemRestore(set))
    }
}

impl cancel::Windows for SystemRestore {
    fn event(&self, event: u32, sequence: i64, text: &str) -> (bool, u32, i64) {
        restore_point_event(self.0, event, sequence, text)
    }

    fn list(&self, stop: &dyn Fn() -> bool) -> Result<Vec<Point>, mcl_sysinfo::os::WmiError> {
        restore_points(stop)
    }

    fn remove(&self, number: u32) -> u32 {
        remove_restore_point(number)
    }
}

/// Mister Cleaner started as the restore point helper (`--restore-point <description>`, the
/// whole command line `args`): its answer on standard output (see [`Helper`]); exit code 0 when a
/// point was begun and ended, 1 when not, 2 for a command line it doesn't take.
///
/// System Restore finishes a point's snapshot after `END_SYSTEM_CHANGE` returns, on behalf of the
/// process that asked, and drops it if that process has ended (Windows 10 logs
/// "QueryFullProcessImageNameW ... The handle is invalid" from VSS and lists no point); it may
/// have deleted the oldest point to make room by then. So the helper stays after its answer until
/// the app says that the point is listed. When the app cancels, waits no longer, or is gone, the
/// helper looks at the list itself and stays until the point is there; a cancelled one is then
/// removed, any other kept, and that said on a last line ([`cancel`]). From the app's word on, or
/// its end, the helper has [`GIVEN_UP`] left: however Windows hangs, it ends then (exit code 3) and
/// with it its turn and its hold on the program's file.
pub fn restore_point_main(args: &[String]) -> std::process::ExitCode {
    use std::io::Write;
    let text = match args {
        [_, switch, text] if switch == RESTORE_POINT_ARG && restore_point_text_ok(text) => text,
        _ => return std::process::ExitCode::from(2),
    };
    let mut say = |line: Helper| {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{}", line.line());
        let _ = out.flush();
    };
    let limits = cancel::Limits {
        turn: TURN,
        linger: HELPER_LINGER,
        wait: REMOVED_WITHIN,
        given_up: GIVEN_UP,
        settle: SETTLED,
        step: SETTLED_STEP,
        look: LOOK,
        pause: PAUSE,
    };
    let orders = cancel::Orders::read(std::io::stdin(), move |over| {
        cancel::end_after(limits.given_up, limits.look, over);
    });
    let Some(windows) = SystemRestore::start() else {
        say(Helper::Missing);
        return std::process::ExitCode::from(1);
    };
    let code = cancel::help(
        text,
        &windows,
        cancel::TURN_NAME,
        &limits,
        &orders,
        &mut say,
    );
    std::process::ExitCode::from(code)
}

/// How long the helper waits at most for the app's word after its point is ended: longer than the
/// app looks for the point ([`RESTORE_POINT_LISTED`]). An app that says nothing for longer hangs:
/// the helper then goes on as if it were gone.
const HELPER_LINGER: std::time::Duration = std::time::Duration::from_secs(20 * 60);

/// How long the helper looks for a point that Windows said it couldn't finish: it may be there all
/// the same, but the next helper mustn't be kept waiting for nothing.
const REMOVED_WITHIN: std::time::Duration = std::time::Duration::from_secs(3 * 60);

/// How long the older points have to be still there beside a cancelled one before it is removed:
/// Windows deleted the oldest to make room up to six seconds after it had made the new one (test
/// machines); the rest is room for slower ones.
const SETTLED: std::time::Duration = std::time::Duration::from_secs(30);

/// What the time between two looks counts for in [`SETTLED`], at most: several times a usual
/// [`PAUSE`] and read, so only a slow disk needs more looks. One standstill, however long, leaves
/// twenty seconds in which Windows works, over three times the longest it took: reads that fail
/// meanwhile count for nothing.
const SETTLED_STEP: std::time::Duration = std::time::Duration::from_secs(10);

/// How long Windows is given to make a point, wherever a limit has to leave room for it. A slow
/// test machine took nine minutes once (Windows 10); the rest is room for slower ones.
const MAKING: std::time::Duration = std::time::Duration::from_secs(12 * 60);

/// How long a finished point may take until it is in the list, wherever a limit has to leave room
/// for it. In the test machines it was 79 seconds at most, and 132 until it was settled and removed.
const SHOWN: std::time::Duration = std::time::Duration::from_secs(150);

/// How long a helper has left once it was told to give its point up, or let go, or the app is
/// gone: for Windows to finish the point ([`MAKING`]), then to find it, and remove a cancelled one.
/// Then it ends whatever Windows does; one that isn't stuck ends by itself, the time of a last look
/// ([`LOOK`]) earlier. That must not come too early: Windows then drops a point that isn't whole,
/// which may have cost the last older one, and none is left. So the time the PC sleeps doesn't
/// count.
const GIVEN_UP: std::time::Duration = std::time::Duration::from_secs(20 * 60);

// Finding the point, the last read of the list included, leaves Windows its time to finish it.
const _: () = assert!(
    GIVEN_UP.as_secs() >= MAKING.as_secs() + SHOWN.as_secs() + SETTLED.as_secs() + LOOK.as_secs()
);

/// How long a helper waits for its turn, while an earlier one finishes (a point nobody waits for
/// being made, then a cancelled one removed) before it gives its own up. An earlier one may take
/// longer, up to [`GIVEN_UP`]: this one then says that it isn't finished, and Windows isn't asked.
const TURN: std::time::Duration = std::time::Duration::from_secs(15 * 60);

// An earlier point is made, listed, settled and removed.
const _: () = assert!(TURN.as_secs() >= MAKING.as_secs() + SHOWN.as_secs() + SETTLED.as_secs());

/// The longest one look at System Restore's list can take, with the pause before it.
const LOOK: std::time::Duration =
    std::time::Duration::from_secs(SLOW_READ.as_secs() + PAUSE.as_secs());

/// Between two looks at System Restore's list.
const PAUSE: std::time::Duration = std::time::Duration::from_secs(2);

/// How long the helper is given to answer: its turn, its read of the list, the point itself (a
/// volume snapshot: minutes on a slow disk).
const HELPER_TIME: std::time::Duration = std::time::Duration::from_secs(30 * 60);

// The turn and the list leave Windows its time for the point.
const _: () =
    assert!(HELPER_TIME.as_secs() >= TURN.as_secs() + SLOW_READ.as_secs() + MAKING.as_secs());

/// A helper that runs. Dropped, it is let go (its standard input closed): it finishes a point that
/// Windows is making, with nobody waiting ([`cancel`]). It is never ended from here: Windows would
/// drop that point, which may have cost the last older one.
struct HelperRun {
    process: OwnedHandle,
    /// None once it was told to give its point up.
    input: Option<std::fs::File>,
    /// Its point is listed, or Windows is making none: it is told so, and ends at once.
    done: bool,
}

impl HelperRun {
    /// Tells the helper to give its point up (`before`: the points there were before it). False
    /// when it couldn't be told (it has ended).
    fn cancel(&mut self, before: &[Point]) -> bool {
        use std::io::Write;
        let line = cancel::cancel_line(before);
        self.input
            .take()
            .is_some_and(|mut input| input.write_all(line.as_bytes()).is_ok())
    }
}

impl Drop for HelperRun {
    fn drop(&mut self) {
        use std::io::Write;
        let Some(mut input) = self.input.take().filter(|_| self.done) else {
            return;
        };
        // It may have ended by itself.
        let _ = input.write_all(cancel::DONE.as_bytes());
        drop(input);
        // Its turn is free for the next one when this returns.
        ended(&self.process, std::time::Duration::from_secs(30));
    }
}

/// Whether `process` ends within `time`.
fn ended(process: &OwnedHandle, time: std::time::Duration) -> bool {
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::System::Threading::WaitForSingleObject;
    // SAFETY: a live process handle.
    unsafe {
        WaitForSingleObject(process.as_raw_handle(), time.as_millis() as u32) == WAIT_OBJECT_0
    }
}

/// The helper started: `program` (this one, as [`super::own`] starts it) with
/// `--restore-point <description>` ([`start`]: with a rule on its process when this one is
/// elevated).
fn start_helper(program: &Program, description: &str) -> SysResult<Started> {
    let exe = program.to_start().map_err(|why| {
        SysError::new(
            ErrorKind::Other,
            format!("the restore point helper can't be started: {why}"),
        )
    })?;
    let elevated = super::is_elevated() == Some(true);
    start::start(&exe, &[RESTORE_POINT_ARG, description], elevated)
        .map_err(|e| io_error(&e, "the restore point helper couldn't be run"))
}

/// The helper `started`, its lines read as soon as they are written and parsed strictly. Let go
/// if it doesn't answer within `time`, told to give up when `progress` is cancelled
/// ([`cancel::await_answer`]). The run is returned with the answer: the helper stays until it is
/// dropped.
fn ask_helper(
    started: Started,
    before: &[Point],
    time: std::time::Duration,
    progress: &RunProgress,
) -> Result<(Helper, HelperRun), NoRestorePoint> {
    use std::io::{BufRead, Read};
    let Started {
        process,
        input,
        said,
    } = started;
    // What it says once nobody waits (what became of the point) is logged.
    let (send, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(said.take(4096)).lines() {
            let Ok(line) = line else { return };
            if let Err(unheard) = send.send(line)
                && let Some(said) = Helper::parse(&unheard.0)
            {
                tracing::info!(
                    "restore point: the helper said \"{}\" with nobody waiting",
                    said.line()
                );
            }
        }
    });
    let mut run = HelperRun {
        process,
        input: Some(input),
        done: false,
    };
    let answer = cancel::await_answer(&lines, before, time, progress, || run.cancel(before));
    let Some(answer) = answer else {
        return Err(SysError::new(
            ErrorKind::Other,
            "the restore point helper didn't answer in time",
        )
        .into());
    };
    Ok((answer?, run))
}

// ---- The system, for the engine ----

/// Windows, as the change engine sees it: `mcl_changes::System` for real, keeping its contract
/// (`crates/changes/src/system.rs`). One per engine: it holds the engine's folder open while it
/// lives ([`System::secure_dir`]).
pub struct Win32System {
    /// The engine's folder and every folder above it, held open without delete sharing.
    held: Vec<OwnedHandle>,
    rules: Rules,
    /// Where the checks of the person's own folder start: their `AppData\Local`, asked of
    /// Windows each time, when none (tests: a folder of their own).
    person_top: Option<PathBuf>,
    /// The program run as the restore point helper: this one.
    helper: Option<Program>,
}

impl Default for Win32System {
    fn default() -> Win32System {
        Win32System::new()
    }
}

impl Win32System {
    pub fn new() -> Win32System {
        Win32System {
            held: Vec::new(),
            rules: Rules::default(),
            person_top: None,
            helper: Some(Program::Own),
        }
    }

    /// One whose person's folder is checked from `top` on (tests: a folder of their own).
    #[cfg(test)]
    fn with_person_top(top: &Path) -> Win32System {
        Win32System {
            person_top: Some(top.to_owned()),
            ..Win32System::new()
        }
    }

    /// One whose engine's folder is checked by `rules` (tests: a folder of their own as the top,
    /// the account trusted where tests don't run elevated).
    #[cfg(test)]
    pub(super) fn with_rules(rules: Rules) -> Win32System {
        Win32System {
            held: Vec::new(),
            rules,
            person_top: None,
            helper: Some(Program::Own),
        }
    }

    /// One whose restore points are asked of `exe` (tests: the app's own program, beside the
    /// test program).
    #[cfg(test)]
    fn with_helper(mut self, exe: PathBuf) -> Win32System {
        self.helper = Some(Program::Other(exe));
        self
    }
}

/// Services, scheduled tasks and app removal: their own steps, after Run Cleaner (#19).
fn not_yet(what: &str) -> SysError {
    SysError::new(ErrorKind::Unsupported, format!("{what}: not supported yet"))
}

/// A target that isn't there, for a method that needs it.
fn not_found(what: &str) -> SysError {
    SysError::new(ErrorKind::NotFound, format!("{what} isn't there"))
}

/// How [`System::folder_is_empty`] opens a folder: to list it, every share mode.
const LISTING: Relative<'static> = Relative {
    access: windows_sys::Win32::Storage::FileSystem::FILE_LIST_DIRECTORY
        | windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES,
    share: super::SHARE_ALL,
    options: 0,
    disposition: windows_sys::Wdk::Storage::FileSystem::FILE_OPEN,
    attributes: 0,
    sd: None,
};

/// How a file or folder's security descriptor is read, never waiting for a program that holds a
/// lock on it (an oplock): it is in use then.
const READING_RULE: Relative<'static> = Relative {
    access: windows_sys::Win32::Storage::FileSystem::READ_CONTROL
        | windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES,
    options: windows_sys::Wdk::Storage::FileSystem::FILE_COMPLETE_IF_OPLOCKED,
    ..LISTING
};

/// How a file or folder's security descriptor is set.
const SETTING_RULE: Relative<'static> = Relative {
    access: READING_RULE.access
        | windows_sys::Win32::Storage::FileSystem::WRITE_DAC
        | windows_sys::Win32::Storage::FileSystem::WRITE_OWNER,
    ..LISTING
};

/// How a file or folder is opened to be moved: to rename it (`DELETE`). Others may keep it open
/// only if they let it be renamed.
const MOVING: Relative<'static> = Relative {
    access: windows_sys::Win32::Storage::FileSystem::DELETE
        | windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES,
    ..LISTING
};

/// How a file is opened to be read (a copy made of it).
const READING_DATA: Relative<'static> = Relative {
    access: windows_sys::Win32::Storage::FileSystem::FILE_READ_DATA
        | windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES,
    options: windows_sys::Wdk::Storage::FileSystem::FILE_NON_DIRECTORY_FILE,
    ..LISTING
};

/// How a file is opened to be emptied or written back: its data and its times.
const WRITING_DATA: Relative<'static> = Relative {
    access: windows_sys::Win32::Storage::FileSystem::FILE_WRITE_DATA
        | windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES
        | windows_sys::Win32::Storage::FileSystem::FILE_WRITE_ATTRIBUTES,
    options: windows_sys::Wdk::Storage::FileSystem::FILE_NON_DIRECTORY_FILE,
    ..LISTING
};

/// The same, with no other program able to write meanwhile: in use when one has it open for that.
const WRITING_ALONE: Relative<'static> = Relative {
    share: windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ
        | windows_sys::Win32::Storage::FileSystem::FILE_SHARE_DELETE,
    ..WRITING_DATA
};

/// How a copy is made: a new file (never one that is there), written by this handle alone, with
/// the security its folder passes on; held to be deleted again if the copy fails.
const NEW_FILE: Relative<'static> = Relative {
    access: windows_sys::Win32::Storage::FileSystem::FILE_GENERIC_WRITE
        | windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES
        | windows_sys::Win32::Storage::FileSystem::DELETE,
    share: 0,
    options: windows_sys::Wdk::Storage::FileSystem::FILE_NON_DIRECTORY_FILE,
    disposition: windows_sys::Wdk::Storage::FileSystem::FILE_CREATE,
    attributes: windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL,
    sd: None,
};

/// The attributes a copy keeps (the ones `FileBasicInfo` can set).
const COPIED_ATTRIBUTES: u32 = {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NOT_CONTENT_INDEXED,
        FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_SYSTEM,
        FILE_ATTRIBUTE_TEMPORARY,
    };
    FILE_ATTRIBUTE_ARCHIVE
        | FILE_ATTRIBUTE_HIDDEN
        | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED
        | FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_READONLY
        | FILE_ATTRIBUTE_SYSTEM
        | FILE_ATTRIBUTE_TEMPORARY
};

/// The file at `parts`, reached as [`reach`] reaches it and opened as `how` says (for a plain
/// file only, `FILE_NON_DIRECTORY_FILE`): a folder there is [`ErrorKind::Invalid`] (Windows
/// answers it as access denied).
fn reach_file(parts: &Parts, how: &Relative<'_>) -> SysResult<OwnedHandle> {
    reach(parts, how).map_err(|e| {
        let folder = e.kind == ErrorKind::AccessDenied
            && reach(parts, &STEP).is_ok_and(|h| kind_of(&h).ok() == Some(Kind::Folder));
        if folder {
            invalid("a folder, not a file")
        } else {
            e
        }
    })
}

/// What the entry open as `h` is.
fn kind_of(h: &OwnedHandle) -> SysResult<Kind> {
    super::entry_kind(h).map_err(|e| io_error(&e, "it couldn't be read"))
}

/// The entry open as `h` must be a plain file: a folder is [`ErrorKind::Invalid`], a link
/// [`ErrorKind::Changed`].
fn plain_file(h: &OwnedHandle) -> SysResult<()> {
    match kind_of(h)? {
        Kind::File => Ok(()),
        Kind::Folder => Err(invalid("a folder, not a file")),
        Kind::Link => Err(changed("a link, not a file")),
    }
}

/// Whether `inner`'s parts start with `outer`'s (or are them), compared as Windows compares
/// names: without case.
fn within(inner: &Parts, outer: &Parts) -> bool {
    let same = |a: &OsStr, b: &OsStr| fold(Path::new(a)) == fold(Path::new(b));
    same(inner.root.as_os_str(), outer.root.as_os_str())
        && inner.names.len() >= outer.names.len()
        && inner
            .names
            .iter()
            .zip(&outer.names)
            .all(|(a, b)| same(a, b))
}

/// The folder `path` checked by `rules` as the engine's is ([`secure_walk`]): it and those above it
/// open, held while the handles live.
pub(super) fn secure_folder(path: &Path, rules: &Rules) -> Result<Vec<OwnedHandle>, NotSecure> {
    secure_walk(&Parts::of(path)?, rules)
}

/// The folder the checks start at (`%ProgramData%`) and those above it, checked and held as
/// [`secure_walk`] does, before anything is made in it: in a link, what is made would be where the link
/// leads. The last handle is its own.
pub(super) fn secure_top(rules: &Rules) -> Result<Vec<OwnedHandle>, NotSecure> {
    let top = Parts::of(&rules.top()?)?;
    if top.names.is_empty() {
        let why = "%ProgramData% is a drive, not a folder";
        return Err(NotSecure::Above(why.to_owned()));
    }
    walk_checked(&top, &top, rules)
}

/// A new folder `name` in the folder open as `top` ([`secure_top`]), made with its rule in the same call; whatever has the name
/// already is [`ErrorKind::AlreadyExists`].
pub(super) fn make_new(top: &OwnedHandle, name: &str, rules: &Rules) -> SysResult<()> {
    let what = "the folder couldn't be made";
    let rule = super::Descriptor::of(&rules.make).map_err(|e| io_error(&e, what))?;
    super::open_beneath(top, OsStr::new(name), Some(&rule))
        .map(drop)
        .map_err(|e| io_error(&e, what))
}

/// What was written in the key `key` put on the disk now: Windows does it by itself only some seconds
/// later, and a power cut before that takes it back.
pub(super) fn flush_key(key: &RegKey) -> SysResult<()> {
    use windows_sys::Win32::System::Registry::{KEY_QUERY_VALUE, RegFlushKey};
    let h = open_key(key, KEY_QUERY_VALUE)?.ok_or_else(|| not_found("the key"))?;
    // SAFETY: an open key with KEY_QUERY_VALUE, as the call needs.
    match unsafe { RegFlushKey(h.0) } {
        0 => Ok(()),
        r => Err(win_error(r, "the key couldn't be put on the disk")),
    }
}

/// The accounts the rule of the folder at `path` names, sorted.
#[cfg(test)]
pub(super) fn sids_in_rule(path: &Path) -> Vec<String> {
    let h = super::open_dir(path, false).unwrap();
    let dacl = read_rule(&h).unwrap().dacl.expect("a rule");
    let mut sids: Vec<String> = dacl.into_iter().map(|ace| ace.sid).collect();
    sids.sort();
    sids.dedup();
    sids
}

/// Why [`secure_walk`] doesn't take a folder. Only the first is a judgement of the folder: the others
/// may be over at the next start, and are no reason to give up what is in it.
#[derive(Debug)]
pub(super) enum NotSecure {
    /// Looked at: another program made it or can change it, or something in it.
    Unsafe(String),
    /// What is above it was judged so, or it isn't in the one place it may be in.
    Above(String),
    /// Windows refused the look (access denied).
    Refused(SysError),
    /// It can't be told: in use, a drive that fails.
    Unknown(SysError),
}

impl From<SysError> for NotSecure {
    fn from(e: SysError) -> NotSecure {
        match e.kind {
            ErrorKind::AccessDenied => NotSecure::Refused(e),
            _ => NotSecure::Unknown(e),
        }
    }
}

impl From<NotSecure> for SysError {
    fn from(why: NotSecure) -> SysError {
        match why {
            NotSecure::Unsafe(why) | NotSecure::Above(why) => {
                SysError::new(ErrorKind::AccessDenied, why)
            }
            NotSecure::Refused(e) | NotSecure::Unknown(e) => e,
        }
    }
}

impl std::fmt::Display for NotSecure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NotSecure::Unsafe(why) | NotSecure::Above(why) => f.write_str(why),
            NotSecure::Refused(e) | NotSecure::Unknown(e) => e.fmt(f),
        }
    }
}

/// The engine's folder and the ones above it walked, checked and made as
/// [`System::secure_dir`] says; the handles to hold.
fn secure_walk(parts: &Parts, rules: &Rules) -> Result<Vec<OwnedHandle>, NotSecure> {
    let top = Parts::of(&rules.top()?)?;
    if top.names.is_empty() || !within(parts, &top) || parts.names.len() == top.names.len() {
        let why = "the engine's folder must be inside the folder kept for it";
        return Err(NotSecure::Above(why.to_owned()));
    }
    let held = walk_checked(parts, &top, rules)?;
    if let Some(folder) = held.last() {
        check_inside(folder, parts, rules)?;
    }
    Ok(held)
}

/// [`secure_walk`]'s way down to `parts`, which is `top` or in it: each folder on it from `top` on
/// judged, one missing below `top` made. The handles to hold, the last one its own.
fn walk_checked(parts: &Parts, top: &Parts, rules: &Rules) -> Result<Vec<OwnedHandle>, NotSecure> {
    use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, ERROR_FILE_NOT_FOUND};
    let make = super::Descriptor::of(&rules.make)
        .map_err(|e| io_error(&e, "the new folder's access rule isn't valid"))?;
    let mut held = Vec::new();
    let mut here = open_root(&parts.root)?;
    for (i, name) in parts.names.iter().enumerate() {
        let depth = i + 1;
        let where_ = parts.joined(depth);
        let judged = match depth > top.names.len() {
            true => NotSecure::Unsafe,
            false => NotSecure::Above,
        };
        let opened = super::open_beneath(&here, name, None);
        let next = match opened {
            Ok(h) => h,
            Err(e)
                if depth > top.names.len()
                    && e.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) =>
            {
                match super::open_beneath(&here, name, Some(&make)) {
                    Ok(h) => h,
                    // Made by another program at the same moment: judged as if it had been there.
                    Err(e) if e.raw_os_error() == Some(ERROR_ALREADY_EXISTS as i32) => {
                        super::open_beneath(&here, name, None)
                            .map_err(|e| io_error(&e, "the engine's folder couldn't be opened"))?
                    }
                    Err(e) => {
                        return Err(io_error(&e, "the engine's folder couldn't be made").into());
                    }
                }
            }
            Err(e) => {
                let what = "a folder on the engine folder's way couldn't be opened";
                return Err(io_error(&e, what).into());
            }
        };
        match kind_of(&next)? {
            Kind::Folder => {}
            Kind::Link => {
                return Err(judged(format!(
                    "{}: a link (junction, symbolic link or mount point) on the engine folder's way",
                    where_.display()
                )));
            }
            Kind::File => {
                return Err(judged(format!(
                    "{}: a file, not a folder",
                    where_.display()
                )));
            }
        }
        if depth >= top.names.len() {
            let rule = read_rule(&next)?;
            let refused = if depth == top.names.len() {
                refusal(&rule, &rules.trusted, AT_TOP, false)
            } else {
                refusal(&rule, &rules.trusted, BELOW_TOP, true)
            };
            if let Some(why) = refused {
                return Err(judged(format!("{}: {why}", where_.display())));
            }
        }
        held.push(
            next.try_clone()
                .map_err(|e| io_error(&e, "a folder's handle couldn't be copied"))?,
        );
        here = next;
    }
    Ok(held)
}

/// What is directly in the engine's folder (open as `h`, to list) judged as
/// [`System::secure_dir`] says: no link; each file or folder that doesn't only inherit its rule
/// (a protected one, or an entry of its own) owned by a trusted account and letting no one else
/// change it. What is deeper is the engine's own (held items, which keep their rule while held,
/// inside folders only administrators can change).
fn check_inside(h: &OwnedHandle, parts: &Parts, rules: &Rules) -> Result<(), NotSecure> {
    for name in list(h)? {
        let where_ = parts.joined(parts.names.len()).join(&name);
        let child = open_in(h, &name, &READING_RULE)?;
        let kind = kind_of(&child)?;
        if kind == Kind::Link {
            return Err(NotSecure::Unsafe(format!(
                "{}: a link (junction, symbolic link or mount point) in the engine's folder",
                where_.display()
            )));
        }
        let rule = read_rule(&child)?;
        let own = rule.protected
            || rule
                .dacl
                .as_ref()
                .is_none_or(|d| d.iter().any(|a| a.flags & INHERITED == 0));
        if own && let Some(why) = refusal(&rule, &rules.trusted, BELOW_TOP, kind == Kind::Folder) {
            return Err(NotSecure::Unsafe(format!("{}: {why}", where_.display())));
        }
    }
    Ok(())
}

/// The entry at `parts`, opened by its text (every share mode, attributes only), a link at it
/// followed only when `follow`; none when it is missing.
fn open_present(parts: &Parts, follow: bool) -> SysResult<Option<OwnedHandle>> {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    match super::open_path(
        &parts.verbatim(),
        windows_sys::Win32::Storage::FileSystem::FILE_READ_ATTRIBUTES,
        super::SHARE_ALL,
        follow,
    ) {
        Ok(h) => Ok(Some(h)),
        Err(e)
            if [ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND]
                .iter()
                .any(|&c| e.raw_os_error() == Some(c as i32)) =>
        {
            Ok(None)
        }
        Err(e) => Err(io_error(&e, "it couldn't be opened")),
    }
}

/// A registry key's names, the hive's own key refused ([`ErrorKind::Invalid`]).
fn key_names(key: &RegKey) -> SysResult<Vec<&str>> {
    let names: Vec<&str> = key.path.split('\\').filter(|p| !p.is_empty()).collect();
    if names.is_empty() {
        return Err(invalid("a hive's own key"));
    }
    Ok(names)
}

/// [`System::raised`], from what Windows says of this process. `all_admins`: every program of its
/// account is an administrator's ([`super::admin_without_split_token`]).
fn raised(elevated: Option<bool>, all_admins: bool) -> bool {
    elevated != Some(false) && !all_admins
}

#[cfg(test)]
impl Win32System {
    /// A key and everything under it removed, whatever is in it: the tests' own keys.
    pub(in crate::win32) fn reg_delete_key(&mut self, key: &RegKey) -> SysResult<()> {
        use windows_sys::Win32::Storage::FileSystem::DELETE;
        use windows_sys::Win32::System::Registry::KEY_ENUMERATE_SUB_KEYS;
        key_names(key)?;
        let h =
            open_key(key, DELETE | KEY_ENUMERATE_SUB_KEYS)?.ok_or_else(|| not_found("the key"))?;
        delete_key_tree(&h, view_flag(key.view))
    }
}

impl System for Win32System {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }

    fn user_sid(&self) -> SysResult<String> {
        super::user_sid()
            .ok_or_else(|| SysError::new(ErrorKind::Other, "the account's SID couldn't be read"))
    }

    fn two_registry_views(&self) -> SysResult<bool> {
        two_registry_views()
    }

    // ---- Registry ----

    fn reg_value(&self, key: &RegKey, name: &str) -> SysResult<Option<RegValue>> {
        match open_key(key, 0)? {
            Some(h) => query_value(&h, name),
            None => Ok(None),
        }
    }

    fn reg_link_on_path(&self, key: &RegKey) -> SysResult<bool> {
        Ok(matches!(walk_key(key, 0)?, KeyWalk::Link))
    }

    fn reg_key(&self, key: &RegKey) -> SysResult<Option<KeyInfo>> {
        match open_key(key, 0)? {
            Some(h) => Ok(Some(key_info(&h)?.1)),
            None => Ok(None),
        }
    }

    fn reg_set_value(&mut self, key: &RegKey, name: &str, value: &RegValue) -> SysResult<()> {
        use windows_sys::Win32::System::Registry::KEY_SET_VALUE;
        let (h, _) = create_key(key, (KEY_SET_VALUE, 0), &NewKey::default())?;
        set_value(&h, name, value)
    }

    fn reg_delete_value(&mut self, key: &RegKey, name: &str) -> SysResult<()> {
        use windows_sys::Win32::System::Registry::{KEY_SET_VALUE, RegDeleteValueW};
        let h = open_key(key, KEY_SET_VALUE)?.ok_or_else(|| not_found("the key"))?;
        let wide = reg_name(name)?;
        // SAFETY: an open key with KEY_SET_VALUE, a NUL-terminated name.
        let r = unsafe { RegDeleteValueW(h.0, wide.as_ptr()) };
        if r != 0 {
            return Err(win_error(r, "the value couldn't be removed"));
        }
        Ok(())
    }

    fn reg_delete_empty_key(&mut self, key: &RegKey) -> SysResult<()> {
        use windows_sys::Win32::Storage::FileSystem::DELETE;
        key_names(key)?;
        let h = open_key(key, DELETE)?.ok_or_else(|| not_found("the key"))?;
        let (_, info) = key_info(&h)?;
        if info.values > 0 || info.subkeys > 0 {
            return Err(SysError::new(
                ErrorKind::AlreadyExists,
                "the key isn't empty",
            ));
        }
        delete_key_handle(&h)
    }

    fn reg_export_key(&self, key: &RegKey) -> SysResult<Option<RegTree>> {
        use windows_sys::Win32::System::Registry::KEY_READ;
        let given = key_names(key)?
            .last()
            .copied()
            .unwrap_or_default()
            .to_owned();
        let Some(h) = open_key(key, KEY_READ)? else {
            return Ok(None);
        };
        let name = stored_name(&h, &given);
        export_tree(&h, name, view_flag(key.view)).map(Some)
    }

    fn reg_can_make(&self, key: &RegKey, tree: &RegTree) -> SysResult<bool> {
        use windows_sys::Win32::System::Registry::KEY_CREATE_SUB_KEY;
        let Some(above) = key.parent() else {
            return Ok(false);
        };
        // Only opened: nothing is made there.
        match open_key(&above, KEY_CREATE_SUB_KEY) {
            Ok(Some(_)) => Maker::this_program()?.could_make(tree),
            Ok(None) => Ok(false),
            Err(e) if e.kind == ErrorKind::AccessDenied => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn reg_delete_key_as(&mut self, key: &RegKey, saved: &RegTree) -> SysResult<()> {
        use windows_sys::Win32::Storage::FileSystem::DELETE;
        use windows_sys::Win32::System::Registry::{KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE};
        key_names(key)?;
        let rights = DELETE | KEY_ENUMERATE_SUB_KEYS | KEY_QUERY_VALUE;
        let h = open_key(key, rights)?.ok_or_else(|| not_found("the key"))?;
        delete_key_as(&h, view_flag(key.view), saved, &mut false)
    }

    fn reg_import_key(&mut self, key: &RegKey, tree: &RegTree, must_make: bool) -> SysResult<()> {
        let sd = tree
            .security
            .as_deref()
            .map(super::Descriptor::of)
            .transpose()
            .map_err(|e| io_error(&e, "a security descriptor that isn't valid"))?;
        let new = NewKey {
            class: tree.class.as_deref(),
            volatile: tree.volatile,
            sd: sd.as_ref(),
        };
        let (h, made) = create_key(key, IMPORT_RIGHTS, &new)?;
        if must_make && !made {
            let why = "a key was made there since";
            return Err(SysError::new(ErrorKind::AlreadyExists, why));
        }
        let reopen = |access: u32| open_key(key, access)?.ok_or_else(|| changed("the key is gone"));
        import_tree(&h, (made, must_make), tree, view_flag(key.view), &reopen)
    }

    fn reg_flush(&mut self, key: &RegKey) -> SysResult<()> {
        // A key above it is in the same hive: the first one found is at the latest the hive's own.
        let mut at = key.clone();
        loop {
            match flush_key(&at) {
                Err(e) if e.kind == ErrorKind::NotFound => match at.path.rfind('\\') {
                    Some(end) => at.path.truncate(end),
                    None => return Err(e),
                },
                done => return done,
            }
        }
    }

    // ---- Files and folders ----

    fn own_dir(&mut self, path: &Path) -> SysResult<()> {
        // The same walk, but the account is trusted too, and it starts in its profile: its other
        // programs can change what is there anyway, other people can't.
        let sid = self.user_sid()?;
        let rules = Rules {
            top: Some(match &self.person_top {
                Some(top) => top.clone(),
                None => local_app_data()?,
            }),
            make: format!("O:{sid}D:P(A;OICI;FA;;;{sid})(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)"),
            trusted: vec![sid],
        };
        let held = secure_walk(&Parts::of(path)?, &rules)?;
        self.held.extend(held);
        Ok(())
    }

    fn raised(&self) -> SysResult<bool> {
        Ok(raised(
            super::is_elevated(),
            super::admin_without_split_token(),
        ))
    }

    fn secure_dir(&mut self, path: &Path) -> SysResult<()> {
        let parts = Parts::of(path)?;
        let held = secure_walk(&parts, &self.rules)?;
        self.held.extend(held);
        Ok(())
    }

    fn path_info(&self, path: &Path) -> SysResult<Option<PathInfo>> {
        let parts = Parts::of(path)?;
        let Some(h) = open_present(&parts, false)? else {
            return Ok(None);
        };
        Ok(Some(path_info_of(&by_handle(&h)?)))
    }

    fn canonical_path(&self, path: &Path) -> SysResult<PathBuf> {
        let parts = Parts::of(path)?;
        let h = open_present(&parts, true)?.ok_or_else(|| {
            not_found("the path").with_code(i64::from(
                windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND,
            ))
        })?;
        super::final_path(&h).map_err(|e| io_error(&e, "its final path couldn't be read"))
    }

    fn file_id(&self, path: &Path) -> SysResult<Option<FileId>> {
        let parts = Parts::of(path)?;
        match open_present(&parts, false)? {
            Some(h) => identity(&h),
            None => Ok(None),
        }
    }

    fn link_on_path(&self, path: &Path) -> SysResult<Option<PathBuf>> {
        let parts = Parts::of(path)?;
        let mut here = open_root(&parts.root)?;
        for (i, name) in parts.names.iter().enumerate() {
            let next = match open_in(&here, name, &STEP) {
                Ok(h) => h,
                Err(e) if e.kind == ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(e),
            };
            match kind_of(&next)? {
                Kind::Link => return Ok(Some(parts.joined(i + 1))),
                Kind::File => return Ok(None),
                Kind::Folder => here = next,
            }
        }
        Ok(None)
    }

    fn folder_is_empty(&self, path: &Path, expected: FileId) -> SysResult<bool> {
        let parts = Parts::of(path)?;
        let h = reach(&parts, &LISTING)?;
        verify(&h, &parts, expected, false)?;
        match kind_of(&h)? {
            Kind::Folder => Ok(list(&h)?.is_empty()),
            Kind::File => Err(invalid("a file, not a folder")),
            Kind::Link => Err(changed("a link, not a folder")),
        }
    }

    fn file_security(&self, path: &Path, expected: FileId) -> SysResult<String> {
        let parts = Parts::of(path)?;
        let h = reach(&parts, &READING_RULE)?;
        verify(&h, &parts, expected, false)?;
        file_sddl(&h)
    }

    fn set_file_security(&mut self, path: &Path, expected: FileId, sddl: &str) -> SysResult<()> {
        let parts = Parts::of(path)?;
        let h = reach(&parts, &SETTING_RULE)?;
        verify(&h, &parts, expected, false)?;
        set_file_sddl(&h, sddl)
    }

    fn has_held_security(&self, path: &Path, expected: FileId) -> SysResult<bool> {
        let held = super::Descriptor::of(mcl_changes::HELD_SECURITY)
            .map_err(|e| io_error(&e, "the holding area's rule couldn't be read"))?;
        // SAFETY: the descriptor just made, alive for the call.
        let held = unsafe { sddl_of(held.0) }?;
        Ok(self.file_security(path, expected)? == held)
    }

    fn look(&self, path: &Path) -> SysResult<Option<OnDisk>> {
        take::look(path)
    }

    fn take_file(
        &mut self,
        from: &Path,
        to: &Path,
        seen: &OnDisk,
        security: Option<&str>,
        into: FileId,
        lock: Option<&str>,
        database: bool,
    ) -> SysResult<Taken> {
        take::take_file(from, to, seen, security, into, lock, database)
    }

    fn move_path(
        &mut self,
        from: &Path,
        to: &Path,
        expected: FileId,
        into: FileId,
    ) -> SysResult<()> {
        let (from, to) = (Parts::of(from)?, Parts::of(to)?);
        if fold(&from.root) != fold(&to.root) {
            return Err(SysError::new(
                ErrorKind::Unsupported,
                "a move to another volume",
            ));
        }
        let name = to.name().ok_or_else(|| invalid("a drive's own folder"))?;
        let h = reach(&from, &MOVING)?;
        verify(&h, &from, expected, false)?;
        let (folder, made) = destination(&to, Some(into))?;
        match rename_into(&h, &folder, name) {
            Ok(()) => Ok(()),
            Err(e) => {
                drop(folder);
                made.undo();
                Err(e)
            }
        }
    }

    fn delete_tree(&mut self, path: &Path, expected: FileId) -> SysResult<u64> {
        let parts = Parts::of(path)?;
        let (h, kind) = open_doomed(|how| reach(&parts, how))?;
        verify(&h, &parts, expected, false)?;
        let mut freed = room_of(&h, kind);
        if kind == Kind::Folder {
            freed += delete_in(&h)?;
        }
        mark_deleted(&h)?;
        Ok(freed)
    }

    fn delete_empty_folder(&mut self, path: &Path, expected: FileId) -> SysResult<()> {
        use windows_sys::Win32::Foundation::ERROR_DIR_NOT_EMPTY;
        let parts = Parts::of(path)?;
        let (h, kind) = open_doomed(|how| reach(&parts, how))?;
        verify(&h, &parts, expected, false)?;
        if kind != Kind::Folder {
            return Err(invalid("not a folder"));
        }
        // Windows itself refuses while anything is in it.
        mark_deleted(&h).map_err(|e| match e.code {
            Some(code) if code == i64::from(ERROR_DIR_NOT_EMPTY) => SysError {
                kind: ErrorKind::AlreadyExists,
                ..e
            },
            _ => e,
        })
    }

    fn copy_file(&mut self, from: &Path, to: &Path, expected: FileId) -> SysResult<()> {
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
        let (from, to) = (Parts::of(from)?, Parts::of(to)?);
        let name = to.name().ok_or_else(|| invalid("a drive's own folder"))?;
        let source = reach_file(&from, &READING_DATA)?;
        let info = verify(&source, &from, expected, false)?;
        plain_file(&source)?;
        let (folder, made) = destination(&to, None)?;
        let copy = match open_in(&folder, name, &NEW_FILE) {
            Ok(h) => h,
            Err(e) => {
                drop(folder);
                made.undo();
                return Err(e);
            }
        };
        let attributes = info.dwFileAttributes & COPIED_ATTRIBUTES;
        let written = copy_content(&source, &copy).and_then(|_| {
            set_basic(
                &copy,
                Basic {
                    created: time(info.ftCreationTime),
                    accessed: time(info.ftLastAccessTime),
                    written: time(info.ftLastWriteTime),
                    attributes: if attributes == 0 {
                        FILE_ATTRIBUTE_NORMAL
                    } else {
                        attributes
                    },
                },
            )
        });
        if let Err(e) = written {
            let _ = mark_deleted(&copy);
            drop(copy);
            drop(folder);
            made.undo();
            return Err(e);
        }
        Ok(())
    }

    fn truncate_file(&mut self, path: &Path, expected: FileId, copied: &PathInfo) -> SysResult<()> {
        let parts = Parts::of(path)?;
        let h = match reach_file(&parts, &WRITING_ALONE) {
            // A log its program has open: emptied under it.
            Err(e) if e.kind == ErrorKind::InUse => reach_file(&parts, &WRITING_DATA)?,
            h => h?,
        };
        let info = verify(&h, &parts, expected, true)?;
        plain_file(&h)?;
        if path_info_of(&info) != *copied {
            return Err(changed("written since its copy was made"));
        }
        let file = std::fs::File::from(
            h.try_clone()
                .map_err(|e| io_error(&e, "its handle couldn't be copied"))?,
        );
        file.set_len(0)
            .map_err(|e| io_error(&e, "it couldn't be emptied"))
    }

    fn write_back(
        &mut self,
        from: &Path,
        to: &Path,
        expected: FileId,
        empty: bool,
    ) -> SysResult<()> {
        let (from, to) = (Parts::of(from)?, Parts::of(to)?);
        let copy = reach_file(&from, &READING_DATA)?;
        plain_file(&copy)?;
        let kept = by_handle(&copy)?;
        let h = reach_file(&to, &WRITING_ALONE)?;
        let now = verify(&h, &to, expected, true)?;
        plain_file(&h)?;
        if empty && path_info_of(&now).size != 0 {
            return Err(changed("written since it was emptied"));
        }
        copy_content(&copy, &h)?;
        set_basic(
            &h,
            Basic {
                written: time(kept.ftLastWriteTime),
                ..Basic::default()
            },
        )
    }

    // ---- Services, scheduled tasks, apps: their own steps, after Run Cleaner (#19) ----

    fn service_start(&self, _service: &str) -> SysResult<Option<StartType>> {
        Err(not_yet("services"))
    }

    fn set_service_start(&mut self, _service: &str, _start: StartType) -> SysResult<()> {
        Err(not_yet("services"))
    }

    fn task_enabled(&self, _task: &str) -> SysResult<Option<bool>> {
        Err(not_yet("scheduled tasks"))
    }

    fn set_task_enabled(&mut self, _task: &str, _enabled: bool) -> SysResult<()> {
        Err(not_yet("scheduled tasks"))
    }

    fn package(&self, package: &PackageId) -> SysResult<Option<PackageInfo>> {
        match package.kind {
            PackageKind::Store => removal::installed(&package.id),
            PackageKind::Provisioned | PackageKind::Desktop => Err(not_yet("such apps")),
        }
    }

    fn packages(&self, packages: &[PackageId]) -> Vec<SysResult<Option<PackageInfo>>> {
        let store = |p: &&PackageId| p.kind == PackageKind::Store;
        let names: Vec<&str> = packages.iter().filter(store).map(|p| &*p.id).collect();
        let mut read = removal::installed_all(&names).into_iter();
        let of = |p: &PackageId| match p.kind {
            PackageKind::Store => read.next().expect("one answer for each"),
            _ => self.package(p),
        };
        packages.iter().map(of).collect()
    }

    fn remove_package(&mut self, package: &PackageId) -> SysResult<()> {
        match package.kind {
            PackageKind::Store => removal::remove(&package.id),
            PackageKind::Provisioned | PackageKind::Desktop => Err(not_yet("such apps")),
        }
    }

    fn has_app(&self, family: &str) -> SysResult<bool> {
        removal::has(family)
    }

    fn app_at_work(&self, package: &PackageId) -> SysResult<bool> {
        removal::at_work(&package.id)
    }

    fn app_kept(&self, family: &str) -> SysResult<bool> {
        removal::kept(family)
    }

    fn register_app(&mut self, family: &str) -> SysResult<()> {
        removal::register(family)
    }

    // ---- Restore points ----

    fn create_restore_point(
        &mut self,
        description: &str,
        progress: &RunProgress,
    ) -> RestorePointResult {
        let program = self.helper.clone().ok_or_else(|| {
            SysError::new(ErrorKind::Other, "the restore point helper isn't known")
        })?;
        // The description as the helper takes it: cut to its length, never refused for it.
        let mut text: String = description.replace('\0', " ");
        while !restore_point_text_ok(&text) {
            if text.is_empty() {
                text = "Mister Cleaner".to_owned();
            } else {
                text.pop();
            }
        }
        asked_for(
            &text,
            &|| start_helper(&program, &text),
            &|stop| restore_points(stop),
            &Waits {
                before: LISTED_BEFORE,
                helper: HELPER_TIME,
                listed: RESTORE_POINT_LISTED,
                pause: PAUSE,
            },
            progress,
        )
    }
}

/// How long the app waits for each step of a restore point (tests have their own).
struct Waits {
    /// For the list from before.
    before: std::time::Duration,
    /// For the helper's answer.
    helper: std::time::Duration,
    /// For the point in the list.
    listed: std::time::Duration,
    /// Between two looks at the list.
    pause: std::time::Duration,
}

/// System Restore's list, read by the app; its argument says when to give up.
type List<'a> = &'a dyn Fn(&dyn Fn() -> bool) -> Result<Vec<Point>, mcl_sysinfo::os::WmiError>;

/// A restore point for `text`, asked of the helper `start` starts and looked for in what `list`
/// gives.
fn asked_for(
    text: &str,
    start: &dyn Fn() -> SysResult<Started>,
    list: List<'_>,
    waits: &Waits,
    progress: &RunProgress,
) -> RestorePointResult {
    use windows_sys::Win32::Foundation::ERROR_SERVICE_DISABLED;
    progress.at(RunStage::Asking);
    let stop = || progress.is_cancelled();
    let gone = |point: CancelledPoint| {
        tracing::info!("restore point: cancelled; {point}");
        Err(NoRestorePoint::Cancelled(point))
    };
    let pause = || progress.pause(waits.pause);
    let mut reads = Reads::default();
    let started = std::time::Instant::now();
    let before = listed_before(&stop, || reads.read(|| list(&stop)), waits.before, pause);
    tracing::info!(
        "restore point: the list from before {} in {:.1?} ({} reads, {} timed out, longest {:.1?})",
        if before.is_ok() { "read" } else { "not read" },
        started.elapsed(),
        reads.count,
        reads.timed_out,
        reads.longest
    );
    if stop() {
        return gone(CancelledPoint::NotAsked);
    }
    let before = before?;
    // The helper stays while its point is looked for (see `restore_point_main`), and longer when
    // this returns without it.
    let started = std::time::Instant::now();
    let asked = start()
        .map_err(NoRestorePoint::from)
        .and_then(|started| ask_helper(started, &before, waits.helper, progress));
    tracing::info!(
        "restore point: the helper {} after {:.1?}",
        match &asked {
            Ok((answer, _)) => format!("answered \"{}\"", answer.line()),
            Err(NoRestorePoint::Failed(e)) => format!("failed ({})", e.log_form()),
            Err(NoRestorePoint::Cancelled(_)) => "was let go".to_owned(),
        },
        started.elapsed()
    );
    let (answer, mut run) = match asked {
        Err(NoRestorePoint::Cancelled(point)) => return gone(point),
        asked => asked?,
    };
    // Otherwise it made none, and ends.
    run.done = !matches!(answer, Helper::Begun { .. });
    let sequence = match answer {
        Helper::Missing => return Err(no_system_restore().into()),
        Helper::NotAsked if stop() => return gone(CancelledPoint::NotAsked),
        Helper::NotAsked => {
            return Err(SysError::new(ErrorKind::InUse, RESTORE_POINT_NO_TURN).into());
        }
        Helper::Refused(ERROR_SERVICE_DISABLED) => {
            return Err(SysError::new(ErrorKind::Disabled, "System Restore is off")
                .with_code(i64::from(ERROR_SERVICE_DISABLED))
                .into());
        }
        Helper::Refused(status) => {
            return Err(asked_error(status, "the restore point couldn't be made").into());
        }
        Helper::Begun { sequence, ended } if ended != 0 => {
            let what = format!("the restore point couldn't be finished (its number: {sequence})");
            return Err(asked_error(ended, &what).into());
        }
        Helper::Begun { sequence, .. } => sequence,
        Helper::Asking | Helper::Listed(_) | Helper::Removed(_) | Helper::Left { .. } => {
            return Err(SysError::new(
                ErrorKind::Other,
                "the restore point helper gave no answer it could be read by",
            )
            .into());
        }
    };
    // Made: listed now, not before, with this description.
    progress.at(RunStage::Listing);
    let mut reads = Reads::default();
    let started = std::time::Instant::now();
    let made = listed_in_time(
        &stop,
        &before,
        sequence,
        text,
        || reads.read(|| list(&stop)),
        waits.listed,
        pause,
    );
    tracing::info!(
        "restore point {sequence}: {} after a wait of {:.1?} ({} reads, {} timed out, longest {:.1?})",
        if made.is_ok() {
            "listed"
        } else {
            "not reported as made"
        },
        started.elapsed(),
        reads.count,
        reads.timed_out,
        reads.longest
    );
    // Windows' daily limit: it answered with an older one's number.
    let skipped = before.iter().any(|(b, _)| i64::from(*b) == sequence);
    run.done = made.is_ok();
    if made.is_err() && stop() {
        let sequence_said = u64::try_from(sequence).ok();
        return gone(if skipped {
            CancelledPoint::NotMade
        } else if run.cancel(&before) {
            CancelledPoint::BeingMade {
                sequence: sequence_said,
            }
        } else {
            CancelledPoint::Unknown {
                sequence: sequence_said,
            }
        });
    }
    Ok(made?)
}

/// System Restore's list from before a point is asked for, which the new one is told from: a read
/// that times out (a disk busy with something else) is tried again for up to `wait`, `pause`
/// between two; then, or for any other error, or as soon as `stop` says so, there is no list and no
/// point is asked for.
fn listed_before(
    stop: &dyn Fn() -> bool,
    mut listed: impl FnMut() -> Result<Vec<Point>, mcl_sysinfo::os::WmiError>,
    wait: std::time::Duration,
    mut pause: impl FnMut(),
) -> SysResult<Vec<Point>> {
    let looked = std::time::Instant::now();
    loop {
        match listed() {
            Err(mcl_sysinfo::os::WmiError::TimedOut) if looked.elapsed() < wait && !stop() => {
                pause()
            }
            got => return got.map_err(list_error),
        }
    }
}

/// The reads of System Restore's list in one wait, for the log.
#[derive(Debug, Default)]
struct Reads {
    count: u32,
    timed_out: u32,
    longest: std::time::Duration,
}

impl Reads {
    /// One read by `list`, counted.
    fn read(
        &mut self,
        list: impl FnOnce() -> Result<Vec<Point>, mcl_sysinfo::os::WmiError>,
    ) -> Result<Vec<Point>, mcl_sysinfo::os::WmiError> {
        let started = std::time::Instant::now();
        let got = list();
        self.count += 1;
        self.timed_out += u32::from(got == Err(mcl_sysinfo::os::WmiError::TimedOut));
        self.longest = self.longest.max(started.elapsed());
        got
    }
}

/// The point System Restore numbered `sequence` for `text`, looked for in its list (`listed`)
/// until it is there, new (not in `before`) and with that description, for up to `wait`,
/// `pause` between two looks. Windows 8 and later answer a second request in a day with the
/// number of a point already listed and make none: [`RESTORE_POINT_SKIPPED`]. A point made is
/// listed once its snapshot is done; one still not listed after `wait` is
/// [`RESTORE_POINT_NOT_LISTED`], never reported as made. A read of the list that times out counts
/// as not listed yet: the snapshot being made slows a slow disk, and one read has a much shorter
/// limit than the whole wait; one that times out as the wait ends gets one last look. Any other
/// error ends the wait, the point's number in it ([`numbered_list_error`]). Ends early, as not
/// listed, when `stop` says so.
fn listed_in_time(
    stop: &dyn Fn() -> bool,
    before: &[Point],
    sequence: i64,
    text: &str,
    mut listed: impl FnMut() -> Result<Vec<Point>, mcl_sysinfo::os::WmiError>,
    wait: std::time::Duration,
    mut pause: impl FnMut(),
) -> SysResult<RestorePoint> {
    if cancel::looks_older(before, sequence) {
        return Err(SysError::new(ErrorKind::Other, RESTORE_POINT_SKIPPED));
    }
    let new = |n: u32| i64::from(n) == sequence && !before.iter().any(|(b, _)| *b == n);
    let looked = std::time::Instant::now();
    let mut last = false;
    loop {
        let (list, timed_out) = match listed() {
            Ok(list) => (list, false),
            Err(mcl_sysinfo::os::WmiError::TimedOut) => (Vec::new(), true),
            Err(e) => return Err(numbered_list_error(sequence, e)),
        };
        if list.iter().any(|(n, t)| new(*n) && t == text) {
            return Ok(RestorePoint {
                sequence: sequence as u64,
            });
        }
        if last || stop() || (looked.elapsed() >= wait && !timed_out) {
            return Err(SysError::new(
                ErrorKind::Other,
                format!("{RESTORE_POINT_NOT_LISTED} (its number: {sequence})"),
            ));
        }
        last = looked.elapsed() >= wait;
        pause();
    }
}

/// `status` of a point Windows was asked for: never [`ErrorKind::InUse`], which says it wasn't.
fn asked_error(status: u32, what: &str) -> SysError {
    let mut error = win_error(status, what);
    if error.kind == ErrorKind::InUse {
        error.kind = ErrorKind::Other;
    }
    error
}

/// What a restore point Windows wasn't asked for is reported with, when the helper didn't get its
/// turn.
pub const RESTORE_POINT_NO_TURN: &str = "an earlier restore point may not be finished yet";

/// What a restore point Windows didn't make (its daily limit: it answered with the number of a
/// point already listed) is reported with.
pub const RESTORE_POINT_SKIPPED: &str = "restore point skipped: Windows allows one a day";

/// What a restore point Windows numbered but didn't list in time is reported with, its number
/// after it (Windows 7 has no daily limit; a slow disk may take minutes).
pub const RESTORE_POINT_NOT_LISTED: &str = "Windows didn't list the restore point in time";

/// How long a restore point Windows made is waited for in its list, at most, once the helper has
/// answered: the wait ends as soon as the point is there. In test machines on a slow disk it took
/// up to 79 seconds (Windows 10), after up to nine minutes in the helper; the rest is room for
/// slower ones.
const RESTORE_POINT_LISTED: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// How long the list from before a point is tried again for while its reads time out.
const LISTED_BEFORE: std::time::Duration = std::time::Duration::from_secs(60);

/// The longest a read of the list takes.
const SLOW_READ: std::time::Duration = super::wmi::LIMIT;

// The helper outlasts the wait for its point: the wait, the read running as it ends and one last
// look (see `listed_in_time`).
const _: () =
    assert!(HELPER_LINGER.as_secs() > RESTORE_POINT_LISTED.as_secs() + 2 * SLOW_READ.as_secs());

#[cfg(test)]
pub(super) mod tests;
