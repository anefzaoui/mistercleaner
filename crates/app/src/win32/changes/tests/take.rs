//! Files cleaned away one by one ([`Change::Clean`], #19) on this computer, in a test's own
//! folder: what "alone" means to Windows, what a move keeps, what counts as changed.

use std::os::windows::fs::{FileTimesExt, MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mcl_changes::{
    Action, BatchReport, Change, Engine, EngineError, EntryKind, ErrorKind, Left, OnDisk, Outcome,
    Refusal, SysError, System, Taken, UndoOptions,
};

use super::super::super::tests::scratch;
use super::super::{Win32System, system_function};
use super::engine::World;
use super::{Probe, id_of, kind, sddl, snapshot};

const SHARE_READ_WRITE: u32 = 3;
const SHARE_ALL: u32 = 7;
const OFFLINE: u32 = 0x1000;
const PINNED: u32 = 0x8_0000;
const READ_ONLY: u32 = 0x1;

fn yes(_: &SysError) -> bool {
    true
}

/// A world whose `work` folder holds these files.
fn world(names: &[&str]) -> World {
    let w = World::new();
    for name in names {
        std::fs::write(w.work().join(name), format!("content of {name}")).unwrap();
    }
    w
}

fn clean(w: &World, name: &str) -> Change {
    Change::Clean {
        path: w.work().join(name),
        root: w.work(),
    }
}

fn open(w: &World) -> Engine<Probe> {
    Engine::open(w.system(), w.config())
        .expect("engine opens")
        .0
}

/// Previews and cleans these files of `work`.
fn run(w: &World, engine: &mut Engine<Probe>, names: &[&str]) -> BatchReport {
    let preview = engine.preview("Test", names.iter().map(|n| clean(w, n)).collect());
    for item in preview.items() {
        assert_eq!(item.action, Action::Apply, "{}", item.text());
    }
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.outcome, Outcome::Complete, "{report:?}");
    report
}

/// The files of `work` as an undo must give them back (not `work` itself, whose write time its
/// files' comings and goings move).
fn files(w: &World) -> Vec<super::Entry> {
    let mut all = snapshot(&Win32System::new(), &w.work());
    all.retain(|e| !e.0.as_os_str().is_empty());
    all
}

#[test]
fn cleaned_files_are_held_and_come_back_exactly() {
    let w = world(&["a.tmp", "b.tmp"]);
    let hidden = w.work().join("b.tmp");
    std::fs::write(
        PathBuf::from(format!("{}:note", hidden.display())),
        b"stream",
    )
    .unwrap();
    set_attributes(&hidden, 0x2 | 0x20);
    let before = files(&w);
    let made = std::fs::metadata(&hidden).unwrap().creation_time();
    let mut engine = open(&w);
    let report = run(&w, &mut engine, &["a.tmp", "b.tmp"]);
    assert_eq!(report.done, vec![1, 2], "{report:?}");
    assert!(files(&w).is_empty());
    // Held for administrators (here: for the account the tests run as) only.
    let held = engine.holding_dir().join("b1").join("1");
    let rule = sddl(&Win32System::new(), &held);
    assert!(rule.contains("D:P"), "{rule}");
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(files(&w), before);
    assert_eq!(std::fs::metadata(&hidden).unwrap().creation_time(), made);
    let note = std::fs::read(PathBuf::from(format!("{}:note", hidden.display()))).unwrap();
    assert_eq!(note, b"stream");
}

/// Most programs that keep a file open let others delete it; the file is still theirs.
#[test]
fn a_file_another_program_has_open_is_left_whatever_it_shares() {
    let w = world(&["a.tmp", "shares.tmp", "keeps.tmp", "z.tmp"]);
    let names = ["a.tmp", "shares.tmp", "keeps.tmp", "z.tmp"];
    let reading = |name: &str, share: u32| {
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(share)
            .open(w.work().join(name))
            .unwrap()
    };
    let open_files = [
        reading("shares.tmp", SHARE_ALL),
        reading("keeps.tmp", SHARE_READ_WRITE),
    ];
    let mut engine = open(&w);
    let report = run(&w, &mut engine, &names);
    assert_eq!(report.done, vec![1, 4], "{report:?}");
    assert_eq!(report.left, vec![(2, Left::InUse), (3, Left::InUse)]);
    drop(open_files);
    assert_eq!(run(&w, &mut engine, &names[1..3]).done, vec![1, 2]);
}

/// A program can have only an extra stream of the file open: with deletion shared, Windows opens
/// the file itself alone all the same, and that program would go on writing into a moved file.
#[test]
fn a_file_with_only_an_extra_stream_open_is_left() {
    for share in [0, SHARE_READ_WRITE, SHARE_ALL] {
        for write in [false, true] {
            let w = world(&["a.tmp"]);
            let note = |n: &str| PathBuf::from(format!("{}:{n}", w.work().join("a.tmp").display()));
            // More than one, and enough of them that their list is long.
            for i in 0..40 {
                std::fs::write(note(&format!("{i}{}", "n".repeat(200))), b"kept").unwrap();
            }
            std::fs::write(note("z note"), b"note").unwrap();
            let mut engine = open(&w);
            let theirs = std::fs::OpenOptions::new()
                .read(!write)
                .write(write)
                .share_mode(share)
                .open(note("z note"))
                .unwrap();
            let report = run(&w, &mut engine, &["a.tmp"]);
            let what = format!("share {share}, write {write}: {report:?}");
            assert_eq!(report.left, vec![(1, Left::InUse)], "{what}");
            drop(theirs);
            assert_eq!(run(&w, &mut engine, &["a.tmp"]).done, vec![1], "{what}");
        }
    }
}

/// The mark Windows puts on a downloaded file is a stream too, which nobody has open.
#[test]
fn a_file_marked_as_downloaded_goes_and_comes_back_with_its_mark() {
    let w = world(&["a.tmp"]);
    let mark = PathBuf::from(format!(
        "{}:Zone.Identifier",
        w.work().join("a.tmp").display()
    ));
    std::fs::write(&mark, b"[ZoneTransfer]\r\nZoneId=3\r\n").unwrap();
    let mut engine = open(&w);
    assert_eq!(run(&w, &mut engine, &["a.tmp"]).done, vec![1]);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(
        std::fs::read(&mark).unwrap(),
        b"[ZoneTransfer]\r\nZoneId=3\r\n"
    );
}

/// A file in this process's memory, every handle to it closed.
struct Mapped(windows_sys::Win32::System::Memory::MEMORY_MAPPED_VIEW_ADDRESS);

impl Mapped {
    fn new(path: &Path, write: bool) -> Mapped {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows_sys::Win32::System::Memory::{
            CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MapViewOfFile, PAGE_READONLY,
            PAGE_READWRITE,
        };
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(write)
            .share_mode(SHARE_ALL)
            .open(path)
            .unwrap();
        let (pages, access) = match write {
            true => (PAGE_READWRITE, FILE_MAP_WRITE),
            false => (PAGE_READONLY, FILE_MAP_READ),
        };
        // SAFETY: an open file that isn't empty; the mapping's handle is owned once.
        let mapping = unsafe {
            let h = CreateFileMappingW(
                file.as_raw_handle(),
                std::ptr::null(),
                pages,
                0,
                0,
                std::ptr::null(),
            );
            assert!(!h.is_null());
            OwnedHandle::from_raw_handle(h)
        };
        // SAFETY: the mapping just made, the whole of it.
        let view = unsafe { MapViewOfFile(mapping.as_raw_handle(), access, 0, 0, 0) };
        assert!(!view.Value.is_null());
        Mapped(view)
    }

    fn first(&self) -> u8 {
        // SAFETY: the view is mapped until the drop, and holds at least one byte.
        unsafe { self.0.Value.cast::<u8>().read_volatile() }
    }
}

impl Drop for Mapped {
    fn drop(&mut self) {
        // SAFETY: the view mapped in `new`, unmapped once.
        unsafe { windows_sys::Win32::System::Memory::UnmapViewOfFile(self.0) };
    }
}

/// A program can close a file and still have it in its memory. One that can write there keeps it
/// where it is. One that only reads doesn't: the file goes, and what that program reads stays.
#[test]
fn a_file_mapped_to_be_written_is_left_after_its_handle_was_closed() {
    let w = world(&["written.tmp", "read.tmp"]);
    let written = Mapped::new(&w.work().join("written.tmp"), true);
    let read = Mapped::new(&w.work().join("read.tmp"), false);
    let mut engine = open(&w);
    let report = run(&w, &mut engine, &["written.tmp", "read.tmp"]);
    assert_eq!(report.left, vec![(1, Left::InUse)], "{report:?}");
    assert_eq!(report.done, vec![2]);
    assert_eq!((written.first(), read.first()), (b'c', b'c'));
    drop((written, read));
    assert_eq!(run(&w, &mut engine, &["written.tmp"]).done, vec![1]);
}

/// The process ends between the lock and the count of the file's names, with another name made
/// just then: the next start opens that one to its owner again.
#[test]
fn the_next_start_gives_another_names_rights_back() {
    let w = world(&["a.tmp"]);
    let sys = Win32System::new();
    let rule = sddl(&sys, &w.work().join("a.tmp"));
    let other = w.root().join("kept.txt");
    let mut system = w.system();
    let made = other.clone();
    system.hook = Some(Box::new(move |what, held| {
        if what == "take_file is done" {
            std::fs::hard_link(held, &made).unwrap();
            panic!("the process ends here");
        }
    }));
    let mut engine = Engine::open(system, w.config()).expect("engine opens").0;
    let preview = engine.preview("Test", vec![clean(&w, "a.tmp")]);
    let ended = std::panic::AssertUnwindSafe(|| engine.run(&preview, &mut yes));
    assert!(std::panic::catch_unwind(ended).is_err());
    drop(engine);
    assert_ne!(sddl(&sys, &other), rule);
    let _engine = open(&w);
    assert_eq!(sddl(&sys, &other), rule);
}

/// Windows lets a loaded library be opened to be deleted, and renamed: only asking to write it
/// too shows that it runs.
#[test]
fn a_library_a_program_runs_is_left() {
    use windows_sys::Win32::Foundation::FreeLibrary;
    use windows_sys::Win32::System::LibraryLoader::LoadLibraryW;
    let w = world(&[]);
    let dll = w.work().join("held.dll");
    let system = std::env::var("SystemRoot").unwrap();
    std::fs::copy(Path::new(&system).join(r"System32\version.dll"), &dll).unwrap();
    let wide: Vec<u16> = std::os::windows::ffi::OsStrExt::encode_wide(dll.as_os_str())
        .chain(Some(0))
        .collect();
    // SAFETY: a NUL-terminated full path to a copy of Windows' own library.
    let module = unsafe { LoadLibraryW(wide.as_ptr()) };
    assert!(!module.is_null());
    let mut engine = open(&w);
    let report = run(&w, &mut engine, &["held.dll"]);
    // SAFETY: the library loaded above, no longer used.
    unsafe { FreeLibrary(module) };
    assert_eq!(report.left, vec![(1, Left::InUse)], "{report:?}");
    assert_eq!(run(&w, &mut engine, &["held.dll"]).done, vec![1]);
}

/// The two names of a file share its rights: locking the held one would lock its owner out of the
/// other, in a folder nobody asked to clean.
#[test]
fn the_other_name_of_a_cleaned_file_stays_open_to_its_owner() {
    let w = world(&["a.tmp"]);
    let other = w.root().join("kept.txt");
    std::fs::hard_link(w.work().join("a.tmp"), &other).unwrap();
    let sys = Win32System::new();
    let rule = sddl(&sys, &other);
    let mut engine = open(&w);
    assert_eq!(run(&w, &mut engine, &["a.tmp"]).done, vec![1]);
    assert_eq!(std::fs::read(&other).unwrap(), b"content of a.tmp");
    assert_eq!(sddl(&sys, &other), rule);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(sddl(&sys, &other), rule);
    assert_eq!(id_of(&sys, &other), id_of(&sys, &w.work().join("a.tmp")));
}

/// A change made between the preview and the move, whatever it is, leaves the file.
#[test]
fn a_file_that_changed_since_the_preview_is_left() {
    type Step = fn(&Path);
    let steps: [(Step, Left); 6] = [
        // The same size, and its write time put back: only the file system's own time tells.
        (
            |f| {
                let file = std::fs::OpenOptions::new().write(true).open(f).unwrap();
                let was = file.metadata().unwrap().modified().unwrap();
                std::io::Write::write_all(&mut &file, b"CONTENT").unwrap();
                file.set_modified(was).unwrap();
            },
            Left::Changed,
        ),
        (
            |f| std::fs::write(f, b"content of b.txt").unwrap(),
            Left::Changed,
        ),
        (|f| set_attributes(f, READ_ONLY), Left::Changed),
        (|f| set_attributes(f, OFFLINE), Left::Changed),
        (
            |f| std::fs::hard_link(f, f.with_file_name("other")).unwrap(),
            Left::Changed,
        ),
        (
            |f| std::fs::rename(f, f.with_file_name("renamed")).unwrap(),
            Left::Gone,
        ),
    ];
    for (i, (step, why)) in steps.into_iter().enumerate() {
        let w = world(&["b.tmp"]);
        let file = w.work().join("b.tmp");
        let mut engine = open(&w);
        let preview = engine.preview("Test", vec![clean(&w, "b.tmp")]);
        // File times count in 100 ns; the clock ticks more slowly.
        std::thread::sleep(std::time::Duration::from_millis(30));
        step(&file);
        let report = engine.run(&preview, &mut yes).expect("batch runs");
        assert_eq!(report.left, vec![(1, why)], "step {i}: {report:?}");
        assert!(!files(&w).is_empty(), "step {i}");
        if file.exists() {
            set_attributes(&file, 0x80);
        }
    }
}

/// The same between the last look and the call, on the system itself.
#[test]
fn a_file_is_compared_again_on_the_handle_that_moves_it() {
    let s = scratch();
    let into = s.path().join("into");
    std::fs::create_dir(&into).unwrap();
    let file = s.path().join("f");
    std::fs::write(&file, b"one").unwrap();
    let mut sys = Win32System::new();
    let folder = id_of(&sys, &into);
    let seen = sys.look(&file).unwrap().expect("there");
    let rule = sddl(&sys, &file);
    let differs = [
        OnDisk { size: 4, ..seen },
        OnDisk {
            modified: seen.modified + 1,
            ..seen
        },
        OnDisk {
            created: seen.created + 1,
            ..seen
        },
        OnDisk {
            changed: seen.changed + 1,
            ..seen
        },
        OnDisk {
            id: id_of(&sys, s.path()),
            ..seen
        },
    ];
    let own = Some(rule.as_str());
    for expected in &differs {
        let r = sys.take_file(&file, &into.join("1"), expected, own, folder, own, false);
        assert_eq!(kind(r), ErrorKind::Changed);
    }
    // Other rights than the journal's.
    let other = Some("O:BAG:BAD:P(A;;FA;;;WD)");
    let r = sys.take_file(&file, &into.join("1"), &seen, other, folder, own, false);
    assert_eq!(kind(r), ErrorKind::Changed);
    // Not the folder the engine checked.
    let r = sys.take_file(&file, &into.join("1"), &seen, own, seen.id, own, false);
    assert_eq!(kind(r), ErrorKind::Changed);
    // A file already there is never replaced.
    std::fs::write(into.join("1"), b"held before").unwrap();
    let r = sys.take_file(&file, &into.join("1"), &seen, own, folder, own, false);
    assert_eq!(kind(r), ErrorKind::AlreadyExists);
    assert_eq!(std::fs::read(into.join("1")).unwrap(), b"held before");
    assert_eq!(std::fs::read(&file).unwrap(), b"one");
    assert_eq!(sys.look(&file).unwrap(), Some(seen));
    // A security that isn't one: nothing is moved.
    let r = sys.take_file(
        &file,
        &into.join("2"),
        &seen,
        own,
        folder,
        Some("nonsense"),
        false,
    );
    assert!(r.is_err(), "{r:?}");
    assert_eq!(sys.look(&file).unwrap(), Some(seen));
    // One that can't be given (an owner this account may not name; elevated it may): the file goes
    // back to its place with its own.
    let foreign = Some("O:S-1-5-21-1-2-3-1001D:P(A;;FA;;;WD)");
    let elevated = super::super::super::is_elevated() == Some(true);
    if !elevated {
        let r = sys.take_file(&file, &into.join("2"), &seen, own, folder, foreign, false);
        assert!(r.is_err(), "{r:?}");
        assert_eq!(std::fs::read(&file).unwrap(), b"one");
        assert_eq!(sddl(&sys, &file), rule);
    }
    // As it is now, it goes.
    let seen = sys.look(&file).unwrap().expect("there");
    let r = sys.take_file(&file, &into.join("2"), &seen, own, folder, own, false);
    assert_eq!(r.unwrap(), Taken::Held);
    assert!(!file.exists() && sys.look(&file).unwrap().is_none());
}

/// A program that holds a lock on a file (an oplock): it is told that someone wants the file, and
/// Windows makes the other one wait for its answer. This one never answers.
struct Locked {
    file: std::fs::File,
    wait: Box<windows_sys::Win32::System::IO::OVERLAPPED>,
}

impl Locked {
    fn new(path: &Path) -> Locked {
        use windows_sys::Win32::Foundation::{ERROR_IO_PENDING, GetLastError};
        use windows_sys::Win32::System::IO::DeviceIoControl;
        /// FILE_FLAG_OVERLAPPED; FSCTL_REQUEST_BATCH_OPLOCK (winioctl.h).
        const OVERLAPPED_FLAG: u32 = 0x4000_0000;
        const BATCH_OPLOCK: u32 = 0x9_0008;
        let file = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(SHARE_ALL)
            .custom_flags(OVERLAPPED_FLAG)
            .open(path)
            .unwrap();
        // SAFETY: a plain structure, all zeros; it stays where it is until the request has ended.
        let mut wait = Box::new(unsafe { std::mem::zeroed() });
        // SAFETY: an open file of the test's own; no data either way; `wait` outlives the request.
        let ok = unsafe {
            DeviceIoControl(
                file.as_raw_handle(),
                BATCH_OPLOCK,
                std::ptr::null(),
                0,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                &mut *wait,
            )
        };
        // SAFETY: reads this thread's last error.
        let code = unsafe { GetLastError() };
        assert!(ok == 0 && code == ERROR_IO_PENDING, "no lock: {ok} {code}");
        Locked { file, wait }
    }

    /// Lets the file go.
    fn end(self) {
        let Locked { file, wait } = self;
        // SAFETY: this thread's own request on its own file; closing the file ends it for good.
        unsafe { windows_sys::Win32::System::IO::CancelIo(file.as_raw_handle()) };
        drop(file);
        // Windows writes the request's end into `wait` as it cancels: given time, then kept anyway.
        std::thread::sleep(Duration::from_millis(50));
        std::mem::forget(wait);
    }
}

/// Nothing waits for a program that never gives its lock up.
#[test]
fn a_program_that_never_gives_its_lock_up_holds_nothing_up() {
    let w = world(&["locked.tmp", "z.tmp"]);
    let names = ["locked.tmp", "z.tmp"];
    let mut engine = open(&w);
    let preview = engine.preview("Test", names.map(|n| clean(&w, n)).to_vec());
    let locked = Locked::new(&w.work().join("locked.tmp"));
    let start = Instant::now();
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    let took = start.elapsed();
    locked.end();
    assert_eq!(report.left, vec![(1, Left::InUse)], "{report:?}");
    assert_eq!(report.done, vec![2]);
    // Only a wait without an end gets there: the program never answers.
    assert!(took < Duration::from_secs(60), "{took:?}");
}

/// A virus scanner that has a file in the engine's own folder locked: the engine says that it is
/// in use, not that others can write there, and opens once the file is let go.
#[test]
fn a_locked_file_in_the_engines_folder_is_in_use() {
    let w = world(&[]);
    drop(open(&w));
    let file = w.config().dir.join("scanned.txt");
    std::fs::write(&file, b"x").unwrap();
    let locked = Locked::new(&file);
    let refused = Engine::open(w.system(), w.config()).map(|_| ());
    locked.end();
    assert!(matches!(refused, Err(EngineError::InUse(_))), "{refused:?}");
    drop(open(&w));
}

/// Marks a sync program leaves on a file, one that is only in the cloud and one that is kept on
/// this PC too; and a file marked read-only. The preview says all three.
#[test]
fn files_marked_as_kept_in_the_cloud_or_read_only_are_never_offered() {
    let names = ["a.tmp", "offline.tmp", "pinned.tmp", "kept.tmp"];
    let w = world(&names);
    set_attributes(&w.work().join("offline.tmp"), OFFLINE);
    set_attributes(&w.work().join("pinned.tmp"), PINNED);
    set_attributes(&w.work().join("kept.tmp"), READ_ONLY);
    // Windows 7 knows nothing of the last mark: it answers that it set it and drops it, so no file
    // there has it.
    let marks = std::fs::metadata(w.work().join("pinned.tmp")).unwrap();
    let pinned = marks.file_attributes() & PINNED != 0;
    let windows = super::super::super::windows_numbers();
    let older = windows.is_some_and(|v| v < (10, 0));
    assert!(pinned || older, "{windows:?}");
    let engine = open(&w);
    let preview = engine.preview("Test", names.map(|n| clean(&w, n)).to_vec());
    let actions: Vec<_> = preview.items().iter().map(|i| i.action.clone()).collect();
    set_attributes(&w.work().join("kept.tmp"), 0x80);
    let cloud = Action::Refused(Refusal::Cloud);
    let expected = vec![
        Action::Apply,
        cloud.clone(),
        if pinned { cloud } else { Action::Apply },
        Action::Refused(Refusal::ReadOnly),
    ];
    assert_eq!(actions, expected);
}

fn set_attributes(path: &Path, attributes: u32) {
    use windows_sys::Win32::Storage::FileSystem::SetFileAttributesW;
    let wide: Vec<u16> = std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str())
        .chain(Some(0))
        .collect();
    // SAFETY: a NUL-terminated path in the test's own folder.
    assert_ne!(unsafe { SetFileAttributesW(wide.as_ptr(), attributes) }, 0);
}

/// Windows' mark for a file that opening fetches has the number of its mark for one with extended
/// attributes: such a file isn't in the cloud.
#[test]
fn a_file_with_an_extended_attribute_isnt_called_cloud() {
    use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;
    /// Looked up while the test runs, not imported: the list of what Windows 7 has
    /// (`tools/ci/win7-imports.tsv`) is for what the app imports. Microsoft documents it under its
    /// kernel name, `ZwSetEaFile`: "Minimum supported client: Windows 2000"
    /// (<https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/nf-ntifs-zwseteafile>).
    type NtSetEaFile = unsafe extern "system" fn(
        *mut std::ffi::c_void,
        *mut IO_STATUS_BLOCK,
        *const std::ffi::c_void,
        u32,
    ) -> i32;
    let w = world(&["ea.tmp"]);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(w.work().join("ea.tmp"))
        .unwrap();
    // FILE_FULL_EA_INFORMATION: no next one, no flags, a name of 4, a value of 3.
    let mut ea = [0u32; 4];
    let bytes = [0, 0, 0, 0, 0, 4, 3, 0, b'T', b'E', b'S', b'T', 0, 1, 2, 3];
    for (word, four) in ea.iter_mut().zip(bytes.as_chunks::<4>().0) {
        *word = u32::from_ne_bytes(*four);
    }
    let f = system_function("ntdll.dll", c"NtSetEaFile").expect("ntdll.dll");
    // SAFETY: the function by that name has this signature.
    let set_ea =
        unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, NtSetEaFile>(f) };
    // SAFETY: a plain structure, all zeros until the call fills it.
    let mut status: IO_STATUS_BLOCK = unsafe { std::mem::zeroed() };
    // SAFETY: an open file of the test's own; `ea` is one whole structure of 16 bytes.
    let r = unsafe { set_ea(file.as_raw_handle(), &mut status, ea.as_ptr().cast(), 16) };
    assert_eq!(r, 0, "{r:#x}");
    drop(file);
    let mut engine = open(&w);
    assert_eq!(run(&w, &mut engine, &["ea.tmp"]).done, vec![1]);
}

/// The path as Windows takes it without a change: the only way to name some files.
fn exact(w: &World, name: &str) -> PathBuf {
    PathBuf::from(format!(r"\\?\{}\{name}", w.work().display()))
}

/// `a.tmp`, `a.tmp.` and `a.tmp ` side by side: an ordinary path opens the first for all three. Only
/// the very file that was named goes, or none, and an undo gives each its own content back.
#[test]
fn of_names_windows_reads_as_one_only_the_right_file_goes() {
    const NAMES: [&str; 3] = ["a.tmp", "a.tmp.", "a.tmp "];
    let w = world(&[]);
    for name in NAMES {
        std::fs::write(exact(&w, name), format!("content of '{name}'")).unwrap();
    }
    let there = || NAMES.map(|name| std::fs::read_to_string(exact(&w, name)).ok());
    let all = there();
    let whole = NAMES.map(|name| Some(format!("content of '{name}'")));
    assert_eq!(all, whole);
    let mut engine = open(&w);
    // Named by an ordinary path, as a list of the folder names them.
    let preview = engine.preview("Test", NAMES[1..].iter().map(|n| clean(&w, n)).collect());
    for item in preview.items() {
        assert_eq!(item.action, Action::Refused(Refusal::ReadAsAnother));
    }
    engine.run(&preview, &mut yes).expect("nothing to run");
    assert_eq!(there(), whole);
    // The plain one by its ordinary path, the others by their exact ones: each alone.
    for (i, name) in NAMES.iter().enumerate() {
        let change = match i {
            0 => clean(&w, name),
            _ => Change::Clean {
                path: exact(&w, name),
                root: w.work(),
            },
        };
        let preview = engine.preview("Test", vec![change]);
        let report = engine.run(&preview, &mut yes).expect("batch runs");
        assert_eq!(report.done, vec![1], "'{name}': {report:?}");
        let mut rest = whole.clone();
        rest[i] = None;
        assert_eq!(there(), rest, "'{name}'");
        let undo = engine.undo_batch(report.batch.unwrap(), UndoOptions::default());
        assert!(undo.failed.is_empty(), "'{name}': {:?}", undo.failed);
        assert_eq!(there(), whole, "'{name}'");
    }
    for name in NAMES {
        std::fs::remove_file(exact(&w, name)).unwrap();
    }
}

/// The same with a folder on the way: `Cache` and `Cache.` side by side, a file of one name in each.
#[test]
fn of_folders_windows_reads_as_one_only_the_right_ones_file_goes() {
    let w = world(&[]);
    let files = [r"Cache\x.tmp", r"Cache.\x.tmp"];
    for name in files {
        std::fs::create_dir(exact(&w, name).parent().unwrap()).unwrap();
        std::fs::write(exact(&w, name), format!("content of {name}")).unwrap();
    }
    let there = || files.map(|name| std::fs::read_to_string(exact(&w, name)).ok());
    let whole = files.map(|name| Some(format!("content of {name}")));
    assert_eq!(there(), whole);
    let mut engine = open(&w);
    let preview = engine.preview("Test", vec![clean(&w, files[1])]);
    let refused = Action::Refused(Refusal::ReadAsAnother);
    assert_eq!(preview.items()[0].action, refused);
    engine.run(&preview, &mut yes).expect("nothing to run");
    assert_eq!(there(), whole);
    for (i, path) in [w.work().join(files[0]), exact(&w, files[1])]
        .into_iter()
        .enumerate()
    {
        let root = w.work();
        let preview = engine.preview("Test", vec![Change::Clean { path, root }]);
        let report = engine.run(&preview, &mut yes).expect("batch runs");
        assert_eq!(report.done, vec![1], "{report:?}");
        let mut rest = whole.clone();
        rest[i] = None;
        assert_eq!(there(), rest);
        let undo = engine.undo_batch(report.batch.unwrap(), UndoOptions::default());
        assert!(undo.failed.is_empty(), "{:?}", undo.failed);
        assert_eq!(there(), whole);
    }
    std::fs::remove_dir_all(exact(&w, "Cache.")).unwrap();
}

/// A file with a device's name (`COM1.tmp`, `nul.txt`) is a file for the engine: it goes and comes
/// back, and the device is never opened.
#[test]
fn a_file_with_a_devices_name_goes_as_a_file() {
    const NAMES: [&str; 4] = ["COM1.tmp", "nul.txt", "aux", "com10.tmp"];
    let w = world(&[]);
    for name in NAMES {
        std::fs::write(exact(&w, name), format!("content of {name}")).unwrap();
    }
    let mut engine = open(&w);
    let report = run(&w, &mut engine, &NAMES);
    assert_eq!(report.done, vec![1, 2, 3, 4], "{report:?}");
    assert_eq!(std::fs::read_dir(w.work()).unwrap().count(), 0);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    for name in NAMES {
        let content = std::fs::read_to_string(exact(&w, name)).unwrap();
        assert_eq!(content, format!("content of {name}"));
        std::fs::remove_file(exact(&w, name)).unwrap();
    }
}

/// How a file starts is read on the very handle that moves it: a database that nobody took for one
/// stays, whatever its size, with the files beside it. One known for a database goes.
#[test]
fn a_file_that_starts_like_a_database_is_left() {
    let ese = [0, 0, 0, 0, 0xef, 0xcd, 0xab, 0x89, 1, 2, 3];
    let starts: [(&str, &[u8]); 6] = [
        ("sqlite.tmp", b"SQLite format 3\0 and more"),
        ("hive.tmp", b"regf and more"),
        ("ese.tmp", &ese),
        ("nearly.tmp", b"SQLite format 3, a text"),
        ("empty.tmp", b""),
        ("known.tmp", b"SQLite format 3\0 and more"),
    ];
    let w = world(&[]);
    for (name, bytes) in starts {
        std::fs::write(w.work().join(name), bytes).unwrap();
    }
    let before = files(&w);
    let mut engine = open(&w);
    let changes = starts.map(|(name, _)| clean(&w, name)).to_vec();
    let preview = engine.preview("Test", changes).known_database(6, 6);
    assert!(preview.items().iter().all(|i| i.action == Action::Apply));
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.outcome, Outcome::Complete, "{report:?}");
    assert_eq!(report.done, vec![4, 5, 6]);
    let left: Vec<_> = (1..=3).map(|n| (n, Left::Changed)).collect();
    assert_eq!(report.left, left);
    for (name, bytes) in &starts[..3] {
        assert_eq!(std::fs::read(w.work().join(name)).unwrap(), *bytes);
    }
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(files(&w), before);
}

/// What can't be read may be a database.
#[test]
fn a_file_whose_start_cant_be_read_is_no_plain_one() {
    use mcl_cleaners::sets::Head;
    let no_database = super::super::take::no_database;
    assert!(no_database(Head::Bytes(b"plain".to_vec())).is_ok());
    let r = no_database(Head::Bytes(b"regf".to_vec()));
    assert_eq!(kind(r), ErrorKind::Changed);
    for head in [Head::Unreadable, Head::NotThere, Head::CloudOnly] {
        assert_eq!(kind(no_database(head)), ErrorKind::Other);
    }
}

/// A folder that took a listed file's place, by the preview or after it, stays with all that is in it.
#[test]
fn a_folder_in_a_files_place_is_left() {
    for after in [false, true] {
        let w = world(&["1.tmp"]);
        let place = w.work().join("1.tmp");
        let swap = || {
            std::fs::remove_file(&place).unwrap();
            std::fs::create_dir(&place).unwrap();
            std::fs::write(place.join("kept.txt"), b"kept").unwrap();
        };
        let mut engine = open(&w);
        if !after {
            swap();
        }
        let preview = engine.preview("Test", vec![clean(&w, "1.tmp")]);
        let want = match after {
            false => Action::Refused(Refusal::NotAFile),
            true => Action::Apply,
        };
        assert_eq!(preview.items()[0].action, want);
        if after {
            swap();
        }
        let report = engine.run(&preview, &mut yes).expect("batch runs");
        assert!(report.done.is_empty(), "{report:?}");
        assert_eq!(std::fs::read(place.join("kept.txt")).unwrap(), b"kept");
    }
}

/// The same at the move itself, on the system: a folder isn't taken although it is just what was seen, nor
/// one that was told to be a file; and neither is a read-only file.
#[test]
fn only_a_file_is_ever_taken() {
    let s = scratch();
    let (into, place) = (s.path().join("into"), s.path().join("place"));
    std::fs::create_dir(&into).unwrap();
    std::fs::create_dir(&place).unwrap();
    std::fs::write(place.join("kept.txt"), b"kept").unwrap();
    let mut sys = Win32System::new();
    let folder = id_of(&sys, &into);
    let seen = sys.look(&place).unwrap().expect("there");
    assert_eq!(seen.kind, EntryKind::Folder);
    let as_file = OnDisk {
        kind: EntryKind::File,
        ..seen
    };
    for told in [seen, as_file] {
        let r = sys.take_file(&place, &into.join("1"), &told, None, folder, None, false);
        assert_eq!(kind(r), ErrorKind::Changed);
        assert_eq!(std::fs::read(place.join("kept.txt")).unwrap(), b"kept");
    }
    let file = s.path().join("f");
    std::fs::write(&file, b"one").unwrap();
    set_attributes(&file, READ_ONLY);
    let seen = sys.look(&file).unwrap().expect("there");
    let r = sys.take_file(&file, &into.join("1"), &seen, None, folder, None, false);
    assert_eq!(kind(r), ErrorKind::Changed);
    assert!(file.exists());
    set_attributes(&file, 0x80);
}

/// A log that its program opened after it was emptied can't be put back: nothing is written, its copy
/// stays, also over a restart, and it comes back once the program is done.
#[test]
fn an_emptied_log_its_program_has_open_comes_back_later() {
    for shares in [0, SHARE_ALL] {
        let w = world(&["app.log"]);
        let log = w.work().join("app.log");
        let before = files(&w);
        let mut engine = open(&w);
        let change = Change::Truncate {
            path: log.clone(),
            root: Some(w.work()),
        };
        let preview = engine.preview("Test", vec![change]);
        let report = engine.run(&preview, &mut yes).expect("batch runs");
        assert_eq!(report.done, vec![1], "{report:?}");
        let theirs = std::fs::OpenOptions::new()
            .append(true)
            .share_mode(shares)
            .open(&log)
            .unwrap();
        for force in [false, true] {
            let undo = engine.undo_batch(1, UndoOptions { force });
            assert_eq!((undo.undone.len(), undo.failed.len()), (0, 1), "{undo:?}");
            assert_eq!(theirs.metadata().unwrap().len(), 0);
        }
        let held = engine.holding_dir().join("b1").join("1");
        assert_eq!(std::fs::read(&held).unwrap(), b"content of app.log");
        drop(engine);
        let mut engine = open(&w);
        drop(theirs);
        let undo = engine.undo_batch(1, UndoOptions::default());
        assert!(undo.failed.is_empty(), "{undo:?}");
        assert_eq!(files(&w), before);
        assert!(!held.exists());
    }
}

/// A log's copy is on the disk before the log is emptied, and its content before the copy goes.
#[test]
fn a_logs_copy_is_put_on_the_disk() {
    let count = || super::super::TO_DISK.get();
    let w = world(&["app.log"]);
    let log = w.work().join("app.log");
    let mut engine = open(&w);
    let change = Change::Truncate {
        path: log,
        root: Some(w.work()),
    };
    let preview = engine.preview("Test", vec![change]);
    let before = count();
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.done, vec![1], "{report:?}");
    assert_eq!(count(), before + 1);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{undo:?}");
    assert_eq!(count(), before + 2);
}

/// In a folder that Windows packs, the journal's spare room takes its place all the same.
#[test]
fn the_spare_room_takes_its_place_in_a_packed_folder() {
    use std::os::windows::process::CommandExt;
    use windows_sys::Win32::Storage::FileSystem::GetCompressedFileSizeW;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const COMPRESSED: u32 = 0x800;
    let w = world(&[]);
    let packed = std::process::Command::new("compact.exe")
        .arg("/c")
        .arg(w.data())
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .unwrap();
    assert!(packed.status.success(), "{packed:?}");
    let engine = open(&w);
    let spare = w.config().dir.join("journal.spare");
    let meta = std::fs::metadata(&spare).unwrap();
    assert_ne!(meta.file_attributes() & COMPRESSED, 0, "it isn't packed");
    let wide = super::super::super::wide(spare.to_str().unwrap());
    let mut high = 0;
    // SAFETY: a NUL-terminated path; `high` outlives the call.
    let low = unsafe { GetCompressedFileSizeW(wide.as_ptr(), &mut high) };
    let takes = (u64::from(high) << 32) | u64::from(low);
    assert!(takes >= meta.len(), "{takes} of {}", meta.len());
    drop(engine);
}

/// The item's limit, asked of real files: one with old dates that came here today is as recent as one
/// written today, since the file system's own time of any change can't be set back.
#[test]
fn a_file_that_only_looks_old_is_left() {
    let w = world(&["written.tmp", "dated-back.tmp"]);
    let old = std::time::SystemTime::now() - Duration::from_secs(30 * 86_400);
    let back = std::fs::File::options()
        .write(true)
        .open(w.work().join("dated-back.tmp"))
        .unwrap();
    let times = std::fs::FileTimes::new().set_modified(old).set_created(old);
    back.set_times(times).unwrap();
    drop(back);
    let mut engine = open(&w);
    let changes = || vec![clean(&w, "written.tmp"), clean(&w, "dated-back.tmp")];
    let limit = std::time::SystemTime::now() - Duration::from_secs(86_400);
    for item in engine
        .preview("Test", changes())
        .settled_before(1, 2, limit)
        .items()
    {
        assert_eq!(
            item.action,
            Action::Refused(Refusal::Recent),
            "{}",
            item.text()
        );
    }
    // The same two, for an item whose limit they are older than.
    let later = std::time::SystemTime::now() + Duration::from_secs(60);
    let preview = engine
        .preview("Test", changes())
        .settled_before(1, 2, later);
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.done, vec![1, 2], "{report:?}");
}

/// The cleaned folder itself was removed since: its files come back all the same, with it.
#[test]
fn files_come_back_when_their_folder_is_gone() {
    let w = World::new();
    let root = w.work().join("App").join("Cache");
    std::fs::create_dir_all(root.join("sub")).unwrap();
    let files = [root.join("1.tmp"), root.join("sub").join("2.tmp")];
    for file in &files {
        std::fs::write(file, b"content").unwrap();
    }
    let clean = |path: &PathBuf| Change::Clean {
        path: path.clone(),
        root: root.clone(),
    };
    let mut engine = open(&w);
    let preview = engine.preview("Test", files.iter().map(clean).collect());
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.done, vec![1, 2], "{report:?}");
    std::fs::remove_dir_all(w.work().join("App")).unwrap();
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    for file in &files {
        assert_eq!(std::fs::read(file).unwrap(), b"content");
    }
}
