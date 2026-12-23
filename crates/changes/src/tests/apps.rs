//! Removing Store apps: only from the person's own side, one by one, each with the way back that
//! was found for it.

use super::*;
use crate::fake::{Op, SID};
use crate::{
    Action, Back, EngineError, ErrorKind, Found, Left, Outcome, PackageId, PackageInfo,
    PackageKind, Refusal, Status, Undo, UndoError, UndoOptions,
};

const OTHER: &str = "S-1-5-21-1111111111-2222222222-3333333333-1002";

/// Long enough for a removal Windows never answered to be over.
const HOURS: std::time::Duration = std::time::Duration::from_secs(2 * 60 * 60);

fn theirs(env: &Env) -> (Engine<FakeSystem>, Recovery) {
    let config = Config {
        side: Side::Person {
            places: vec![p(r"D:\Users\me\AppData\Local\Temp")],
            personal: Vec::new(),
        },
        ..env.config()
    };
    Engine::open(env.fake.clone(), config).unwrap_or_else(|e: EngineError| panic!("{e}"))
}

fn id(name: &str, version: &str) -> PackageId {
    PackageId {
        kind: PackageKind::Store,
        id: format!("{name}_{version}_x64__abc"),
    }
}

fn info(name: &str, back: Back) -> PackageInfo {
    PackageInfo {
        name: name.to_owned(),
        publisher: "Vendor".to_owned(),
        version: "1.0".to_owned(),
        family: Some(format!("{name}_abc")),
        back,
        needed: false,
    }
}

/// An installed app, and its removal.
fn app(env: &Env, name: &str, back: Back) -> (PackageId, Change) {
    let package = id(name, "1.0");
    env.fake.put_package(&package, info(name, back));
    (package.clone(), Change::RemovePackage { package })
}

fn status(engine: &Engine<FakeSystem>, seq: u32) -> Status {
    let batch = engine.batches().last().expect("a batch");
    batch.steps[&seq].status.clone()
}

fn undo(engine: &mut Engine<FakeSystem>, force: bool) -> crate::UndoReport {
    let batch = engine.batches().last().expect("a batch").id;
    engine.undo_batch(batch, UndoOptions { force })
}

#[test]
fn each_app_says_its_own_way_back_and_promises_no_more() {
    let env = Env::new();
    let changes = [Back::Here, Back::Store, Back::Nowhere]
        .map(|b| app(&env, &format!("App.{b:?}"), b).1)
        .to_vec();
    let (engine, _) = theirs(&env);
    let preview = engine.preview("Apps", changes);
    let [here, store, nowhere] = preview.items() else {
        panic!("three");
    };
    for i in [here, store, nowhere] {
        assert_eq!(i.action, Action::Apply);
        assert!(!i.text().contains("undo"), "{}", i.text());
    }
    assert_eq!(here.undo, Undo::WithoutData);
    assert!(
        here.text()
            .contains("can be put back here, without its own data")
    );
    assert!(matches!(store.undo, Undo::Reinstall(_)));
    let text = store.text();
    for words in [
        "can be installed again",
        "if the Store still offers it",
        "without its own data",
    ] {
        assert!(text.contains(words), "{text}");
    }
    assert_eq!(nowhere.undo, Undo::Never);
    assert!(nowhere.text().contains("can't be put back from here"));
}

/// A journal or a system that says nothing of it promises nothing, and counts it as needed.
#[test]
fn an_app_nothing_is_said_of_has_no_way_back_and_stays() {
    let read: PackageInfo = serde_json::from_str(r#"{"name":"A"}"#).expect("reads");
    assert_eq!((read.back, read.needed), (Back::Nowhere, true));
}

#[test]
fn an_app_windows_needs_is_refused_on_both_sides() {
    let env = Env::new();
    let package = id("Part", "1.0");
    let mut needed = info("Part", Back::Here);
    needed.needed = true;
    env.fake.put_package(&package, needed);
    let change = Change::RemovePackage {
        package: package.clone(),
    };
    let (engine, _) = theirs(&env);
    let preview = engine.preview("Apps", vec![change.clone()]);
    assert_eq!(preview.items()[0].action, Action::Refused(Refusal::Needed));
    assert_eq!(preview.items()[0].left(), Some(Left::Needed));
    drop(engine);
    let preview = env.open().preview("Apps", vec![change]);
    assert_eq!(preview.items()[0].action, Action::Refused(Refusal::Needed));
    assert!(env.fake.has_package(&package));
}

/// The computer's programs and the copies kept for new accounts are nobody's own.
#[test]
fn the_person_removes_only_store_apps() {
    let env = Env::new();
    let (engine, _) = theirs(&env);
    for kind in [PackageKind::Provisioned, PackageKind::Desktop] {
        let package = PackageId {
            kind,
            id: "Some.App".to_owned(),
        };
        env.fake.put_package(&package, info("Some.App", Back::Here));
        let preview = engine.preview("Apps", vec![Change::RemovePackage { package }]);
        assert_eq!(
            preview.items()[0].action,
            Action::Refused(Refusal::NotTheirs)
        );
    }
}

#[test]
fn an_app_windows_keeps_comes_back_and_the_others_say_why_not() {
    let env = Env::new();
    let (here, one) = app(&env, "Here", Back::Here);
    let (store, two) = app(&env, "Store", Back::Store);
    let (nowhere, three) = app(&env, "Nowhere", Back::Nowhere);
    let (mut engine, _) = theirs(&env);
    let report = run(&mut engine, vec![one, two, three]);
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.done, [1, 2, 3]);
    assert!(
        ![&here, &store, &nowhere]
            .iter()
            .any(|a| env.fake.has_package(a))
    );
    // The way back is in the journal, also after a new start.
    drop(engine);
    let (mut engine, _) = theirs(&env);
    let report = undo(&mut engine, false);
    assert_eq!(report.undone.len(), 1);
    assert!(env.fake.has_package(&here));
    assert_eq!(status(&engine, 1), Status::Undone);
    let mut failed: Vec<_> = report
        .failed
        .iter()
        .map(|(_, s, e)| (*s, e.clone()))
        .collect();
    failed.sort_by_key(|f| f.0);
    assert!(
        matches!(
            &failed[..],
            [
                (2, UndoError::NotUndoable(Undo::Reinstall(_))),
                (3, UndoError::NotUndoable(Undo::Never))
            ]
        ),
        "{failed:?}"
    );
}

/// The way back is looked at again when it is used: Windows may have let the files go since.
#[test]
fn an_app_windows_no_longer_keeps_isnt_said_to_be_back() {
    let env = Env::new();
    let (package, change) = app(&env, "Here", Back::Here);
    let (mut engine, _) = theirs(&env);
    run(&mut engine, vec![change]);
    env.fake.forget_app("Here_abc");
    let report = undo(&mut engine, true);
    assert!(report.undone.is_empty());
    assert!(
        matches!(&report.failed[..], [(_, 1, UndoError::System(e))] if e.kind == ErrorKind::NotFound)
    );
    assert!(!env.fake.has_package(&package));
    assert_eq!(status(&engine, 1), Status::Done);
}

/// Installed again by the person since, in whatever version: there is nothing to put back.
#[test]
fn an_app_that_came_back_by_itself_is_left_as_it_is() {
    let env = Env::new();
    let (_, change) = app(&env, "Here", Back::Here);
    let (mut engine, _) = theirs(&env);
    run(&mut engine, vec![change]);
    env.fake
        .put_package(&id("Here", "2.0"), info("Here", Back::Store));
    let report = undo(&mut engine, false);
    assert_eq!(report.undone.len(), 1);
    assert!(!env.fake.ops().contains(&Op::RegisterApp));
}

/// Another account can't be given its app back from here, forced or not.
#[test]
fn an_app_of_another_account_isnt_put_back() {
    let env = Env::new();
    let (_, change) = app(&env, "Here", Back::Here);
    let (mut engine, _) = theirs(&env);
    run(&mut engine, vec![change]);
    drop(engine);
    env.fake.run_as(OTHER);
    let (mut engine, _) = theirs(&env);
    let report = undo(&mut engine, true);
    assert!(
        matches!(&report.failed[..], [(_, 1, UndoError::OtherAccount)]),
        "{report:?}"
    );
}

/// Each app is read again right before its turn: removing the ones before it takes a while.
#[test]
fn an_app_updated_or_gone_since_is_left_and_the_others_go() {
    let env = Env::new();
    let (one, first) = app(&env, "One", Back::Store);
    let (two, second) = app(&env, "Two", Back::Store);
    let (three, third) = app(&env, "Three", Back::Store);
    let (four, fourth) = app(&env, "Four", Back::Store);
    let (mut engine, _) = theirs(&env);
    let preview = engine.preview("Apps", vec![first, second, third, fourth]);
    let newer = id("Two", "2.0");
    let to = newer.clone();
    env.fake.before_op(Op::RemovePackage, 0, move |f| {
        f.update_app(&two, &to);
        f.take_package(&three);
    });
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.done, [1, 4]);
    assert_eq!(report.left, [(2, Left::Changed), (3, Left::Gone)]);
    assert!(env.fake.has_package(&newer));
    assert!(!env.fake.has_package(&one) && !env.fake.has_package(&four));
}

/// Windows says no to one: it is left with why, the next ones go.
#[test]
fn one_app_that_wont_go_doesnt_stop_the_others() {
    let env = Env::new();
    let (one, first) = app(&env, "One", Back::Store);
    let (two, second) = app(&env, "Two", Back::Store);
    let (mut engine, _) = theirs(&env);
    let no = SysError::new(ErrorKind::AccessDenied, "Windows refused").with_code(5);
    env.fake.fail(Op::RemovePackage, 0, no);
    let report = run(&mut engine, vec![first, second]);
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.done, [2]);
    assert_eq!(report.left, [(1, Left::Denied)]);
    assert!(report.skipped[0].1.contains("Windows refused"));
    assert!(env.fake.has_package(&one) && !env.fake.has_package(&two));
}

/// What counts is whether the app is there, not what the call said.
#[test]
fn an_app_that_went_though_windows_gave_an_error_is_done() {
    let env = Env::new();
    let (one, first) = app(&env, "One", Back::Store);
    let (mut engine, _) = theirs(&env);
    let gone = one.clone();
    env.fake
        .before_op(Op::RemovePackage, 0, move |f| f.take_package(&gone));
    env.fake
        .fail(Op::RemovePackage, 0, SysError::new(ErrorKind::Other, "odd"));
    let report = run(&mut engine, vec![first]);
    assert_eq!(report.done, [1]);
    assert_eq!(status(&engine, 1), Status::Done);
}

#[test]
fn no_answer_in_time_is_not_known_yet_until_it_is_looked_at_again() {
    for went in [true, false] {
        let env = Env::new();
        let (one, first) = app(&env, "One", Back::Here);
        let (two, second) = app(&env, "Two", Back::Here);
        let (mut engine, _) = theirs(&env);
        let late = SysError::new(ErrorKind::NoAnswer, "no answer yet");
        env.fake.fail(Op::RemovePackage, 0, late);
        let report = run(&mut engine, vec![first, second]);
        assert_eq!(report.outcome, Outcome::Complete);
        assert_eq!(report.done, [2], "the next one goes");
        assert!(matches!(&report.unknown[..], [(1, _)]), "{report:?}");
        assert!(report.skipped.is_empty());
        assert!(matches!(status(&engine, 1), Status::Unknown(_)));
        // Its outcome isn't known, so its undo has to be asked for on purpose.
        let batch = report.batch.expect("batch");
        let asked = engine.undo_change(batch, 1, UndoOptions::default());
        assert!(matches!(asked, Err(UndoError::Drifted(_))), "{asked:?}");
        drop(engine);
        if went {
            env.fake.take_package(&one);
        } else {
            // Still there so soon: Windows may be at it.
            let (engine, recovery) = theirs(&env);
            assert!(recovery.found.is_empty(), "{recovery:?}");
            assert!(matches!(status(&engine, 1), Status::Unknown(_)));
            env.fake.advance(HOURS);
        }
        // The next start looks.
        let (mut engine, recovery) = theirs(&env);
        let (found, now) = match went {
            true => (Found::Applied, Status::Done),
            false => (Found::NotApplied, Status::Failed { partial: false }),
        };
        assert_eq!(recovery.found, [(batch, 1, found)]);
        assert_eq!(status(&engine, 1), now);
        assert!(engine.settle_apps().expect("settles").is_empty());
        assert!(!env.fake.has_package(&two));
    }
}

/// Another account that opens the same journal doesn't have the app, which says nothing of the
/// account it was removed for.
#[test]
fn an_unanswered_removal_is_settled_only_by_its_own_account() {
    let env = Env::new();
    let (one, first) = app(&env, "One", Back::Here);
    let (mut engine, _) = theirs(&env);
    let late = SysError::new(ErrorKind::NoAnswer, "no answer yet");
    env.fake.fail(Op::RemovePackage, 0, late);
    run(&mut engine, vec![first]);
    drop(engine);
    env.fake.advance(HOURS);
    env.fake.run_as(OTHER);
    env.fake.take_package(&one);
    let (mut engine, recovery) = theirs(&env);
    assert!(recovery.found.is_empty(), "{recovery:?}");
    assert!(engine.settle_apps().expect("settles").is_empty());
    assert!(matches!(status(&engine, 1), Status::Unknown(_)));
    drop(engine);
    env.fake.run_as(SID);
    env.fake.put_package(&one, info("One", Back::Here));
    let (_, recovery) = theirs(&env);
    assert_eq!(recovery.found, [(1, 1, Found::NotApplied)]);
}

/// Whether another version of it is there can't be read: it isn't said to be gone.
#[test]
fn an_app_that_cant_be_looked_for_isnt_said_to_be_gone() {
    let env = Env::new();
    let (one, first) = app(&env, "One", Back::Store);
    let (_, second) = app(&env, "Two", Back::Store);
    let (mut engine, _) = theirs(&env);
    let preview = engine.preview("Apps", vec![first, second]);
    env.fake.take_package(&one);
    env.fake.hide_apps(true);
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.left, [(1, Left::Changed)]);
}

/// Windows goes on removing an app when the program that asked is gone: one that is still there
/// right after a crash may go yet.
#[test]
fn a_crash_is_settled_by_whether_the_app_is_there() {
    let crashed = |after: bool| {
        let env = Env::new();
        let (one, first) = app(&env, "One", Back::Here);
        let (engine, _) = theirs(&env);
        let preview = engine.preview("Apps", vec![first]);
        match after {
            true => env.fake.crash_after(0),
            false => env.fake.crash_before(Op::RemovePackage),
        }
        run_crashing(engine, &preview);
        (env, one)
    };
    // It went.
    let (env, _) = crashed(true);
    assert_eq!(theirs(&env).1.found, [(1, 1, Found::Applied)]);
    // Still there, and gone or updated by the next start.
    for updated in [false, true] {
        let (env, one) = crashed(false);
        let (engine, recovery) = theirs(&env);
        assert!(
            matches!(recovery.found[..], [(1, 1, Found::Unknown(_))]),
            "{recovery:?}"
        );
        drop(engine);
        let found = match updated {
            true => {
                env.fake.update_app(&one, &id("One", "2.0"));
                env.fake.advance(HOURS);
                Found::NotApplied
            }
            false => {
                env.fake.take_package(&one);
                Found::Applied
            }
        };
        assert_eq!(theirs(&env).1.found, [(1, 1, found)]);
    }
    // Still there long after: told once, as what it is.
    let (env, _) = crashed(false);
    env.fake.advance(HOURS);
    assert_eq!(theirs(&env).1.found, [(1, 1, Found::NotApplied)]);
}
