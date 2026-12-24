//! What Tools > Drive Wiper asks Windows and has it do (#28): the drives and what is on them
//! ([`drives`]), and a wipe's own folder on one of them ([`Folder`], mcl-wiper's `Disk`).
//!
//! For the list no drive is opened for reading or writing, none is mounted, and no health,
//! temperature or SMART question is asked. A USB drive isn't asked what is in it either: some
//! enclosures reset on questions.
//!
//! [`Folder`] writes and removes files with mcl-wiper's names in that one folder, never through a
//! link. Windows is told at their making to delete them when they are closed, so they go when the
//! program ends in any way; after a power cut mcl-wiper's `tidy` has the rest removed. Only
//! `tools/wiper.rs` makes one, after it asked `abilities::WIPE_FREE_SPACE`.
//!
//! Every function here is in kernel32 as on Windows 7 SP1.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::fs::{FileExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use mcl_sysinfo::cpu::RegValue;
use mcl_sysinfo::storage::{DEVICE, SEEK_PENALTY, StorageProbe, bus};
use mcl_sysinfo::storage_decode as decode;
use mcl_wiper::drives::{Drive, Kind, Medium, Uses, page_file_roots};
use mcl_wiper::{Disk, Entry, Fault, Note, file_name, file_number};
use windows_sys::Win32::Storage::FileSystem as win;

use super::storage::StorageWin;
use super::{reg_any, reg_string, system_dir, wide};

/// The bytes that are free for this account, and the drive's size.
fn room(root: &str) -> io::Result<(u64, u64)> {
    let w = wide(root);
    let (mut own, mut total, mut all) = (0u64, 0u64, 0u64);
    // SAFETY: `w` is NUL-terminated; the three numbers are written.
    if unsafe { win::GetDiskFreeSpaceExW(w.as_ptr(), &mut own, &mut total, &mut all) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // An account with a quota is told what it may use, which can also be more than there is.
    Ok((own.min(all), total))
}

/// The name of the volume mounted at `root` (`D:\`).
fn volume_at(root: &str) -> Option<String> {
    let w = wide(root);
    let mut buf = [0u16; 64];
    // SAFETY: `w` is NUL-terminated and ends in a backslash; `buf`'s length is given.
    let ok = unsafe {
        win::GetVolumeNameForVolumeMountPointW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32)
    };
    (ok != 0).then(|| super::icon::until_nul(&buf))
}

/// The name of the volume `path` really is on, links on the way followed.
fn volume_of(path: &Path) -> Option<String> {
    let real = fs::canonicalize(path).ok()?;
    let w: Vec<u16> = real.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut buf = vec![0u16; w.len().max(260)];
    // SAFETY: `w` is NUL-terminated; `buf`'s length in characters is given.
    let ok = unsafe { win::GetVolumePathNameW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
    if ok == 0 {
        return None;
    }
    let end = buf.iter().position(|c| *c == 0)?;
    let at = std::ffi::OsString::from_wide(&buf[..end]);
    let at = at.to_str()?;
    volume_at(at.strip_prefix(r"\\?\").unwrap_or(at))
}

/// The device a volume is (`\Device\HarddiskVolume3`).
fn device(volume: &str) -> Option<String> {
    let name = volume.strip_prefix(r"\\?\")?.trim_end_matches('\\');
    let w = wide(name);
    let mut buf = [0u16; 512];
    // SAFETY: `w` is NUL-terminated; `buf`'s length in characters is given.
    let n = unsafe { win::QueryDosDeviceW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
    (n != 0).then(|| super::icon::until_nul(&buf))
}

/// Where what a drive must never lose is; none where that couldn't be told.
struct InUse {
    windows: Option<String>,
    /// A device, not a volume's name.
    starts: Option<String>,
    page_files: Option<Vec<String>>,
    app: Option<String>,
    data: Option<String>,
    profile: Option<String>,
}

impl InUse {
    fn read() -> InUse {
        const MEMORY: &str = r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management";
        let list = |value| match reg_any(MEMORY, value) {
            Some(RegValue::Multi(all)) => Some(all),
            _ => None,
        };
        let roots = page_file_roots(
            list("ExistingPageFiles").as_deref(),
            list("PagingFiles").as_deref(),
        );
        InUse {
            windows: system_dir().and_then(|p| volume_of(&p)),
            starts: reg_string(r"SYSTEM\Setup", "SystemPartition")
                .filter(|d| d.starts_with(r"\Device\HarddiskVolume")),
            // A page file on a drive that isn't found counts as not told.
            page_files: roots.and_then(|r| r.iter().map(|root| volume_at(root)).collect()),
            app: std::env::current_exe().ok().and_then(|p| volume_of(&p)),
            data: mcl_ipc::data_dir().and_then(|p| volume_of(&p)),
            profile: super::profile_dir().ok().and_then(|p| volume_of(&p)),
        }
    }

    fn on(&self, volume: &str) -> Uses {
        let is = |v: &Option<String>| v.as_ref().map(|v| v.eq_ignore_ascii_case(volume));
        Uses {
            windows: is(&self.windows),
            starts: self
                .starts
                .as_ref()
                .zip(device(volume))
                .map(|(a, b)| a.eq_ignore_ascii_case(&b)),
            page_file: self
                .page_files
                .as_ref()
                .map(|all| all.iter().any(|v| v.eq_ignore_ascii_case(volume))),
            app: is(&self.app),
            data: is(&self.data),
            profile: is(&self.profile),
        }
    }
}

/// What kind of drive the volume is on, and whether it is a real one: from what Windows keeps of
/// its device, and for one inside the PC, whether it has moving parts.
fn kind(probe: &StorageWin, volume: &str, removable: bool) -> (Kind, Medium) {
    if removable {
        return (Kind::Stick, Medium::Own);
    }
    let path = volume.trim_end_matches('\\');
    let found = probe.ask(path, DEVICE).ok();
    let Some(drive) = found.and_then(|b| decode::descriptor(&b)) else {
        return (Kind::Unknown, Medium::Unsure);
    };
    let kind = match drive.bus {
        bus::VIRTUAL | bus::VIRTUAL_FILE | bus::SPACES => {
            return (Kind::Unknown, Medium::Virtual);
        }
        bus::USB => Kind::Usb,
        bus::NVME => Kind::Ssd,
        bus::ATA | bus::SATA | bus::RAID => {
            let moving = probe.ask(path, SEEK_PENALTY).ok();
            match moving.and_then(|b| decode::flag(&b)) {
                Some(true) => Kind::HardDisk,
                Some(false) => Kind::Ssd,
                None => Kind::Unknown,
            }
        }
        // Also SAS, SCSI, eMMC and UFS: written over once, as any that may be an SSD.
        _ => Kind::Unknown,
    };
    (kind, Medium::Own)
}

/// Reads this PC's drives: those with a letter or a folder that Windows has open already. `tell`
/// is given the list so far after each, and says `false` once nobody wants it any more. `Err`:
/// Windows gave no list.
pub fn drives(tell: &mut dyn FnMut(&[Drive]) -> bool) -> Result<(), ()> {
    // FILE_READ_ONLY_VOLUME.
    const READ_ONLY: u32 = 0x8_0000;
    let probe = StorageWin::default();
    let volumes = probe.volumes().ok_or(())?;
    let in_use = InUse::read();
    let mut all: Vec<Drive> = Vec::new();
    for volume in volumes {
        let Some(root) = probe.mounts(&volume).into_iter().min_by_key(String::len) else {
            continue;
        };
        let Ok(what) = probe.volume_device(&volume) else {
            continue;
        };
        if what.optical || !what.mounted {
            continue;
        }
        let info = probe.volume_info(&volume).ok();
        let (free, total) = room(&volume).unwrap_or_default();
        let (kind, medium) = kind(&probe, &volume, what.removable);
        all.push(Drive {
            root,
            // Whoever formatted a stick wrote it.
            label: info
                .as_ref()
                .map(|i| crate::tools::plain::plain(&i.label))
                .unwrap_or_default(),
            read_only: info.as_ref().is_some_and(|i| i.flags & READ_ONLY != 0),
            file_system: info.map(|i| i.file_system).unwrap_or_default(),
            total,
            free,
            kind,
            medium,
            removable: what.removable,
            uses: in_use.on(&volume),
            volume,
        });
        all.sort_by(|a, b| a.root.cmp(&b.root));
        if !tell(&all) {
            return Ok(());
        }
    }
    Ok(())
}

/// Windows' errors as mcl-wiper tells them apart.
fn fault(e: io::Error) -> Fault {
    let Some(code) = e.raw_os_error() else {
        return Fault::Other(0);
    };
    match code {
        // ERROR_DISK_FULL, ERROR_HANDLE_DISK_FULL, ERROR_DISK_QUOTA_EXCEEDED.
        112 | 39 | 1295 => Fault::Full,
        // Not found (the folder is held: only the whole drive can go), not ready, no such device,
        // the device isn't connected or doesn't work, the volume was changed from outside.
        2 | 3 | 21 | 31 | 55 | 433 | 1006 | 1167 => Fault::Gone,
        // No right to it, write-protected.
        5 | 19 => Fault::Refused,
        // ERROR_FILE_EXISTS, ERROR_ALREADY_EXISTS.
        80 | 183 => Fault::Exists,
        // Shared or locked by another program, not empty yet, being deleted.
        32 | 33 | 145 | 303 => Fault::InUse,
        n => Fault::Other(n as u32),
    }
}

fn is_missing(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound
}

fn is_link(m: &fs::Metadata) -> bool {
    m.file_attributes() & win::FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// A wipe's folder on its drive, reached by the volume's own name: a letter given to another drive
/// meanwhile leads nowhere else.
pub struct Folder {
    volume: String,
    path: PathBuf,
    /// The folder, open so that nobody can rename or replace it.
    held: Option<File>,
    /// The files made here. Closed, each is deleted by Windows.
    files: HashMap<u32, File>,
}

impl Folder {
    /// The folder of `note`; none when its drive isn't connected. Nothing is made yet.
    pub fn of(note: &Note) -> Option<Folder> {
        room(&note.volume).ok()?;
        Some(Folder {
            path: Path::new(&note.volume).join(note.folder.to_string()),
            volume: note.volume.clone(),
            held: None,
            files: HashMap::new(),
        })
    }

    fn file(&self, n: u32) -> PathBuf {
        self.path.join(file_name(n))
    }

    /// Opens the folder and keeps it open; a link in its place is refused.
    fn hold(&mut self) -> io::Result<Result<(), Fault>> {
        if self.held.is_none() {
            let dir = OpenOptions::new()
                .access_mode(
                    win::FILE_LIST_DIRECTORY
                        | win::FILE_ADD_FILE
                        | win::FILE_READ_ATTRIBUTES
                        | win::SYNCHRONIZE,
                )
                .share_mode(win::FILE_SHARE_READ | win::FILE_SHARE_WRITE)
                .custom_flags(win::FILE_FLAG_BACKUP_SEMANTICS | win::FILE_FLAG_OPEN_REPARSE_POINT)
                .open(&self.path)?;
            let m = dir.metadata()?;
            if is_link(&m) || !m.is_dir() {
                return Ok(Err(Fault::Link));
            }
            self.held = Some(dir);
        }
        Ok(Ok(()))
    }
}

impl Disk for Folder {
    fn free(&mut self) -> Result<u64, Fault> {
        room(&self.volume).map(|r| r.0).map_err(fault)
    }

    fn make_folder(&mut self) -> Result<(), Fault> {
        fs::create_dir(&self.path).map_err(fault)?;
        self.hold().map_err(fault)?
    }

    fn create(&mut self, n: u32) -> Result<(), Fault> {
        const DELETE: u32 = 0x1_0000;
        let file = OpenOptions::new()
            .write(true)
            .access_mode(windows_sys::Win32::Foundation::GENERIC_WRITE | DELETE)
            .create_new(true)
            .share_mode(0)
            .attributes(win::FILE_ATTRIBUTE_NOT_CONTENT_INDEXED)
            .custom_flags(win::FILE_FLAG_DELETE_ON_CLOSE | win::FILE_FLAG_OPEN_REPARSE_POINT)
            .open(self.file(n))
            .map_err(fault)?;
        // An empty folder can be made a link while it is held, one with a file in it can't: so the
        // held folder is looked at again now.
        let link = match &self.held {
            Some(dir) => is_link(&dir.metadata().map_err(fault)?),
            None => true,
        };
        if link {
            return Err(Fault::Link);
        }
        self.files.insert(n, file);
        Ok(())
    }

    fn write(&mut self, n: u32, at: u64, bytes: &[u8]) -> Result<(), Fault> {
        let file = self.files.get(&n).ok_or(Fault::Other(0))?;
        let mut done = 0;
        while done < bytes.len() {
            match file.seek_write(&bytes[done..], at + done as u64) {
                Ok(0) => return Err(Fault::Full),
                Ok(n) => done += n,
                Err(e) => return Err(fault(e)),
            }
        }
        Ok(())
    }

    fn flush(&mut self, n: u32) -> Result<(), Fault> {
        let file = self.files.get(&n).ok_or(Fault::Other(0))?;
        file.sync_all().map_err(fault)
    }

    fn remove(&mut self, n: u32) -> Result<(), Fault> {
        let path = self.file(n);
        // One of this run goes by being closed; one from before a cut is deleted by its name, if
        // it is a plain file.
        if self.files.remove(&n).is_none() {
            let m = fs::symlink_metadata(&path).map_err(fault)?;
            if is_link(&m) || !m.is_file() {
                return Err(Fault::Link);
            }
            fs::remove_file(&path).map_err(fault)?;
        }
        match fs::symlink_metadata(&path) {
            Err(e) if is_missing(&e) => self.free().map(|_| ()),
            // Windows keeps the name until everybody has closed the file.
            Err(e) if e.raw_os_error() == Some(5) => Err(Fault::InUse),
            Err(e) => Err(fault(e)),
            Ok(_) => Err(Fault::InUse),
        }
    }

    fn list(&mut self) -> Result<Option<Vec<Entry>>, Fault> {
        match self.hold() {
            // Missing is also said of a drive that was pulled out: only one that answers has no
            // such folder.
            Err(e) if is_missing(&e) => return self.free().map(|_| None),
            Err(e) => return Err(fault(e)),
            Ok(held) => held?,
        }
        let mut all = Vec::new();
        for entry in fs::read_dir(&self.path).map_err(fault)? {
            let entry = entry.map_err(fault)?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let plain = file_number(&name).is_some()
                && entry.metadata().is_ok_and(|m| m.is_file() && !is_link(&m));
            all.push(Entry { name, plain });
        }
        Ok(Some(all))
    }

    fn remove_folder(&mut self) -> Result<(), Fault> {
        // It can't go while it is held. A link put there now would go itself, not what it leads to.
        self.held = None;
        fs::remove_dir(&self.path).map_err(fault)
    }
}
