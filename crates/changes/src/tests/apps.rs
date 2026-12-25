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
        work: None,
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
    assert_eq!(store.undo, Undo::Try);
    let text = store.text();
    for words in [
        "Mister Cleaner can try to put it back from files Windows may still have. If that fails, \
         you can install it again from the Microsoft Store, if the Store still offers it.",
        "doesn't come back",
    ] {
        assert!(text.contains(words), "{text}");
    }
    for i in [here, nowhere] {
        assert!(!i.text().contains("Store"), "{}", i.text());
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
fn an_app_windows_needs_is_refused() {
    let env = Env::new();
    let package = id("Part", "1.0");
    let mut needed = info("Part", Back::Here);
    needed.needed = true;
    env.fake.put_package(&package, needed);
    let change = Change::RemovePackage {
        package: package.clone(),
    };
    let (engine, _) = theirs(&env);
    let preview = engine.preview("Apps", vec![change]);
    assert_eq!(preview.items()[0].action, Action::Refused(Refusal::Needed));
    assert_eq!(preview.items()[0].left(), Some(Left::Needed));
    assert!(env.fake.has_package(&package));
}

/// The computer's side works with an administrator's rights, which may be another account's: a
/// Store app is removed only by the account that has it.
#[test]
fn the_computers_side_removes_no_store_app() {
    let env = Env::new();
    let (package, change) = app(&env, "Mine", Back::Here);
    let mut engine = env.open();
    let preview = engine.preview("Apps", vec![change]);
    let refused = Action::Refused(Refusal::OneAccounts);
    assert_eq!(preview.items()[0].action, refused);
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert!(report.done.is_empty());
    assert!(env.fake.has_package(&package));
}

/// What the person reads before the click: what is lost, and that an open app is closed.
#[test]
fn the_preview_says_what_goes_with_an_app() {
    let env = Env::new();
    let changes = [Back::Here, Back::Store, Back::Nowhere]
        .map(|b| app(&env, &format!("App.{b:?}"), b).1)
        .to_vec();
    let (engine, _) = theirs(&env);
    for item in engine.preview("Apps", changes).items() {
        let text = item.text();
        for words in [
            "Its data, settings and sign-ins are deleted",
            "closed first if it is open",
            "unsaved work",
        ] {
            assert!(text.contains(words), "{words}: {text}");
        }
        // Also where a page shows the way back alone.
        assert!(item.undo.to_string().contains("own data"), "{}", item.undo);
    }
}

/// Only the app being removed has an intent: a crash says nothing of those Windows wasn't asked
/// about.
#[test]
fn a_crash_leaves_no_word_about_the_apps_after_it() {
    let env = Env::new();
    let (one, first) = app(&env, "One", Back::Here);
    let (two, second) = app(&env, "Two", Back::Here);
    let (three, third) = app(&env, "Three", Back::Here);
    let (engine, _) = theirs(&env);
    let preview = engine.preview("Apps", vec![first, second, third]);
    env.fake.crash_after(0);
    run_crashing(engine, &preview);
    assert!(!env.fake.has_package(&one));
    // Removed by the person before the next start: still nothing of ours.
    env.fake.take_package(&two);
    let (engine, recovery) = theirs(&env);
    assert_eq!(recovery.found, [(1, 1, Found::Applied)]);
    let batch = engine.batches().last().expect("a batch");
    assert_eq!(batch.steps.keys().copied().collect::<Vec<_>>(), [1]);
    assert!(env.fake.has_package(&three));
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
                (2, UndoError::NotBack(_)),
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

/// Without administrator's rights Windows doesn't say what it keeps: a try finds out.
#[test]
fn a_store_app_is_put_back_when_windows_still_has_its_files() {
    let env = Env::new();
    let (package, change) = app(&env, "Store", Back::Store);
    env.fake.keep_app(&package, info("Store", Back::Store));
    let (mut engine, _) = theirs(&env);
    run(&mut engine, vec![change]);
    let report = undo(&mut engine, false);
    assert_eq!(report.undone, [(1, 1)]);
    assert!(env.fake.has_package(&package));
    assert_eq!(status(&engine, 1), Status::Undone);
}

/// A failed try changes nothing, says so and names the Store, and may be made again.
#[test]
fn a_try_that_fails_leaves_the_removal_as_it_was() {
    let env = Env::new();
    let (package, change) = app(&env, "Store", Back::Store);
    let (mut engine, _) = theirs(&env);
    run(&mut engine, vec![change]);
    let report = undo(&mut engine, false);
    assert!(report.undone.is_empty());
    let [(_, 1, e @ UndoError::NotBack(_))] = &report.failed[..] else {
        panic!("{report:?}");
    };
    let said = e.to_string();
    for words in ["couldn't be put back", "from the Microsoft Store"] {
        assert!(said.contains(words), "{said}");
    }
    assert_eq!(status(&engine, 1), Status::Done);
    // Not known afterwards either: the removal still stands.
    env.fake
        .before_op(Op::RegisterApp, 0, |f| f.hide_apps(true));
    undo(&mut engine, false);
    assert_eq!(status(&engine, 1), Status::Done);
    env.fake.hide_apps(false);
    env.fake.keep_app(&package, info("Store", Back::Store));
    assert_eq!(undo(&mut engine, false).undone, [(1, 1)]);
}

/// Windows may still be at it, or it can't be looked at: neither is "couldn't be put back".
#[test]
fn a_try_without_an_answer_says_so() {
    for hidden in [false, true] {
        let env = Env::new();
        let (_, change) = app(&env, "Store", Back::Store);
        let (mut engine, _) = theirs(&env);
        run(&mut engine, vec![change]);
        let late = SysError::new(ErrorKind::NoAnswer, "not yet");
        match hidden {
            true => (env.fake).before_op(Op::RegisterApp, 0, |f| f.hide_apps(true)),
            false => env.fake.fail(Op::RegisterApp, 0, late),
        }
        let report = undo(&mut engine, false);
        let said = report.failed[0].2.to_string();
        assert!(said.contains("isn't known yet"), "{said}");
        assert!(!said.contains("couldn't be put back"), "{said}");
        assert_eq!(status(&engine, 1), Status::Done);
    }
}

/// As for the removals: only the app being put back has an undo's intent, so one the person
/// installs again after a crash isn't said to be put back here.
#[test]
fn a_crash_while_one_is_put_back_says_nothing_of_the_others() {
    let env = Env::new();
    let (one, first) = app(&env, "One", Back::Here);
    let (_, second) = app(&env, "Two", Back::Here);
    let (mut engine, _) = theirs(&env);
    let batch = run(&mut engine, vec![first, second]).batch.expect("batch");
    env.fake.crash_after(0);
    let crash = std::panic::AssertUnwindSafe(|| undo(&mut engine, false));
    assert!(std::panic::catch_unwind(crash).is_err());
    drop(engine);
    env.fake.put_package(&one, info("One", Back::Here));
    // The second was put back first, last to first.
    let (engine, recovery) = theirs(&env);
    assert_eq!(recovery.found, [(batch, 2, Found::Undone)]);
    assert_eq!(status(&engine, 1), Status::Done);
}

/// Nobody saw who removed it, and a try to put it back that a crash cuts doesn't change that.
#[test]
fn an_app_found_gone_stays_so_after_a_try_that_was_cut() {
    let env = Env::new();
    let (one, first) = app(&env, "One", Back::Here);
    let (mut engine, _) = theirs(&env);
    let late = SysError::new(ErrorKind::NoAnswer, "no answer yet");
    env.fake.fail(Op::RemovePackage, 0, late);
    let batch = run(&mut engine, vec![first]).batch.expect("batch");
    env.fake.take_package(&one);
    drop(engine);
    let (mut engine, _) = theirs(&env);
    env.fake.crash_before(Op::RegisterApp);
    let crash = std::panic::AssertUnwindSafe(|| undo(&mut engine, false));
    assert!(std::panic::catch_unwind(crash).is_err());
    drop(engine);
    let (engine, recovery) = theirs(&env);
    assert_eq!(recovery.found, [(batch, 1, Found::NotUndone)]);
    drop(engine);
    // Nor does one that couldn't be looked at right after.
    let (mut engine, _) = theirs(&env);
    env.fake.crash_before(Op::RegisterApp);
    let crash = std::panic::AssertUnwindSafe(|| undo(&mut engine, false));
    assert!(std::panic::catch_unwind(crash).is_err());
    drop(engine);
    env.fake.no_app_read(true);
    drop(theirs(&env));
    env.fake.no_app_read(false);
    let (engine, _) = theirs(&env);
    let step = &engine.batches().last().expect("a batch").steps[&1];
    assert_eq!((&step.status, step.looked), (&Status::Done, true));
}

/// The crash cut its way back, and Windows couldn't be asked at the next start: what isn't known is
/// whether it is back, never whether it was removed.
#[test]
fn a_put_back_that_was_cut_and_unread_is_settled_as_one() {
    for back in [true, false] {
        let env = Env::new();
        let (one, first) = app(&env, "One", Back::Here);
        let (mut engine, _) = theirs(&env);
        let batch = run(&mut engine, vec![first]).batch.expect("batch");
        env.fake.crash_before(Op::RegisterApp);
        let crash = std::panic::AssertUnwindSafe(|| undo(&mut engine, false));
        assert!(std::panic::catch_unwind(crash).is_err());
        drop(engine);
        env.fake.no_app_read(true);
        let (engine, _) = theirs(&env);
        let step = &engine.batches().last().expect("a batch").steps[&1];
        assert!(matches!(step.status, Status::Unknown(_)) && step.undoing);
        drop(engine);
        env.fake.no_app_read(false);
        if back {
            env.fake.put_package(&one, info("One", Back::Here));
        }
        let (engine, recovery) = theirs(&env);
        let (found, then) = match back {
            true => (Found::Undone, Status::Undone),
            false => (Found::NotUndone, Status::Done),
        };
        assert_eq!(recovery.found, [(batch, 1, found)]);
        let step = &engine.batches().last().expect("a batch").steps[&1];
        assert_eq!((&step.status, step.undoing), (&then, false));
    }
}

/// Whether it is back is read from Windows, whatever the call said.
#[test]
fn an_app_is_back_when_it_is_there_not_when_windows_says_so() {
    let env = Env::new();
    let (package, change) = app(&env, "Store", Back::Store);
    let (mut engine, _) = theirs(&env);
    run(&mut engine, vec![change]);
    let back = package.clone();
    env.fake.before_op(Op::RegisterApp, 0, move |f| {
        f.put_package(&back, info("Store", Back::Store));
    });
    let odd = SysError::new(ErrorKind::Other, "odd");
    env.fake.fail(Op::RegisterApp, 0, odd);
    assert_eq!(undo(&mut engine, false).undone, [(1, 1)]);
    assert_eq!(status(&engine, 1), Status::Undone);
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

/// "Not found" from the call itself: the Store put a newer version there in that very moment.
#[test]
fn an_app_updated_as_it_is_removed_is_changed_not_gone() {
    let env = Env::new();
    let (one, first) = app(&env, "One", Back::Store);
    let newer = id("One", "2.0");
    let to = newer.clone();
    (env.fake).before_op(Op::RemovePackage, 0, move |f| f.update_app(&one, &to));
    let (mut engine, _) = theirs(&env);
    let report = run(&mut engine, vec![first]);
    assert_eq!(report.left, [(1, Left::Changed)]);
    assert!(report.skipped[0].1.contains("updated"), "{report:?}");
    assert!(env.fake.has_package(&newer));
}

/// The person's own work is named, not only "data".
#[test]
fn the_preview_names_what_the_person_made_in_an_app() {
    let env = Env::new();
    let package = id("Notes", "1.0");
    let mut notes = info("Notes", Back::Store);
    notes.work = Some("your notes".to_owned());
    env.fake.put_package(&package, notes);
    let (engine, _) = theirs(&env);
    let text = engine
        .preview("Apps", vec![Change::RemovePackage { package }])
        .items()[0]
        .text();
    assert!(text.contains("your notes are deleted with it"), "{text}");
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
        assert_eq!(report.outcome, Outcome::Unsettled);
        assert_eq!(report.done, [2], "the next one goes");
        assert!(matches!(&report.unknown[..], [(1, _)]), "{report:?}");
        assert!(report.skipped.is_empty());
        assert!(matches!(status(&engine, 1), Status::Unknown(_)));
        // Its outcome isn't known: nothing is put back before it is, asked for on purpose or not.
        let batch = report.batch.expect("batch");
        for force in [false, true] {
            let asked = engine.undo_change(batch, 1, UndoOptions { force });
            assert!(matches!(asked, Err(UndoError::NotKnownYet)), "{asked:?}");
        }
        assert!(!env.fake.ops().contains(&Op::RegisterApp));
        assert!(matches!(status(&engine, 1), Status::Unknown(_)));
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
        // Gone, but nobody saw who removed it; the second one was seen to go.
        let steps = &engine.batches().last().expect("a batch").steps;
        assert_eq!((steps[&1].looked, steps[&2].looked), (went, false));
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

/// Reading the apps takes Windows a second or two: once for a whole preview, and in a run once at its
/// start, then each app right before it goes and after.
#[test]
fn the_apps_are_read_once_for_a_preview_and_again_before_each_goes() {
    let env = Env::new();
    let changes: Vec<Change> = (0..5)
        .map(|n| app(&env, &format!("App{n}"), Back::Store).1)
        .collect();
    let (mut engine, _) = theirs(&env);
    env.fake.app_reads();
    let preview = engine.preview("Apps", changes);
    assert_eq!(env.fake.app_reads(), (0, 1));
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.done, [1, 2, 3, 4, 5]);
    assert_eq!(env.fake.app_reads(), (2 * 5, 1));
}

/// What was read at the start of a run isn't what counts: an app others came to need meanwhile stays,
/// and so does one that changed.
#[test]
fn an_app_that_changes_while_the_ones_before_it_go_stays() {
    for needed in [true, false] {
        let env = Env::new();
        let (_, first) = app(&env, "One", Back::Store);
        let (two, second) = app(&env, "Two", Back::Store);
        let (mut engine, _) = theirs(&env);
        let preview = engine.preview("Apps", vec![first, second]);
        let (id, mut now) = (two.clone(), info("Two", Back::Store));
        match needed {
            true => now.needed = true,
            false => now.version = "1.0 changed".to_owned(),
        }
        env.fake
            .before_op(Op::RemovePackage, 0, move |f| f.put_package(&id, now));
        let report = engine.run(&preview, &mut yes).expect("runs");
        assert_eq!(report.done, [1]);
        let why = match needed {
            true => Left::Needed,
            false => Left::Changed,
        };
        assert_eq!(report.left, [(2, why)]);
        assert!(env.fake.has_package(&two));
    }
}

/// An app that is still there after a crash is "not removed" ten minutes after the next start saw it,
/// also when the clock was set back meanwhile; never unknown for good, and never "removed".
#[test]
fn an_app_that_is_still_there_is_settled_after_ten_minutes() {
    use std::time::Duration;
    let minutes = |n: u64| Duration::from_secs(60 * n);
    for back in [false, true] {
        let env = Env::new();
        let (one, first) = app(&env, "One", Back::Here);
        let (mut engine, _) = theirs(&env);
        let late = SysError::new(ErrorKind::NoAnswer, "no answer yet");
        env.fake.fail(Op::RemovePackage, 0, late);
        run(&mut engine, vec![first]);
        drop(engine);
        env.fake.at_work(Some(false));
        env.fake.advance(minutes(9));
        assert!(theirs(&env).1.found.is_empty());
        match back {
            false => env.fake.advance(minutes(2)),
            true => env.fake.set_back(minutes(60 * 24)),
        }
        let (engine, recovery) = theirs(&env);
        assert_eq!(recovery.found, [(1, 1, Found::NotApplied)]);
        assert_eq!(status(&engine, 1), Status::Failed { partial: false });
        assert!(env.fake.has_package(&one));
    }
}

/// A removal that is really still running isn't called over, however long it takes; where Windows
/// can't say, an hour has to do.
#[test]
fn a_removal_windows_is_still_at_isnt_called_over() {
    let env = Env::new();
    let (one, first) = app(&env, "One", Back::Here);
    let (mut engine, _) = theirs(&env);
    let late = SysError::new(ErrorKind::NoAnswer, "no answer yet");
    env.fake.fail(Op::RemovePackage, 0, late);
    run(&mut engine, vec![first]);
    drop(engine);
    env.fake.at_work(Some(true));
    env.fake.advance(HOURS);
    let (engine, recovery) = theirs(&env);
    assert!(recovery.found.is_empty(), "{recovery:?}");
    assert!(matches!(status(&engine, 1), Status::Unknown(_)));
    drop(engine);
    // It ends: gone, or left there.
    env.fake.take_package(&one);
    assert_eq!(theirs(&env).1.found, [(1, 1, Found::Applied)]);

    let env = Env::new();
    let (_, first) = app(&env, "One", Back::Here);
    let (mut engine, _) = theirs(&env);
    let late = SysError::new(ErrorKind::NoAnswer, "no answer yet");
    env.fake.fail(Op::RemovePackage, 0, late);
    run(&mut engine, vec![first]);
    drop(engine);
    env.fake.at_work(None);
    env.fake.advance(std::time::Duration::from_secs(30 * 60));
    assert!(theirs(&env).1.found.is_empty());
    env.fake.advance(std::time::Duration::from_secs(31 * 60));
    assert_eq!(theirs(&env).1.found, [(1, 1, Found::NotApplied)]);
}
