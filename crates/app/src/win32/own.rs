//! This program, as the program its own helpers are started from (#124): the crash monitor
//! (crash.rs) and the restore point helper (win32/changes.rs) are runs of Mister Cleaner itself.
//! Both take the program to start from [`to_start`], never from `current_exe()` directly.
//!
//! - **The program's file is held** from the start of the app until it ends ([`Held`]): open
//!   without sharing its deletion, so its name stays its own and no folder above it moves; and
//!   checked to be the file this process runs, by asking Windows about the file, not by its path.
//! - **Windows' own DLLs come from Windows' folder** ([`system_dlls_first`]), for the app and for
//!   the helpers, which inherit it; a helper looks nowhere else for one it loads later
//!   ([`system_dlls_only`]). The program's own manifest is in the program (build.rs).
//! - An elevated copy that can't have both starts no helper and says why. A copy that isn't
//!   elevated starts them as any program would: its helpers have no more rights than the
//!   programs around it.
//!
//! An update that replaces the program while it runs has to end the app first: the held file
//! can't be renamed meanwhile. A restore point helper whose point isn't finished outlives the
//! app by up to twenty minutes and runs from the same file: the update waits for it or tries again later,
//! and doesn't end it (docs/ARCHITECTURE.md; win32/changes/cancel.rs).

use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use mcl_sysinfo::cpu::RegValue;
use mcl_sysinfo::os::View;

use super::{
    CHANGE_RIGHTS, Kind, admin_without_split_token, entry_kind, final_path, is_elevated,
    kept_owner, open_dir, open_path, owner_of, programs_rights, user_sid,
};

/// The program a helper is a run of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Program {
    /// This one ([`to_start`]).
    Own,
    /// Another (tests: the app's own program, asked by the test program).
    #[cfg(test)]
    Other(PathBuf),
}

impl Program {
    /// The path to start it by; else why it isn't started, for the person.
    pub fn to_start(&self) -> Result<PathBuf, String> {
        match self {
            Program::Own => to_start(),
            #[cfg(test)]
            Program::Other(exe) => Ok(exe.clone()),
        }
    }
}

/// Windows' list of installed programs.
const INSTALLED: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";

/// The folders that programs with a setup like Mister Cleaner's (Inno Setup) were put in, as those
/// wrote them down for everyone (`View::Native`) or for this account (`View::User`). Only read, and
/// what they say isn't looked at: any program may write the account's.
pub fn setup_folders(view: View) -> Vec<String> {
    setup_folders_in(view, INSTALLED)
}

pub(super) fn setup_folders_in(view: View, list: &str) -> Vec<String> {
    let ours = |key: &String| key.ends_with("_is1");
    super::reg_names(view, list, false)
        .iter()
        .filter(|key| ours(key))
        .filter_map(|key| {
            let key = format!(r"{list}\{key}");
            match super::reg_in(view, &key, "Inno Setup: App Path")? {
                RegValue::Str(folder) => Some(folder),
                _ => None,
            }
        })
        .collect()
}

/// This program's file, held.
struct Held {
    /// Open without sharing its deletion or writing.
    file: OwnedHandle,
    /// Its folder, open without sharing its deletion. Writing stays shared, as the folder holds the
    /// app's other files too: what is put in it is what [`system_dlls_first`] and the manifest are for.
    folder: OwnedHandle,
    /// Its own path, links resolved.
    path: PathBuf,
}

/// This program held for the run, once it could be ([`held`]).
static HELD: OnceLock<Held> = OnceLock::new();

/// Whether Windows took [`system_dlls_first`].
static SYSTEM_FIRST: OnceLock<bool> = OnceLock::new();

/// First thing in the app: Windows' DLLs from Windows' folder, and this program held until the
/// app ends. What went wrong is tried again, and said, when a helper is asked for ([`to_start`]).
pub fn settle() {
    system_first();
    let _ = held();
}

fn system_first() -> bool {
    *SYSTEM_FIRST.get_or_init(system_dlls_first)
}

/// This program, held: by an earlier call, or now. A failure isn't remembered: another program may
/// have had the file open for a moment, so the next call tries again. A later try is as good as
/// the first: each one opens the file anew and takes it only if it is, while held, the very file
/// this process runs ([`runs_from`]), whatever happened to its path since the start.
fn held() -> Result<&'static Held, String> {
    if let Some(held) = HELD.get() {
        return Ok(held);
    }
    let exe =
        std::env::current_exe().map_err(|e| format!("the program's path isn't known ({e})"))?;
    let held = hold(&exe).map_err(|e| format!("the program's file can't be held ({e})"))?;
    if !runs_from(&held.file) {
        return Err("the program's file isn't the one that runs any more".to_owned());
    }
    // Two threads may both have held it: one of the two is kept, the other let go.
    Ok(HELD.get_or_init(|| held))
}

/// The path to start this program by, as a helper; else why no helper is started, in words for
/// the person and the log.
pub fn to_start() -> Result<PathBuf, String> {
    #[cfg(test)]
    if tests::refuses() {
        return Err("refused by the test".to_owned());
    }
    let held = held();
    let state = State {
        elevated: is_elevated() != Some(false),
        held: held.as_ref().map(|h| h.path.as_path()),
        system_first: system_first(),
    };
    match state.decide(|| held.as_ref().is_ok_and(|h| only_admins_change(&h.folder))) {
        Some(path) => path.map(Path::to_path_buf),
        None => {
            if let Err(why) = &held {
                tracing::warn!("a helper is started without this copy's file held: {why}");
            }
            std::env::current_exe().map_err(|e| format!("the program's path isn't known ({e})"))
        }
    }
}

/// What decides whether a helper is started.
struct State<'a> {
    /// Elevated, or Windows doesn't say.
    elevated: bool,
    held: Result<&'a Path, &'a String>,
    system_first: bool,
}

impl<'a> State<'a> {
    /// The path to start, or why none; `None`: the program's path as it is, for a copy that isn't
    /// elevated. `admins_folder`: whether only administrators can change the program's folder,
    /// asked only when it matters.
    fn decide(&self, admins_folder: impl FnOnce() -> bool) -> Option<Result<&'a Path, String>> {
        match self.held {
            Ok(path) if !self.elevated || self.system_first || admins_folder() => Some(Ok(path)),
            Ok(_) => Some(Err(CHANGEABLE_FOLDER.to_owned())),
            Err(_) if !self.elevated => None,
            Err(why) => Some(Err(why.clone())),
        }
    }
}

/// Why an elevated copy starts no helper on a Windows older than Windows 10 version 1607, from a
/// folder that isn't administrators' only.
const CHANGEABLE_FOLDER: &str = "on this version of Windows, Mister Cleaner running as \
     administrator needs a folder that only administrators can change: move its folder into \
     Program Files and start it from there";

/// The program at `exe`, opened to be held while the handle lives: shared for reading (Windows
/// starts it again so), never for deleting, so neither it nor a folder above it can be renamed,
/// moved or replaced. With its own path, links resolved, read from the handle.
fn hold(exe: &Path) -> std::io::Result<Held> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_READ, READ_CONTROL,
    };
    let file = open_path(
        exe,
        FILE_READ_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL,
        FILE_SHARE_READ,
        true,
    )?;
    if entry_kind(&file)? != Kind::File {
        return Err(std::io::Error::other("not a file"));
    }
    let path = final_path(&file)?;
    let folder = path
        .parent()
        .ok_or_else(|| std::io::Error::other("it is in no folder"))?;
    let folder = open_dir(folder, false)?;
    Ok(Held { file, folder, path })
}

/// Whether this process runs from the very file open as `file`, as Windows' memory manager knows
/// it (`NtAreMappedFilesTheSame`, in ntdll on every Windows since XP): its path says nothing
/// here, since a file can be renamed while it runs. False when Windows doesn't say.
fn runs_from(file: &OwnedHandle) -> bool {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows_sys::Win32::System::Memory::{
        CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY, UnmapViewOfFile,
    };
    type AreTheSame = unsafe extern "system" fn(*const c_void, *const c_void) -> i32;
    use std::ffi::c_void;
    let ntdll = super::wide("ntdll.dll");
    // SAFETY: a NUL-terminated name; ntdll is in every process.
    let ntdll = unsafe { GetModuleHandleW(ntdll.as_ptr()) };
    if ntdll.is_null() {
        return false;
    }
    // SAFETY: the module just found; the name is NUL-terminated.
    let Some(f) = (unsafe { GetProcAddress(ntdll, c"NtAreMappedFilesTheSame".as_ptr().cast()) })
    else {
        return false;
    };
    // SAFETY: the function's signature: an address in an image, one in a mapped file, a status.
    let same =
        unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, AreTheSame>(f) };
    // SAFETY: an open handle; no name, the file's own size.
    let mapping = unsafe {
        CreateFileMappingW(
            file.as_raw_handle(),
            std::ptr::null(),
            PAGE_READONLY,
            0,
            0,
            std::ptr::null(),
        )
    };
    if mapping.is_null() {
        return false;
    }
    // SAFETY: a handle just made, owned once.
    let mapping = unsafe { OwnedHandle::from_raw_handle(mapping) };
    // SAFETY: the mapping just made; its first page, to read.
    let view = unsafe { MapViewOfFile(mapping.as_raw_handle(), FILE_MAP_READ, 0, 0, 4096) };
    if view.Value.is_null() {
        return false;
    }
    // SAFETY: this program's own image, and the view just made, unmapped once after the call.
    unsafe {
        let status = same(GetModuleHandleW(std::ptr::null()), view.Value);
        UnmapViewOfFile(view);
        status == 0
    }
}

/// Whether only administrators' programs can change the folder open as `folder` or what it
/// holds: by its owner and its rule ([`kept_owner`]).
fn only_admins_change(folder: &OwnedHandle) -> bool {
    let Some(owner) = owner_of(folder) else {
        return false;
    };
    kept_owner(&owner, user_sid().as_deref(), admin_without_split_token())
        .and_then(|others| programs_rights(folder, others))
        .is_some_and(|rights| rights & CHANGE_RIGHTS == 0)
}

/// A function of kernel32 that Windows 7 may lack.
fn kernel32(name: &std::ffi::CStr) -> Option<unsafe extern "system" fn() -> isize> {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    let module = super::wide("kernel32.dll");
    // SAFETY: NUL-terminated names; kernel32 is in every process.
    unsafe {
        let module = GetModuleHandleW(module.as_ptr());
        if module.is_null() {
            return None;
        }
        GetProcAddress(module, name.as_ptr().cast())
    }
}

/// Have Windows look for a DLL named without a folder in its own folder first, before the
/// program's, in this process and the ones it starts (the image load policy's "prefer System32
/// images", Windows 10 version 1607 and later). False when this Windows doesn't have it.
fn system_dlls_first() -> bool {
    use windows_sys::Win32::System::Threading::ProcessImageLoadPolicy;
    /// `PreferSystem32Images` in PROCESS_MITIGATION_IMAGE_LOAD_POLICY's flags.
    const PREFER_SYSTEM32: u32 = 0x4;
    type SetPolicy = unsafe extern "system" fn(i32, *const std::ffi::c_void, usize) -> i32;
    let Some(f) = kernel32(c"SetProcessMitigationPolicy") else {
        return false;
    };
    let flags = PREFER_SYSTEM32;
    // SAFETY: SetProcessMitigationPolicy's signature; the policy is one DWORD of flags, which
    // outlives the call.
    unsafe {
        let set = std::mem::transmute::<unsafe extern "system" fn() -> isize, SetPolicy>(f);
        set(
            ProcessImageLoadPolicy,
            (&raw const flags).cast(),
            std::mem::size_of_val(&flags),
        ) != 0
    }
}

/// First thing in a helper: a DLL it loads by name from now on comes from Windows' folder alone.
/// (Windows 7 has this with its update KB2533623; without it, nothing changes.)
pub fn system_dlls_only() {
    use windows_sys::Win32::System::LibraryLoader::LOAD_LIBRARY_SEARCH_SYSTEM32;
    type SetDirectories = unsafe extern "system" fn(u32) -> i32;
    if let Some(f) = kernel32(c"SetDefaultDllDirectories") {
        // SAFETY: SetDefaultDllDirectories' signature: flags in, a BOOL out.
        unsafe {
            let set =
                std::mem::transmute::<unsafe extern "system" fn() -> isize, SetDirectories>(f);
            set(LOAD_LIBRARY_SEARCH_SYSTEM32);
        }
    }
}

#[cfg(test)]
mod tests;
