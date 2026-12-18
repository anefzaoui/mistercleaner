//! The change engine over [`Win32System`], end to end on this computer: a batch of file and
//! registry changes previewed, made, undone exactly and purged; a batch cut by a killed process
//! and recovered; files swapped for junctions between the preview and the change, and during
//! it. In a test's own folder and key; restore points refused ([`Probe`]).

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use mcl_changes::{
    Action, Change, Config, Engine, Outcome, RegKey, RegRoot, RegTree, SysError, System,
    UndoOptions,
};

use super::super::super::tests::{Scratch, junction, scratch};
use super::super::Win32System;
use super::{Probe, TestKey, rules, sample_folder, sample_tree, snapshot, sz, value};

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
            dir: self.data().join("Mister Cleaner").join("changes"),
            protected_paths: vec![self.data()],
            protected_keys: Vec::new(),
        }
    }

    pub(super) fn system(&self) -> Probe {
        Probe::new(Win32System::with_rules(rules(&self.data())))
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
    pub(super) fn state(&self) -> (Vec<(PathBuf, Vec<u8>, u32, u64, String)>, Option<RegTree>) {
        let sys = Win32System::new();
        let mut files = snapshot(&sys, &self.work());
        files.retain(|e| !e.0.as_os_str().is_empty());
        let tree = sys.reg_export_key(&self.key).unwrap().map(sorted);
        (files, tree)
    }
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
