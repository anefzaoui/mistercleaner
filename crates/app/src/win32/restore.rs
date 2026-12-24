//! What Tools > System Restore asks Windows (#25): the facts of [`mcl_restore::Pc`], which only read,
//! and the acts ([`Restore`]), which the page starts only while `abilities.rs` says so.
//!
//! Every function here is in Windows 7. No drive is opened: a volume is asked for its kind, its
//! name and its size by the calls Explorer's own list uses.

use std::io;
use std::path::PathBuf;

use mcl_changes::{RestorePointResult, RunProgress, System};
use mcl_restore::{Maker, Pc, Points, Reg, Remover, Volume, Why};
use mcl_sysinfo::os::{OsSystem, WmiError, WmiRow};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeInformationW,
};

use super::{OsWin, icon, storage, system_dir, wide, wmi};

/// This PC, for reading.
pub struct ThisPc;

impl Pc for ThisPc {
    fn elevated(&self) -> Option<bool> {
        super::is_elevated()
    }

    fn wmi(&self, namespace: &str, query: &str) -> Result<Vec<WmiRow>, WmiError> {
        // Whole or an error: a point left out could be the newest one.
        wmi::query_whole(namespace, query, &|| false)
    }

    fn reg(&self, key: &str, value: &str) -> Reg {
        use mcl_sysinfo::os::View::Native;
        match super::reg_in(Native, key, value) {
            Some(found) => Reg::Value(found),
            None if missing(key) || super::reg_missing(Native, key, value) => Reg::Missing,
            None => Reg::Unread,
        }
    }

    fn volumes(&self) -> Option<Vec<Volume>> {
        const FIXED: u32 = 3; // DRIVE_FIXED
        let system = system_dir().map(|d| d.to_string_lossy().to_lowercase());
        let mut all = Vec::new();
        for id in storage::volumes()? {
            let name = wide(&id);
            // SAFETY: a NUL-terminated name that outlives the call.
            if unsafe { GetDriveTypeW(name.as_ptr()) } != FIXED {
                continue;
            }
            // Its letter before a folder it is mounted in. Without either it is one of Windows' own partitions.
            let Some(place) = storage::mounts(&id).into_iter().min_by_key(String::len) else {
                continue;
            };
            let (label, files) = names(&name);
            // System Restore protects NTFS volumes only. One that doesn't say (locked) stays.
            if files.as_deref().is_some_and(|f| f != "NTFS") {
                continue;
            }
            let is_system = system
                .as_ref()
                .is_some_and(|s| s.starts_with(&place.to_lowercase()));
            let volume = Volume {
                place: place.trim_end_matches('\\').to_string(),
                label,
                size: size(&name),
                id,
            };
            all.push((!is_system, volume));
        }
        all.sort_by(|a, b| (a.0, &a.1.place).cmp(&(b.0, &b.1.place)));
        Some(all.into_iter().map(|(_, v)| v).collect())
    }
}

/// Whether a key of the computer (the 64-bit view) is surely not there.
fn missing(key: &str) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_QUERY_VALUE, KEY_WOW64_64KEY, RegCloseKey, RegOpenKeyExW,
    };
    let path = wide(key);
    let mut h: HKEY = std::ptr::null_mut();
    let access = KEY_QUERY_VALUE | KEY_WOW64_64KEY;
    // SAFETY: `path` is NUL-terminated and outlives the call; `h` receives the key.
    let r = unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, path.as_ptr(), 0, access, &mut h) };
    if r == 0 {
        // SAFETY: the key opened above, closed once.
        unsafe { RegCloseKey(h) };
    }
    matches!(r, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
}

/// A volume's label and its file system.
fn names(volume: &[u16]) -> (String, Option<String>) {
    let (mut label, mut files) = ([0u16; 261], [0u16; 261]);
    // SAFETY: a NUL-terminated name; both buffers' lengths in characters are given.
    let ok = unsafe {
        GetVolumeInformationW(
            volume.as_ptr(),
            label.as_mut_ptr(),
            label.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            files.as_mut_ptr(),
            files.len() as u32,
        )
    };
    if ok == 0 {
        return (String::new(), None);
    }
    (icon::until_nul(&label), Some(icon::until_nul(&files)))
}

fn size(volume: &[u16]) -> Option<u64> {
    let mut all = 0u64;
    // SAFETY: a NUL-terminated name; `all` receives the size.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            volume.as_ptr(),
            std::ptr::null_mut(),
            &mut all,
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(all)
}

/// A time (seconds since 1970) as the PC's own clock shows it: "2026-12-22 18:30".
pub fn local_time(unix: i64) -> Option<String> {
    OsWin.local(unix).map(|t| t.text())
}

/// System Restore itself, for the acts.
#[derive(Default)]
pub struct Restore {
    engine: super::changes::Win32System,
}

impl Remover for Restore {
    fn points(&mut self) -> Result<Points, Why> {
        mcl_restore::read::points(&ThisPc)
    }

    fn remove(&mut self, number: u32) -> u32 {
        super::changes::remove_restore_point(number)
    }
}

impl Maker for Restore {
    fn points(&mut self) -> Result<Points, Why> {
        mcl_restore::read::points(&ThisPc)
    }

    fn make(&mut self, name: &str, progress: &RunProgress) -> RestorePointResult {
        self.engine.create_restore_point(name, progress)
    }
}

/// Opens Windows' own System Restore, by its full path, as a double click on it would: the desktop's
/// shell starts it, so Windows asks for the rights itself. It changes nothing before the person has
/// gone through its steps. Blocks until the shell answered: on a thread of its own.
pub fn open_wizard() -> io::Result<()> {
    let windows = system_dir().ok_or_else(|| io::Error::other("Windows' folder isn't known"))?;
    let program: PathBuf = windows.join("System32").join("rstrui.exe");
    // A 32-bit program on 64-bit Windows sees the real System32 under another name only.
    let there = [&program, &windows.join("Sysnative").join("rstrui.exe")]
        .iter()
        .any(|p| p.is_file());
    if !there {
        return Err(io::ErrorKind::NotFound.into());
    }
    super::open_as_desktop(program.as_os_str())
}
