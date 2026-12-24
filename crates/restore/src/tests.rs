//! The rules, against a made-up Windows: none, off, late, refused, many, broken dates.

use mcl_changes::{CancelledPoint, NoRestorePoint, RunProgress};
use mcl_sysinfo::cpu::RegValue;
use mcl_sysinfo::os::{Wmi, WmiError};

use crate::acts::*;
use crate::fake::{C, D, FakePc, FakeRestore, failed, point, storage};
use crate::read::*;

const GB: u64 = 1 << 30;

fn listed(pc: &FakePc) -> Points {
    points(pc).expect("a list")
}

fn all_of(pc: &FakePc) -> Vec<Drive> {
    let mut all = drives(pc).expect("the drives");
    room(pc, &mut all);
    all
}

#[test]
fn the_points_come_newest_first_with_their_date_kind_and_number() {
    let points = listed(&FakePc::default());
    let numbers: Vec<u32> = points.all.iter().map(|p| p.number).collect();
    assert_eq!(numbers, [46, 45, 42, 41, 38]);
    let first = &points.all[0];
    assert_eq!(first.description, "Before the new printer");
    assert_eq!(first.kind(), "Made by hand");
    // 2026-12-22 17:30:00 UTC.
    assert_eq!(first.made, Some(1_797_960_600));
    assert_eq!(points.newest(), Some(first));
}

/// By the number, not by the date: the clock may have been wrong when one was made.
#[test]
fn the_newest_is_the_one_with_the_highest_number() {
    let pc = FakePc {
        points: Ok(vec![
            point(7, "clock set ahead", "20360101000000.000000-000", 0),
            point(8, "the newest", "20261201000000.000000-000", 0),
        ]),
        ..FakePc::default()
    };
    assert_eq!(listed(&pc).newest().unwrap().number, 8);
}

#[test]
fn a_date_that_is_none_leaves_the_point_in_the_list() {
    for broken in [
        "",
        "yesterday",
        "16010101000000.000000-000",
        "20261301000000.000000-000",
        "20260230000000.000000-000",
        "20250229000000.000000-000",
        "2026",
        "2026é201000000.000000-000",
        "20261201250000.000000-000",
    ] {
        let pc = FakePc {
            points: Ok(vec![point(1, "a point", broken, 0)]),
            ..FakePc::default()
        };
        let points = listed(&pc);
        assert_eq!(points.all.len(), 1, "{broken}");
        assert_eq!(points.all[0].made, None, "{broken}");
        assert_eq!(points.unread, 0, "{broken}");
    }
    let leap = FakePc {
        points: Ok(vec![point(1, "a point", "20280229000000.000000-000", 0)]),
        ..FakePc::default()
    };
    assert!(listed(&leap).all[0].made.is_some());
}

/// A time with minutes from UTC is the same moment as without.
#[test]
fn a_time_zone_in_the_date_counts() {
    let at = |t: &str| {
        let pc = FakePc {
            points: Ok(vec![point(1, "a point", t, 0)]),
            ..FakePc::default()
        };
        listed(&pc).all[0].made.unwrap()
    };
    assert_eq!(
        at("20261222183000.000000+060"),
        at("20261222173000.000000-000")
    );
}

#[test]
fn a_kind_we_dont_know_is_said_by_its_number() {
    let pc = FakePc {
        points: Ok(vec![point(2, "x", "", 99), point(1, "y", "", -1)]),
        ..FakePc::default()
    };
    let points = listed(&pc);
    assert_eq!(points.all[0].kind(), "Other (99)");
    assert_eq!(points.all[1].kind(), "Not known");
}

#[test]
fn many_points_are_all_there() {
    let pc = FakePc {
        points: Ok((1..=512)
            .map(|n| point(n, &format!("Point {n}"), "20261201000000.000000-000", 7))
            .collect()),
        ..FakePc::default()
    };
    let points = listed(&pc);
    assert_eq!(points.all.len(), 512);
    assert!(points.all.is_sorted_by(|a, b| a.number > b.number));
}

/// Without administrator rights: Windows' refusal, its other errors and an empty answer all mean
/// that the rights are missing, never that there are no points.
#[test]
fn without_rights_the_list_is_never_called_empty() {
    for answer in [
        Err(WmiError::Denied),
        Err(WmiError::Failed(0x8004_1014_u32 as i32)),
        Ok(Vec::new()),
    ] {
        let pc = FakePc {
            points: answer,
            ..FakePc::without_rights()
        };
        assert_eq!(points(&pc), Err(Why::Rights));
    }
    // Windows doesn't say whether there are rights: empty isn't believed either.
    let pc = FakePc {
        elevated: None,
        points: Ok(Vec::new()),
        ..FakePc::default()
    };
    assert_eq!(points(&pc), Err(Why::Rights));
}

#[test]
fn with_rights_each_failure_keeps_its_own_reason() {
    for (answer, want) in [
        (WmiError::TimedOut, Why::Late),
        (WmiError::Missing, Why::NotHere),
        (WmiError::Failed(5), Why::Failed(5)),
    ] {
        let pc = FakePc {
            points: Err(answer),
            ..FakePc::default()
        };
        assert_eq!(points(&pc), Err(want));
    }
    assert_eq!(listed(&FakePc::off()), Points::default());
}

/// The registry says which drives are protected also to a program without rights; the room isn't even
/// asked for.
#[test]
fn without_rights_the_protection_still_shows() {
    let pc = FakePc::without_rights();
    let drives = all_of(&pc);
    assert_eq!(drives[0].protection, Protection::On);
    assert_eq!(drives[1].protection, Protection::Off);
    assert!(drives.iter().all(|d| d.room == Room::NotRead(Why::Rights)));
    assert!(pc.asked.borrow().is_empty());
}

#[test]
fn the_room_is_its_own_drives() {
    let pc = FakePc {
        storage: Ok(vec![
            storage(D, C, GB, 4 * GB),
            storage(C, C, 6 * GB, 12 * GB),
        ]),
        ..FakePc::default()
    };
    let drives = all_of(&pc);
    assert_eq!(
        drives[0].room,
        Room::Taken {
            used: 6 * GB,
            limit: Limit::Bytes(12 * GB),
            on: None
        }
    );
    assert_eq!(drives[0].share(), Some(0.5));
    let Room::Taken { on: Some(on), .. } = &drives[1].room else {
        panic!("{:?}", drives[1].room);
    };
    assert_eq!(place_of(&drives, on), Some("C:"));
    assert_eq!(drives[1].share(), Some(0.25));
}

#[test]
fn no_limit_is_a_share_of_the_drive() {
    for most in [u64::MAX, i64::MAX as u64] {
        let mut row = storage(C, C, 237 * GB / 2, most);
        if most != u64::MAX {
            row.insert("MaxSpace".into(), Wmi::Int(i64::MAX));
        }
        let pc = FakePc {
            storage: Ok(vec![row]),
            ..FakePc::default()
        };
        let drives = all_of(&pc);
        assert!(matches!(
            drives[0].room,
            Room::Taken {
                limit: Limit::None,
                ..
            }
        ));
        assert_eq!(drives[0].share(), Some(0.5));
        assert_eq!(drives[1].room, Room::Nothing);
        assert_eq!(drives[1].share(), None);
    }
}

/// More used than the limit (it was made smaller), a limit of nothing, a number that isn't there.
#[test]
fn odd_numbers_make_no_odd_bar() {
    let share = |used, most| {
        let pc = FakePc {
            storage: Ok(vec![storage(C, C, used, most)]),
            ..FakePc::default()
        };
        all_of(&pc)[0].share()
    };
    assert_eq!(share(9, 3), Some(1.0));
    assert_eq!(share(0, 0), None);
    let mut row = storage(C, C, 1, 2);
    row.insert("UsedSpace".into(), Wmi::Null);
    let pc = FakePc {
        storage: Ok(vec![row]),
        ..FakePc::default()
    };
    assert!(matches!(all_of(&pc)[0].room, Room::NotRead(_)));
}

#[test]
fn protection_is_never_guessed() {
    let on = FakePc::default().clients;
    let list = |texts: &[&str]| {
        Reg::Value(RegValue::Multi(
            texts.iter().map(|t| t.to_string()).collect(),
        ))
    };
    let of = |clients: Reg, session: Reg, policy: Reg| {
        let pc = FakePc {
            clients,
            session,
            policy,
            ..FakePc::default()
        };
        drives(&pc).unwrap()[0].protection
    };
    let dword = |n| Reg::Value(RegValue::Dword(n));
    let none = || Reg::Missing;
    assert_eq!(of(on.clone(), dword(1), none()), Protection::On);
    assert_eq!(of(none(), dword(0), none()), Protection::Off);
    // The list empty, and with an empty text in it.
    assert_eq!(of(list(&[]), dword(1), none()), Protection::Off);
    assert_eq!(of(list(&[""]), dword(1), none()), Protection::Off);
    // The policy counts first; one set to 0 says nothing.
    assert_eq!(of(on.clone(), dword(1), dword(1)), Protection::OffByPolicy);
    assert_eq!(of(on.clone(), dword(1), dword(0)), Protection::On);
    // Not clear: not known.
    for (clients, session, policy) in [
        (Reg::Unread, dword(1), none()),
        (dword(1), dword(1), none()),
        (list(&["C:"]), dword(1), none()),
        (on.clone(), dword(0), none()),
        (on.clone(), dword(1), Reg::Unread),
    ] {
        assert_eq!(of(clients, session, policy), Protection::NotKnown);
    }
}

#[test]
fn a_volume_without_a_name_of_its_own_isnt_guessed_either() {
    let mut pc = FakePc::default();
    pc.volumes.as_mut().unwrap()[0].id = r"\\?\Volume{short}\".into();
    let drives = all_of(&pc);
    assert_eq!(drives[0].protection, Protection::NotKnown);
    assert!(matches!(drives[0].room, Room::NotRead(_)));
    pc.volumes = None;
    assert_eq!(super::read::drives(&pc), None);
}

#[test]
fn the_newest_point_is_never_removed() {
    let mut windows = FakeRestore::default();
    let points = listed(&windows.pc);
    let newest = points.newest().unwrap().clone();
    assert_eq!(may_remove(&points, &newest), Err(Keep::Newest));
    assert_eq!(remove(&mut windows, &newest), Removed::Kept(Keep::Newest));
    // One alone is the newest too.
    windows.pc.points.as_mut().unwrap().truncate(1);
    let only = listed(&windows.pc).all[0].clone();
    assert_eq!(remove(&mut windows, &only), Removed::Kept(Keep::Newest));
    assert!(windows.removed.is_empty(), "Windows was asked");
}

/// The newer ones went after the person had seen the list: what was an older point is the way back now.
#[test]
fn a_point_that_has_become_the_newest_stays() {
    let mut windows = FakeRestore::default();
    let seen = listed(&windows.pc).by_number(45).unwrap().clone();
    windows.pc.points.as_mut().unwrap().pop();
    assert_eq!(remove(&mut windows, &seen), Removed::Kept(Keep::Newest));
    assert!(windows.removed.is_empty());
}

#[test]
fn only_the_point_the_person_saw_is_removed() {
    let mut windows = FakeRestore::default();
    let seen = listed(&windows.pc).by_number(41).unwrap().clone();
    let mut other = seen.clone();
    other.description = "Another".into();
    assert_eq!(remove(&mut windows, &other), Removed::Kept(Keep::Changed));
    other.number = 40;
    assert_eq!(remove(&mut windows, &other), Removed::Kept(Keep::Gone));
    assert!(windows.removed.is_empty());
    let others = Gone::default();
    assert_eq!(remove(&mut windows, &seen), Removed::Done { others });
    assert_eq!(windows.removed, [41]);
    // Again: it is gone, and Windows isn't asked a second time.
    assert_eq!(remove(&mut windows, &seen), Removed::Kept(Keep::Gone));
    assert_eq!(windows.removed, [41]);
}

/// A row without a number, or two with the same: the newest one may be among them.
#[test]
fn a_list_that_isnt_whole_removes_nothing() {
    let mut odd = point(0, "no number", "", 0);
    odd.insert("SequenceNumber".into(), Wmi::Null);
    for extra in [
        odd,
        point(-3, "below nothing", "", 0),
        point(41, "twice", "", 0),
    ] {
        let mut windows = FakeRestore::default();
        windows.pc.points.as_mut().unwrap().push(extra);
        let points = listed(&windows.pc);
        assert_eq!((points.all.len(), points.unread), (5, 1));
        assert_eq!(points.newest(), None);
        let seen = points.by_number(38).unwrap().clone();
        assert_eq!(remove(&mut windows, &seen), Removed::Kept(Keep::NotWhole));
        assert!(windows.removed.is_empty());
    }
}

/// What is said comes from the list afterwards, not from Windows' answer.
#[test]
fn a_removal_says_what_the_list_says_afterwards() {
    let run = |mut windows: FakeRestore| {
        let seen = listed(&windows.pc).by_number(41).unwrap().clone();
        remove(&mut windows, &seen)
    };
    let refused = FakeRestore {
        status: 13,
        ..FakeRestore::default()
    };
    assert_eq!(run(refused), Removed::Refused(13));
    let lies = FakeRestore {
        only_says_so: true,
        ..FakeRestore::default()
    };
    assert_eq!(run(lies), Removed::StillThere);
    let late = FakeRestore {
        meanwhile: Some(Box::new(|pc| pc.points = Err(WmiError::TimedOut))),
        ..FakeRestore::default()
    };
    assert_eq!(run(late), Removed::NotKnown(Why::Late));
    let another = FakeRestore {
        meanwhile: Some(Box::new(|pc| {
            pc.points.as_mut().unwrap().remove(0);
        })),
        ..FakeRestore::default()
    };
    assert_eq!(
        run(another).says(),
        "The restore point is removed. Meanwhile 1 other restore point went too."
    );
    // The one that was the newest: said by that name, never as just another one.
    let newest = |also: bool| FakeRestore {
        meanwhile: Some(Box::new(move |pc| {
            let points = pc.points.as_mut().unwrap();
            points.pop();
            if also {
                points.remove(0);
            }
        })),
        ..FakeRestore::default()
    };
    assert_eq!(
        run(newest(false)).says(),
        "The restore point is removed. Meanwhile the restore point that was the newest went too."
    );
    assert_eq!(
        run(newest(true)).says(),
        "The restore point is removed. Meanwhile 2 other restore points went, with the one that \
         was the newest, too."
    );
    let unread = FakeRestore {
        pc: FakePc::without_rights(),
        ..FakeRestore::default()
    };
    let mut unread = unread;
    let seen = listed(&FakePc::default()).all[1].clone();
    assert_eq!(
        remove(&mut unread, &seen),
        Removed::Kept(Keep::Unread(Why::Rights))
    );
}

#[test]
fn the_question_names_the_point_and_says_that_there_is_no_way_back() {
    let points = listed(&FakePc::default());
    let q = ask_remove(points.by_number(41).unwrap(), "2026-12-11 08:04");
    let words = q.words.join(" ");
    for want in [
        "Example Office",
        "41",
        "2026-12-11 08:04",
        "can't be undone",
    ] {
        assert!(words.contains(want), "{want} in {words}");
    }
    let mut nameless = points.all[1].clone();
    nameless.description.clear();
    assert!(ask_remove(&nameless, "x").words[0].starts_with("number 45, made"));
    // One made before a change of Mister Cleaner's own is the way back from it: that is said. One a
    // person made with it isn't.
    let says = |name: &str| {
        let mut ours = points.all[1].clone();
        ours.description = name.into();
        let words = ask_remove(&ours, "x").words.join(" ");
        words.contains("before one of its own changes")
    };
    assert!(says("Mister Cleaner: Registry"));
    assert!(!says(NAME));
    assert!(!says("Example Office"));
    let make = ask_make().words.join(" ");
    assert!(make.contains("removes the oldest one"), "{make}");
}

#[test]
fn making_a_point_tells_of_older_ones_that_went_for_it() {
    let progress = RunProgress::default();
    let mut windows = FakeRestore::default();
    let made = make(&mut windows, &progress);
    assert_eq!(made.gone, Some(Gone::default()));
    assert_eq!(made.says(), "The restore point is made.");
    assert_eq!(listed(&windows.pc).newest().unwrap().description, NAME);

    windows.meanwhile = Some(Box::new(|pc| {
        pc.points.as_mut().unwrap().drain(..2);
    }));
    let made = make(&mut windows, &progress);
    assert_eq!(made.gone.unwrap().all, 2);
    assert_eq!(
        made.says(),
        "The restore point is made. For it, 2 older restore points went to make room."
    );

    windows.makes_none = Some(failed("System Restore is off"));
    assert_eq!(
        make(&mut windows, &progress).says(),
        "No restore point was made: System Restore is off."
    );
    windows.pc.points = Err(WmiError::TimedOut);
    assert_eq!(make(&mut windows, &progress).gone, None);
}

#[test]
fn a_cancelled_point_says_what_became_of_it() {
    let progress = RunProgress::default();
    progress.cancel();
    let mut windows = FakeRestore::default();
    assert_eq!(
        make(&mut windows, &progress).says(),
        "Cancelled. No restore point was made."
    );
    windows.makes_none = Some(NoRestorePoint::Cancelled(CancelledPoint::BeingMade {
        sequence: Some(47),
    }));
    let said = make(&mut windows, &RunProgress::default()).says();
    assert!(said.contains("Windows was still making"), "{said}");
}
