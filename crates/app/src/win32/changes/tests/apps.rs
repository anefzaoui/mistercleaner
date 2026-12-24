//! Store apps removed and given back by the engine on a real Windows: only in a test machine, as
//! its ordinary user, without administrator rights (#30).
//!
//! ```text
//! set MCL_VM_APPS=<full name>;<full name>;...
//! set MCL_VM_DIR=<an empty folder of the account's own>
//! <test binary> win32::changes::tests::apps::vm_ --include-ignored --test-threads=1 --nocapture
//! ```
//!
//! It prints what Windows and the engine say, to compare with `Get-AppxPackage` before and after;
//! then the machine is reverted to its clean checkpoint.

use std::path::{Path, PathBuf};

use mcl_changes::{
    Change, Config, Engine, EngineError, PackageId, PackageKind, Recovery, Side, State, Status,
    SysError, System, UndoOptions,
};

use super::super::Win32System;

/// Never on a person's PC, whatever is asked: only where the machine itself says that it is a
/// Hyper-V one.
fn in_a_test_machine() {
    let key = mcl_changes::RegKey::new(
        mcl_changes::RegRoot::LocalMachine,
        r"HARDWARE\DESCRIPTION\System\BIOS",
    );
    let read = |name: &str| {
        let value = Win32System::new().reg_value(&key, name).ok().flatten();
        let units = value.map(|v| v.data).unwrap_or_default();
        let units: Vec<u16> = (units.as_chunks::<2>().0.iter())
            .map(|b| u16::from_le_bytes(*b))
            .collect();
        String::from_utf16_lossy(&units)
            .trim_end_matches('\0')
            .to_owned()
    };
    assert_eq!(
        (
            read("SystemManufacturer").as_str(),
            read("SystemProductName").as_str()
        ),
        ("Microsoft Corporation", "Virtual Machine"),
        "only in a test machine"
    );
}

/// The journal's folder, kept after the test for the other account to try.
fn folder() -> PathBuf {
    let folder = std::env::var_os("MCL_VM_DIR").expect("a folder for the journal");
    PathBuf::from(folder)
}

fn open(folder: &Path) -> Result<(Engine<Win32System>, Recovery), EngineError> {
    let config = Config {
        side: Side::Person {
            places: Vec::new(),
            personal: Vec::new(),
        },
        dir: folder.join("changes"),
        protected_paths: vec![folder.to_owned()],
        protected_keys: Vec::new(),
    };
    Engine::open(Win32System::with_person_top(folder), config)
}

/// Another account's look at the journal of the one that removed the apps: it isn't let in, or it
/// writes nothing about them.
#[test]
#[ignore = "opens another account's journal: only in a test machine"]
fn vm_another_account_notes_nothing() {
    in_a_test_machine();
    match open(&folder()) {
        Ok((_, recovery)) => {
            println!("OPENED\t{recovery:?}");
            assert!(recovery.found.is_empty(), "{recovery:?}");
        }
        Err(e) => println!("NOT OPENED\t{e}"),
    }
}

/// The apps to remove (`MCL_VM_APPS`), as changes.
fn removals() -> Vec<Change> {
    let names = std::env::var("MCL_VM_APPS").expect("the apps' full names");
    let store = |id: &str| Change::RemovePackage {
        package: PackageId {
            kind: PackageKind::Store,
            id: id.to_owned(),
        },
    };
    let names = names.split(';').filter(|n| !n.is_empty());
    names.map(store).collect()
}

fn family(old: &State) -> Option<&str> {
    match old {
        State::Package(Some(info)) => info.family.as_deref(),
        _ => None,
    }
}

/// A made-up file among the app's own data.
fn own_file(family: &str) -> PathBuf {
    let local = std::env::var_os("LOCALAPPDATA").expect("the account's own folder");
    PathBuf::from(local).join(format!(r"Packages\{family}\LocalState\mcl-made-up.txt"))
}

/// Removes the apps, reads back whether they and their data are gone, and tries to put each back.
#[test]
#[ignore = "removes the machine's apps: only in a test machine"]
fn vm_apps_go_and_those_windows_keeps_come_back() {
    in_a_test_machine();
    let folder = folder();
    let (mut engine, _) = open(&folder).unwrap_or_else(|e| panic!("{e}"));
    let preview = engine.preview("Apps", removals());
    for item in preview.items() {
        println!("PREVIEW\t{}\t{:?}\t{}", item.seq, item.action, item.text());
        println!("FOUND\t{}\t{:?}", item.seq, item.old);
        if let Some(family) = family(&item.old) {
            let file = own_file(family);
            let made = std::fs::create_dir_all(file.parent().expect("a folder"))
                .and_then(|()| std::fs::write(&file, "made up"));
            println!("DATA BEFORE\t{}\t{made:?}\t{}", item.seq, file.exists());
        }
    }
    let began = std::time::Instant::now();
    let report = engine
        .run(&preview, &mut |_: &SysError| true)
        .unwrap_or_else(|e| panic!("{e}"));
    println!("RUN\t{} ms\t{report:?}", began.elapsed().as_millis());
    let gone: Vec<_> = (preview.items().iter())
        .filter(|i| report.done.contains(&i.seq))
        .filter_map(|i| Some((i.seq, family(&i.old)?)))
        .collect();
    for (seq, family) in &gone {
        assert_eq!(engine.system().has_app(family), Ok(false), "{family}");
        let left = own_file(family).try_exists();
        println!("DATA AFTER REMOVAL\t{seq}\t{left:?}");
    }
    let Some(batch) = report.batch else {
        return;
    };
    let undo = engine.undo_batch(batch, UndoOptions::default());
    println!("UNDO\t{undo:?}");
    for (_, seq, e) in &undo.failed {
        println!("NOT BACK\t{seq}\t{e}");
    }
    for (seq, family) in &gone {
        let there = engine.system().has_app(family);
        let data = own_file(family).try_exists();
        println!("BACK\t{seq}\t{there:?}\tdata {data:?}");
        assert_eq!(there, Ok(undo.undone.contains(&(batch, *seq))), "{family}");
    }
}

/// The part [`vm_a_kill_in_the_middle`] starts and kills.
#[test]
#[ignore = "removes the machine's apps: only in a test machine"]
fn vm_only_remove() {
    in_a_test_machine();
    let (mut engine, _) = open(&folder()).unwrap_or_else(|e| panic!("{e}"));
    let preview = engine.preview("Apps", removals());
    let report = engine.run(&preview, &mut |_: &SysError| true);
    println!("NOT KILLED\t{report:?}");
}

/// Mister Cleaner killed while Windows removes the first of several apps: the journal speaks of
/// that one alone, and the next start says of it what is true.
#[test]
#[ignore = "removes the machine's apps: only in a test machine"]
fn vm_a_kill_in_the_middle() {
    use std::time::{Duration, Instant};
    in_a_test_machine();
    let folder = folder();
    let journal = folder.join("changes").join(mcl_changes::journal::FILE);
    let changes = removals();
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["win32::changes::tests::apps::vm_only_remove", "--exact"])
        .args(["--ignored", "--nocapture"])
        .spawn()
        .unwrap();
    let end = Instant::now() + Duration::from_secs(60);
    let asked = |text: Vec<u8>| String::from_utf8_lossy(&text).contains(r#""t":"intent""#);
    while !std::fs::read(&journal).is_ok_and(asked) {
        assert!(Instant::now() < end, "no intent was seen");
        assert!(child.try_wait().unwrap().is_none(), "it ended by itself");
        std::thread::sleep(Duration::from_millis(1));
    }
    child.kill().unwrap();
    child.wait().unwrap();
    // Right after, once Windows has had the time to end what it was asked, and when it is settled.
    for (n, wait) in [0, 30, 11 * 60].into_iter().enumerate() {
        std::thread::sleep(Duration::from_secs(wait));
        let (engine, recovery) = open(&folder).unwrap_or_else(|e| panic!("{e}"));
        println!("START {n}\t{recovery:?}");
        let batch = engine.batches().last().expect("a batch");
        let steps: Vec<_> = batch.steps.values().collect();
        for s in &steps {
            println!("STEP {n}\t{}\t{:?}\tlooked {}", s.seq, s.status, s.looked);
        }
        assert_eq!(steps.len(), 1, "only the app Windows was asked about");
        let open = matches!(steps[0].status, Status::Unknown(_));
        assert!(n < 2 || !open, "it stays unknown for good");
        for (i, change) in changes.iter().enumerate() {
            let Change::RemovePackage { package } = change else {
                unreachable!("only apps");
            };
            let there = engine.system().package(package).map(|p| p.is_some());
            let at_work = engine.system().app_at_work(package);
            println!("THERE {n}\t{}\t{there:?}\tat work {at_work:?}", i + 1);
            assert!(i == 0 || there == Ok(true), "nobody asked for it to go");
        }
    }
}
