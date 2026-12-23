//! Cleaned files as only a test machine shows them: encrypted ones (encrypting makes a
//! certificate in the account's profile) and a real synced folder (registered with Windows).

use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Instant;

use mcl_changes::{Action, Change, Engine, Left, Outcome, Refusal, SysError, UndoOptions};

use super::super::super::Win32System;
use super::super::super::system_function;
use super::super::engine::World;
use super::super::snapshot;
use super::elevated;

fn wide(path: &Path) -> Vec<u16> {
    std::os::windows::ffi::OsStrExt::encode_wide(path.as_os_str())
        .chain(Some(0))
        .collect()
}

fn clean(w: &World, name: &str) -> Change {
    Change::Clean {
        path: w.work().join(name),
        root: w.work(),
    }
}

#[test]
#[ignore = "encrypts a file (makes the account's certificate): test machines only"]
fn vm_an_encrypted_file_stays_encrypted() {
    /// Looked up while the test runs, not imported: the list of what Windows 7 has
    /// (`tools/ci/win7-imports.tsv`) is for what the app imports. Microsoft's page says "Minimum
    /// supported client: Windows XP Professional"
    /// (<https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-encryptfilew>).
    type EncryptFileW = unsafe extern "system" fn(*const u16) -> i32;
    const ENCRYPTED: u32 = 0x4000;
    elevated();
    let w = World::new();
    let file = w.work().join("secret.tmp");
    std::fs::write(&file, b"for this account only").unwrap();
    let f = system_function("advapi32.dll", c"EncryptFileW").expect("advapi32.dll");
    // SAFETY: the function by that name has this signature.
    let encrypt =
        unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, EncryptFileW>(f) };
    // SAFETY: a NUL-terminated path in the test's own folder.
    let ok = unsafe { encrypt(wide(&file).as_ptr()) };
    if ok == 0 {
        // Windows' Home editions can't.
        eprintln!("not encrypted: {}", std::io::Error::last_os_error());
        return;
    }
    let mut engine = Engine::open(w.system(), w.config())
        .expect("engine opens")
        .0;
    let preview = engine.preview("Test", vec![clean(&w, "secret.tmp")]);
    let report = engine
        .run(&preview, &mut |_: &SysError| true)
        .expect("batch runs");
    assert_eq!(report.done, vec![1], "{report:?}");
    let held = engine.holding_dir().join("b1").join("1");
    let attributes = std::fs::metadata(held).unwrap().file_attributes();
    assert_ne!(attributes & ENCRYPTED, 0);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    let attributes = std::fs::metadata(&file).unwrap().file_attributes();
    assert_ne!(attributes & ENCRYPTED, 0);
    assert_eq!(std::fs::read(&file).unwrap(), b"for this account only");
}

/// A folder registered with Windows as a synced one (`CfRegisterSyncRoot`), until it is dropped.
struct SyncRoot(Vec<u16>);

/// CF_SYNC_REGISTRATION (cfapi.h).
#[repr(C)]
struct Registration {
    size: u32,
    name: *const u16,
    version: *const u16,
    identity: *const u8,
    identity_length: u32,
    file_identity: *const u8,
    file_identity_length: u32,
    provider: [u32; 4],
}

/// CF_SYNC_POLICIES (cfapi.h): files whole on this PC, folders always filled.
#[repr(C)]
struct Policies {
    size: u32,
    hydration: [u16; 2],
    population: [u16; 2],
    in_sync: u32,
    hard_link: u32,
    placeholders: u32,
}

impl SyncRoot {
    /// None on a Windows without synced folders of this kind (before 10 1709).
    fn register(path: &Path) -> Option<SyncRoot> {
        type Register =
            unsafe extern "system" fn(*const u16, *const Registration, *const Policies, u32) -> i32;
        let f = system_function("cldapi.dll", c"CfRegisterSyncRoot")?;
        // SAFETY: CfRegisterSyncRoot has this signature (cfapi.h).
        let f = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Register>(f) };
        let name = wide(Path::new("Mister Cleaner test"));
        let version = wide(Path::new("1"));
        let registration = Registration {
            size: std::mem::size_of::<Registration>() as u32,
            name: name.as_ptr(),
            version: version.as_ptr(),
            identity: b"test".as_ptr(),
            identity_length: 4,
            file_identity: std::ptr::null(),
            file_identity_length: 0,
            provider: [0x4d43_4c54, 1, 2, 3],
        };
        let policies = Policies {
            size: std::mem::size_of::<Policies>() as u32,
            hydration: [2, 0],
            population: [3, 0],
            in_sync: 0,
            hard_link: 0,
            placeholders: 0,
        };
        let path = wide(path);
        // SAFETY: NUL-terminated texts and structures that outlive the call.
        let r = unsafe { f(path.as_ptr(), &registration, &policies, 0) };
        assert!(r >= 0, "not registered: {r:#x}");
        Some(SyncRoot(path))
    }
}

impl Drop for SyncRoot {
    fn drop(&mut self) {
        type Unregister = unsafe extern "system" fn(*const u16) -> i32;
        if let Some(f) = system_function("cldapi.dll", c"CfUnregisterSyncRoot") {
            // SAFETY: CfUnregisterSyncRoot has this signature; the path registered above.
            unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, Unregister>(f)(
                    self.0.as_ptr(),
                )
            };
        }
    }
}

/// Files of a synced folder are left, also when they are all on this PC, in a folder below it too,
/// and when it became one only after the preview.
#[test]
#[ignore = "registers a synced folder with Windows: test machines only"]
fn vm_a_sync_roots_files_are_left() {
    elevated();
    let w = World::new();
    let below = w.work().join("below");
    std::fs::create_dir(&below).unwrap();
    std::fs::write(w.work().join("a.tmp"), b"a").unwrap();
    std::fs::write(below.join("b.tmp"), b"b").unwrap();
    let changes = || vec![clean(&w, "a.tmp"), clean(&w, r"below\b.tmp")];
    let mut engine = Engine::open(w.system(), w.config())
        .expect("engine opens")
        .0;
    let before = engine.preview("Test", changes());
    assert!(before.items().iter().all(|i| i.action == Action::Apply));
    let Some(root) = SyncRoot::register(&w.work()) else {
        eprintln!("this Windows has no synced folders of this kind");
        return;
    };
    let report = engine
        .run(&before, &mut |_: &SysError| true)
        .expect("batch runs");
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.left, vec![(1, Left::Changed), (2, Left::Changed)]);
    for item in engine.preview("Test", changes()).items() {
        assert_eq!(item.action, Action::Refused(Refusal::Cloud));
    }
    drop(root);
    assert!(w.work().join("a.tmp").exists() && below.join("b.tmp").exists());
}

/// The entry at `path`, in a synced folder, made one that its provider keeps: a placeholder.
fn keep_in_cloud(path: &Path) {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    type Convert = unsafe extern "system" fn(
        windows_sys::Win32::Foundation::HANDLE,
        *const u8,
        u32,
        u32,
        *mut i64,
        *mut core::ffi::c_void,
    ) -> i32;
    /// FILE_FLAG_BACKUP_SEMANTICS (a folder is opened with it) and FILE_FLAG_OPEN_REPARSE_POINT.
    const FLAGS: u32 = 0x0220_0000;
    /// CF_CONVERT_FLAG_MARK_IN_SYNC (cfapi.h).
    const IN_SYNC: u32 = 1;
    let entry = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(FLAGS)
        .open(path)
        .unwrap();
    let f = system_function("cldapi.dll", c"CfConvertToPlaceholder").expect("cldapi.dll");
    // SAFETY: CfConvertToPlaceholder has this signature (cfapi.h).
    let f = unsafe { std::mem::transmute::<unsafe extern "system" fn() -> isize, Convert>(f) };
    let id = b"test";
    // SAFETY: an open entry of the test's own; the identity outlives the call; neither the change
    // number nor an overlapped answer is asked for.
    let r = unsafe {
        f(
            entry.as_raw_handle(),
            id.as_ptr(),
            id.len() as u32,
            IN_SYNC,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert!(r >= 0, "{}: {r:#x}", path.display());
}

/// The folders in a synced one carry a mark of their own, which looks like a link's: what is below
/// them is in the cloud, not behind a link.
#[test]
#[ignore = "registers a synced folder with Windows: test machines only"]
fn vm_below_a_folder_kept_in_the_cloud_the_reason_is_the_cloud() {
    let w = World::new();
    let below = w.work().join("below");
    std::fs::create_dir(&below).unwrap();
    let names = [r"below\kept.tmp", r"below\plain.tmp"];
    for name in names {
        std::fs::write(w.work().join(name), b"content").unwrap();
    }
    let Some(root) = SyncRoot::register(&w.work()) else {
        eprintln!("this Windows has no synced folders of this kind");
        return;
    };
    keep_in_cloud(&w.work().join(names[0]));
    keep_in_cloud(&below);
    let engine = Engine::open(w.system(), w.config())
        .expect("engine opens")
        .0;
    let preview = engine.preview("Test", names.map(|n| clean(&w, n)).to_vec());
    let actions: Vec<_> = preview.items().iter().map(|i| i.action.clone()).collect();
    drop(root);
    assert_eq!(actions, vec![Action::Refused(Refusal::Cloud); 2]);
}

/// Two thousand files of many sizes, cleaned and brought back, each compared by its content, its
/// rights, its last write, its attributes and its streams. How long it took is printed.
#[test]
#[ignore = "two thousand files: test machines only"]
fn vm_two_thousand_files_go_and_come_back_exactly() {
    const FILES: usize = 2_000;
    // Removed at the end only: after a failure everything stays, to be looked at.
    let w = std::mem::ManuallyDrop::new(World::new());
    println!("in {}", w.root().display());
    let mut names = Vec::new();
    for i in 0..FILES {
        let folder = format!("d{}", i % 20);
        std::fs::create_dir_all(w.work().join(&folder)).unwrap();
        let name = format!(r"{folder}\f{i}.tmp");
        let file = w.work().join(&name);
        std::fs::write(&file, vec![i as u8; i * 37 % 40_000]).unwrap();
        if i % 10 == 0 {
            let stream = PathBuf::from(format!("{}:note", file.display()));
            std::fs::write(stream, format!("note {i}")).unwrap();
        }
        names.push(name);
    }
    let state = || {
        let mut all = snapshot(&Win32System::new(), &w.work());
        // A folder's write time moves as its files come and go.
        all.retain(|e| w.work().join(&e.0).is_file());
        all
    };
    // The streams, which the snapshot doesn't read.
    let notes = || -> Vec<Option<Vec<u8>>> {
        let note = |n: &String| format!("{}:note", w.work().join(n).display());
        names.iter().map(|n| std::fs::read(note(n)).ok()).collect()
    };
    let (before, noted) = (state(), notes());
    assert_eq!(noted.iter().flatten().count(), FILES / 10);
    assert_eq!(before.len(), FILES);
    let mut engine = Engine::open(w.system(), w.config())
        .expect("engine opens")
        .0;
    let start = Instant::now();
    let preview = engine.preview("Test", names.iter().map(|n| clean(&w, n)).collect());
    let previewed = start.elapsed();
    let report = engine
        .run(&preview, &mut |_: &SysError| true)
        .expect("batch runs");
    let cleaned = start.elapsed() - previewed;
    // Something else in the machine (its virus scanner) may have a file open for a moment: that
    // one stays, whole.
    println!("left: {:?}", report.left);
    assert!(report.left.iter().all(|(_, why)| *why == Left::InUse));
    assert_eq!(report.done.len() + report.left.len(), FILES);
    assert_eq!(state().len(), report.left.len());
    let start = Instant::now();
    let undo = engine.undo_batch(1, UndoOptions::default());
    let undone = start.elapsed();
    println!("{FILES} files: preview {previewed:?}, clean {cleaned:?}, undo {undone:?}");
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(state(), before);
    assert_eq!(notes(), noted);
    drop(engine);
    drop(std::mem::ManuallyDrop::into_inner(w));
}
