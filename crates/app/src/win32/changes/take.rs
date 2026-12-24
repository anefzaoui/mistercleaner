//! A file to clean, looked at and taken by one handle (Run Cleaner, #19): the Windows side of
//! [`System::look`] and [`System::take_file`], whose contract is the trait's documentation.

use std::sync::OnceLock;

use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_WRITE_DATA,
    READ_CONTROL, WRITE_DAC, WRITE_OWNER,
};

use super::*;
use mcl_changes::{EntryKind, OnDisk, Taken};
use mcl_cleaners::sets::{HEAD, Head, starts_like_a_database};

/// How a file is opened alone: no sharing at all, so the open fails when anyone has it open,
/// whatever they share, and never waiting for a program that holds a lock on it (an oplock).
/// Asking to read and write (neither is done) also finds a running program or a loaded library,
/// which Windows lets be opened for deletion only.
const ALONE: Relative<'static> = Relative {
    access: DELETE | READ_CONTROL | FILE_READ_DATA | FILE_WRITE_DATA | FILE_READ_ATTRIBUTES,
    share: 0,
    options: windows_sys::Wdk::Storage::FileSystem::FILE_NON_DIRECTORY_FILE
        | windows_sys::Wdk::Storage::FileSystem::FILE_COMPLETE_IF_OPLOCKED,
    ..STEP
};

/// [`ALONE`], for a file that is locked once it is held.
const ALONE_TO_LOCK: Relative<'static> = Relative {
    access: ALONE.access | WRITE_DAC | WRITE_OWNER,
    ..ALONE
};

/// How each extra stream of a file opened [`ALONE`] is opened beside it. Our own handle on the file
/// may delete it, which this one has to share; anyone else who reads or writes the stream makes the
/// open fail.
const STREAM_ALONE: Relative<'static> = Relative {
    access: FILE_READ_DATA | FILE_READ_ATTRIBUTES,
    share: windows_sys::Win32::Storage::FileSystem::FILE_SHARE_DELETE,
    ..ALONE
};

// ---- The cloud's marks ----

/// Any mark of a file kept in the cloud: offline, recalled when opened or read, always kept on
/// this PC, kept online only (winnt.h).
const CLOUD_MARKS: u32 = 0x1000 | 0x4_0000 | 0x40_0000 | 0x8_0000 | 0x10_0000;

/// Whether an entry with these attributes and this reparse tag is kept in the cloud: the tags are
/// IO_REPARSE_TAG_CLOUD and its sixteen variants.
fn cloud(attributes: u32, tag: u32) -> bool {
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
    attributes & CLOUD_MARKS != 0
        || (attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 && tag & 0xFFFF_0FFF == 0x9000_001A)
}

/// This thread sees cloud files' placeholders as what they are, until it is dropped: Windows may
/// show them to a program as plain files. (`RtlSetThreadPlaceholderCompatibilityMode`, Windows
/// 10 1803 and later; there are no placeholders to hide before 1709, whose own answer
/// [`in_sync_root`] still gives.)
struct Exposed(Option<i8>);

type SetMode = unsafe extern "system" fn(i8) -> i8;

fn set_mode() -> Option<SetMode> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    static FOUND: OnceLock<Option<SetMode>> = OnceLock::new();
    *FOUND.get_or_init(|| {
        let ntdll = super::super::wide("ntdll.dll");
        // SAFETY: a NUL-terminated name of a library every process has loaded; the function, where
        // it is there, has this signature (ntifs.h).
        unsafe {
            let module = GetModuleHandleW(ntdll.as_ptr());
            if module.is_null() {
                return None;
            }
            GetProcAddress(
                module,
                c"RtlSetThreadPlaceholderCompatibilityMode".as_ptr().cast(),
            )
            .map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, SetMode>(f))
        }
    })
}

impl Exposed {
    fn now() -> Exposed {
        /// PHCM_EXPOSE_PLACEHOLDERS (ntifs.h).
        const EXPOSE: i8 = 2;
        // SAFETY: sets a mode of this thread only; a negative answer is an error, nothing set.
        Exposed(set_mode().map(|f| unsafe { f(EXPOSE) }).filter(|m| *m >= 0))
    }
}

impl Drop for Exposed {
    fn drop(&mut self) {
        if let (Some(before), Some(f)) = (self.0, set_mode()) {
            // SAFETY: this thread's mode given back as it was.
            unsafe { f(before) };
        }
    }
}

/// Whether the folder open as `h` is a synced folder or in one, as Windows' cloud files say
/// (`CfGetSyncRootInfoByHandle`, Windows 10 1709 and later; no older Windows has such folders). It
/// reads, and changes nothing. An answer that isn't known is an error: nothing is cleaned there.
fn in_sync_root(h: &OwnedHandle) -> SysResult<bool> {
    use windows_sys::Win32::Foundation::{
        ERROR_INVALID_FUNCTION, ERROR_MORE_DATA, ERROR_NOT_SUPPORTED,
    };
    type Info = unsafe extern "system" fn(
        windows_sys::Win32::Foundation::HANDLE,
        i32,
        *mut core::ffi::c_void,
        u32,
        *mut u32,
    ) -> i32;
    /// ERROR_CLOUD_FILE_NOT_UNDER_SYNC_ROOT (winerror.h).
    const NOT_UNDER: u32 = 390;
    static FOUND: OnceLock<Option<Info>> = OnceLock::new();
    let Some(info) = *FOUND.get_or_init(|| {
        // SAFETY: CfGetSyncRootInfoByHandle has this signature (cfapi.h).
        system_function("cldapi.dll", c"CfGetSyncRootInfoByHandle").map(|f| unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, Info>(f)
        })
    }) else {
        return Ok(false);
    };
    // CF_SYNC_ROOT_BASIC_INFO: the root's file id.
    let mut root = 0i64;
    let mut length = 0u32;
    // SAFETY: an open handle; `root` is the class's structure (0, CF_SYNC_ROOT_INFO_BASIC) and
    // outlives the call.
    let r = unsafe {
        info(
            h.as_raw_handle(),
            0,
            (&raw mut root).cast(),
            std::mem::size_of::<i64>() as u32,
            &mut length,
        )
    } as u32;
    // An HRESULT made of a Windows error code.
    let code = (r & 0xFFFF_0000 == 0x8007_0000).then_some(r & 0xFFFF);
    match code {
        _ if r & 0x8000_0000 == 0 => Ok(true),
        Some(ERROR_MORE_DATA) => Ok(true),
        Some(NOT_UNDER | ERROR_INVALID_FUNCTION | ERROR_NOT_SUPPORTED) => Ok(false),
        Some(c) => Err(win_error(c, "whether the folder is synced isn't known")),
        None => Err(
            SysError::new(ErrorKind::Other, "whether the folder is synced isn't known")
                .with_code(i64::from(r)),
        ),
    }
}

// ---- Files ----

/// The attributes and reparse tag of the entry open as `h`.
fn attributes(h: &OwnedHandle) -> SysResult<(u32, u32)> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_TAG_INFO, FileAttributeTagInfo, GetFileInformationByHandleEx,
    };
    // SAFETY: a plain structure, all zeros until the call fills it.
    let mut info: FILE_ATTRIBUTE_TAG_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: an open handle; `info` is the class's structure and outlives the call.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            h.as_raw_handle(),
            FileAttributeTagInfo,
            (&raw mut info).cast(),
            std::mem::size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(last_error("its attributes couldn't be read"));
    }
    Ok((info.FileAttributes, info.ReparseTag))
}

/// What the folder's own list says of `name`, before it is opened: the only place where Windows
/// says that opening a file fetches it (`FILE_ATTRIBUTE_RECALL_ON_OPEN`). Some for such a file
/// (its volume left out: it is never taken).
fn recalled_on_open(folder: &OwnedHandle, name: &OsStr) -> SysResult<Option<OnDisk>> {
    use windows_sys::Wdk::Storage::FileSystem::{
        FILE_ID_BOTH_DIR_INFORMATION, FileIdBothDirectoryInformation, NtQueryDirectoryFile,
    };
    use windows_sys::Win32::Foundation::{RtlNtStatusToDosError, UNICODE_STRING};
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;
    const RECALL_ON_OPEN: u32 = 0x4_0000;
    // The same folder opened anew (an empty name): a handle keeps the name it first looked for.
    let listing = Relative {
        access: FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES,
        options: windows_sys::Wdk::Storage::FileSystem::FILE_DIRECTORY_FILE,
        ..STEP
    };
    let again = super::super::open_relative(folder, OsStr::new(""), &listing)
        .map_err(|e| io_error(&e, "its folder couldn't be listed"))?;
    let mut wide: Vec<u16> = name.encode_wide().collect();
    let bytes = u16::try_from(wide.len() * 2).map_err(|_| invalid("a name too long"))?;
    let wanted = UNICODE_STRING {
        Length: bytes,
        MaximumLength: bytes,
        Buffer: wide.as_mut_ptr(),
    };
    // One entry: the structure and a name of 255 characters at most.
    let mut buf = [0u64; 128];
    // SAFETY: a plain structure, all zeros until the call fills it.
    let mut status_block: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    // SAFETY: a folder open to be listed; `buf` is 8-byte aligned and its length in bytes; the
    // name outlives the call.
    let status = unsafe {
        NtQueryDirectoryFile(
            again.as_raw_handle(),
            std::ptr::null_mut(),
            None,
            std::ptr::null(),
            &mut status_block,
            buf.as_mut_ptr().cast(),
            std::mem::size_of_val(&buf) as u32,
            FileIdBothDirectoryInformation,
            true,
            &wanted,
            true,
        )
    };
    if status < 0 {
        // SAFETY: converts a status code, nothing else.
        let code = unsafe { RtlNtStatusToDosError(status) };
        return Err(win_error(code, "its folder couldn't be listed"));
    }
    // SAFETY: the call succeeded: `buf` starts with one whole structure.
    let entry = unsafe { &*buf.as_ptr().cast::<FILE_ID_BOTH_DIR_INFORMATION>() };
    if entry.FileAttributes & RECALL_ON_OPEN == 0 {
        return Ok(None);
    }
    Ok(Some(OnDisk {
        id: FileId {
            volume: 0,
            id: u128::from(entry.FileId as u64),
            links: 1,
        },
        kind: EntryKind::File,
        size: entry.EndOfFile as u64,
        created: entry.CreationTime as u64,
        modified: entry.LastWriteTime as u64,
        changed: entry.ChangeTime as u64,
        read_only: false,
        cloud: true,
    }))
}

/// The time of the last change of any kind to the entry open as `h` (its rights, its name, its
/// attributes, its content), as its file system keeps it: programs can set the other three.
fn change_time(h: &OwnedHandle) -> SysResult<u64> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandleEx,
    };
    // SAFETY: a plain structure, all zeros until the call fills it.
    let mut info: FILE_BASIC_INFO = unsafe { std::mem::zeroed() };
    // SAFETY: an open handle; `info` is the class's structure and outlives the call.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            h.as_raw_handle(),
            FileBasicInfo,
            (&raw mut info).cast(),
            std::mem::size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(last_error("its times couldn't be read"));
    }
    Ok(info.ChangeTime as u64)
}

/// The names of the extra streams of the file open as `h` (`:name:$DATA`), its content itself left
/// out. None on a file system without streams (FAT, exFAT); a list that can't be read is an error.
pub(super) fn extra_streams(h: &OwnedHandle) -> SysResult<Vec<OsString>> {
    use windows_sys::Win32::Foundation::{ERROR_HANDLE_EOF, ERROR_MORE_DATA};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_STREAM_INFO, FileStreamInfo, GetFileInformationByHandleEx,
    };
    /// Far more than the attributes that hold a file's streams can list.
    const MOST: usize = 16 << 20;
    /// FILE_NAMED_STREAMS (winnt.h).
    const NAMED_STREAMS: u32 = 0x4_0000;
    const NAME: usize = std::mem::offset_of!(FILE_STREAM_INFO, StreamName);
    let mut buf = vec![0u64; 128];
    loop {
        let bytes = std::mem::size_of_val(&buf[..]);
        // SAFETY: an open handle; `buf` is 8-byte aligned, zeroed, and `bytes` long.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                h.as_raw_handle(),
                FileStreamInfo,
                buf.as_mut_ptr().cast(),
                bytes as u32,
            )
        };
        if ok != 0 {
            break;
        }
        let e = std::io::Error::last_os_error();
        match e.raw_os_error().map(|c| c as u32) {
            Some(ERROR_MORE_DATA) if bytes < MOST => buf = vec![0u64; buf.len() * 4],
            Some(ERROR_HANDLE_EOF) => return Ok(Vec::new()),
            // Asked only now: most files have a list.
            _ if volume_of(h)?.0 & NAMED_STREAMS == 0 => return Ok(Vec::new()),
            _ => return Err(io_error(&e, "its streams couldn't be listed")),
        }
    }
    let list: Vec<u8> = buf.iter().flat_map(|n| n.to_ne_bytes()).collect();
    let cut = || SysError::new(ErrorKind::Other, "its list of streams couldn't be read");
    let number = |at: usize| -> SysResult<usize> {
        let four = list.get(at..at + 4).and_then(|b| b.try_into().ok());
        Ok(u32::from_ne_bytes(four.ok_or_else(cut)?) as usize)
    };
    let (mut names, mut at) = (Vec::new(), 0);
    loop {
        let (next, length) = (number(at)?, number(at + 4)?);
        let name = list.get(at + NAME..at + NAME + length).ok_or_else(cut)?;
        let wide: Vec<u16> = name
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_ne_bytes(*c))
            .collect();
        let name = OsString::from_wide(&wide);
        if !name.is_empty() && name != "::$DATA" {
            names.push(name);
        }
        if next == 0 {
            return Ok(names);
        }
        at += next;
    }
}

/// Every extra stream of the file `name` in `folder`, open as `h`, opened alone: a program can have
/// only a stream open, which the open of the file itself doesn't find when that program shares
/// deletion. Kept open until the file has moved, so none is opened in between.
fn streams_alone(
    h: &OwnedHandle,
    folder: &OwnedHandle,
    name: &OsStr,
) -> SysResult<Vec<OwnedHandle>> {
    extra_streams(h)?
        .iter()
        .map(|stream| {
            let mut full = name.to_owned();
            full.push(stream);
            open_in(folder, &full, &STREAM_ALONE).map_err(|e| match e.kind {
                ErrorKind::NotFound => changed("one of its streams is gone"),
                _ => e,
            })
        })
        .collect()
}

/// What is said of an entry that isn't looked at because it is in the cloud: never taken.
const IN_THE_CLOUD: OnDisk = OnDisk {
    id: FileId {
        volume: 0,
        id: 0,
        links: 1,
    },
    kind: EntryKind::File,
    size: 0,
    created: 0,
    modified: 0,
    changed: 0,
    read_only: false,
    cloud: true,
};

/// All that is known of the entry open as `h`, which must be at its place by its real path.
fn facts(h: &OwnedHandle, parts: &Parts) -> SysResult<OnDisk> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT,
    };
    let Some(id) = identity(h)? else {
        return Err(changed("its file system gives no stable identity"));
    };
    if !at_place(h, parts) {
        return Err(changed("it isn't where its path says"));
    }
    let info = by_handle(h)?;
    let (marks, tag) = attributes(h)?;
    let kind = if marks & FILE_ATTRIBUTE_REPARSE_POINT != 0 && !cloud(marks, tag) {
        EntryKind::Link
    } else if marks & FILE_ATTRIBUTE_DIRECTORY != 0 {
        EntryKind::Folder
    } else {
        EntryKind::File
    };
    Ok(OnDisk {
        id,
        kind,
        size: match kind {
            EntryKind::Folder => 0,
            _ => (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow),
        },
        created: time(info.ftCreationTime) as u64,
        modified: time(info.ftLastWriteTime) as u64,
        changed: change_time(h)?,
        read_only: marks & FILE_ATTRIBUTE_READONLY != 0,
        cloud: cloud(marks, tag),
    })
}

/// Whether a folder on the way to the entry is kept in the cloud: it carries a mark of its own,
/// which looks like a link's.
fn below_the_cloud(parts: &Parts) -> SysResult<bool> {
    let mut here = open_root(&parts.root)?;
    for name in &parts.names[..parts.names.len().saturating_sub(1)] {
        here = open_in(&here, name, &STEP)?;
        let (marks, tag) = attributes(&here)?;
        if cloud(marks, tag) {
            return Ok(true);
        }
        if super::super::entry_kind(&here).ok() != Some(Kind::Folder) {
            return Ok(false);
        }
    }
    Ok(false)
}

/// [`System::look`].
pub(super) fn look(path: &Path) -> SysResult<Option<OnDisk>> {
    let _exposed = Exposed::now();
    let parts = Parts::of(path)?;
    let name = parts
        .name()
        .ok_or_else(|| invalid("a drive's own folder"))?;
    let missing = |e: SysError| match e.kind {
        ErrorKind::NotFound => Ok(None),
        _ => Err(e),
    };
    let folder = match through(&parts, parts.names.len() - 1) {
        Ok(h) => h,
        // Not entered: what is below is in the cloud, whatever it is.
        Err(e) if e.kind == ErrorKind::Changed && below_the_cloud(&parts)? => {
            return Ok(Some(IN_THE_CLOUD));
        }
        Err(e) => return missing(e),
    };
    // Asked first: without its sync program running, Windows doesn't even list a synced folder.
    if in_sync_root(&folder)? {
        return Ok(Some(IN_THE_CLOUD));
    }
    match recalled_on_open(&folder, name) {
        Ok(None) => {}
        Ok(marked) => return Ok(marked),
        Err(e) => return missing(e),
    }
    match open_in(&folder, name, &STEP) {
        Ok(h) => facts(&h, &parts).map(Some),
        Err(e) => missing(e),
    }
}

/// Refuses a file that starts like a database, and one of which that can't be told.
pub(super) fn no_database(head: Head) -> SysResult<()> {
    match head {
        Head::Bytes(b) if !starts_like_a_database(&b) => Ok(()),
        Head::Bytes(_) => Err(changed("it starts like a database")),
        _ => Err(SysError::new(
            ErrorKind::Other,
            "its first bytes couldn't be read",
        )),
    }
}

/// How the file open as `h` starts. Nothing was read from it yet: a file starts at its first byte.
fn head(h: &OwnedHandle) -> Head {
    match h.try_clone() {
        Ok(h) => crate::cleaning::contents::first_bytes(std::fs::File::from(h), HEAD),
        Err(_) => Head::Unreadable,
    }
}

/// The file at `from`, in the folder open as `home`, opened alone and everything the engine knows of it
/// compared: its handle, and those of its extra streams. `to_lock`: its rights are to be set.
pub(super) fn open_checked(
    (home, from): (&OwnedHandle, &Parts),
    seen: &OnDisk,
    security: Option<&str>,
    to_lock: bool,
    database: bool,
) -> SysResult<(OwnedHandle, Vec<OwnedHandle>)> {
    if seen.kind != EntryKind::File || seen.read_only || seen.cloud {
        return Err(changed("not a file to clean"));
    }
    // The same answer as at the preview: a folder can become a synced one, its files unchanged.
    if in_sync_root(home)? {
        return Err(changed("its folder is synced now"));
    }
    let name = from.name().ok_or_else(|| invalid("a drive's own folder"))?;
    let how = if to_lock { ALONE_TO_LOCK } else { ALONE };
    let h = match open_in(home, name, &how) {
        Ok(h) => h,
        // A file made read-only since the preview can't be opened to be written: it changed,
        // which says more than Windows' refusal.
        Err(e) if e.kind == ErrorKind::AccessDenied => {
            return Err(match look(&from.verbatim()) {
                Ok(Some(now)) if now != *seen => changed("it changed since the preview"),
                _ => e,
            });
        }
        Err(e) => return Err(e),
    };
    if facts(&h, from)? != *seen {
        return Err(changed("it changed since the preview"));
    }
    if let Some(own) = security
        && file_sddl(&h)? != own
    {
        return Err(changed("its security changed"));
    }
    if !database {
        no_database(head(&h))?;
    }
    let streams = streams_alone(&h, home, name)?;
    Ok((h, streams))
}

/// The held file `name` in the folder open as `home`, opened alone, with its streams.
pub(super) fn open_held(
    home: &OwnedHandle,
    name: &OsStr,
    to_lock: bool,
) -> SysResult<(OwnedHandle, Vec<OwnedHandle>)> {
    let how = if to_lock { ALONE_TO_LOCK } else { ALONE };
    let h = open_in(home, name, &how)?;
    let streams = streams_alone(&h, home, name)?;
    Ok((h, streams))
}

/// This thread sees the cloud's placeholders as what they are until this is dropped.
pub(super) fn exposed() -> impl Drop {
    Exposed::now()
}

/// [`System::take_file`]. From the open to the end of the function nobody else can open the file:
/// the folders and the lock are made ready before. (Its real path is compared while it is open:
/// that is what the comparison is about.)
pub(super) fn take_file(
    from: &Path,
    to: &Path,
    seen: &OnDisk,
    security: Option<&str>,
    into: FileId,
    lock: Option<&str>,
    database: bool,
) -> SysResult<Taken> {
    let _exposed = Exposed::now();
    let (from, to) = (Parts::of(from)?, Parts::of(to)?);
    if fold(&from.root) != fold(&to.root) {
        return Err(SysError::new(
            ErrorKind::Unsupported,
            "a move to another volume",
        ));
    }
    let drive = || invalid("a drive's own folder");
    let (name, new_name) = (from.name().ok_or_else(drive)?, to.name().ok_or_else(drive)?);
    let lock = lock.map(descriptor_to_set).transpose()?;
    let home = through(&from, from.names.len() - 1)?;
    let (folder, made) = destination(&to, Some(into))?;
    let taken = (|| {
        let to_lock = lock.is_some();
        let (h, streams) = open_checked((&home, &from), seen, security, to_lock, database)?;
        rename_into(&h, &folder, new_name)?;
        drop(streams);
        let Some(lock) = &lock else {
            return Ok(Taken::Held);
        };
        if let Err(e) = set_descriptor(&h, lock) {
            return match rename_into(&h, &home, name) {
                Ok(()) => Err(e),
                // Its place was taken meanwhile: held, open to those it was open to before.
                Err(back) => {
                    tracing::warn!(error = %e.log_form(), back = %back.log_form(), "held unlocked");
                    Ok(Taken::Unlocked)
                }
            };
        }
        // Another name made since it was compared: the rights are that one's too.
        if let Some(own) = security
            && by_handle(&h)?.nNumberOfLinks > 1
        {
            set_file_sddl(&h, own)?;
        }
        Ok(Taken::Held)
    })();
    if taken.is_err() {
        drop(folder);
        made.undo();
    }
    taken
}
