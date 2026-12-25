//! The door on the engine's made-up Windows. The real one isn't opened by a test.

use mcl_changes::fake::FakeSystem;
use mcl_changes::{BatchKind, Change, Outcome, PackageId, PackageKind, RegKey, RegValue, Status};

use super::*;

const ACTS: [Act; 3] = [Act::SwitchStartup, Act::FixRegistry, Act::RemoveApps];

fn record(root: RegRoot, key: &str) -> Change {
    Change::SetValue {
        key: RegKey::new(root, &format!(r"{STARTUP_RECORDS}\{key}")),
        name: "Example".into(),
        value: RegValue {
            kind: RegValue::BINARY,
            data: vec![3; 12],
        },
    }
}

fn foreign() -> Change {
    Change::SetValue {
        key: RegKey::new(RegRoot::CurrentUser, r"Software\Example"),
        name: "x".into(),
        value: RegValue::dword(1),
    }
}

/// People's builds ask the act's constant alone; the way for test machines needs all three, and no
/// release has it. Whatever opens it, never with more rights than the account's other programs.
#[test]
fn it_opens_by_the_constant_or_in_a_test_machine() {
    let no = || false;
    for (people, built, asked, machine, want) in [
        (true, false, false, false, None),
        (true, true, false, false, None),
        (false, false, true, true, Some(Closed::NotYet)),
        (false, false, false, false, Some(Closed::NotYet)),
        (false, true, false, true, Some(Closed::NotHere)),
        (false, true, true, false, Some(Closed::NotHere)),
        (false, true, true, true, None),
    ] {
        let why = closed_for(people, built, || asked, || machine, no);
        assert_eq!(why, want, "{people} {built} {asked} {machine}");
        let raised = closed_for(people, built, || asked, || machine, || true);
        assert_eq!(raised, want.or(Some(Closed::Raised)));
    }
}

/// This very build: closed for each act whose constant is off, and `closed` asks that constant.
#[test]
fn an_act_whose_constant_is_off_is_closed_here() {
    for act in ACTS {
        assert!(!asked(act), "{act:?}: not set where tests run");
        let shut = matches!(closed(act), Some(Closed::NotYet | Closed::NotHere));
        assert_eq!(shut, !act.for_people(), "{act:?}: {:?}", closed(act));
    }
    assert_eq!(
        ACTS.map(Act::for_people),
        [
            crate::abilities::SWITCH_STARTUP,
            crate::abilities::FIX_REGISTRY,
            crate::abilities::REMOVE_APPS
        ]
    );
}

/// Nobody gets in while it is closed, and the place stays free.
#[test]
fn a_closed_door_lets_nobody_in() {
    static T: One = One::new();
    for why in [Closed::NotYet, Closed::NotHere, Closed::Raised] {
        for act in ACTS {
            let r = Place::take(act, Some(why), &T, || {});
            assert_eq!(r.err(), Some(Refused::Closed(why)));
        }
    }
    assert!(T.lock().is_none());
    let first = Place::take(Act::SwitchStartup, None, &T, || {}).ok();
    let second = Place::take(Act::FixRegistry, None, &T, || {});
    assert_eq!(second.err(), Some(Refused::Busy), "one at a time, all acts");
    drop(first);
    assert!(Place::take(Act::FixRegistry, None, &T, || {}).is_ok());
}

/// Each act has a list of its own; one that has none yet is refused everything.
#[test]
fn an_act_makes_only_what_is_on_its_own_list() {
    let app = Change::RemovePackage {
        package: PackageId {
            kind: PackageKind::Store,
            id: "Example_1.0.0.0_x64__0000000000000".into(),
        },
    };
    let entry = Change::DeleteKey {
        key: RegKey::new(RegRoot::CurrentUser, r"Software\Example"),
    };
    let value = |root| Change::DeleteValue {
        key: RegKey::new(root, r"Software\Example"),
        name: "x".into(),
    };
    let (mine, everyones) = (value(RegRoot::CurrentUser), value(RegRoot::LocalMachine));
    let all = Change::DeleteKey {
        key: RegKey::new(RegRoot::CurrentUser, ""),
    };
    let own = record(RegRoot::CurrentUser, "Run");
    for (act, change, may) in [
        (Act::SwitchStartup, &own, true),
        (Act::SwitchStartup, &app, false),
        (Act::SwitchStartup, &entry, false),
        (Act::FixRegistry, &own, false),
        (Act::FixRegistry, &app, false),
        (Act::RemoveApps, &own, false),
        (Act::RemoveApps, &entry, false),
        (Act::FixRegistry, &entry, true),
        (Act::FixRegistry, &mine, true),
        (Act::FixRegistry, &everyones, false),
        (Act::FixRegistry, &all, false),
        // Until this act brings its list.
        (Act::RemoveApps, &app, false),
    ] {
        assert_eq!(act.allows(change), may, "{act:?}: {change:?}");
        let dir = tempfile::tempdir().unwrap();
        let (own, _) = tried(act, dir.path(), FakeSystem::new());
        let asked = own.preview("x", vec![change.clone()], Exclusions::default());
        assert_eq!(asked.is_ok(), may, "{act:?}: {change:?}");
    }
}

/// A preview another way than through the door isn't made either, not even in part.
#[test]
fn a_preview_with_another_change_isnt_run() {
    let dir = tempfile::tempdir().unwrap();
    let system = FakeSystem::new();
    let (mut own, _) = tried(Act::SwitchStartup, dir.path(), system.clone());
    let changes = vec![record(RegRoot::CurrentUser, "Run"), foreign()];
    let preview = own.engine.preview("x", changes);
    assert_eq!(preview.to_apply().count(), 2);
    let ran = own.run(&preview, &RunProgress::new());
    assert_eq!(ran.err(), Some(Failure::Refused(Refused::NotAllowed)));
    assert_eq!(own.engine.batches().count(), 0, "nothing was made");
}

/// One journal for all acts: each sees, and undoes, its own changes only.
#[test]
fn an_act_neither_sees_nor_undoes_changes_of_others() {
    let dir = tempfile::tempdir().unwrap();
    let system = FakeSystem::new();
    let made = |act, changes: Vec<Change>| {
        let (mut own, _) = tried(act, dir.path(), system.clone());
        let preview = own.engine.preview("x", changes).made_by(BatchKind::Tweak);
        let report = own.engine.run(&preview, &mut |_: &SysError| false);
        let report = report.unwrap();
        assert_eq!(report.outcome, Outcome::Complete);
        report.batch.unwrap()
    };
    let mine = record(RegRoot::CurrentUser, "Run");
    let theirs = made(Act::SwitchStartup, vec![foreign()]);
    let mixed = made(
        Act::SwitchStartup,
        vec![record(RegRoot::CurrentUser, "StartupFolder"), foreign2()],
    );
    let ours = made(Act::SwitchStartup, vec![mine.clone()]);
    let (mut own, _) = tried(Act::SwitchStartup, dir.path(), system.clone());
    assert_eq!(own.batches().map(|b| b.id).collect::<Vec<_>>(), [ours]);
    for batch in [theirs, mixed] {
        assert!(own.batch(batch).is_none());
        for force in [false, true] {
            let undo = own.undo_change(batch, 1, UndoOptions { force });
            assert!(matches!(undo, Err(UndoError::NoSuchChange)), "{undo:?}");
            let all = own.undo_batch(batch, UndoOptions { force });
            assert!(all.undone.is_empty(), "{all:?}");
        }
        let stands = |s: &mcl_changes::StepView| s.status == Status::Done;
        assert!(own.engine.batch(batch).unwrap().steps.values().all(stands));
    }
    own.undo_change(ours, 1, UndoOptions::default()).unwrap();
    drop(own);
    let (other, _) = tried(Act::FixRegistry, dir.path(), system);
    assert_eq!(other.batches().count(), 0, "none is one of its own");
}

fn foreign2() -> Change {
    Change::SetValue {
        key: RegKey::new(RegRoot::CurrentUser, r"Software\Example2"),
        name: "x".into(),
        value: RegValue::dword(1),
    }
}

/// As Mister Cleaner ends, an act that works on a thread of its own is stopped and waited for too.
#[test]
fn an_act_without_orders_is_stopped_and_waited_for() {
    static T: One = One::new();
    let place = Place::take(Act::SwitchStartup, None, &T, || {}).unwrap();
    let progress = RunProgress::new();
    place.at_work(&progress);
    assert!(!finish_one(&T, Duration::from_millis(1)));
    assert!(progress.is_stopping(), "asked to stop");
    drop(place);
    assert!(finish_one(&T, Duration::ZERO));
}
