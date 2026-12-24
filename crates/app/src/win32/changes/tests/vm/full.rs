//! A drive that is really full: the engine and its files on a small volume of their own, which the test
//! fills to its last byte. `MCL_FULL_WORK` is an empty folder on it. The simulated Windows asks the same
//! of the engine alone (`crates/changes/src/tests/full.rs`); here Windows itself says "full".

use std::fs::File;
use std::io::Write;

use mcl_changes::{RegValue, SysError};

use super::super::rules;
use super::*;

/// The parts: what is put back, what is deleted for good, what can't be cleaned any more. The first is as
/// many as need more than the 1 MB that was once kept for an undo's lines (6,400 came back then).
const FILES: [usize; 3] = [12_000, 600, 600];
/// No larger volume is ever filled: the system's drive can't be meant.
const LARGEST: u64 = 2 << 30;

/// The size of the volume `path` is on, and what is free there.
fn room(path: &Path) -> (u64, u64) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let (mut size, mut free) = (0u64, 0u64);
    // SAFETY: a NUL-terminated path, and two numbers that live through the call.
    let read =
        unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), std::ptr::null_mut(), &mut size, &mut free) };
    assert_ne!(read, 0, "{}", std::io::Error::last_os_error());
    (size, free)
}

/// Writes into a new file until Windows takes not one byte more.
fn fill(dir: &Path, name: &str) {
    let mut f = File::create(dir.join(name)).unwrap();
    let mut step = 1 << 20;
    while step > 0 {
        match f.write(&vec![1u8; step]) {
            Ok(0) => step /= 2,
            Ok(_) => {}
            Err(e) => {
                assert_eq!(e.raw_os_error(), Some(112), "{e}");
                step /= 2;
            }
        }
    }
    f.sync_all().unwrap();
    let (_, free) = room(dir);
    println!("filled, free: {free} bytes");
    assert_eq!(free, 0, "the drive isn't full");
}

#[test]
#[ignore = "fills a small volume of its own: test machines only"]
fn vm_on_a_full_drive_nothing_is_lost_and_held_files_come_back() {
    elevated();
    let top = PathBuf::from(std::env::var_os("MCL_FULL_WORK").expect("MCL_FULL_WORK"));
    let (size, _) = room(&top);
    assert!(
        size <= LARGEST,
        "a volume of {size} bytes is too large to be the test's own"
    );
    let (work, data) = (top.join("work"), top.join("data"));
    std::fs::create_dir(&work).unwrap();
    std::fs::create_dir(&data).unwrap();
    let file = |part: usize, i: usize| work.join(format!("p{part}-{i}.tmp"));
    let content = |part: usize, i: usize| format!("{part} {i}\n").repeat(200).into_bytes();
    for (part, count) in FILES.into_iter().enumerate() {
        for i in 0..count {
            std::fs::write(file(part, i), content(part, i)).unwrap();
        }
    }
    let there = |part: usize| {
        (0..FILES[part])
            .filter(|i| std::fs::read(file(part, *i)).is_ok_and(|c| c == content(part, *i)))
            .count()
    };
    let clean = |part: usize| -> Vec<Change> {
        (0..FILES[part])
            .map(|i| Change::Clean {
                path: file(part, i),
                root: work.clone(),
            })
            .collect()
    };
    let open = || {
        let system = Probe::new(Win32System::with_rules(rules(&data)));
        let config = Config {
            side: Side::Windows,
            dir: data.join("Mister Cleaner").join("changes"),
            protected_paths: vec![data.clone()],
            protected_keys: Vec::new(),
        };
        Engine::open(system, config).expect("engine opens")
    };
    let mut engine = open().0;
    let mut batches = Vec::new();
    for (part, count) in FILES.into_iter().enumerate().take(2) {
        let preview = engine.preview("Test", clean(part));
        let report = engine
            .run(&preview, &mut |_: &SysError| true)
            .expect("batch runs");
        assert_eq!(report.done.len(), count, "{:?}", report.outcome);
        batches.push(report.batch.expect("a batch"));
    }
    // A registry value beside them, whose old data only the journal has.
    let own = super::super::TestKey::new();
    Win32System::new()
        .reg_set_value(&own.0, "old", &RegValue::sz("the old data"))
        .unwrap();
    let delete = Change::DeleteValue {
        key: own.0.clone(),
        name: "old".to_owned(),
    };
    let preview = engine.preview("Test", vec![delete]);
    let report = engine
        .run(&preview, &mut |_: &SysError| true)
        .expect("batch runs");
    assert_eq!(report.done, vec![1], "{report:?}");
    let value = report.batch.expect("a batch");
    let journal = data
        .join("Mister Cleaner")
        .join("changes")
        .join("journal.jsonl");
    let size = std::fs::metadata(&journal).unwrap().len();
    println!("journal: {size} bytes");
    assert!(size > 1 << 20, "a journal over 1 MB");

    fill(&top, "fill1");
    // A clean begins nothing it can't write down.
    let preview = engine.preview("Test", clean(2));
    match engine.run(&preview, &mut |_: &SysError| true) {
        Ok(report) => {
            println!("a clean on the full drive: {:?}", report.outcome);
            assert!(report.done.is_empty(), "{:?}", report.done);
            assert!(matches!(report.outcome, Outcome::Halted { .. }));
        }
        Err(e) => {
            println!("a clean on the full drive: {e}");
            assert!(matches!(e, mcl_changes::EngineError::Full), "{e}");
        }
    }
    assert_eq!(
        there(2),
        FILES[2],
        "a file of the clean that couldn't begin"
    );

    // The next start finds the full drive too; then an undo, which needs the room kept for it.
    drop(engine);
    let (mut engine, recovery) = open();
    assert!(recovery.found.is_empty(), "{:?}", recovery.found);
    // The value goes for good; the journal's rewrite without its old data doesn't fit, and stops nothing.
    let freed = engine.purge_batch(value).expect("deletes");
    assert_eq!(freed.purged.len(), 1, "{freed:?}");
    println!(
        "the old value is still in the journal: {}",
        freed.still_told
    );
    assert!(freed.still_told);
    let undo = engine.undo_batch(batches[0], UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(there(0), FILES[0], "put back");

    // Full once more, whatever the undo gave back: a deletion for good makes room.
    fill(&top, "fill2");
    let freed = engine.purge_batch(batches[1]).expect("deletes");
    assert!(freed.failed.is_empty(), "{:?}", freed.failed);
    assert_eq!(freed.purged.len(), FILES[1]);
    let (_, free) = room(&top);
    println!("free after the deletion: {free} bytes");
    assert!(free > 0);

    // What the journal says is still so at the next start.
    drop(engine);
    let (engine, recovery) = open();
    assert!(recovery.found.is_empty(), "{:?}", recovery.found);
    assert_eq!(engine.held_files(), 0);
    assert_eq!((there(0), there(1), there(2)), (FILES[0], 0, FILES[2]));
    println!(
        "all {} files of the undo and the refused clean are whole",
        FILES[0] + FILES[2]
    );
}
