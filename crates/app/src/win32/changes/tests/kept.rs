//! What a folder kept open keeps: whether another program can still rename, delete or swap it, or
//! the folder above it, or make a link of it, while its files are worked on from its handle. Every
//! way is tried on a folder of the test's own.

use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use mcl_changes::{Change, Engine, Outcome, RunProgress, UndoOptions};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_READ_ATTRIBUTES, FILE_WRITE_ATTRIBUTES,
};

use super::super::super::tests::junction;
use super::super::super::{SHARE_ALL, entry_kind, open_path};
use super::super::kept::KEPT;
use super::super::*;
use super::Probe;
use super::engine::World;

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

// ---- The engine and the calls over folders kept open ----

fn yes(_: &SysError) -> bool {
    true
}

/// A world whose `work\cache` holds these files, and that folder.
fn cache(names: &[&str]) -> (World, PathBuf) {
    let w = World::new();
    let cache = w.work().join("cache");
    std::fs::create_dir(&cache).unwrap();
    for name in names {
        std::fs::write(cache.join(name), format!("content of {name}")).unwrap();
    }
    (w, cache)
}

fn clean(w: &World, path: PathBuf) -> Change {
    Change::Clean {
        path,
        root: w.work(),
    }
}

fn opened(w: &World) -> Engine<Probe> {
    Engine::open(w.system(), w.config())
        .expect("engine opens")
        .0
}

/// Every answer about a place is the one a new walk gives, whatever is there and however it is
/// spelled, and the folders are really kept meanwhile.
#[test]
fn the_answers_are_those_of_a_new_walk() {
    let (w, cache) = cache(&["a file with a long name.tmp", "b.tmp"]);
    std::fs::create_dir(cache.join("inner")).unwrap();
    std::fs::write(cache.join("inner").join("c.tmp"), b"c").unwrap();
    junction(&cache.join("link"), &w.root().join("data"));
    std::fs::write(w.data().join("d.tmp"), b"d").unwrap();
    let text = cache.display().to_string();
    let paths: Vec<PathBuf> = [
        "",
        r"\a file with a long name.tmp",
        r"\A FILE with a long name.TMP",
        r"\AFILEW~1.TMP",
        r"\b.tmp",
        r"\b.tmp. .",
        r"\missing.tmp",
        r"\missing\b.tmp",
        r"\b.tmp\below a file",
        r"\inner",
        r"\inner\c.tmp",
        r"\link",
        r"\link\d.tmp",
    ]
    .iter()
    .flat_map(|end| {
        let path = format!("{text}{end}");
        [path.to_uppercase(), format!(r"\\?\{path}"), path]
    })
    .map(PathBuf::from)
    .chain(cache.ancestors().skip(1).map(Path::to_owned))
    .collect();
    let sys = Win32System::new();
    let all = |p: &Path| {
        let id = sys.file_id(p);
        let security = match &id {
            Ok(Some(id)) => Some(sys.file_security(p, *id)),
            _ => None,
        };
        (
            sys.link_on_path(p),
            sys.path_info(p),
            sys.canonical_path(p),
            sys.look(p),
            id,
            security,
        )
    };
    let mut most = 0;
    for path in &paths {
        let walked = all(path);
        let group = sys.keep_folders();
        assert_eq!(all(path), walked, "{}", path.display());
        // Asked again, now that they are open.
        assert_eq!(all(path), walked, "{}", path.display());
        most = most.max(kept::open_now());
        drop(group);
        assert_eq!(kept::open_now(), 0);
    }
    assert!(most > cache.components().count() - 2, "{most} kept");
}

/// While its files are cleaned, or put back, nobody renames or deletes the folder or one above it;
/// afterwards everyone can, and nothing of it is open.
#[test]
fn the_folder_cant_be_swapped_while_its_files_go_and_is_free_afterwards() {
    let names = ["a.tmp", "b.tmp", "c.tmp"];
    let (w, cache) = cache(&names);
    let mut engine = opened(&w);
    let changes = names.map(|n| clean(&w, cache.join(n))).to_vec();
    let preview = engine.preview("Test", changes);
    assert_eq!(kept::open_now(), 0);
    let tried = Rc::new(RefCell::new(Vec::new()));
    let (folder, above, seen) = (cache.clone(), w.work(), tried.clone());
    engine.system_mut().hook = Some(Box::new(move |what: &str, _: &Path| {
        if what == "take_file" || what == "move_path" {
            for from in [&folder, &above] {
                let to = from.with_file_name("elsewhere");
                let there = std::fs::rename(from, &to).is_err() && from.exists();
                seen.borrow_mut().push(there);
            }
        }
    }));
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.done, vec![1, 2, 3], "{report:?}");
    assert_eq!(kept::open_now(), 0);
    assert_eq!(*tried.borrow(), vec![true; 6]);
    tried.borrow_mut().clear();
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(*tried.borrow(), vec![true; 6]);
    engine.system_mut().hook = None;
    assert_eq!(kept::open_now(), 0);
    std::fs::rename(&cache, w.work().join("elsewhere")).expect("free again");
}

/// A folder emptied by the clean can be made a link while it is kept: the next file isn't looked
/// for in it any more, and nothing where the link leads is touched.
#[test]
fn a_kept_folder_made_a_link_is_left_at_once() {
    let (w, cache) = cache(&["a.tmp"]);
    let outside = w.root().join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("b.tmp"), b"theirs").unwrap();
    std::fs::write(outside.join("a.tmp"), b"theirs").unwrap();
    let sys = Win32System::new();
    let _group = sys.keep_folders();
    assert!(sys.look(&cache.join("a.tmp")).unwrap().is_some());
    let parts = Parts::of(&cache).unwrap();
    assert!(through(&parts, parts.names.len()).is_ok() && kept::open_now() > 0);
    std::fs::remove_file(cache.join("a.tmp")).unwrap();
    make_link(&theirs(&cache, Attack::Link).unwrap(), &outside).expect("empty: it can be");
    let e = through(&parts, parts.names.len()).expect_err("a link now");
    assert_eq!(e.kind, ErrorKind::Changed);
    assert_eq!(kept::open_now(), 0);
    assert_eq!(
        sys.link_on_path(&cache.join("b.tmp")).unwrap(),
        Some(cache.clone())
    );
    assert_eq!(
        sys.look(&cache.join("b.tmp")).unwrap_err().kind,
        ErrorKind::Changed
    );
}

/// A folder above that isn't empty can still be marked (as a sync program marks its folders): every
/// folder on the way is asked, not only the last.
#[test]
fn a_mark_on_a_folder_above_is_seen() {
    let (w, cache) = cache(&["a.tmp"]);
    let sys = Win32System::new();
    let _group = sys.keep_folders();
    let parts = Parts::of(&cache.join("a.tmp")).unwrap();
    assert!(reach(&parts, &STEP).is_ok() && kept::open_now() > 0);
    /// ERROR_DIR_NOT_EMPTY: a Windows without such marks (7) has nothing to see here.
    const NOT_EMPTY: i32 = 145;
    match mark(&theirs(&w.work(), Attack::Link).unwrap(), true) {
        Err(e) if e.raw_os_error() == Some(NOT_EMPTY) => {
            println!("not checked: this Windows marks no folder that isn't empty");
            return;
        }
        marked => marked.expect("marked, though not empty"),
    }
    let e = reach(&parts, &STEP).expect_err("marked");
    assert_eq!((e.kind, kept::open_now()), (ErrorKind::Changed, 0));
    mark(&theirs(&w.work(), Attack::Link).unwrap(), false).expect("unmarked");
    assert!(reach(&parts, &STEP).is_ok());
}

/// Sets, or takes off, a mark of nobody's (not Microsoft's) that a folder with something in it can
/// carry.
fn mark(h: &OwnedHandle, set: bool) -> std::io::Result<()> {
    use windows_sys::Win32::System::IO::DeviceIoControl;
    const SET: u32 = 0x0009_00A4;
    const DELETE_MARK: u32 = 0x0009_00AC;
    /// The bit that allows it on such a folder, and a number no program has.
    const TAG: u32 = 0x1000_0000 | 0x0ABC;
    let data = [7u8; 4];
    let mut buf = TAG.to_le_bytes().to_vec();
    buf.extend((if set { data.len() as u16 } else { 0 }).to_le_bytes());
    buf.extend([0, 0]);
    buf.extend([0x4D; 16]);
    if set {
        buf.extend(data);
    }
    let mut n = 0;
    // SAFETY: an open handle; the buffer outlives the call, which isn't overlapped.
    let done = unsafe {
        DeviceIoControl(
            h.as_raw_handle(),
            if set { SET } else { DELETE_MARK },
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

/// Another program has the folder open and may delete it: it can't be kept, and its files go as
/// they did without.
#[test]
fn a_folder_that_cant_be_kept_is_walked_as_before() {
    let (w, cache) = cache(&["a.tmp", "b.tmp"]);
    let _theirs = theirs(&cache, Attack::Rename).unwrap();
    let mut engine = opened(&w);
    let changes = vec![
        clean(&w, cache.join("a.tmp")),
        clean(&w, cache.join("b.tmp")),
    ];
    let preview = engine.preview("Test", changes);
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.done, vec![1, 2], "{report:?}");
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(
        std::fs::read(cache.join("b.tmp")).unwrap(),
        b"content of b.tmp"
    );
}

/// The folder itself goes in the same group as its files, and comes back before them: it isn't kept
/// open then.
#[test]
fn a_folder_goes_after_its_files_in_one_group() {
    let (w, cache) = cache(&["a.tmp", "b.tmp"]);
    let mut engine = opened(&w);
    let changes = vec![
        clean(&w, cache.join("a.tmp")),
        clean(&w, cache.join("b.tmp")),
        Change::RemoveEmptyFolder {
            path: cache.clone(),
            root: Some(w.work()),
        },
    ];
    let preview = engine.preview("Test", changes);
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.done, vec![1, 2, 3], "{report:?}");
    assert!(!cache.exists());
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(
        std::fs::read(cache.join("a.tmp")).unwrap(),
        b"content of a.tmp"
    );
}

/// A folder that is kept is deleted all the same, with what is in it or empty: it is closed first.
#[test]
fn a_kept_folder_can_be_deleted() {
    let (w, cache) = cache(&["a.tmp"]);
    let mut sys = Win32System::new();
    let _group = sys.keep_folders();
    let (tree, empty) = (w.work().join("tree"), w.work().join("empty"));
    for folder in [&tree, &empty] {
        std::fs::create_dir(folder).unwrap();
        std::fs::write(folder.join("a.tmp"), b"a").unwrap();
        assert!(sys.look(&folder.join("a.tmp")).unwrap().is_some());
    }
    std::fs::remove_file(empty.join("a.tmp")).unwrap();
    // Both are kept: neither can be deleted by anyone else.
    for folder in [&tree, &empty] {
        assert!(
            theirs(folder, Attack::Delete).is_err(),
            "{}",
            folder.display()
        );
    }
    let id = |sys: &Win32System, p: &Path| sys.file_id(p).unwrap().unwrap();
    let (tree_id, empty_id) = (id(&sys, &tree), id(&sys, &empty));
    sys.delete_tree(&tree, tree_id).expect("closed first");
    sys.delete_empty_folder(&empty, empty_id)
        .expect("closed first");
    assert!(!tree.exists() && !empty.exists() && cache.exists());
}

/// However a group ends, nothing stays open: stopped, or with an error on the way out.
#[test]
fn a_stopped_batch_keeps_nothing_open() {
    let (w, cache) = cache(&["a.tmp", "b.tmp", "c.tmp"]);
    let mut engine = opened(&w);
    let names = ["a.tmp", "b.tmp", "c.tmp"];
    let changes = names.map(|n| clean(&w, cache.join(n))).to_vec();
    let preview = engine.preview("Test", changes);
    let progress = RunProgress::new();
    let (stop, open) = (progress.clone(), Rc::new(Cell::new(0)));
    let seen = open.clone();
    engine.system_mut().hook = Some(Box::new(move |_: &str, _: &Path| {
        seen.set(kept::open_now());
        stop.stop();
    }));
    let report = engine
        .run_with_progress(&preview, &mut yes, &progress)
        .expect("batch runs");
    assert_eq!((report.outcome, report.done), (Outcome::Stopped, vec![1]));
    assert!(open.get() > 0);
    assert_eq!(kept::open_now(), 0);
}

/// `path` through its volume's own name (`\\?\Volume{…}\…`): a text that isn't the real path, as the
/// letter of a made-up drive (`subst`) is none. (Such a letter would be there for the whole account.)
fn by_its_volume(path: &Path) -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Storage::FileSystem::VOLUME_NAME_GUID;
    let h = open_path(path, FILE_READ_ATTRIBUTES, SHARE_ALL, false).unwrap();
    let text = super::super::super::final_path_as(&h, VOLUME_NAME_GUID).unwrap();
    PathBuf::from(std::ffi::OsString::from_wide(&text))
}

/// Of a folder whose text isn't its real path nothing is kept: its files are refused in a group as
/// they are without one.
#[test]
fn a_folder_that_isnt_where_its_path_says_isnt_kept() {
    let (_w, cache) = cache(&["a.tmp"]);
    let real = cache.join("a.tmp");
    let given = by_its_volume(&real);
    assert!(given.to_string_lossy().starts_with(r"\\?\Volume{"));
    let sys = Win32System::new();
    let id = sys.file_id(&real).unwrap().unwrap();
    let refused = |when: &str| {
        // The same file, by a name that isn't its place.
        assert_eq!(sys.file_id(&given).unwrap(), Some(id), "{when}");
        let e = sys.file_security(&given, id).expect_err(when);
        assert_eq!(e.kind, ErrorKind::Changed, "{when}: {e}");
    };
    refused("without a group");
    let _group = sys.keep_folders();
    refused("in a group");
    refused("in a group, asked again");
    assert_eq!(kept::open_now(), 0);
    sys.file_security(&real, id).expect("by its real path");
    assert!(kept::open_now() > 0);
}

/// The folder a file goes to is made a link after its handle was opened: the file isn't moved.
#[test]
fn nothing_moves_into_a_folder_made_a_link_since() {
    let (w, cache) = cache(&["a.tmp"]);
    let (into, outside) = (w.work().join("into"), w.root().join("outside"));
    std::fs::create_dir(&into).unwrap();
    std::fs::create_dir(&outside).unwrap();
    let parts = |p: &Path| Parts::of(p).unwrap();
    let to = through(&parts(&into), parts(&into).names.len()).unwrap();
    let alone = Relative {
        access: DELETE | FILE_READ_ATTRIBUTES,
        share: 0,
        ..STEP
    };
    let file = reach(&parts(&cache.join("a.tmp")), &alone).unwrap();
    make_link(&theirs(&into, Attack::Link).unwrap(), &outside).expect("empty: it can be");
    let e = rename_into(&file, &to, OsStr::new("held")).expect_err("a link now");
    assert_eq!(e.kind, ErrorKind::Changed, "{e}");
    drop(file);
    assert!(cache.join("a.tmp").exists());
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
}

/// Windows can show a program the cloud's folders as plain ones. Whatever it shows this thread, a
/// kept folder is asked with them shown as what they are: when it is opened, each time a file is
/// reached through it, and when it is asked itself.
#[test]
fn kept_folders_are_asked_with_the_clouds_shown() {
    /// PHCM_DISGUISE_PLACEHOLDER and PHCM_EXPOSE_PLACEHOLDERS (ntifs.h).
    const DISGUISED: i8 = 1;
    const SHOWN: i8 = 2;
    let (_w, cache) = cache(&["a.tmp"]);
    let Some(before) = take::swap_mode(DISGUISED) else {
        println!("not checked: this Windows hides no such folder");
        return;
    };
    let asked = || kept::ASKED.take();
    let parts = Parts::of(&cache).unwrap();
    let n = parts.names.len();
    let _group = kept::keep();
    asked();
    // Opened, each folder asked once below the root, then all of them for the first use.
    through(&parts, n).unwrap();
    assert_eq!(asked(), vec![SHOWN; n + n + 1]);
    through(&parts, n).unwrap();
    assert_eq!(asked(), vec![SHOWN; n + 1]);
    assert!(kept::id_of(&parts).is_some());
    assert_eq!(asked(), vec![SHOWN]);
    // Given back each time.
    assert_eq!(take::swap_mode(before), Some(DISGUISED));
}

/// The remembered identity is a plain folder's only: one made a link is looked up anew.
#[test]
fn a_kept_folder_made_a_link_is_known_by_no_remembered_identity() {
    let (w, cache) = cache(&[]);
    let _group = kept::keep();
    let parts = Parts::of(&cache).unwrap();
    through(&parts, parts.names.len()).unwrap();
    assert!(kept::id_of(&parts).is_some());
    make_link(&theirs(&cache, Attack::Link).unwrap(), &w.data()).expect("empty: it can be");
    assert!(kept::id_of(&parts).is_none());
}

/// While the content of a file is copied, which can take long, no folder is kept.
#[test]
fn nothing_is_kept_while_a_content_is_copied() {
    let (w, cache) = cache(&["a.log"]);
    let (log, copy) = (cache.join("a.log"), w.work().join("copy"));
    let mut sys = Win32System::new();
    let _group = sys.keep_folders();
    let id = sys.file_id(&log).unwrap().unwrap();
    assert!(sys.look(&log).unwrap().is_some() && kept::open_now() > 0);
    sys.copy_file(&log, &copy, id).unwrap();
    assert_eq!(kept::open_now(), 0);
    assert!(sys.look(&log).unwrap().is_some() && kept::open_now() > 0);
    sys.write_back(&copy, &log, id, false).unwrap();
    assert_eq!(kept::open_now(), 0);
    assert_eq!(std::fs::read(&log).unwrap(), b"content of a.log");
}

/// An undo that can't move one file back looks at it again in the holding area and locks it again,
/// all while the folders are open; the others come back, and the next undo brings it.
#[test]
fn a_file_that_couldnt_go_back_is_locked_again_while_folders_are_open() {
    let names = ["a.tmp", "b.tmp", "c.tmp"];
    let (w, cache) = cache(&names);
    let mut engine = opened(&w);
    let changes = names.map(|n| clean(&w, cache.join(n))).to_vec();
    let preview = engine.preview("Test", changes);
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.done, vec![1, 2, 3], "{report:?}");
    // Another program opens the second one alone, right before it is moved back.
    type Steps = Vec<(String, PathBuf, bool)>;
    let theirs = Rc::new(RefCell::new(None));
    let steps = Rc::new(RefCell::new(Steps::new()));
    let (open, seen, mut moves) = (theirs.clone(), steps.clone(), 0);
    engine.system_mut().hook = Some(Box::new(move |what: &str, path: &Path| {
        use std::os::windows::fs::OpenOptionsExt;
        let mut steps = seen.borrow_mut();
        steps.push((what.to_owned(), path.to_owned(), kept::open_now() > 0));
        if what == "move_path" {
            moves += 1;
            if moves == 2 {
                let alone = std::fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(path);
                *open.borrow_mut() = Some(alone.expect("its own rights are back"));
            }
        }
    }));
    let undo = engine.undo_batch(1, UndoOptions::default());
    engine.system_mut().hook = None;
    assert_eq!(kept::open_now(), 0);
    let failed: Vec<u32> = undo.failed.iter().map(|f| f.1).collect();
    assert_eq!(failed, vec![2], "{:?}", undo.failed);
    let there = names.map(|n| cache.join(n).exists());
    assert_eq!(there, [true, false, true]);
    // Its rights were set again after the move that failed, the folders open.
    let steps = steps.borrow();
    let moved: Vec<usize> = (0..steps.len())
        .filter(|&i| steps[i].0 == "move_path")
        .collect();
    let (what, held, open) = &steps[moved[1] + 1];
    assert_eq!((what.as_str(), *open), ("set_file_security", true));
    assert_eq!(*held, steps[moved[1]].1);
    let sys = engine.system_mut();
    let id = sys.file_id(held).unwrap().expect("still held");
    assert!(sys.has_held_security(held, id).unwrap(), "locked again");
    drop(theirs.borrow_mut().take());
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(
        std::fs::read(cache.join("b.tmp")).unwrap(),
        b"content of b.tmp"
    );
}
