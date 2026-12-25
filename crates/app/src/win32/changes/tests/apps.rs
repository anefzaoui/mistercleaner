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
    Change, Config, Engine, EngineError, PackageId, PackageKind, Recovery, RegKey, RegRoot,
    RegValue, Side, State, Status, SysError, System, UndoOptions,
};

use super::super::Win32System;

/// Never on a person's PC, whatever is asked: only where the machine itself says that it is a
/// Hyper-V one.
fn in_a_test_machine() {
    assert!(
        crate::win32::in_a_virtual_machine(),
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

/// Tries to put back every app the journal has as removed, one by one, with the rights this runs with:
/// one line each, with what Windows says that it keeps, what it answered and whether the app is there.
/// Which of them come back is what this measures: none has to.
#[test]
#[ignore = "changes the machine's apps: only in a test machine"]
fn vm_each_is_tried_to_be_put_back() {
    in_a_test_machine();
    let (mut engine, _) = open(&folder()).unwrap_or_else(|e| panic!("{e}"));
    let mut gone = Vec::new();
    for batch in engine.batches() {
        for s in batch.steps.values().filter(|s| s.status == Status::Done) {
            gone.extend(family(&s.step.old).map(|f| (batch.id, s.seq, f.to_owned())));
        }
    }
    for (batch, seq, family) in &gone {
        let before = engine.system().has_app(family);
        let kept = engine.system().app_kept(family);
        let began = std::time::Instant::now();
        let back = engine.undo_change(*batch, *seq, UndoOptions::default());
        let took = began.elapsed().as_millis();
        let there = engine.system().has_app(family);
        println!(
            "TRY\t{family}\tthere before {before:?}\tkept {kept:?}\t{took} ms\t{back:?}\tthere {there:?}"
        );
    }
    println!("END\t{}", gone.len());
}

/// The entry of an older batch: a program that doesn't start with Windows, as Startup writes it.
fn older_entry() -> (RegKey, &'static str) {
    let run = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    (RegKey::new(RegRoot::CurrentUser, run), "MclMadeUp")
}

/// Before the power goes: an older batch in the same journal, which nothing after it may touch.
#[test]
#[ignore = "writes to the machine's registry: only in a test machine"]
fn vm_cut_an_older_batch() {
    in_a_test_machine();
    let (mut engine, _) = open(&folder()).unwrap_or_else(|e| panic!("{e}"));
    let (key, name) = older_entry();
    let off = Change::SetValue {
        key,
        name: name.to_owned(),
        value: RegValue {
            kind: RegValue::BINARY,
            data: vec![3, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8],
        },
    };
    let preview = engine.preview("Startup", vec![off]);
    let report = engine
        .run(&preview, &mut |_: &SysError| true)
        .unwrap_or_else(|e| panic!("{e}"));
    println!("OLDER\t{report:?}");
    assert_eq!(report.done, [1]);
}

/// Puts back the app of the last removal in the journal.
#[test]
#[ignore = "changes the machine's apps: only in a test machine"]
fn vm_cut_put_back() {
    in_a_test_machine();
    let (mut engine, _) = open(&folder()).unwrap_or_else(|e| panic!("{e}"));
    let last = engine.batches().last().expect("a batch");
    let step = last.steps.values().next_back().expect("a step");
    let app = matches!(step.step.change, Change::RemovePackage { .. });
    assert!(app, "not an app: {step:?}");
    let (batch, seq) = (last.id, step.seq);
    let back = engine.undo_change(batch, seq, UndoOptions::default());
    println!("PUT BACK\t{batch}\t{seq}\t{back:?}");
}

/// After the power went: what the journal says of each change, and what Windows has. One line each,
/// for the host to compare; `END` says that all were told.
#[test]
#[ignore = "looks at the machine's apps: only in a test machine"]
fn vm_cut_what_is_said() {
    in_a_test_machine();
    let (engine, recovery) = open(&folder()).unwrap_or_else(|e| panic!("{e}"));
    println!("FOUND\t{recovery:?}");
    let mut told = 0;
    for batch in engine.batches() {
        for s in batch.steps.values() {
            let status = match &s.status {
                Status::Unknown(_) => "Unknown".to_owned(),
                other => format!("{other:?}"),
            };
            let there = match family(&s.step.old) {
                Some(family) => format!("app {:?}", engine.system().has_app(family)),
                None => {
                    let (key, name) = older_entry();
                    let now = engine.system().reg_value(&key, name).map(State::Value);
                    format!("value {:?}", now.map(|now| now == s.step.new))
                }
            };
            println!(
                "SAID\t{}\t{}\t{status}\tlooked {}\tundoing {}\t{there}",
                batch.id, s.seq, s.looked, s.undoing
            );
            told += 1;
        }
    }
    println!("END\t{told}");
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
