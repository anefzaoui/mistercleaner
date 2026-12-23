use super::*;
use crate::tools::fake::{FakePc, units};
use crate::tools::startup::exact::in_key;
use crate::tools::startup::{APPROVED, RUN, RUN_ONCE};
use crate::tools::{Hive, MOST_ITEMS};

const EVERYONES: &str = r"C:\Start";

/// A PC whose places can all be read.
fn pc() -> FakePc {
    FakePc::new().everyone(EVERYONES)
}

fn record_of(key: &str) -> String {
    format!(r"{APPROVED}\{key}")
}

fn bytes(data: &[u8]) -> Stored {
    Stored::Whole {
        kind: Stored::BINARY,
        data: data.to_vec(),
    }
}

/// What each entry of the whole computer is known by.
fn read(pc: &FakePc) -> Vec<Result<Option<Fingerprint>, Unread>> {
    let found = whole_computers(pc);
    found.entries.iter().map(|e| known_by(pc, e)).collect()
}

/// The same, on a PC where each can be read.
fn known(pc: &FakePc) -> Vec<Option<Fingerprint>> {
    read(pc).into_iter().map(Result::unwrap).collect()
}

/// The one entry's.
fn one(pc: &FakePc) -> Option<Fingerprint> {
    let all = known(pc);
    assert_eq!(all.len(), 1, "{all:?}");
    all[0]
}

#[test]
fn an_entry_is_known_by_its_record_too() {
    let run = || pc().text(Hive::Machine, RUN, "A", "a.exe");
    let approved = record_of("Run");
    let with = |data: &[u8]| run().raw(Hive::Machine, &approved, &units("A"), bytes(data));
    let all = [run(), with(&[2, 0]), with(&[3, 0]), with(&[])].map(|pc| one(&pc).unwrap());
    for (i, a) in all.iter().enumerate() {
        assert_eq!(all.iter().filter(|b| *b == a).count(), 1, "{i}");
    }
    // Read again, it is the same.
    assert_eq!(one(&run()), Some(all[0]));
}

#[test]
fn the_same_name_in_another_place_is_another_entry() {
    let pc = pc()
        .text(Hive::Machine, RUN, "A", "a.exe")
        .text(Hive::Machine32, RUN, "A", "a.exe");
    let all = known(&pc);
    assert_eq!(all.len(), 2);
    assert!(all[0].is_some() && all[1].is_some() && all[0] != all[1]);
}

/// Two names to Windows, one to Rust's lower case: each with its own record.
#[test]
fn names_that_only_look_alike_stay_apart() {
    let both = |off: &str| {
        pc().text(Hive::Machine, RUN, "\u{212A}ey", "a.exe")
            .text(Hive::Machine, RUN, "key", "a.exe")
            .raw(Hive::Machine, &record_of("Run"), &units(off), bytes(&[3]))
    };
    let (first, second) = (known(&both("\u{212A}ey")), known(&both("key")));
    assert_ne!(first[0], first[1]);
    assert_ne!(first[0], second[0]);
    assert_ne!(first[1], second[1]);
}

#[test]
fn a_file_is_known_by_its_content() {
    let file = |content: &[u8]| pc().holding(r"C:\Start\a.lnk", content.to_vec());
    let (a, b) = (one(&file(b"a")), one(&file(b"b")));
    assert!(a.is_some() && b.is_some() && a != b);
}

/// An entry that can't be told whole from every other can't be asked for.
#[test]
fn what_isnt_known_whole_is_known_by_nothing() {
    let machine = |name: &[u16], data| pc().raw(Hive::Machine, RUN, name, data);
    let a = units("A");
    let run = record_of("Run");
    let none = [
        ("broken text", machine(&[0x41, 0xD800], bytes(b"a"))),
        ("a NUL in its name", machine(&units("A\0b"), bytes(b"a"))),
        ("too long", machine(&a, Stored::TooLong)),
        (
            "its record too long",
            machine(&a, bytes(b"a")).raw(Hive::Machine, &run, &a, Stored::TooLong),
        ),
        ("a folder", pc().dir(r"C:\Start\a")),
        ("a link", pc().link(r"C:\Start\a.lnk", r"C:\b.lnk")),
        (
            "a file too long",
            pc().holding(
                r"C:\Start\a.lnk",
                vec![0; crate::tools::lnk::MOST_BYTES as usize + 1],
            ),
        ),
    ];
    for (why, pc) in none {
        assert_eq!(one(&pc), None, "{why}");
    }
    // Two files with one record between them.
    let two = pc()
        .raw_name(EVERYONES, &units("a.lnk"))
        .raw_name(EVERYONES, &units("A.lnk"));
    assert!(known(&two).iter().all(Option::is_none));
}

/// Nothing outside the computer's three places is ever meant.
#[test]
fn a_place_no_job_is_for_is_known_by_nothing() {
    let pc = pc()
        .text(Hive::Account, RUN, "A", "a.exe")
        .text(Hive::Account, RUN_ONCE, "A", "a.exe")
        .text(Hive::Machine, RUN_ONCE, "A", "a.exe")
        .text(Hive::Machine32, RUN_ONCE, "A", "a.exe");
    let places = [
        Place::AccountRun,
        Place::AccountRunOnce,
        Place::MachineRunOnce,
        Place::MachineRunOnce32,
    ];
    for place in places {
        let held = in_key(&pc, place).unwrap().entries;
        assert_eq!(held.len(), 1);
        assert_eq!(known_by(&pc, &held[0]), Ok(None), "{place:?}");
    }
    assert!(whole_computers(&pc).entries.is_empty());
}

#[test]
fn the_entries_meant_are_those_seen_and_still_the_same() {
    let three = |b: &str| {
        pc().text(Hive::Machine, RUN, "A", "a.exe")
            .text(Hive::Machine, RUN, "B", b)
            .text(Hive::Machine32, RUN, "C", "c.exe")
    };
    let seen: Vec<Fingerprint> = known(&three("b.exe")).into_iter().flatten().collect();
    let names = |m: &Meant| -> Vec<String> { m.entries.iter().flat_map(Exact::text).collect() };
    // In the order they were asked for.
    let asked = [seen[2], seen[0]];
    let all = meant(&three("b.exe"), &asked);
    assert_eq!(
        (names(&all).as_slice(), all.missing),
        (["C", "A"].map(String::from).as_slice(), 0)
    );
    // One changed since: it fits no more, the others do.
    let changed = meant(&three("other.exe"), &seen);
    assert_eq!(
        (names(&changed).join(" ").as_str(), changed.missing),
        ("A C", 1)
    );
    assert!(!changed.unsure);
}

/// A place that wasn't read, or not whole, may hold the missing one.
#[test]
fn a_place_not_read_is_said() {
    let a = pc().text(Hive::Machine, RUN, "A", "a.exe");
    let seen = [one(&a).unwrap()];
    assert!(meant(&a.refuse(Hive::Machine32, RUN), &seen).unsure);
    // No folder for everyone on this PC.
    let without = FakePc::new().text(Hive::Machine, RUN, "A", "a.exe");
    let m = meant(&without, &seen);
    assert_eq!((m.entries.len(), m.missing, m.unsure), (1, 0, true));
    let full = (0..MOST_ITEMS).fold(pc(), |pc, i| {
        pc.text(Hive::Machine32, RUN, &format!("{i}"), "x.exe")
    });
    assert!(meant(&full, &seen).unsure);
}

/// An entry that couldn't be read is never "gone": it may be the missing one.
#[test]
fn an_entry_not_read_is_said() {
    let link = r"C:\Start\a.lnk";
    let value = || pc().text(Hive::Machine, RUN, "A", "a.exe");
    let file = || pc().holding(link, b"a".to_vec());
    let cases = [
        (
            "a value's record",
            value(),
            value().refuse(Hive::Machine, &record_of("Run")),
        ),
        (
            "a file's record",
            file(),
            file().refuse(Hive::Machine, &record_of("StartupFolder")),
        ),
        ("a file", file(), pc().file(link)),
        ("what is there", file(), pc().denied(link)),
        ("a file kept online", file(), pc().online(link)),
    ];
    for (why, seen, now) in cases {
        let asked = [one(&seen).unwrap()];
        assert_eq!(read(&now), [Err(Unread)], "{why}");
        let m = meant(&now, &asked);
        assert_eq!(
            (m.entries.len(), m.missing, m.unsure),
            (0, 1, true),
            "{why}"
        );
        // One that is found is found, whatever else wasn't read.
        let other = || pc().text(Hive::Machine32, RUN, "C", "c.exe");
        let both = now.text(Hive::Machine32, RUN, "C", "c.exe");
        let m = meant(&both, &[one(&other()).unwrap()]);
        assert_eq!((m.entries.len(), m.missing), (1, 0), "{why}");
    }
}

/// What is no plain file was never an entry a job is for, so it leaves no doubt.
#[test]
fn what_is_no_file_leaves_no_doubt() {
    let seen = [one(&pc().holding(r"C:\Start\a.lnk", b"a".to_vec())).unwrap()];
    let others = pc()
        .dir(r"C:\Start\Tools")
        .link(r"C:\Start\b.lnk", r"C:\b.lnk");
    let m = meant(&others, &seen);
    assert_eq!((m.entries.len(), m.missing, m.unsure), (0, 1, false));
}

/// Windows opens another file for such a name: no job can be asked for it, by either file's
/// content, and nothing opens it. The other file is its own entry all the same.
#[test]
fn a_file_windows_takes_for_another_is_known_by_nothing() {
    let alone = one(&pc().holding(r"C:\Start\a.lnk", b"a".to_vec())).unwrap();
    for name in ["a.lnk.", "a.lnk ", "a.lnk. .", "nul", "com1.lnk"] {
        let there = pc()
            .holding(r"C:\Start\a.lnk", b"a".to_vec())
            .holding(&format!(r"C:\Start\{name}"), b"b".to_vec());
        let found = whole_computers(&there);
        assert_eq!(found.entries.len(), 2, "{name:?}");
        for e in &found.entries {
            let want = (e.name == units("a.lnk")).then_some(alone);
            assert_eq!(known_by(&there, e), Ok(want), "{name:?}: {e:?}");
        }
        assert!(
            there.opened().iter().all(|p| p.ends_with("a.lnk")),
            "{name:?}: {:?}",
            there.opened()
        );
        // With the ordinary one gone, the odd one isn't taken for it, and leaves no doubt.
        let odd = pc().holding(&format!(r"C:\Start\{name}"), b"a".to_vec());
        let m = meant(&odd, &[alone]);
        assert_eq!(
            (m.entries.len(), m.missing, m.unsure),
            (0, 1, false),
            "{name:?}"
        );
    }
    // A value's name is only a name.
    assert!(one(&pc().text(Hive::Machine, RUN, "A.", "a.exe")).is_some());
}
