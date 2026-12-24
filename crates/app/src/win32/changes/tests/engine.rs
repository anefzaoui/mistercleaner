//! The change engine over [`Win32System`], end to end on this computer: a batch of file and
//! registry changes previewed, made, undone exactly and purged; a batch cut by a killed process
//! and recovered; files swapped for junctions between the preview and the change, and during
//! it. In a test's own folder and key; restore points refused ([`Probe`]).

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use mcl_changes::{
    Action, BatchKind, Change, Config, Engine, Outcome, RegKey, RegRoot, RegTree, Side, SysError,
    System, UndoOptions,
};

use super::super::super::tests::{Scratch, junction, scratch};
use super::super::Win32System;
use super::{Entry, Probe, TestKey, rules, sample_folder, sample_tree, snapshot, sz, value};

/// A test's world: its folder (`data` stands for `%ProgramData%`, `work` holds what the changes
/// touch) and its registry key. Owned by the test that made it, or borrowed by a crash test's
/// child process, which leaves both to its parent.
pub(super) struct World {
    root: PathBuf,
    pub(super) key: RegKey,
    _owned: Option<(Scratch, TestKey)>,
}

impl World {
    pub(super) fn new() -> World {
        let s = scratch();
        let key = TestKey::new();
        let world = World {
            root: s.path().to_owned(),
            key: key.0.clone(),
            _owned: Some((s, key)),
        };
        std::fs::create_dir(world.data()).unwrap();
        std::fs::create_dir(world.work()).unwrap();
        world
    }

    /// The world a parent test made, as its child process finds it.
    fn borrowed(root: PathBuf, key: RegKey) -> World {
        World {
            root,
            key,
            _owned: None,
        }
    }

    pub(super) fn root(&self) -> &Path {
        &self.root
    }

    pub(super) fn data(&self) -> PathBuf {
        self.root.join("data")
    }

    pub(super) fn work(&self) -> PathBuf {
        self.root.join("work")
    }

    pub(super) fn config(&self) -> Config {
        Config {
            side: Side::Windows,
            dir: self.data().join("Mister Cleaner").join("changes"),
            protected_paths: vec![self.data()],
            protected_keys: Vec::new(),
        }
    }

    pub(super) fn system(&self) -> Probe {
        Probe::new(Win32System::with_rules(rules(&self.data())))
    }

    /// The same for the person's own engine, its folder checked from the world's on.
    pub(super) fn person(&self) -> Probe {
        Probe::new(Win32System::with_person_top(&self.root))
    }

    /// What the changes act on.
    pub(super) fn fill(&self) {
        let work = self.work();
        sample_folder(&work.join("item"), &self.root.join("outside"));
        std::fs::write(work.join("a.txt"), b"a file").unwrap();
        std::fs::write(work.join("t.log"), b"a log to empty").unwrap();
        let mut sys = Win32System::new();
        sys.reg_set_value(&self.key, "keep", &value(1, &sz("old")))
            .unwrap();
        sys.reg_set_value(&self.key, "gone", &value(3, &[1, 2]))
            .unwrap();
        sample_tree(&mut sys, &self.key.child("tree"));
    }

    /// One change of each kind the engine makes with files and the registry.
    pub(super) fn changes(&self) -> Vec<Change> {
        let work = self.work();
        vec![
            Change::Remove {
                path: work.join("item"),
                root: None,
            },
            Change::Remove {
                path: work.join("a.txt"),
                root: Some(work.clone()),
            },
            Change::Truncate {
                path: work.join("t.log"),
                root: None,
            },
            Change::SetValue {
                key: self.key.clone(),
                name: "new".to_owned(),
                value: value(1, &sz("new")),
            },
            Change::SetValue {
                key: self.key.clone(),
                name: "keep".to_owned(),
                value: value(4, &[2, 0, 0, 0]),
            },
            Change::DeleteValue {
                key: self.key.clone(),
                name: "gone".to_owned(),
            },
            Change::DeleteKey {
                key: self.key.child("tree"),
            },
            Change::SetValue {
                key: self.key.child("made").child("deeper"),
                name: "v".to_owned(),
                value: value(4, &[1, 0, 0, 0]),
            },
        ]
    }

    /// Everything the changes touch, as an undo must give it back: each file and folder in
    /// `work` (not `work` itself, whose write time its entries' comings and goings move), and
    /// the key's tree, values and subkeys in name order (Windows lists a value written back
    /// last).
    pub(super) fn state(&self) -> (Vec<Entry>, Option<RegTree>) {
        let sys = Win32System::new();
        let mut files = snapshot(&sys, &self.work());
        files.retain(|e| !e.0.as_os_str().is_empty());
        let tree = sys.reg_export_key(&self.key).unwrap().map(sorted);
        (files, tree)
    }
}

/// What an undo wrote in the registry is put on the disk after its last write, also where it took
/// away the very key the change had made; a removal too.
#[test]
fn registry_changes_and_their_undos_are_put_on_the_disk() {
    let w = World::new();
    let (made, tree) = (w.key.child("made").child("deeper"), w.key.child("tree"));
    Win32System::new()
        .reg_set_value(&tree.child("sub"), "deep", &value(4, &[1, 0, 0, 0]))
        .unwrap();
    let before = w.state();
    let calls = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = calls.clone();
    let mut engine = Engine::open(w.system(), w.config())
        .expect("engine opens")
        .0;
    engine.system_mut().hook = Some(Box::new(move |what: &str, key: &Path| {
        let name = key.file_name().unwrap_or_default().to_string_lossy();
        if what.starts_with("reg_") && what != "reg_flush is done" {
            seen.borrow_mut().push(format!("{what} {name}"));
        }
    }));
    let changes = vec![
        Change::SetValue {
            key: made,
            name: "v".to_owned(),
            value: value(4, &[1, 0, 0, 0]),
        },
        Change::DeleteKey { key: tree },
    ];
    let preview = engine.preview("Test", changes);
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.done, vec![1, 2], "{report:?}");
    assert_eq!(
        calls.take(),
        // Once for the whole hive, by the first key in it.
        ["reg_set_value v", "reg_delete_key tree", "reg_flush deeper"]
    );
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(
        calls.take(),
        ["reg_import_key tree", "reg_flush tree", "reg_flush deeper"]
    );
    assert_eq!(w.state(), before);
}

/// A key another program wrote into stays, whether that was after the preview or after its backup
/// was saved; untouched, it goes.
#[test]
fn a_key_another_program_wrote_into_stays() {
    let w = World::new();
    let (first, tree) = (w.key.child("first"), w.key.child("tree"));
    let mut sys = Win32System::new();
    sys.reg_set_value(&tree.child("sub"), "deep", &value(4, &[1, 0, 0, 0]))
        .unwrap();
    let changes = |n: u8| {
        vec![
            Change::SetValue {
                key: first.clone(),
                name: "v".to_owned(),
                value: value(4, &[n, 0, 0, 0]),
            },
            Change::DeleteKey { key: tree.clone() },
        ]
    };
    let mut engine = Engine::open(w.system(), w.config())
        .expect("engine opens")
        .0;
    // After the preview: a value two keys down.
    let preview = engine.preview("Test", changes(1));
    sys.reg_set_value(&tree.child("sub"), "deep", &value(4, &[2, 0, 0, 0]))
        .unwrap();
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.done, vec![1], "{report:?}");
    // After its backup, as the change before it is made: a new value.
    let preview = engine.preview("Test", changes(2));
    let theirs = tree.clone();
    engine.system_mut().hook = Some(Box::new(move |what: &str, _: &Path| {
        if what == "reg_set_value" {
            Win32System::new()
                .reg_set_value(&theirs, "new", &value(4, &[3, 0, 0, 0]))
                .unwrap();
        }
    }));
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    engine.system_mut().hook = None;
    assert_eq!(report.done, vec![1], "{report:?}");
    assert!(sys.reg_value(&tree, "new").unwrap().is_some());
    // Nobody writes: it goes, and comes back whole.
    let before = w.state();
    let preview = engine.preview("Test", changes(3));
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.done, vec![1, 2], "{report:?}");
    assert!(sys.reg_key(&tree).unwrap().is_none());
    let undo = engine.undo_batch(3, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(w.state(), before);
}

/// `tree` with its values and subkeys in name order, all the way down.
fn sorted(mut tree: RegTree) -> RegTree {
    tree.values.sort_by_key(|v| v.name.to_lowercase());
    tree.subkeys = tree.subkeys.into_iter().map(sorted).collect();
    tree.subkeys.sort_by_key(|k| k.name.to_lowercase());
    tree
}

fn yes(_: &SysError) -> bool {
    true
}

/// Every file left in `dir`, folders not counted.
fn files_in(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_owned()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let t = e.file_type().unwrap();
            if t.is_dir() && !t.is_symlink() {
                todo.push(e.path());
            } else {
                out.push(e.path());
            }
        }
    }
    out
}

#[test]
fn a_batch_is_made_undone_exactly_and_purged() {
    let w = World::new();
    w.fill();
    let before = w.state();
    let (mut engine, recovery) = Engine::open(w.system(), w.config()).expect("engine opens");
    assert!(recovery.found.is_empty() && recovery.interrupted.is_empty());
    let preview = engine.preview("Test", w.changes());
    for item in preview.items() {
        assert_eq!(item.action, Action::Apply, "{}", item.text());
    }
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.outcome, Outcome::Complete, "{report:?}");
    let work = w.work();
    assert!(!work.join("item").exists() && !work.join("a.txt").exists());
    assert_eq!(std::fs::metadata(work.join("t.log")).unwrap().len(), 0);
    let sys = Win32System::new();
    assert_eq!(sys.reg_value(&w.key, "gone").unwrap(), None);
    assert_eq!(sys.reg_key(&w.key.child("tree")).unwrap(), None);
    assert_eq!(
        sys.reg_value(&w.key, "new").unwrap(),
        Some(value(1, &sz("new")))
    );
    // Undone: everything exactly as it was, rights, times and attributes included.
    let undo = engine.undo_batch(report.batch.unwrap(), UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(w.state(), before);
    // Made again, then purged: the holding area keeps nothing.
    let preview = engine.preview("Again", w.changes());
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.outcome, Outcome::Complete, "{report:?}");
    let purged = engine
        .purge(
            BatchKind::Other,
            SystemTime::now() + Duration::from_secs(3600),
        )
        .expect("purge runs");
    assert!(purged.failed.is_empty(), "{:?}", purged.failed);
    assert!(!purged.purged.is_empty());
    assert_eq!(files_in(engine.holding_dir()), Vec::<PathBuf>::new());
    // Nothing outside was touched through the junction the removed folder held.
    assert_eq!(
        std::fs::read(w.root().join("outside").join("keep.txt")).unwrap(),
        b"keep"
    );
}

#[test]
fn an_item_swapped_for_a_junction_after_the_preview_is_left() {
    let w = World::new();
    w.fill();
    let (mut engine, _) = Engine::open(w.system(), w.config()).expect("engine opens");
    let item = w.work().join("item");
    let preview = engine.preview(
        "Test",
        vec![Change::Remove {
            path: item.clone(),
            root: None,
        }],
    );
    let real = w.work().join("item-real");
    std::fs::rename(&item, &real).unwrap();
    junction(&item, &w.root().join("outside"));
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert!(report.done.is_empty(), "{report:?}");
    assert!(
        std::fs::symlink_metadata(&item)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        std::fs::read(w.root().join("outside").join("keep.txt")).unwrap(),
        b"keep"
    );
    assert_eq!(std::fs::read(real.join("a.txt")).unwrap(), b"alpha");
    assert_eq!(files_in(engine.holding_dir()), Vec::<PathBuf>::new());
}

#[test]
fn a_folder_above_swapped_for_a_junction_during_the_move_is_never_entered() {
    let w = World::new();
    w.fill();
    let decoy = w.root().join("decoy");
    std::fs::create_dir_all(decoy.join("item")).unwrap();
    std::fs::write(decoy.join("item").join("bait.txt"), b"bait").unwrap();
    let (mut engine, _) = Engine::open(w.system(), w.config()).expect("engine opens");
    let preview = engine.preview(
        "Test",
        vec![Change::Remove {
            path: w.work().join("item"),
            root: None,
        }],
    );
    let (work, moved, target) = (w.work(), w.root().join("work-real"), decoy.clone());
    let mut swapped = false;
    engine.system_mut().hook = Some(Box::new(move |what: &str, _: &Path| {
        if what == "move_path" && !swapped {
            swapped = true;
            std::fs::rename(&work, &moved).unwrap();
            junction(&work, &target);
        }
    }));
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    engine.system_mut().hook = None;
    assert!(report.done.is_empty(), "{report:?}");
    assert_eq!(
        std::fs::read(decoy.join("item").join("bait.txt")).unwrap(),
        b"bait"
    );
    assert_eq!(
        std::fs::read(w.root().join("work-real").join("item").join("a.txt")).unwrap(),
        b"alpha"
    );
    assert_eq!(files_in(engine.holding_dir()), Vec::<PathBuf>::new());
}

/// The environment a crash test's child process finds its world in.
const CRASH_ROOT: &str = "MCL_TEST_CRASH_ROOT";
const CRASH_KEY: &str = "MCL_TEST_CRASH_KEY";

/// The child of [`a_batch_cut_by_a_killed_process_is_recovered_and_undone`]: runs the batch and
/// waits, before its second move, to be killed. Does nothing when run on its own.
#[test]
#[ignore = "run by a_batch_cut_by_a_killed_process_is_recovered_and_undone, in a process of its own"]
fn crash_child() {
    let (Some(root), Some(key)) = (std::env::var_os(CRASH_ROOT), std::env::var(CRASH_KEY).ok())
    else {
        return;
    };
    let w = World::borrowed(PathBuf::from(root), RegKey::new(RegRoot::CurrentUser, &key));
    let (mut engine, _) = Engine::open(w.system(), w.config()).expect("engine opens");
    let preview = engine.preview("Test", w.changes());
    let marker = w.root().join("killed-here");
    let mut moves = 0;
    engine.system_mut().hook = Some(Box::new(move |what: &str, _: &Path| {
        if what == "move_path" {
            moves += 1;
            if moves == 2 {
                std::fs::write(&marker, b"").unwrap();
                std::thread::sleep(Duration::from_secs(300));
            }
        }
    }));
    let _ = engine.run(&preview, &mut yes);
    panic!("the parent test was to kill this process");
}

/// Runs [`crash_child`] in a process of its own for `w`, kills it at its second move, and
/// waits for it to end.
pub(super) fn run_and_kill(w: &World) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "win32::changes::tests::engine::crash_child",
            "--exact",
            "--ignored",
            "--test-threads=1",
        ])
        .env(CRASH_ROOT, w.root())
        .env(CRASH_KEY, &w.key.path)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let marker = w.root().join("killed-here");
    let start = std::time::Instant::now();
    while !marker.exists() {
        if let Some(status) = child.try_wait().unwrap() {
            panic!("the child process ended before its second move: {status}");
        }
        assert!(
            start.elapsed() < Duration::from_secs(120),
            "the child process never reached its second move"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    std::fs::remove_file(&marker).unwrap();
}

#[test]
fn a_batch_cut_by_a_killed_process_is_recovered_and_undone() {
    let w = World::new();
    w.fill();
    let before = w.state();
    run_and_kill(&w);
    // The first removal was made; the batch never ended.
    assert!(!w.work().join("item").exists());
    let (mut engine, recovery) = Engine::open(w.system(), w.config()).expect("engine opens");
    assert_eq!(recovery.interrupted, vec![1], "{recovery:?}");
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(w.state(), before);
}
