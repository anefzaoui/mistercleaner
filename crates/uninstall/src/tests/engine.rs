//! What is found, handed to the change engine on its made-up PC: previewed, made, and undone.

use std::path::{Path, PathBuf};

use mcl_changes::fake::FakeSystem;
use mcl_changes::{BatchKind, Change, Config, Engine, Outcome, RegValue, Side, StartType};
use mcl_changes::{SysError, UndoOptions};

use super::{DATA, HOME, ROAMING, first, hklm, installed, second, uninstall};
use crate::entry::{Entry, remove, rename};
use crate::{Leftover, What, again, changes, total};

fn folder(path: &str, everyones: bool) -> Leftover {
    Leftover {
        what: What::Folder { path: path.into() },
        proof: crate::Proof::SaysInstalled,
        doubts: Vec::new(),
        size: Some(10),
        files: Some(1),
        everyones,
    }
}

#[test]
fn a_folder_in_a_folder_counts_once() {
    let rows = [
        folder(HOME, true),
        folder(&format!(r"{HOME}\logs"), true),
        folder(ROAMING, false),
    ];
    assert_eq!(total(&rows), 20);
    assert_eq!(total(&rows[1..2]), 10);
    assert_eq!(total(&[]), 0);
}

#[test]
fn the_batches_keep_each_side_apart_and_the_folders_last() {
    let (mut pc, entry) = installed();
    let seen = first(&pc, &entry);
    uninstall(&mut pc, &entry);
    let all = second(&pc, &seen).leftovers;
    let batches = changes(&again(&pc, &seen, &all, &|| true).unwrap());
    let kinds = |changes: &[Change]| changes.iter().map(Change::category).collect::<Vec<_>>();
    assert_eq!(
        kinds(&batches.everyones),
        [
            "scheduled tasks",
            "services",
            "files and folders",
            "registry values",
            "registry keys",
            "registry keys",
            "files and folders",
            "files and folders",
        ]
    );
    assert_eq!(
        kinds(&batches.accounts),
        ["registry keys", "files and folders"]
    );
    let folders = |c: &Change| c.path().map(|(p, _)| p.to_owned());
    let last: Vec<PathBuf> = batches.everyones.iter().filter_map(folders).collect();
    assert_eq!(last[1..], [PathBuf::from(HOME), PathBuf::from(DATA)]);
}

/// The engine's own made-up PC with Foo's leftovers on it.
fn system() -> FakeSystem {
    let sys = FakeSystem::new();
    sys.put_file(Path::new(r"C:\Program Files\Foo\logs\a.log"), 30);
    let menu = r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Foo\Foo.lnk";
    sys.put_file(Path::new(menu), 1_000);
    sys.put_value(&hklm(r"Software\Acme\Foo"), "Path", RegValue::sz(HOME));
    let version = r"Software\Microsoft\Windows\CurrentVersion";
    let exe = RegValue::sz(r"C:\Program Files\Foo\foo.exe");
    sys.put_value(
        &hklm(&format!(r"{version}\App Paths\foo.exe")),
        "",
        exe.clone(),
    );
    sys.put_value(&hklm(&format!(r"{version}\Run")), "Foo", exe);
    sys.put_service("FooService", StartType::Automatic);
    sys.put_task(r"\Foo Update", true);
    sys
}

/// Made as one batch, then undone: the PC is as it was.
fn there_and_back(sys: &FakeSystem, what: Vec<Change>, made: impl Fn(&FakeSystem)) {
    let tmp = tempfile::tempdir().unwrap();
    let config = Config {
        side: Side::Windows,
        dir: tmp.path().join("changes"),
        protected_paths: Vec::new(),
        protected_keys: Vec::new(),
    };
    let (mut engine, _) = Engine::open(sys.clone(), config).unwrap();
    let n = what.len();
    let was = sys.snapshot();
    let preview = engine
        .preview("Leftovers of Foo", what)
        .made_by(BatchKind::Uninstall);
    assert_eq!(preview.to_apply().count(), n, "{:?}", preview.lines());
    assert_eq!(sys.snapshot(), was, "a preview changes nothing");
    let report = engine.run(&preview, &mut |_: &SysError| true).unwrap();
    assert_eq!(report.outcome, Outcome::Complete);
    made(sys);
    let undone = engine.undo_batch(report.batch.unwrap(), UndoOptions::default());
    assert!(undone.failed.is_empty(), "{undone:?}");
    assert_eq!(sys.snapshot(), was, "as before");
}

#[test]
fn the_sure_ones_go_and_come_back() {
    let (mut pc, entry) = installed();
    let seen = first(&pc, &entry);
    uninstall(&mut pc, &entry);
    let mut listed = second(&pc, &seen).leftovers;
    listed.retain(Leftover::ticked);
    let batches = changes(&again(&pc, &seen, &listed, &|| true).unwrap());
    assert!(
        batches.accounts.is_empty(),
        "nothing of the account's is sure"
    );
    assert_eq!(batches.everyones.len(), 6);
    there_and_back(&system(), batches.everyones, |sys| {
        assert_eq!(sys.file(Path::new(HOME)), None);
        assert_eq!(sys.service("FooService"), Some(StartType::Disabled));
        assert_eq!(sys.task(r"\Foo Update"), Some(false));
        let app = r"Software\Microsoft\Windows\CurrentVersion\App Paths\foo.exe";
        assert!(!sys.key_exists(&hklm(app)));
        let own = hklm(r"Software\Acme\Foo");
        assert!(sys.key_exists(&own), "never ticked by itself");
    });
}

#[test]
fn a_rename_and_a_delete_come_back() {
    let (mut pc, key) = installed();
    pc.take(HOME);
    let line = r#""C:\Program Files\Foo\unins.exe" /x"#;
    let entry = Entry {
        key: key.clone(),
        name: "Foo 2.1 (64-bit)".into(),
        uninstaller: Some(line.into()),
    };
    let sys = FakeSystem::new();
    sys.put_value(&key, "DisplayName", RegValue::sz(&entry.name));
    sys.put_value(&key, "UninstallString", RegValue::sz(line));
    there_and_back(&sys, vec![rename(&pc, &entry, "Mine").unwrap()], |sys| {
        assert_eq!(sys.value(&key, "DisplayName"), Some(RegValue::sz("Mine")));
        assert_eq!(sys.value(&key, "UninstallString"), Some(RegValue::sz(line)));
    });
    there_and_back(&sys, vec![remove(&pc, &entry).unwrap().change], |sys| {
        assert!(!sys.key_exists(&key));
    });
}
