//! What a folder kept open keeps: whether another program can still rename, delete or swap it, or
//! the folder above it, or make a link of it, while its files are worked on from its handle. Every
//! way is tried on a folder of the test's own.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};

use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
    FILE_WRITE_ATTRIBUTES,
};

use super::super::super::{SHARE_ALL, entry_kind, open_path};
use super::super::*;
use super::engine::World;

/// A folder held while its files are worked on: listed, so that its sharing counts, and not shared
/// for deletion.
const KEPT: Relative<'static> = Relative {
    access: FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES,
    share: FILE_SHARE_READ | FILE_SHARE_WRITE,
    ..STEP
};

/// What the other program does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Attack {
    Rename,
    /// As newer Windows renames, open or not.
    RenamePosix,
    /// Its name goes at once, where Windows can do that (10, 1809 and later).
    Delete,
    /// As every Windows deletes: gone when the last handle closes.
    DeletePlain,
    Link,
}

/// What became of it.
#[derive(Debug, PartialEq)]
enum End {
    /// The folder is where its path says, itself.
    Stayed,
    /// It is a link now, and its handle says so.
    Seen,
    /// It couldn't be kept open: the other program was first. Today's way is taken then.
    NotKept,
    /// The handle still looks like the folder, and the path leads elsewhere.
    Fooled,
}

/// The other program's handle on a folder: all it can ask for, everything shared.
fn theirs(path: &Path, attack: Attack) -> std::io::Result<OwnedHandle> {
    let access = match attack {
        Attack::Link => FILE_WRITE_ATTRIBUTES | FILE_READ_ATTRIBUTES,
        _ => DELETE | FILE_WRITE_ATTRIBUTES | FILE_READ_ATTRIBUTES,
    };
    open_path(path, access, SHARE_ALL, false)
}

/// Renames the entry open as `h` to `to` with `FILE_RENAME_FLAG_POSIX_SEMANTICS`.
fn rename_posix(h: &OwnedHandle, to: &Path) -> std::io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_RENAME_INFO, FileRenameInfoEx, SetFileInformationByHandle,
    };
    const POSIX_SEMANTICS: u32 = 2;
    let wide: Vec<u16> = to.as_os_str().encode_wide().collect();
    let names_at = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    let size = names_at + (wide.len() + 1) * 2;
    let mut buf = vec![0u64; size.div_ceil(8) + 1];
    let info = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: `buf` is zeroed, aligned, and holds the structure and the name after it.
    let done = unsafe {
        (*info).Anonymous.Flags = POSIX_SEMANTICS;
        (*info).FileNameLength = (wide.len() * 2) as u32;
        std::ptr::copy_nonoverlapping(
            wide.as_ptr().cast::<u8>(),
            buf.as_mut_ptr().cast::<u8>().add(names_at),
            wide.len() * 2,
        );
        SetFileInformationByHandle(
            h.as_raw_handle(),
            FileRenameInfoEx,
            buf.as_ptr().cast(),
            size as u32,
        )
    };
    match done {
        0 => Err(std::io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// Makes the folder open as `h` a junction to `target`, by its handle.
fn make_link(h: &OwnedHandle, target: &Path) -> std::io::Result<()> {
    use windows_sys::Win32::System::IO::DeviceIoControl;
    const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
    const MOUNT_POINT: u32 = 0xA000_0003;
    let shown: Vec<u16> = target.as_os_str().encode_wide().collect();
    let mut name: Vec<u16> = OsStr::new(r"\??\").encode_wide().collect();
    name.extend(&shown);
    let mut data: Vec<u8> = Vec::new();
    let lens = (name.len() as u16 * 2, shown.len() as u16 * 2);
    for n in [0, lens.0, lens.0 + 2, lens.1] {
        data.extend(n.to_le_bytes());
    }
    for unit in name.iter().chain(&[0]).chain(&shown).chain(&[0]) {
        data.extend(unit.to_le_bytes());
    }
    let mut buf = MOUNT_POINT.to_le_bytes().to_vec();
    buf.extend((data.len() as u16).to_le_bytes());
    buf.extend([0, 0]);
    buf.extend(data);
    let mut n = 0;
    // SAFETY: an open handle; the buffer outlives the call, which isn't overlapped.
    let done = unsafe {
        DeviceIoControl(
            h.as_raw_handle(),
            FSCTL_SET_REPARSE_POINT,
            buf.as_ptr().cast(),
            buf.len() as u32,
            std::ptr::null_mut(),
            0,
            &mut n,
            std::ptr::null_mut(),
        )
    };
    match done {
        0 => Err(std::io::Error::last_os_error()),
        _ => Ok(()),
    }
}

fn attack(h: OwnedHandle, how: Attack, place: &Path, away: &Path) -> Result<(), String> {
    let text = |e: std::io::Error| e.to_string();
    match how {
        Attack::Rename => {
            let parent = Parts::of(away.parent().expect("a folder")).expect("a path");
            let into = through(&parent, parent.names.len()).expect("the folder it goes to");
            rename_into(&h, &into, away.file_name().expect("a name")).map_err(|e| e.to_string())?;
        }
        Attack::RenamePosix => rename_posix(&h, away).map_err(text)?,
        Attack::Delete => mark_deleted(&h).map_err(|e| e.to_string())?,
        Attack::DeletePlain => mark_deleted_plainly(&h).map_err(|e| e.to_string())?,
        Attack::Link => make_link(&h, away.parent().expect("a folder")).map_err(text)?,
    }
    drop(h);
    // The swap: something else in its place.
    if how != Attack::Link && std::fs::symlink_metadata(place).is_err() {
        std::fs::create_dir_all(place).map_err(text)?;
    }
    Ok(())
}

/// One case: which folder is attacked, with a file in the kept one or not, and who opened first.
fn case(keep: &Relative<'_>, how: Attack, above: bool, full: bool, first: bool) -> (End, String) {
    let w = World::new();
    let outer = w.work().join("outer");
    let kept: PathBuf = outer.join("kept");
    std::fs::create_dir_all(&kept).unwrap();
    if full {
        std::fs::write(kept.join("a.tmp"), b"a").unwrap();
    }
    let place = if above { &outer } else { &kept };
    let away = w.work().join("away");
    let before = first.then(|| theirs(place, how).expect("nobody keeps it yet"));
    let parts = Parts::of(&kept).unwrap();
    let h = match reach(&parts, keep) {
        Ok(h) => h,
        Err(e) => return (End::NotKept, e.to_string()),
    };
    let id = identity(&h).unwrap().expect("an identity");
    let said = match before.map_or_else(|| theirs(place, how), Ok) {
        Err(e) => format!("not even opened: {e}"),
        Ok(h) => match attack(h, how, place, &away) {
            Ok(()) => "done".to_owned(),
            Err(e) => e,
        },
    };
    if entry_kind(&h).ok() != Some(Kind::Folder) {
        return (End::Seen, said);
    }
    let there = through(&parts, parts.names.len()).ok();
    let there = there.and_then(|h| identity(&h).ok().flatten());
    match there {
        Some(now) if (now.volume, now.id) == (id.volume, id.id) => (End::Stayed, said),
        _ => (End::Fooled, said),
    }
}

/// Every case, each on its line, and their count last; how many fooled the handle.
fn all(name: &str, keep: &Relative<'_>) -> usize {
    use Attack::*;
    let (mut cases, mut fooled) = (0, 0);
    for how in [Rename, RenamePosix, Delete, DeletePlain, Link] {
        for above in [false, true] {
            for full in [false, true] {
                for first in [false, true] {
                    let (end, said) = case(keep, how, above, full, first);
                    println!(
                        "{name} | {how:?} | {} | {} | {} | {end:?} | {said}",
                        if above {
                            "the folder above"
                        } else {
                            "the folder"
                        },
                        if full { "a file in it" } else { "empty" },
                        if first {
                            "they were first"
                        } else {
                            "we were first"
                        },
                    );
                    cases += 1;
                    fooled += usize::from(end == End::Fooled);
                }
            }
        }
    }
    println!("{name}: {cases} cases, {fooled} fooled");
    assert_eq!(cases, 40);
    fooled
}

#[test]
fn a_folder_kept_open_stays_or_says_it_is_a_link() {
    assert_eq!(all("kept", &KEPT), 0);
}

/// Why it isn't opened as the walk opens a folder: that keeps nobody from anything.
#[test]
fn a_folder_open_for_its_attributes_only_can_be_swapped() {
    assert!(all("attributes only", &STEP) > 0);
}

/// What the work itself needs: with both folders and each folder above them kept open, a file
/// opened alone still moves from one to the other and back, and a new one can be made in them.
#[test]
fn files_move_between_folders_kept_open() {
    let w = World::new();
    let (a, b) = (w.work().join("a"), w.work().join("b"));
    std::fs::create_dir(&a).unwrap();
    std::fs::create_dir(&b).unwrap();
    std::fs::write(a.join("one.tmp"), b"one").unwrap();
    let keep = |path: &Path| -> Vec<OwnedHandle> {
        let parts = Parts::of(path).unwrap();
        let root = open_path(&parts.root, KEPT.access, KEPT.share, true).expect("the drive");
        let mut all = vec![root];
        for name in &parts.names {
            let next = open_in(all.last().unwrap(), name, &KEPT).expect("each folder");
            all.push(next);
        }
        all
    };
    let (from, to) = (keep(&a), keep(&b));
    let (from, to) = (from.last().unwrap(), to.last().unwrap());
    let alone = Relative {
        access: DELETE | FILE_READ_ATTRIBUTES,
        share: 0,
        ..STEP
    };
    let h = open_in(from, OsStr::new("one.tmp"), &alone).unwrap();
    rename_into(&h, to, OsStr::new("held")).expect("into a kept folder");
    assert!(b.join("held").exists() && !a.join("one.tmp").exists());
    rename_into(&h, from, OsStr::new("one.tmp")).expect("back");
    drop(h);
    assert_eq!(std::fs::read(a.join("one.tmp")).unwrap(), b"one");
    std::fs::write(b.join("new"), b"new").expect("made by another program");
    println!("moves: into a kept folder and back");
}
