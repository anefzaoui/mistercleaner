//! What Tools > Duplicate Finder asks of this PC ([`mcl_duplicates::disk::Disk`]): folders' listings,
//! which file a path leads to, and files' bytes. Everything is read only; every function is in
//! kernel32 as on Windows 7 SP1.
//!
//! A file is looked at first without following a link and without touching its content, and opened
//! for its content only when it is a plain file whose content is on this PC. The two openings have
//! to give the same file.

use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};

use mcl_duplicates::disk::{Content, Disk, Entry, Facts, Fail, Identity, Kind, Place};
use mcl_duplicates::rules::{install_folders, is_plain};
use windows_sys::Win32::Foundation::{
    ERROR_BAD_PATHNAME, ERROR_FILE_NOT_FOUND, ERROR_INVALID_DRIVE, ERROR_INVALID_NAME,
    ERROR_LOCK_VIOLATION, ERROR_PATH_NOT_FOUND, ERROR_SHARING_VIOLATION,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE,
    FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM, FILE_ATTRIBUTE_TAG_INFO,
    FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_SEQUENTIAL_SCAN, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
    FileAttributeTagInfo, GetFileInformationByHandleEx,
};

use super::changes::{Exposed, by_handle, identity, in_sync_root};
use crate::appicons::{Live, System};
use crate::tools::{Hive, Pc};

/// Content kept online only: opening the file, or listing the folder, would download it.
const AWAY: u32 =
    FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN;

/// The bit of a reparse point's tag that says it stands for another place (`IsReparseTagNameSurrogate`):
/// junctions, symbolic links, mounted disks. Others are files stored in another way.
const STANDS_FOR_ANOTHER: u32 = 0x2000_0000;

/// This PC's drives, for the thread that made it: while it is there, that thread sees files kept
/// online only as what they are. Windows may else show them to a program as plain files, and
/// reading one downloads it.
pub struct ThisPc {
    exposed: Exposed,
    /// Whether a folder is in a cloud folder. Asked only when the switch failed: then none is
    /// gone through.
    in_cloud: fn(&OwnedHandle) -> bool,
    /// The switch is the thread's own: it can't be taken to another.
    _here: std::marker::PhantomData<*const ()>,
}

impl ThisPc {
    pub fn here() -> ThisPc {
        ThisPc {
            exposed: Exposed::now(),
            // An answer that isn't known counts as one.
            in_cloud: |h| in_sync_root(h).unwrap_or(true),
            _here: std::marker::PhantomData,
        }
    }

    fn place(&self, path: &Path, follow: bool) -> Result<Place, Fail> {
        let h = super::open_path(path, FILE_READ_ATTRIBUTES, super::SHARE_ALL, follow)
            .map_err(|e| fail(&e))?;
        let (is, tag) = attributes(&h)?;
        if is & FILE_ATTRIBUTE_DIRECTORY == 0 || is & AWAY != 0 || is_link(is, tag) {
            return Err(Fail::Other);
        }
        if !self.exposed.is_on() && (self.in_cloud)(&h) {
            return Err(Fail::Cloud);
        }
        let real = super::final_path(&h).map_err(|e| fail(&e))?;
        // A link may have led to another computer.
        if !is_here(&real) {
            return Err(Fail::Other);
        }
        let id = identity(&h).map_err(|_| Fail::Unread)?;
        Ok(Place {
            identity: id.map(|i| Identity {
                volume: i.volume,
                id: i.id,
            }),
            real,
        })
    }
}

fn fail(e: &io::Error) -> Fail {
    match e.raw_os_error().and_then(|e| u32::try_from(e).ok()) {
        Some(
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND | ERROR_INVALID_NAME | ERROR_BAD_PATHNAME
            | ERROR_INVALID_DRIVE,
        ) => Fail::Gone,
        Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION) => Fail::InUse,
        _ => Fail::Unread,
    }
}

/// `path` as Windows takes it at its word: longer than 260 characters, and with a dot or a space at
/// the end of a name.
fn exact(path: &Path) -> PathBuf {
    let text = path.as_os_str();
    if text.to_string_lossy().starts_with(r"\\") {
        return path.to_path_buf();
    }
    let mut out = std::ffi::OsString::from(r"\\?\");
    out.push(text);
    out.into()
}

/// Whether `path` is on a drive of this PC: a network drive's files are never read.
fn is_here(path: &Path) -> bool {
    let first = path.to_string_lossy().chars().next();
    is_plain(path) && first.is_some_and(|l| Live.local_drive(l.to_ascii_uppercase()))
}

/// The attributes of the entry open as `h`, and its reparse point's tag.
fn attributes(h: &OwnedHandle) -> Result<(u32, u32), Fail> {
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
        return Err(fail(&io::Error::last_os_error()));
    }
    Ok((info.FileAttributes, info.ReparseTag))
}

fn is_link(attributes: u32, tag: u32) -> bool {
    attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 && tag & STANDS_FOR_ANOTHER != 0
}

fn facts(h: &OwnedHandle) -> Result<Facts, Fail> {
    let info = by_handle(h).map_err(|_| Fail::Unread)?;
    let id = identity(h).map_err(|_| Fail::Unread)?;
    let whole = |high: u32, low: u32| (u64::from(high) << 32) | u64::from(low);
    Ok(Facts {
        identity: id.map(|i| Identity {
            volume: i.volume,
            id: i.id,
        }),
        links: info.nNumberOfLinks,
        size: whole(info.nFileSizeHigh, info.nFileSizeLow),
        modified: whole(
            info.ftLastWriteTime.dwHighDateTime,
            info.ftLastWriteTime.dwLowDateTime,
        ),
    })
}

/// A plain file open for its content.
struct Open {
    handle: OwnedHandle,
    file: std::fs::File,
}

impl Read for Open {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }
}

impl Seek for Open {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

impl Content for Open {
    fn facts(&self) -> Result<Facts, Fail> {
        facts(&self.handle)
    }
}

fn open(path: &Path, share: u32) -> Result<Box<dyn Content>, Fail> {
    let path = exact(path);
    let seen = super::open_path(&path, FILE_READ_ATTRIBUTES, super::SHARE_ALL, false)
        .map_err(|e| fail(&e))?;
    let (is, tag) = attributes(&seen)?;
    if is & (FILE_ATTRIBUTE_DIRECTORY | AWAY) != 0 || is_link(is, tag) {
        return Err(Fail::Other);
    }
    // By its content as programs see it: a file stored in another way (compressed, joined with
    // others by a server) has other bytes under its reparse point.
    let file = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(share)
        .custom_flags(FILE_FLAG_SEQUENTIAL_SCAN | FILE_FLAG_OPEN_NO_RECALL)
        .open(&path)
        .map_err(|e| fail(&e))?;
    let handle = OwnedHandle::from(file.try_clone().map_err(|_| Fail::Unread)?);
    let same = facts(&seen)? == facts(&handle)?
        && super::final_path(&seen).ok() == super::final_path(&handle).ok();
    if !same {
        return Err(Fail::Gone);
    }
    Ok(Box::new(Open { handle, file }))
}

impl Disk for ThisPc {
    fn resolve(&self, path: &Path) -> Result<Place, Fail> {
        // As the person wrote it, on a drive of this PC.
        if !is_here(path) {
            return Err(Fail::Gone);
        }
        self.place(path, true)
    }

    fn folder(&self, path: &Path) -> Result<Place, Fail> {
        self.place(&exact(path), false)
    }

    fn list(&self, path: &Path, each: &mut dyn FnMut(Entry) -> bool) -> Result<(), Fail> {
        for entry in std::fs::read_dir(exact(path)).map_err(|e| fail(&e))? {
            // Both from the listing itself: nothing is opened.
            let entry = entry.map_err(|e| fail(&e))?;
            let md = entry.metadata().map_err(|e| fail(&e))?;
            let is = md.file_attributes();
            let kind = if md.file_type().is_symlink() {
                Kind::Link
            } else if is & AWAY != 0 {
                Kind::Online
            } else if md.is_dir() {
                Kind::Folder
            } else {
                Kind::File
            };
            let go_on = each(Entry {
                name: entry.file_name(),
                kind,
                size: md.file_size(),
                modified: md.last_write_time(),
                read_only: is & FILE_ATTRIBUTE_READONLY != 0,
                hidden: is & FILE_ATTRIBUTE_HIDDEN != 0,
                system: is & FILE_ATTRIBUTE_SYSTEM != 0,
            });
            if !go_on {
                break;
            }
        }
        Ok(())
    }

    fn open(&self, path: &Path) -> Result<Box<dyn Content + '_>, Fail> {
        open(path, super::SHARE_ALL)
    }

    fn hold(&self, path: &Path) -> Result<Box<dyn Content + '_>, Fail> {
        open(path, FILE_SHARE_READ)
    }
}

/// The account's own folders a search starts with: Desktop, Documents, Downloads, Music, Pictures and
/// Videos, those that are on a drive of this PC.
pub fn persons_folders() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for name in [
        "Desktop",
        "Personal",
        // Downloads has no other name there.
        "{374DE290-123F-4565-9164-39C4925E467B}",
        "My Music",
        "My Pictures",
        "My Video",
    ] {
        let folder = super::shell_folder(name).map(PathBuf::from);
        if let Some(f) = folder.filter(|f| is_here(f) && !out.contains(f)) {
            out.push(f);
        }
    }
    out
}

/// The folders of Windows and of programs, from the machine's own registry, beside those the rules
/// know by name; and Mister Cleaner's data folder.
pub fn programs_folders() -> Vec<PathBuf> {
    let machine = super::machine_folders();
    let mut out: Vec<PathBuf> = [
        machine.windows,
        machine.program_data,
        machine.program_files,
        machine.program_files_x86,
        machine.common_files,
        machine.common_files_x86,
        mcl_ipc::data_dir(),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut personal = persons_folders();
    personal.extend(machine.public);
    for profile in profiles() {
        out.push(profile.join("AppData"));
        personal.push(profile);
    }
    let registered: Vec<String> = super::icon::uninstall_icons()
        .into_iter()
        .filter_map(|e| e.install_location)
        .collect();
    out.extend(install_folders(&registered, &personal));
    out
}

/// Every account's profile folder.
fn profiles() -> Vec<PathBuf> {
    const LIST: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList";
    let Some(windows) = super::system_dir() else {
        return Vec::new();
    };
    let sids = super::programs::ThisPc
        .keys(Hive::Machine, LIST)
        .unwrap_or_default();
    sids.iter()
        .filter_map(|sid| {
            super::reg_value_unexpanded(&format!(r"{LIST}\{sid}"), "ProfileImagePath")
        })
        .filter_map(|raw| super::expand_system(&raw, &windows).ok())
        .collect()
}

/// A file's time (100 ns since 1601) as this PC's clock shows it.
pub fn local_time(modified: u64) -> Option<String> {
    use mcl_sysinfo::os::OsSystem;
    let unix = i64::try_from(modified / 10_000_000).ok()? - 11_644_473_600;
    super::OsWin.local(unix).map(|s| s.text())
}

/// Only in a temporary folder of each test's own.
#[cfg(test)]
mod tests {
    use super::*;
    use mcl_duplicates::rules::{Ignore, Match};
    use mcl_duplicates::{Settings, search};
    use std::fs;

    fn settings(folder: &Path) -> Settings {
        Settings {
            by: Match {
                name: false,
                ..Match::default()
            },
            ignore: Ignore::default(),
            include: vec![folder.to_path_buf()],
            exclude: Vec::new(),
        }
    }

    /// The temporary folder is in AppData as a rule, which a search stays out of; elsewhere the two
    /// files are found.
    #[test]
    fn a_search_stays_out_of_appdata_on_this_pc_too() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("a"), "12345").unwrap();
        fs::write(tmp.path().join("b"), "12345").unwrap();
        let found = search(&ThisPc::here(), &settings(tmp.path()), &[], &mut |_| true).unwrap();
        let real = ThisPc::here().resolve(tmp.path()).unwrap().real;
        let own = real.components().any(|c| c.as_os_str() == "AppData");
        assert_eq!(found.groups.len(), usize::from(!own), "{own}");
        assert_eq!(found.left_out.own, u64::from(own));
    }

    /// While the disk is there, its thread sees placeholders as what they are; after, as before.
    /// (Windows before 10 1803 has no such switch.)
    #[test]
    fn online_only_files_are_seen_as_what_they_are() {
        const EXPOSED: i8 = 2;
        let first = Exposed::now().before();
        let pc = ThisPc::here();
        let meanwhile = Exposed::now().before();
        drop(pc);
        let after = Exposed::now().before();
        assert_eq!(after, first);
        assert_eq!(meanwhile, first.map(|_| EXPOSED));
    }

    /// Without the switch a cloud folder isn't listed and none of its files is opened; the search
    /// counts it. Other folders are searched.
    #[test]
    fn without_the_switch_cloud_folders_are_left_out() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("a"), "12345").unwrap();
        let mut pc = ThisPc::here();
        pc.exposed = Exposed::off();
        pc.in_cloud = |_| true;
        assert_eq!(pc.resolve(tmp.path()), Err(Fail::Cloud));
        assert_eq!(pc.folder(tmp.path()), Err(Fail::Cloud));
        let found = search(&pc, &settings(tmp.path()), &[], &mut |_| true).unwrap();
        assert_eq!((found.files, found.left_out.cloud), (0, 1));
        assert!(!found.whole());
        pc.in_cloud = |_| false;
        assert!(pc.folder(tmp.path()).is_ok());
    }

    #[test]
    fn a_folders_listing_and_its_files() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("plain.txt"), "12345").unwrap();
        fs::hard_link(tmp.path().join("plain.txt"), tmp.path().join("other.txt")).unwrap();
        // A name Windows' ordinary paths can't open.
        let dotted = exact(&tmp.path().join("dot."));
        fs::write(&dotted, "123").unwrap();
        fs::create_dir(tmp.path().join("folder")).unwrap();
        let mut seen = Vec::new();
        let list = ThisPc::here().list(tmp.path(), &mut |e| {
            seen.push((e.name.to_string_lossy().into_owned(), e.kind, e.size));
            true
        });
        assert_eq!(list, Ok(()));
        seen.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            seen,
            [
                ("dot.".into(), Kind::File, 3),
                ("folder".into(), Kind::Folder, 0),
                ("other.txt".into(), Kind::File, 5),
                ("plain.txt".into(), Kind::File, 5),
            ]
        );
        let facts = |name: &str| {
            ThisPc
                .open(&tmp.path().join(name))
                .unwrap()
                .facts()
                .unwrap()
        };
        assert_eq!(facts("plain.txt"), facts("other.txt"), "one file");
        assert_eq!(facts("plain.txt").links, 2);
        assert_ne!(facts("dot.").identity, facts("plain.txt").identity);
        let mut text = String::new();
        let mut open = ThisPc::here().open(&tmp.path().join("dot.")).unwrap();
        open.read_to_string(&mut text).unwrap();
        assert_eq!(text, "123");
        let gone = ThisPc::here().open(&tmp.path().join("gone")).err();
        assert_eq!(gone, Some(Fail::Gone));
        let folder = ThisPc::here().open(&tmp.path().join("folder")).err();
        assert_eq!(folder, Some(Fail::Other));
    }

    /// While a file is held nobody writes, renames or deletes it; after, anybody.
    #[test]
    fn a_held_file_stays_as_it_is() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("kept");
        fs::write(&path, "12345").unwrap();
        let held = ThisPc::here().hold(&path).unwrap();
        assert!(fs::write(&path, "other").is_err());
        assert!(fs::remove_file(&path).is_err());
        assert!(fs::rename(&path, tmp.path().join("moved")).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "12345");
        drop(held);
        fs::write(&path, "other").unwrap();
        fs::remove_file(&path).unwrap();
    }

    /// A file another program is writing can't be held.
    #[test]
    fn a_file_open_for_writing_is_in_use() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("busy");
        let busy = fs::File::create(&path).unwrap();
        assert_eq!(ThisPc::here().hold(&path).err(), Some(Fail::InUse));
        assert!(ThisPc::here().open(&path).is_ok(), "looking at it is fine");
        drop(busy);
    }

    #[test]
    fn another_computers_folders_are_not_asked_for() {
        for p in [
            r"\\server\share",
            r"\\?\UNC\server\share",
            "Docs",
            r"C:Docs",
        ] {
            assert_eq!(ThisPc::here().resolve(Path::new(p)), Err(Fail::Gone), "{p}");
        }
    }
}
