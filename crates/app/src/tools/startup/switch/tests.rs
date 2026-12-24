//! Switching worked out on a made-up PC, then made and undone by the change engine on its own
//! made-up Windows: nothing of this PC is written.

use std::path::PathBuf;

use mcl_changes::fake::FakeSystem;
use mcl_changes::{Config, Engine, Outcome, Side, SysError, UndoOptions};

use super::super::super::fake::{FakePc, units};
use super::super::super::{Data, Pc, Stored};
use super::super::exact::whole_computers;
use super::super::{FOLDERS, RUN, RUN_ONCE, entries, is_off};
use super::*;

/// 2026-12-23 05:25:33.5 UTC, and the same as a FILETIME.
const NOW: Duration = Duration::from_millis(1_798_003_533_500);
const NOW_FILETIME: u64 = 134_424_771_335_000_000;

fn now() -> SystemTime {
    SystemTime::UNIX_EPOCH + NOW
}

/// One entry of each kind.
fn pc() -> FakePc {
    let start = r"C:\Users\someone\Start\Startup";
    let everyone = r"C:\ProgramData\Start\StartUp";
    FakePc::new()
        .text(Hive::Account, RUN, "Mine", "a.exe")
        .text(Hive::Account, RUN_ONCE, "Once", "a.exe")
        .text(Hive::Machine, RUN, "Everyone's", "a.exe")
        .text(Hive::Machine32, RUN, "Everyone's 32", "a.exe")
        .text(Hive::Account, FOLDERS, "Startup", start)
        .text(Hive::Machine, FOLDERS, "Common Startup", everyone)
        .file(&format!(r"{start}\mine.lnk"))
        .file(&format!(r"{everyone}\all.lnk"))
}

fn named(pc: &FakePc, name: &str) -> Entry {
    let listed = entries(pc).entries;
    let e = listed.iter().find(|e| e.name == name);
    e.unwrap_or_else(|| panic!("{name} in {listed:#?}")).clone()
}

#[test]
fn each_kind_of_entry_has_its_own_record() {
    let pc = pc();
    let approved = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
    for (shown, whose, root, key, name) in [
        ("Mine", Whose::Account, RegRoot::CurrentUser, "Run", "Mine"),
        (
            "Everyone's",
            Whose::Computer,
            RegRoot::LocalMachine,
            "Run",
            "Everyone's",
        ),
        // Kept beside the 64-bit ones, in the computer's own view.
        (
            "Everyone's 32",
            Whose::Computer,
            RegRoot::LocalMachine,
            "Run32",
            "Everyone's 32",
        ),
        // By the file's whole name.
        (
            "mine",
            Whose::Account,
            RegRoot::CurrentUser,
            "StartupFolder",
            "mine.lnk",
        ),
        (
            "all",
            Whose::Computer,
            RegRoot::LocalMachine,
            "StartupFolder",
            "all.lnk",
        ),
    ] {
        let (is, change) = switch(&named(&pc, shown), false, now(), pc.windows()).unwrap();
        assert_eq!(is, whose, "{shown}");
        let Change::SetValue {
            key: at,
            name: under,
            value,
        } = change
        else {
            panic!("{shown}: only a value is written");
        };
        assert_eq!(
            at,
            RegKey::new(root, &format!(r"{approved}\{key}")),
            "{shown}"
        );
        assert_eq!(under, name);
        assert_eq!(value.kind, RegValue::BINARY);
    }
}

#[test]
fn the_bytes_are_task_managers() {
    assert_eq!(bytes(true, now()), [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    let off = bytes(false, now());
    assert_eq!(off[..4], [3, 0, 0, 0]);
    assert_eq!(off[4..], NOW_FILETIME.to_le_bytes());
    assert!(is_off(&off) && !is_off(&bytes(true, now())));
}

#[test]
fn what_cant_be_switched_says_why() {
    let start = r"C:\Users\someone\Start\Startup";
    let shared = pc()
        .raw_name(start, &units("mine.lnk"))
        .raw_name(start, &units("MINE.lnk"));
    let mut pc = pc();
    let why = |pc: &FakePc, name: &str, on| {
        switch(&named(pc, name), on, now(), pc.windows()).unwrap_err()
    };
    assert_eq!(why(&pc, "Once", false), Cant::RunsOnce);
    assert_eq!(why(&pc, "Mine", true), Cant::Already);
    assert_eq!(why(&shared, "mine", false), Cant::Shared);
    pc = pc.refuse(Hive::Account, &format!(r"{APPROVED}\Run"));
    assert_eq!(why(&pc, "Mine", false), Cant::Unknown);
    let command = Stored::Whole {
        kind: Stored::TEXT,
        data: b"a\0".to_vec(),
    };
    pc = pc
        .text(Hive::Machine, RUN, "", "a.exe")
        .raw(Hive::Machine, RUN, &[0x68, 0xD800], command);
    assert_eq!(why(&pc, "(no name)", false), Cant::Name);
    assert_eq!(why(&pc, "h\u{FFFD}", false), Cant::Name);
    pc.seven = true;
    assert_eq!(why(&pc, "Everyone's", false), Cant::NoRecords);
}

/// A file that Windows takes for another isn't switched, whichever of the two is meant; a value of
/// a Run key may have such a name.
#[test]
fn a_file_windows_takes_for_another_isnt_switched() {
    let start = r"C:\ProgramData\Start\StartUp";
    let mut pc = pc().text(Hive::Account, RUN, "Sound.", "a.exe");
    let odd = ["all.lnk.", "all.lnk ", "com1.lnk"];
    for n in odd {
        pc = pc.file(&format!(r"{start}\{n}"));
    }
    let held = whole_computers(&pc).entries;
    for n in odd {
        let e = held.iter().find(|e| e.name == units(n)).expect(n);
        for on in [false, true] {
            assert_eq!(change(e, on, now()), Err(Cant::Misread), "{n:?}");
        }
    }
    let e = entries(&pc).entries;
    let e = e.iter().find(|e| e.command.ends_with("all.lnk.")).unwrap();
    assert_eq!(switch(e, false, now(), pc.windows()), Err(Cant::Misread));
    let own = named(&pc, "Sound.");
    assert!(switch(&own, false, now(), pc.windows()).is_ok());
    assert!(switch(&named(&pc, "all"), false, now(), pc.windows()).is_ok());
}

/// The list shows a name made fit to read; the record is written under the name Windows has.
#[test]
fn the_record_goes_by_windows_own_name() {
    let odd = "A\u{202E}b\tc \u{FFFD} テスト";
    let pc = FakePc::new().text(Hive::Account, RUN, odd, "a.exe");
    let e = entries(&pc).entries.remove(0);
    assert_ne!(e.name, odd, "shown without what can't be read");
    let (_, change) = switch(&e, false, now(), pc.windows()).unwrap();
    assert!(matches!(change, Change::SetValue { name, .. } if name == odd));
}

/// Switched, then undone: the record is what it was, byte for byte, also when there was none.
#[test]
fn an_undo_puts_the_old_record_back() {
    // As another program left it: on, with bytes Task Manager wouldn't write.
    let odd_on = vec![6, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
    let off = vec![7, 0, 0, 0, 9, 9, 9, 9, 9, 9, 9, 9];
    for (old, on) in [(None, false), (Some(odd_on), false), (Some(off), true)] {
        let mut pc = pc();
        let system = FakeSystem::new();
        let key = RegKey::new(RegRoot::LocalMachine, &format!(r"{APPROVED}\Run"));
        let old = old.map(|data| RegValue {
            kind: RegValue::BINARY,
            data,
        });
        if let Some(v) = &old {
            pc = pc.value(
                Hive::Machine,
                &format!(r"{APPROVED}\Run"),
                "Everyone's",
                Data::Bytes(v.data.clone()),
            );
            system.put_value(&key, "Everyone's", v.clone());
        }
        let (_, change) = switch(&named(&pc, "Everyone's"), on, now(), pc.windows()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let config = Config {
            side: Side::Windows,
            dir: PathBuf::from(dir.path()).join("changes"),
            protected_paths: Vec::new(),
            protected_keys: Vec::new(),
        };
        let (mut engine, _) = Engine::open(system.clone(), config).unwrap();
        let preview = engine.preview("Startup", vec![change]);
        assert_eq!(preview.to_apply().count(), 1, "{:?}", preview.lines());
        let report = engine.run(&preview, &mut |_: &SysError| true).unwrap();
        assert_eq!(report.outcome, Outcome::Complete, "{report:?}");
        let new = system.value(&key, "Everyone's").unwrap();
        assert_eq!(is_off(&new.data), !on);
        let undo = engine.undo_batch(report.batch.unwrap(), UndoOptions::default());
        assert_eq!(system.value(&key, "Everyone's"), old, "{undo:?}");
    }
}

/// Every kind is found again by the record its switch writes, with what it starts.
#[test]
fn an_entry_is_found_by_its_record() {
    let start = r"C:\Users\someone\Start\Startup";
    let everyone = r"C:\ProgramData\Start\StartUp";
    let link = super::super::super::lnk::made(r"C:\Apps\mine.exe", "--tray");
    let pc = pc()
        .holding(&format!(r"{start}\mine.lnk"), link)
        .holding(&format!(r"{everyone}\all.lnk"), b"not a link".to_vec());
    for (name, starts) in [
        ("Mine", "a.exe"),
        ("Everyone's", "a.exe"),
        ("Everyone's 32", "a.exe"),
        ("mine", r"mine.lnk, which starts C:\Apps\mine.exe --tray"),
        ("all", r"StartUp\all.lnk"),
    ] {
        let e = named(&pc, name);
        let (_, change) = switch(&e, false, now(), pc.windows()).unwrap();
        assert_eq!(wants(&change), Some(false));
        let found = look(&pc, &change);
        assert!(found.is(&e), "{name}: {found:?}");
        assert_eq!(found.on(), Some(true));
        let Now::There(seen) = &found else {
            panic!("{name}: {found:?}");
        };
        assert_eq!(seen.name, name);
        assert!(seen.about.ends_with(starts), "{}", seen.about);
        assert!(found.same(&look(&pc, &change)));
    }
}

/// Another value or another file under the name is another entry, and what can't be read whole is
/// never the same as anything, itself included.
#[test]
fn an_entry_is_the_same_only_byte_for_byte() {
    let start = r"C:\Users\someone\Start\Startup";
    let file = format!(r"{start}\mine.lnk");
    let base = || pc().holding(&file, b"one".to_vec());
    let of = |name: &str| {
        let pc = base();
        let (_, change) = switch(&named(&pc, name), false, now(), pc.windows()).unwrap();
        (look(&pc, &change), change)
    };
    let (value, its) = of("Mine");
    let other = FakePc::new().text(Hive::Account, RUN, "Mine", "b.exe");
    assert!(!value.same(&look(&other, &its)));
    let case = FakePc::new().text(Hive::Account, RUN, "MINE", "a.exe");
    assert!(!value.same(&look(&case, &its)), "added anew in other case");
    assert_eq!(look(&FakePc::new(), &its), Now::Gone);
    let refused = base().refuse(Hive::Account, RUN);
    assert_eq!(look(&refused, &its), Now::Unread);
    let long = FakePc::new().value(Hive::Account, RUN, "Mine", Data::TooLong);
    assert_eq!(look(&long, &its), Now::Unread);
    let (link, its) = of("mine");
    let edited = pc().holding(&file, b"two".to_vec());
    let now = look(&edited, &its);
    assert!(matches!(now, Now::There(_)) && !link.same(&now));
    // It is there, and nothing is known of what it holds.
    assert_eq!(look(&pc(), &its), Now::Unread);
    assert!(!Now::Unread.same(&Now::Unread));
    let twice = base()
        .raw_name(start, &units("mine.lnk"))
        .raw_name(start, &units("MINE.lnk"));
    assert_eq!(look(&twice, &its), Now::Unread);
}

/// In a folder with more than is read, an entry that isn't found may be among the rest: it is never
/// called gone.
#[test]
fn an_entry_not_found_in_a_full_folder_isnt_gone() {
    let start = r"C:\Users\someone\Start\Startup";
    let (_, its) = switch(&named(&pc(), "mine"), false, now(), pc().windows()).unwrap();
    let mut other = FakePc::new().text(Hive::Account, FOLDERS, "Startup", start);
    other = other.file(&format!(r"{start}\one.lnk"));
    assert_eq!(look(&other, &its), Now::Gone);
    for i in 0..crate::tools::MOST_ITEMS {
        other = other.raw_name(start, &units(&format!("{i}.lnk")));
    }
    assert_eq!(look(&other, &its), Now::Unread);
}

/// Windows 7: nothing can be switched, in its place or taken out by System Configuration, whose
/// folder the list tells right (#223).
#[test]
fn nothing_can_be_switched_on_windows_7() {
    let everyone = r"C:\ProgramData\Start\StartUp";
    let kept = format!(r"{everyone}\away.lnk").replace('\\', "^");
    let key = format!(r"{}\startupfolder\{kept}", super::super::MSCONFIG);
    let mut pc = pc()
        .text(Hive::Machine, &key, "command", "away.exe")
        .text(Hive::Machine, &key, "location", everyone)
        .text(Hive::Machine, &key, "backupExtension", ".CommonStartup");
    pc.seven = true;
    let all = entries(&pc).entries;
    let away = all.iter().find(|e| e.name == "away").expect("listed");
    assert_eq!((away.place, away.on), (Place::EveryonesFolder, Some(false)));
    assert!(all.len() > 5);
    for e in &all {
        for on in [true, false] {
            let r = switch(e, on, now(), pc.windows());
            assert_eq!(r.unwrap_err(), Cant::NoRecords, "{}", e.name);
        }
    }
}
