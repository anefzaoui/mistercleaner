use std::cell::RefCell;

use super::super::super::fake::{FakePc, units};
use super::super::{Details, details, entries};
use super::*;

const EVERYONES: &str = r"C:\ProgramData\Start\StartUp";

fn approved(key: &str) -> String {
    format!(r"{APPROVED}\{key}")
}

fn off() -> Stored {
    let mut b = vec![0; 12];
    b[0] = 3;
    Stored::Whole {
        kind: Stored::BINARY,
        data: b,
    }
}

fn text(s: &str) -> Stored {
    Stored::Whole {
        kind: Stored::TEXT,
        data: units(s).into_iter().flat_map(u16::to_le_bytes).collect(),
    }
}

/// Pairs that Rust's lower case makes one and Windows doesn't.
const APART: [(&str, &str); 3] = [
    ("\u{212A}ey", "key"),
    ("\u{212B}ngstrom", "\u{E5}ngstrom"),
    ("Stra\u{1E9E}e", "stra\u{DF}e"),
];

/// Off is told of the entry whose record says so, not of one with a name that only looks like it.
#[test]
fn a_record_belongs_to_the_name_windows_finds() {
    for (a, b) in APART {
        assert_eq!(a.to_lowercase(), b.to_lowercase(), "Rust's rule");
        let pc = FakePc::new()
            .text(Hive::Machine, RUN, a, r"C:\a.exe")
            .text(Hive::Machine, RUN, b, r"C:\b.exe")
            .raw(Hive::Machine, &approved("Run"), &units(a), off());
        let held = in_key(&pc, Place::MachineRun).unwrap().entries;
        assert_eq!(record(&pc, &held[0]), Ok(Some(off())), "{a}");
        assert_eq!(record(&pc, &held[1]), Ok(None), "{b}");
        // The same on the page: two rows, each with its own answer and its own id.
        let listed = entries(&pc).entries;
        let on = |command: &str| listed.iter().find(|e| e.command == command).unwrap().on;
        assert_eq!(
            (on(r"C:\a.exe"), on(r"C:\b.exe")),
            (Some(false), Some(true))
        );
        assert_ne!(listed[0].id, listed[1].id);
        assert!(!listed.iter().any(|e| e.id.ends_with("\n2")), "{listed:?}");
    }
}

/// Letter case still makes no difference where it makes none to Windows.
#[test]
fn a_record_in_another_letter_case_is_found() {
    let pc = FakePc::new()
        .text(Hive::Machine, RUN, "\u{C9}t\u{E9} App", r"C:\a.exe")
        .raw(
            Hive::Machine,
            &approved("Run"),
            &units("\u{E9}T\u{C9} aPP"),
            off(),
        );
    assert_eq!(entries(&pc).entries[0].on, Some(false));
}

/// Names that aren't text: Windows keeps them apart, and so does the list.
#[test]
fn names_with_broken_utf_16_stay_apart() {
    let (a, b) = ([0x41, 0xD800], [0x41, 0xD801]);
    let pc = FakePc::new()
        .raw(Hive::Machine, RUN, &a, text("C:\\a.exe\0"))
        .raw(Hive::Machine, RUN, &b, text("C:\\b.exe\0"))
        .raw(Hive::Machine, &approved("Run"), &b, off());
    let held = in_key(&pc, Place::MachineRun).unwrap().entries;
    assert_eq!((&held[0].name[..], &held[1].name[..]), (&a[..], &b[..]));
    assert_eq!((held[0].text(), held[1].text()), (None, None));
    let listed = entries(&pc).entries;
    let on: Vec<_> = listed.iter().map(|e| (e.command.as_str(), e.on)).collect();
    assert_eq!(on, [(r"C:\a.exe", Some(true)), (r"C:\b.exe", Some(false))]);
    assert!(!listed.iter().any(|e| e.id.ends_with("\n2")), "{listed:?}");
}

/// A name with a NUL in it stays in the list; its record isn't known, as asking for it would give
/// the record of the name before the NUL.
#[test]
fn a_nul_in_a_name_doesnt_give_the_record_of_another() {
    let pc = FakePc::new()
        .raw(Hive::Machine, RUN, &units("Sound\0x"), text("C:\\a.exe\0"))
        .raw(Hive::Machine, &approved("Run"), &units("Sound"), off());
    let held = in_key(&pc, Place::MachineRun).unwrap().entries;
    assert!(record(&pc, &held[0]).is_err());
    assert_eq!(held[0].text(), None);
    assert_eq!(entries(&pc).entries[0].on, None);
}

/// The type and every byte, also after a NUL and of an odd length.
#[test]
fn a_value_is_kept_whole() {
    let data = [b'a', 0, 0, 0, b'b', 0, 7].to_vec();
    let kept = Stored::Whole {
        kind: Stored::TEXT_WITH_VARIABLES,
        data,
    };
    let pc = FakePc::new()
        .raw(Hive::Machine, RUN, &units("a"), kept.clone())
        .raw(Hive::Machine, RUN, &units("b"), Stored::TooLong)
        .raw(Hive::Machine, &approved("Run"), &units("a"), text("3"))
        .raw(
            Hive::Machine,
            &approved("Run"),
            &units("b"),
            Stored::TooLong,
        );
    let held = in_key(&pc, Place::MachineRun).unwrap().entries;
    assert_eq!(held[0].holds, Holds::Value(kept));
    assert_eq!(held[1].holds, Holds::Value(Stored::TooLong));
    // A record of another type comes as it is, one that is too long as that.
    assert_eq!(record(&pc, &held[0]), Ok(Some(text("3"))));
    assert_eq!(record(&pc, &held[1]), Ok(Some(Stored::TooLong)));
    // To the page the first is `a`, and on: no record of Windows' kind says otherwise. Of the
    // second it isn't known.
    let on: Vec<_> = entries(&pc).entries.iter().map(|e| e.on).collect();
    assert_eq!(on, [Some(true), None]);
}

/// Two files whose names differ in letter case only have one record between them.
#[test]
fn files_that_share_a_record_are_marked() {
    let mut pc = FakePc::new().everyone(EVERYONES);
    for n in [
        "Notes.lnk",
        "a.lnk",
        "NOTES.LNK",
        "\u{212A}.lnk",
        "k.lnk",
        "Desktop.INI",
    ] {
        pc = pc.raw_name(EVERYONES, &units(n));
    }
    let dir = pc.everyones_folder().unwrap();
    let held = in_folder(&pc, Place::EveryonesFolder, &dir).unwrap();
    let mut got: Vec<_> = held
        .entries
        .iter()
        .map(|e| (e.text().unwrap(), e.alone))
        .collect();
    got.sort();
    let want = |n: &str, alone| (n.to_string(), alone);
    assert_eq!(
        got,
        [
            want("NOTES.LNK", false),
            want("Notes.lnk", false),
            want("a.lnk", true),
            want("k.lnk", true),
            want("\u{212A}.lnk", true),
        ]
    );
    // Of a folder with more than is read, nobody knows.
    for i in 0..MOST_ITEMS {
        pc = pc.raw_name(EVERYONES, &units(&format!("{i}.lnk")));
    }
    let held = in_folder(&pc, Place::EveryonesFolder, &dir).unwrap();
    assert!(held.cut && held.entries.iter().all(|e| !e.alone));
}

#[test]
fn a_files_bytes_or_why_not() {
    let at = |n: &str| format!(r"{EVERYONES}\{n}");
    let pc = FakePc::new()
        .everyone(EVERYONES)
        .holding(&at("a.lnk"), b"abc".to_vec())
        .holding(&at("b.lnk"), vec![0; lnk::MOST_BYTES as usize + 1])
        .link(&at("c.lnk"), r"C:\elsewhere.lnk")
        .holding(r"C:\elsewhere.lnk", b"far".to_vec())
        .dir(&at("d"))
        .online(&at("e.lnk"))
        .denied(&at("f.lnk"));
    let got: Vec<_> = whole_computers(&pc)
        .entries
        .iter()
        .map(|e| contents(&pc, e))
        .collect();
    assert_eq!(
        got,
        [
            Contents::Whole(b"abc".to_vec()),
            Contents::TooLong,
            // A link and a folder: no file. One kept online or refused is there.
            Contents::NoFile,
            Contents::NoFile,
            Contents::Unread,
            Contents::Unread,
        ]
    );
    let gone = Exact {
        place: Place::EveryonesFolder,
        name: units("gone.lnk"),
        holds: Holds::File(EVERYONES.into()),
        alone: true,
    };
    assert_eq!(contents(&pc, &gone), Contents::NoFile);
    let value = Exact {
        place: Place::MachineRun,
        name: units("a"),
        holds: Holds::Value(text("a")),
        alone: true,
    };
    assert_eq!(contents(&pc, &value), Contents::NoFile);
}

/// Windows would open `a.lnk` for `a.lnk.`, find nothing for `b.lnk.`, and open the port for
/// `com1.lnk`: such a file is listed as there and unread, and nothing opens it.
#[test]
fn a_name_windows_takes_for_another_is_listed_and_never_opened() {
    let odd = ["a.lnk.", "a.lnk ", "b.lnk.", "com1.lnk"];
    let mut pc = FakePc::new()
        .everyone(EVERYONES)
        .holding(&format!(r"{EVERYONES}\a.lnk"), b"abc".to_vec())
        .raw(
            Hive::Machine,
            &approved("StartupFolder"),
            &units("a.lnk."),
            off(),
        );
    for n in odd {
        pc = pc.holding(&format!(r"{EVERYONES}\{n}"), b"odd".to_vec());
    }
    let found = whole_computers(&pc).entries;
    let mut got: Vec<_> = found
        .iter()
        .map(|e| (e.text().unwrap(), e.misread(), contents(&pc, e)))
        .collect();
    got.sort_by(|a, b| a.0.cmp(&b.0));
    let row = |n: &str| (n.to_string(), true, Contents::Unread);
    let plain = ("a.lnk".to_string(), false, Contents::Whole(b"abc".to_vec()));
    assert_eq!(
        got,
        [plain, row(odd[1]), row(odd[0]), row(odd[2]), row(odd[3])]
    );
    // On the page: there, with its own record, and why nothing is told of it.
    let listed = entries(&pc).entries;
    assert_eq!(listed.len(), 5);
    for n in odd {
        let file = format!(r"{EVERYONES}\{n}");
        let e = listed
            .iter()
            .find(|e| e.command.trim_end() == file.trim_end());
        let e = e.unwrap_or_else(|| panic!("{n:?} isn't listed"));
        assert_eq!(details(e, &pc).why, Some("couldn't be read"), "{n:?}");
    }
    let is_off = |e: &&super::super::Entry| e.on == Some(false);
    let off: Vec<_> = listed.iter().filter(is_off).map(|e| &e.command).collect();
    assert_eq!(off, [&format!(r"{EVERYONES}\a.lnk.")]);
    let opened = pc.opened();
    let a = Path::new(EVERYONES).join("a.lnk");
    assert!(opened.iter().all(|p| *p == a), "{opened:?}");
}

/// The same in a Run key is only a name: its command is what counts.
#[test]
fn a_value_may_have_any_name() {
    let pc = FakePc::new().text(Hive::Machine, RUN, "Sound.", r"C:\s.exe");
    let held = in_key(&pc, Place::MachineRun).unwrap().entries;
    assert!(!held[0].misread());
}

/// No two names give one id, whatever is in them.
#[test]
fn ids_stay_apart() {
    let id = |name: &[u16]| {
        let e = Exact {
            place: Place::MachineRun,
            name: name.to_vec(),
            holds: Holds::Value(text("a")),
            alone: true,
        };
        e.id()
    };
    assert_ne!(id(&[0xD800]), id(&units("\0d800")));
}

/// A made-up PC that fails the test when anything of the account is asked for. A variable or the
/// account's name can't be: [`Reader`] has no question for them.
struct OnlyTheComputer {
    pc: FakePc,
    keys: RefCell<Vec<(Hive, String)>>,
}

impl OnlyTheComputer {
    fn key(&self, hive: Hive, key: &str) {
        assert_ne!(hive, Hive::Account, "{key}");
        self.keys.borrow_mut().push((hive, key.into()));
    }
}

impl Reader for OnlyTheComputer {
    fn has_32_bit_view(&self) -> bool {
        self.pc.has_32_bit_view()
    }
    fn raw_values(&self, hive: Hive, key: &str) -> Result<Vec<Raw>, String> {
        self.key(hive, key);
        self.pc.raw_values(hive, key)
    }
    fn raw_value(&self, hive: Hive, key: &str, name: &[u16]) -> Result<Option<Stored>, String> {
        self.key(hive, key);
        self.pc.raw_value(hive, key, name)
    }
    fn everyones_folder(&self) -> Option<PathBuf> {
        self.pc.everyones_folder()
    }
    fn raw_names(&self, dir: &Path) -> Result<Vec<Vec<u16>>, String> {
        assert_eq!(dir, Path::new(EVERYONES));
        self.pc.raw_names(dir)
    }
    fn at(&self, dir: &Path, name: &[u16]) -> PathBuf {
        self.pc.at(dir, name)
    }
    fn raw_file(&self, path: &Path, cap: u64) -> Contents {
        assert!(path.starts_with(EVERYONES), "{}", path.display());
        self.pc.raw_file(path, cap)
    }
    fn order(&self, a: &[u16], b: &[u16]) -> Ordering {
        self.pc.order(a, b)
    }
}

/// What a job with an administrator's rights reads: the three places and their records.
#[test]
fn the_computers_entries_ask_nothing_of_the_account() {
    let pc = OnlyTheComputer {
        pc: FakePc::new()
            .everyone(EVERYONES)
            .text(Hive::Account, RUN, "Chat", r"C:\c.exe")
            .text(Hive::Machine, RUN, "Sound", r"C:\s.exe")
            .text(Hive::Machine, RUN_ONCE, "Setup", r"C:\s.exe")
            .text(Hive::Machine32, RUN, "Old Tray", r"C:\t.exe")
            .raw(Hive::Machine, &approved("Run32"), &units("old tray"), off())
            .holding(&format!(r"{EVERYONES}\all.lnk"), b"abc".to_vec()),
        keys: RefCell::default(),
    };
    let found = whole_computers(&pc);
    let got: Vec<_> = found
        .entries
        .iter()
        .map(|e| {
            let on = record(&pc, e).unwrap().is_none();
            (e.place, e.text().unwrap(), on, contents(&pc, e))
        })
        .collect();
    let row = |place, n: &str, on, what| (place, n.to_string(), on, what);
    assert_eq!(
        got,
        [
            row(Place::MachineRun, "Sound", true, Contents::NoFile),
            row(Place::MachineRun32, "Old Tray", false, Contents::NoFile),
            row(
                Place::EveryonesFolder,
                "all.lnk",
                true,
                Contents::Whole(b"abc".to_vec())
            ),
        ]
    );
    assert_eq!((found.unread, found.cut), (vec![], vec![]));
    let keys = pc.keys.borrow();
    assert_eq!(
        *keys,
        [
            (Hive::Machine, RUN.to_string()),
            (Hive::Machine32, RUN.to_string()),
            (Hive::Machine, approved("Run")),
            (Hive::Machine, approved("Run32")),
            (Hive::Machine, approved("StartupFolder")),
        ]
    );
}

#[test]
fn a_place_of_the_computers_that_cant_be_read_is_named() {
    let pc = FakePc::new()
        .text(Hive::Machine, RUN, "Sound", r"C:\s.exe")
        .refuse(Hive::Machine32, RUN);
    let found = whole_computers(&pc);
    assert_eq!(found.entries.len(), 1);
    assert_eq!(found.unread, [Place::MachineRun32, Place::EveryonesFolder]);
    // An entry whose record can't be read isn't one without a record.
    let pc = pc.refuse(Hive::Machine, &approved("Run"));
    assert!(record(&pc, &found.entries[0]).is_err());
}

/// A file with a name that isn't text is found by its real path.
#[test]
fn a_files_real_path_is_asked_for() {
    let name = [0x41, 0xD800, 0x2E, 0x65, 0x78, 0x65];
    let pc = FakePc::new().everyone(EVERYONES).raw_name(EVERYONES, &name);
    let listed = entries(&pc).entries;
    let d: Details = details(&listed[0], &pc);
    assert_eq!((listed.len(), d.why), (1, None), "{d:?}");
}
