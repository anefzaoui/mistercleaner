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
    Change, Config, Engine, EngineError, PackageId, PackageKind, Recovery, Side, State, SysError,
    System, Undo, UndoOptions,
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

#[test]
#[ignore = "removes the machine's apps: only in a test machine"]
fn vm_apps_go_and_those_windows_keeps_come_back() {
    in_a_test_machine();
    let names = std::env::var("MCL_VM_APPS").expect("the apps' full names");
    let names: Vec<&str> = names.split(';').filter(|n| !n.is_empty()).collect();
    let folder = folder();
    let (mut engine, _) = open(&folder).unwrap_or_else(|e| panic!("{e}"));
    let changes = names.iter().map(|n| Change::RemovePackage {
        package: PackageId {
            kind: PackageKind::Store,
            id: (*n).to_owned(),
        },
    });
    let preview = engine.preview("Apps", changes.collect());
    for item in preview.items() {
        println!("PREVIEW\t{}\t{:?}\t{}", item.seq, item.action, item.text());
        println!("FOUND\t{}\t{:?}", item.seq, item.old);
    }
    let began = std::time::Instant::now();
    let report = engine
        .run(&preview, &mut |_: &SysError| true)
        .unwrap_or_else(|e| panic!("{e}"));
    println!("RUN\t{} ms\t{report:?}", began.elapsed().as_millis());
    for item in preview.items() {
        let State::Package(Some(info)) = &item.old else {
            continue;
        };
        let family = info.family.as_deref().unwrap_or_default();
        println!("AFTER\t{}\t{:?}", item.seq, engine.system().has_app(family));
        if report.done.contains(&item.seq) {
            assert_eq!(engine.system().has_app(family), Ok(false), "{family}");
        }
    }
    let Some(batch) = report.batch else {
        return;
    };
    let undo = engine.undo_batch(batch, UndoOptions::default());
    println!("UNDO\t{undo:?}");
    for item in preview
        .items()
        .iter()
        .filter(|i| report.done.contains(&i.seq))
    {
        let State::Package(Some(info)) = &item.old else {
            continue;
        };
        let family = info.family.as_deref().unwrap_or_default();
        let there = engine.system().has_app(family);
        println!("BACK\t{}\t{there:?}", item.seq);
        if undo.undone.contains(&(batch, item.seq)) {
            assert_eq!(there, Ok(true), "{family}");
        }
        // What was not promised: does Windows give it back to an ordinary user all the same?
        if item.undo != Undo::WithoutData {
            let tried = engine.system_mut().register_app(family);
            let there = engine.system().has_app(family);
            println!("TRIED\t{}\t{tried:?}\t{there:?}", item.seq);
        }
    }
}
