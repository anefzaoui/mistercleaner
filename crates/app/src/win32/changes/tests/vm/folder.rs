//! An emptied folder that its program makes again before the undo, on the real Windows of a test machine.
//! The simulated one asks the same, and the cases between (`crates/changes/src/tests/folder_again.rs`).

use std::path::PathBuf;

use mcl_changes::{
    Change, Config, Engine, HOLDING, Side, Status, SysError, UndoError, UndoOptions,
};

use super::super::super::Win32System;
use super::super::engine::World;
use super::super::{Entry, snapshot};
use crate::win32::is_elevated;

/// The files of the cache, in the order of their changes; the first is made again too.
const FILES: [&str; 3] = [r"Cache\same.tmp", r"Cache\one.tmp", r"Cache\deep\two.tmp"];
/// Emptied after them, the deepest first.
const FOLDERS: [&str; 2] = [r"Cache\deep", "Cache"];

/// A cache is cleaned with its folders, its program makes the folder again with a file named as an old one,
/// and the clean is undone. All other files are back as they were, the new one stays as it is and is the one
/// that is named, and nothing but its old file is still held. Without rights it is the person's engine, else
/// the computer's: to be run both ways.
#[test]
#[ignore = "the undo of an emptied folder on each real Windows: test machines only"]
fn vm_files_come_back_into_a_folder_that_was_made_again() {
    // Removed at the end only: after a failure everything stays, to be looked at.
    let w = std::mem::ManuallyDrop::new(World::new());
    let raised = is_elevated().expect("whether it has rights is known");
    println!("in {}, with rights: {raised}", w.root().display());
    let at = |name: &str| w.work().join(name);
    for folder in FOLDERS.iter().rev() {
        std::fs::create_dir(at(folder)).unwrap();
    }
    for file in FILES {
        std::fs::write(at(file), format!("the old {file}")).unwrap();
    }
    let state = || -> Vec<Entry> { snapshot(&Win32System::new(), &w.work()) };
    let of = |all: &[Entry], name: &str| -> Option<Entry> {
        all.iter().find(|e| e.0.as_os_str() == name).cloned()
    };
    let before = state();
    let open = || {
        let (system, side) = match raised {
            true => (w.system(), Side::Windows),
            false => {
                let places = vec![w.work()];
                let personal = Vec::new();
                (w.person(), Side::Person { places, personal })
            }
        };
        let config = Config { side, ..w.config() };
        Engine::open(system, config).expect("engine opens").0
    };
    let mut engine = open();
    let root = at("Cache");
    let files = FILES.map(|f| Change::Clean {
        path: at(f),
        root: root.clone(),
    });
    let folders = FOLDERS.map(|f| Change::RemoveEmptyFolder {
        path: at(f),
        root: Some(root.clone()),
    });
    let changes = files.into_iter().chain(folders).collect();
    let preview = engine.preview("Test", changes);
    let report = engine
        .run(&preview, &mut |_: &SysError| true)
        .expect("batch runs");
    assert_eq!(report.done, [1, 2, 3, 4, 5], "{report:?}");
    assert!(!root.exists());

    // Its program starts again.
    std::fs::create_dir(&root).unwrap();
    std::fs::write(at(FILES[0]), b"the new one").unwrap();
    let new = state();
    // As the app does: another opening of the journal undoes it.
    drop(engine);
    let mut engine = open();
    let undo = engine.undo_batch(1, UndoOptions::default());
    println!("{undo:?}");
    assert!(
        matches!(undo.failed[..], [(1, 1, UndoError::Drifted(_))]),
        "only the one whose name is taken"
    );
    let after = state();
    for file in &FILES[1..] {
        let back = of(&after, file);
        assert!(back.is_some(), "{file} isn't back");
        assert_eq!(back, of(&before, file), "{file}, with its rights and dates");
    }
    assert_eq!(of(&after, FILES[0]), of(&new, FILES[0]), "the new file");
    // Its write time moved as the files came.
    let folder = |all: &[Entry]| of(all, "Cache").map(|e| (e.2, e.4));
    assert_eq!(folder(&after), folder(&new), "the new folder's own rights");
    assert_eq!(after.len(), 1 + FOLDERS.len() + FILES.len());

    let holding = w.config().dir.join(HOLDING).join("b1");
    let held: Vec<PathBuf> = std::fs::read_dir(&holding)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(held, [holding.join("1")], "only the old one of the two");
    let status = &engine.batch(1).expect("batch").steps[&1].status;
    assert_eq!(*status, Status::Done);

    // Once the new one is gone, the old one comes back too, and nothing is held.
    std::fs::remove_file(at(FILES[0])).unwrap();
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert_eq!(undo.undone, [(1, 1)], "{undo:?}");
    assert_eq!(of(&state(), FILES[0]), of(&before, FILES[0]));
    assert_eq!(engine.held_files(), 0);
    assert_eq!(std::fs::read_dir(&holding).map_or(0, |d| d.count()), 0);
    println!("as it should be, with rights: {raised}");
    drop(engine);
    drop(std::mem::ManuallyDrop::into_inner(w));
}
