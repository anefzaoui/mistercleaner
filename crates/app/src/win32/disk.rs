//! What Tools > Disk Analyzer asks this PC (#26): a folder's list with every fact in one question
//! ([`mcl_disk::Source`]), the drives with their space, and the window that picks a folder.
//!
//! No file is opened: names, sizes, space on disk, dates and file numbers come with the folder's
//! list, so nothing kept online is downloaded. Every function is in kernel32 or ole32 as on Windows
//! 7 SP1.

use std::cell::RefCell;
use std::ffi::OsString;
use std::mem::offset_of;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use mcl_disk::{Entry, Source, What};
use mcl_sysinfo::os::OsSystem;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_BOTH_DIR_INFO, FILE_LIST_DIRECTORY, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FileIdBothDirectoryInfo, GetDiskFreeSpaceExW, GetDriveTypeW,
    GetFileInformationByHandleEx, GetLogicalDrives, GetVolumeInformationByHandleW,
    GetVolumeInformationW, SYNCHRONIZE,
};

use super::programs::{self, ThisPc};
use super::{OsWin, icon, wide};
use crate::appicons::{Stock, System};
use crate::tools::disk::{Drive, NoRoot, without_prefix};
use crate::tools::local_dir;

/// The room for one part of a folder's list: a few hundred names.
const ROOM: usize = 64 * 1024;

thread_local! {
    /// Each walking thread's own room, in 8-byte steps as the entries need.
    static BUFFER: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

/// The folders below one place of this PC.
pub struct Below {
    root: PathBuf,
    /// Whether a file's number is the same under each of its names, and no other file's: said of
    /// NTFS only. FAT and exFAT have no such number, ReFS's doesn't fit.
    numbers: bool,
    /// Where a 32-bit program finds the real System32: Windows' folder.
    windows: Option<PathBuf>,
}

/// Judges the folder a person picked: its whole path with every link on the way resolved, and how
/// to walk it. Only a folder on a drive of this PC.
pub fn place(folder: &Path) -> Result<(PathBuf, Below), NoRoot> {
    let found = local_dir(folder, &ThisPc)
        .or_else(|| drive_root(folder))
        .ok_or(NoRoot::NotHere)?;
    // The name Windows itself has for it: no short names, one spelling for one folder.
    let root = std::fs::canonicalize(&found).map_err(|e| NoRoot::Unread(e.to_string()))?;
    let plain = without_prefix(&root);
    if !crate::appicons::is_local(&plain, &ThisPc) {
        return Err(NoRoot::NotHere);
    }
    let below = Below {
        root: root.clone(),
        numbers: open(&root, true)
            .ok()
            .and_then(|f| file_system(&f))
            .as_deref()
            == Some("NTFS"),
        windows: programs::redirected_windows(),
    };
    Ok((root, below))
}

/// A drive's own folder (`C:\`), which no folder holds.
fn drive_root(path: &Path) -> Option<PathBuf> {
    (path.parent().is_none() && crate::appicons::is_local(path, &ThisPc))
        .then(|| path.to_path_buf())
}

/// Opens a folder to list it, in everybody else's way as little as can be. Without `follow` it is
/// the folder itself, never what a link put there in the meantime leads to.
fn open(dir: &Path, follow: bool) -> std::io::Result<std::fs::File> {
    let itself = if follow {
        0
    } else {
        FILE_FLAG_OPEN_REPARSE_POINT
    };
    std::fs::OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY | SYNCHRONIZE)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | itself)
        .open(dir)
}

/// The name of the file system an open folder is on.
fn file_system(dir: &std::fs::File) -> Option<String> {
    let mut name = [0u16; 64];
    // SAFETY: an open handle; `name` holds its length in characters; the rest isn't asked for.
    let ok = unsafe {
        GetVolumeInformationByHandleW(
            dir.as_raw_handle(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            null_mut(),
            name.as_mut_ptr(),
            name.len() as u32,
        )
    };
    (ok != 0).then(|| icon::until_nul(&name))
}

impl Source for Below {
    fn list(&self, dir: &Path, each: &mut dyn FnMut(Entry) -> bool) -> Result<(), String> {
        if BUFFER.with_borrow(Vec::is_empty) {
            // A walking thread's first folder: Windows shows no box of its own for a drive that fails.
            super::quiet_thread_errors();
        }
        let real = match &self.windows {
            Some(w) => &programs::native(&without_prefix(dir), w),
            None => dir,
        };
        // The place itself may be where a volume is mounted; what is below it is never followed.
        let folder = open(real, dir == self.root).map_err(|e| e.to_string())?;
        // Else Windows may show this program a file kept online only as an ordinary one.
        let _exposed = super::changes::Exposed::now();
        BUFFER.with_borrow_mut(|buf| {
            buf.resize(ROOM / 8, 0);
            let mut next = |buf: &mut [u64]| {
                // SAFETY: an open handle; `buf` is 8-byte aligned and as long as said.
                let ok = unsafe {
                    GetFileInformationByHandleEx(
                        folder.as_raw_handle(),
                        FileIdBothDirectoryInfo,
                        buf.as_mut_ptr().cast(),
                        size_of_val(buf) as u32,
                    )
                };
                match ok {
                    0 => Err(std::io::Error::last_os_error()),
                    _ => Ok(()),
                }
            };
            answers(&mut next, buf, self.numbers, each)
        })
    }
}

/// Reads a folder's list, one answer of `next` after the other, until there are no more or `each`
/// wants none.
fn answers(
    next: &mut dyn FnMut(&mut [u64]) -> std::io::Result<()>,
    buf: &mut [u64],
    numbers: bool,
    each: &mut dyn FnMut(Entry) -> bool,
) -> Result<(), String> {
    loop {
        if let Err(e) = next(buf) {
            // FAT and exFAT say of an empty drive, which has not even "." in it, that no file was
            // found.
            let end = [ERROR_NO_MORE_FILES, ERROR_FILE_NOT_FOUND].map(|c| Some(c as i32));
            return if end.contains(&e.raw_os_error()) {
                Ok(())
            } else {
                Err(e.to_string())
            };
        }
        // SAFETY: the same memory as bytes, every one of them written before.
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast(), size_of_val(buf)) };
        if !entries(bytes, numbers, each).ok_or("an answer that can't be read")? {
            return Ok(());
        }
    }
}

/// Gives each entry of one answer of Windows to `each`: whether it wants more; none when the
/// answer doesn't fit its own numbers.
fn entries(bytes: &[u8], numbers: bool, each: &mut dyn FnMut(Entry) -> bool) -> Option<bool> {
    let mut at = 0usize;
    loop {
        let entry = bytes.get(at..)?;
        let four = |o: usize| Some(u32::from_le_bytes(*entry.get(o..)?.first_chunk()?));
        let eight = |o: usize| Some(u64::from_le_bytes(*entry.get(o..)?.first_chunk()?));
        let len = four(offset_of!(FILE_ID_BOTH_DIR_INFO, FileNameLength))? as usize;
        let start = offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
        let name: Vec<u16> = entry
            .get(start..start.checked_add(len)?)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        let attributes = four(offset_of!(FILE_ID_BOTH_DIR_INFO, FileAttributes))?;
        // For a reparse point, this field holds what kind of one it is.
        let tag = four(offset_of!(FILE_ID_BOTH_DIR_INFO, EaSize))?;
        let id = eight(offset_of!(FILE_ID_BOTH_DIR_INFO, FileId))?;
        let what = what(attributes, tag);
        let e = Entry {
            name: OsString::from_wide(&name),
            what,
            size: eight(offset_of!(FILE_ID_BOTH_DIR_INFO, EndOfFile))?,
            on_disk: eight(offset_of!(FILE_ID_BOTH_DIR_INFO, AllocationSize))?,
            modified: eight(offset_of!(FILE_ID_BOTH_DIR_INFO, LastWriteTime))?,
            id: (numbers && what == What::File && id != 0).then_some(id),
        };
        if !each(e) {
            return Some(false);
        }
        let next = four(offset_of!(FILE_ID_BOTH_DIR_INFO, NextEntryOffset))? as usize;
        if next == 0 {
            return Some(true);
        }
        at = at.checked_add(next)?;
    }
}

/// What an entry with these attributes is, and with this reparse tag where it has one.
fn what(attributes: u32, tag: u32) -> What {
    /// IsReparseTagNameSurrogate (winnt.h): it stands for something elsewhere (a symbolic link, a
    /// junction, a mounted volume). The others are files and folders whose content a driver
    /// brings: cloud files, deduplicated ones.
    const STANDS_FOR_ANOTHER: u32 = 0x2000_0000;
    let has = |a: u32| attributes & a != 0;
    if has(FILE_ATTRIBUTE_REPARSE_POINT) && tag & STANDS_FOR_ANOTHER != 0 {
        return What::Link;
    }
    let recalled = has(FILE_ATTRIBUTE_RECALL_ON_OPEN | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS);
    match (has(FILE_ATTRIBUTE_DIRECTORY), recalled) {
        (true, true) => What::OnlineFolder,
        (true, false) => What::Folder,
        (false, true) => What::OnlineFile,
        (false, false) if has(FILE_ATTRIBUTE_OFFLINE) => What::OnlineFile,
        (false, false) => What::File,
    }
}

/// The drives of this PC (no network drives), with their names and space. Asks each drive: call it
/// on a thread that may wait.
pub fn drives() -> Vec<Drive> {
    // SAFETY: no arguments.
    let letters = unsafe { GetLogicalDrives() };
    ('A'..='Z')
        .enumerate()
        .filter(|(i, letter)| letters & (1 << i) != 0 && ThisPc.local_drive(*letter))
        .map(|(_, letter)| drive(letter))
        .collect()
}

fn drive(letter: char) -> Drive {
    let path = format!("{letter}:\\");
    let root = wide(&path);
    // SAFETY: `root` is NUL-terminated; the call reads the drive's kind.
    let stock = match unsafe { GetDriveTypeW(root.as_ptr()) } {
        2 => Stock::DriveRemovable,
        5 => Stock::DriveCd,
        6 => Stock::DriveRam,
        _ => Stock::DriveFixed,
    };
    let mut label = [0u16; 261];
    // SAFETY: as above; `label` holds its length in characters; the rest isn't asked for.
    let named = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
            0,
        )
    };
    let (mut size, mut free) = (0u64, 0u64);
    // SAFETY: as above; both numbers are written.
    let known =
        unsafe { GetDiskFreeSpaceExW(root.as_ptr(), null_mut(), &mut size, &mut free) } != 0;
    Drive {
        path: path.into(),
        label: if named != 0 {
            icon::until_nul(&label)
        } else {
            String::new()
        },
        stock,
        space: (known && size > 0).then_some((size, free.min(size))),
    }
}

/// A file's time (100-nanosecond steps since 1601, UTC) as this PC's clock shows it.
pub fn time_text(modified: u64) -> Option<String> {
    let unix = i64::try_from(modified / 10_000_000).ok()? - 11_644_473_600;
    (modified != 0)
        .then(|| OsWin.local(unix))?
        .map(|s| s.text())
}

/// The window in front, for a window of Windows' own to stand over; 0: none.
pub fn window_in_use() -> isize {
    // SAFETY: no arguments; this thread's own active window.
    unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow() as isize }
}

/// Windows' own window to pick a folder, over `owner`; none when it was closed without one. Waits
/// for the person: call it on a thread of its own.
pub fn pick_folder(owner: isize) -> std::io::Result<Option<PathBuf>> {
    use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
    use windows::Win32::UI::Shell::{
        FOS_DONTADDTORECENT, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog,
        SIGDN_FILESYSPATH,
    };
    let mut picked = None;
    super::with_com(|| {
        // SAFETY: COM is started on this thread; every pointer is a local that outlives its call,
        // and the name Windows gives is freed as it asks.
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let options = dialog.GetOptions()?;
            dialog.SetOptions(
                options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT,
            )?;
            let owner = (owner != 0).then_some(HWND(owner as *mut _));
            match dialog.Show(owner) {
                Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => return Ok(()),
                shown => shown?,
            }
            let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            picked = Some(PathBuf::from(OsString::from_wide(name.as_wide())));
            CoTaskMemFree(Some(name.as_ptr().cast()));
        }
        Ok(())
    })?;
    Ok(picked)
}

#[cfg(test)]
mod tests;
