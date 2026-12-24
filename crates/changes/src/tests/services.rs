//! Services and scheduled tasks: "made" and "undone" are said only of what is on the disk, a cut at
//! any point is settled truly, an undo writes only over what the engine left, and what may not be
//! changed is refused in the preview.

use super::*;
use crate::fake::Op;
use crate::journal::Found;
use crate::system::ErrorKind;
use crate::{
    Action, BatchKind, Left, Outcome, Refusal, StartType, Status, Stays, Undo, UndoError,
    UndoOptions,
};

const TASK: &str = r"\Paper Boat\Update";

fn start(start: StartType) -> Change {
    Change::ServiceStart {
        service: "Boat".to_owned(),
        start,
    }
}

fn service_run(run: bool) -> Change {
    Change::ServiceRun {
        service: "Boat".to_owned(),
        run,
    }
}

fn enabled(enabled: bool) -> Change {
    Change::Task {
        task: TASK.to_owned(),
        enabled,
    }
}

fn delete() -> Change {
    Change::DeleteTask {
        task: TASK.to_owned(),
    }
}

/// An automatic service that runs, and a task that is on.
fn world() -> Env {
    let env = Env::new();
    env.fake.put_service("Boat", StartType::Automatic);
    env.fake.alter_service("Boat", |s| s.running = true);
    env.fake.put_task(TASK, true);
    env.fake.registry_written();
    env
}

/// Each change that is on the disk once it is made, and the call that puts it there.
fn written() -> Vec<(Change, Op)> {
    vec![
        (start(StartType::Disabled), Op::FlushService),
        (start(StartType::AutomaticDelayed), Op::FlushService),
        (enabled(false), Op::FlushTask),
        (delete(), Op::FlushTask),
    ]
}

fn status(engine: &Engine<FakeSystem>) -> Status {
    engine.batch(1).expect("batch").steps[&1].status.clone()
}

fn undo(engine: &mut Engine<FakeSystem>, force: bool) -> Result<(), UndoError> {
    engine.undo_change(1, 1, UndoOptions { force })
}

fn dying(engine: Engine<FakeSystem>, f: impl FnOnce(&mut Engine<FakeSystem>)) {
    let mut engine = engine;
    let died = catch_unwind(AssertUnwindSafe(|| f(&mut engine)));
    assert!(died.is_err(), "it was to die");
}

fn made(env: &Env, change: &Change) -> Engine<FakeSystem> {
    let mut engine = env.open();
    let report = run(&mut engine, vec![change.clone()]);
    assert_eq!(report.done, vec![1], "{report:?}");
    engine
}

fn no() -> SysError {
    SysError::new(ErrorKind::Other, "the disk said no")
}

fn action(engine: &Engine<FakeSystem>, change: Change) -> Action {
    let preview = engine.preview("Test", vec![change]);
    preview.items()[0].action.clone()
}

#[test]
fn what_is_said_to_be_made_is_there_after_a_power_cut() {
    for (change, _) in written() {
        let env = world();
        drop(made(&env, &change));
        let after = env.fake.snapshot();
        env.fake.power_cut();
        // What runs is Windows' to say again.
        env.fake.alter_service("Boat", |s| s.running = true);
        assert_eq!(status(&env.open()), Status::Done);
        assert_eq!(env.fake.snapshot(), after, "{change:?}");
    }
}

#[test]
fn what_is_said_to_be_undone_is_undone_after_a_power_cut() {
    for (change, _) in written() {
        let env = world();
        let before = env.fake.snapshot();
        let mut engine = made(&env, &change);
        undo(&mut engine, false).expect("undone");
        drop(engine);
        env.fake.power_cut();
        assert_eq!(status(&env.open()), Status::Undone);
        assert_eq!(env.fake.snapshot(), before, "{change:?}");
    }
}

/// The program dies between the act and the disk, the power goes too or not: the next start tells
/// what is there, and the undo brings back what was, without asking.
#[test]
fn a_cut_between_the_act_and_the_disk_is_told_truly() {
    for (change, flush) in written() {
        for power in [false, true] {
            let env = world();
            let before = env.fake.snapshot();
            env.fake.crash_before(flush);
            dying(env.open(), |e| {
                run(e, vec![change.clone()]);
            });
            if power {
                env.fake.power_cut();
            }
            let (mut engine, recovery) = env.reopen();
            let found = match power {
                true => Found::NotApplied,
                false => Found::Applied,
            };
            assert_eq!(recovery.found, vec![(1, 1, found)], "{change:?}");
            match power {
                true => assert!(matches!(
                    undo(&mut engine, false),
                    Err(UndoError::NothingToUndo)
                )),
                false => {
                    // What the start said is on the disk by then.
                    drop(engine);
                    env.fake.power_cut();
                    let mut engine = env.open();
                    undo(&mut engine, false).expect("undone");
                }
            }
            assert_eq!(env.fake.snapshot(), before, "{change:?}, power {power}");
        }
    }
}

#[test]
fn a_cut_between_the_undo_and_the_disk_is_told_truly() {
    for (change, flush) in written() {
        for power in [false, true] {
            let env = world();
            let before = env.fake.snapshot();
            let engine = made(&env, &change);
            env.fake.crash_before(flush);
            dying(engine, |e| {
                let _ = undo(e, false);
            });
            if power {
                env.fake.power_cut();
            }
            let (mut engine, recovery) = env.reopen();
            let found = match power {
                true => Found::NotUndone,
                false => Found::Undone,
            };
            assert_eq!(recovery.found, vec![(1, 1, found)], "{change:?}");
            if power {
                undo(&mut engine, false).expect("undone");
            }
            drop(engine);
            env.fake.power_cut();
            assert_eq!(env.fake.snapshot(), before, "{change:?}, power {power}");
        }
    }
}

/// One that can't be put on the disk stops the batch and is never "done"; what is there is put back
/// without a question, also after a power cut took it back by itself.
#[test]
fn a_change_that_cant_reach_the_disk_isnt_done() {
    for (change, flush) in written() {
        for power in [false, true] {
            let env = world();
            let before = env.fake.snapshot();
            env.fake.fail(flush, 0, no());
            let mut engine = env.open();
            let report = run(&mut engine, vec![change.clone()]);
            assert!(matches!(report.outcome, Outcome::Halted { at: 1, .. }));
            assert_eq!(report.done, vec![], "{change:?}");
            assert_eq!(status(&engine), Status::Failed { partial: true });
            if power {
                drop(engine);
                env.fake.power_cut();
                engine = env.open();
            }
            undo(&mut engine, false).expect("undone");
            assert_eq!(env.fake.snapshot(), before, "{change:?}, power {power}");
        }
    }
}

#[test]
fn an_undo_that_cant_reach_the_disk_isnt_undone_and_can_be_tried_again() {
    for (change, flush) in written() {
        let env = world();
        let before = env.fake.snapshot();
        let mut engine = made(&env, &change);
        env.fake.fail(flush, 0, no());
        let e = undo(&mut engine, false).expect_err("not undone");
        assert!(matches!(e, UndoError::System(_)), "{e}");
        assert_eq!(status(&engine), Status::Done);
        undo(&mut engine, false).expect("undone");
        drop(engine);
        env.fake.power_cut();
        assert_eq!(status(&env.open()), Status::Undone);
        assert_eq!(env.fake.snapshot(), before, "{change:?}");
    }
}

/// The next start finds the change made and can't put it on the disk: it isn't said to be made.
#[test]
fn a_start_that_cant_put_it_on_the_disk_doesnt_say_so() {
    for (change, flush) in written() {
        let env = world();
        let before = env.fake.snapshot();
        env.fake.crash_before(flush);
        dying(env.open(), |e| {
            run(e, vec![change.clone()]);
        });
        env.fake.fail(flush, 0, no());
        let (mut engine, recovery) = env.reopen();
        assert_eq!(recovery.found, vec![(1, 1, Found::Partial)], "{change:?}");
        undo(&mut engine, false).expect("undone");
        assert_eq!(env.fake.snapshot(), before, "{change:?}");
    }
}

/// Windows keeps "automatic" and "delayed" apart: cut between the two, in the change or its undo, the
/// next undo puts the whole back and asks nothing.
#[test]
fn a_start_type_set_in_part_is_put_back_whole() {
    let types = [StartType::Manual, StartType::AutomaticDelayed];
    for (old, new) in [(types[0], types[1]), (types[1], types[0])] {
        let env = Env::new();
        env.fake.put_service("Boat", old);
        let before = env.fake.snapshot();
        let engine = env.open();
        if new == StartType::AutomaticDelayed {
            env.fake.crash_after(0);
            dying(engine, |e| {
                run(e, vec![start(new)]);
            });
        } else {
            drop(engine);
            let engine = made(&env, &start(new));
            env.fake.crash_after(0);
            dying(engine, |e| {
                let _ = undo(e, false);
            });
        }
        assert_eq!(env.fake.service("Boat"), Some(StartType::Automatic));
        let (mut engine, recovery) = env.reopen();
        assert_eq!(recovery.found, vec![(1, 1, Found::HalfSet)], "{old}");
        // Known from the journal too, at a later start.
        drop(engine);
        engine = env.open();
        undo(&mut engine, false).expect("undone");
        assert_eq!(env.fake.snapshot(), before, "{old}");
    }
}

/// Only a cut leaves a start type half set. After a flush that failed, "Automatic" and "Automatic
/// (Delayed)" are the person's own choice, whichever of the two the change had to do with.
#[test]
fn a_start_type_picked_after_a_failure_is_asked_about() {
    use StartType::{Automatic, AutomaticDelayed, Disabled, Manual};
    for (old, new, theirs) in [
        (Automatic, Disabled, AutomaticDelayed),
        (AutomaticDelayed, Disabled, Automatic),
        (Manual, AutomaticDelayed, Automatic),
        (Manual, Automatic, AutomaticDelayed),
    ] {
        for at_the_start in [false, true] {
            let env = Env::new();
            env.fake.put_service("Boat", old);
            let mut engine = env.open();
            if at_the_start {
                env.fake.crash_before(Op::FlushService);
                dying(engine, |e| {
                    run(e, vec![start(new)]);
                });
                env.fake.fail(Op::FlushService, 0, no());
                engine = env.reopen().0;
            } else {
                env.fake.fail(Op::FlushService, 0, no());
                assert_eq!(run(&mut engine, vec![start(new)]).done, vec![]);
            }
            assert_eq!(status(&engine), Status::Failed { partial: true });
            env.fake.alter_service("Boat", |s| s.start = theirs);
            let e = undo(&mut engine, false).expect_err("asks");
            assert!(matches!(e, UndoError::Drifted(_)), "{old} to {new}: {e}");
            assert_eq!(env.fake.service("Boat"), Some(theirs));
            undo(&mut engine, true).expect("undone");
            assert_eq!(env.fake.service("Boat"), Some(old));
        }
    }
}

/// Windows may still do what it hasn't answered: that isn't "nothing was changed".
#[test]
fn an_act_without_an_answer_isnt_called_undone() {
    for (change, act) in [
        (delete(), Op::DeleteTask),
        (enabled(false), Op::SetTask),
        (service_run(false), Op::RunService),
    ] {
        let env = world();
        env.fake
            .fail(act, 0, SysError::new(ErrorKind::NoAnswer, "no answer"));
        let mut engine = env.open();
        let report = run(&mut engine, vec![change.clone()]);
        assert!(matches!(report.outcome, Outcome::Halted { at: 1, .. }));
        assert_eq!(status(&engine), Status::Failed { partial: true });
        // It did it after all.
        match change {
            Change::DeleteTask { .. } => env.fake.take_task(TASK),
            Change::Task { .. } => env.fake.put_task(TASK, false),
            _ => env.fake.alter_service("Boat", |s| s.running = false),
        }
        undo(&mut engine, false).expect("undone");
        assert_eq!(env.fake.task(TASK), Some(true), "{change:?}");
        assert_eq!(env.fake.runs("Boat"), Some(true), "{change:?}");
    }
}

/// Without these no undo can get its rights, or nobody can sign in to ask for one.
#[test]
fn what_an_undo_and_a_sign_in_need_is_never_changed() {
    let env = world();
    let engine = env.open();
    for service in [
        "Appinfo",
        "EventSystem",
        "KeyIso",
        "Netlogon",
        "NgcCtnrSvc",
        "NgcSvc",
        "SCardSvr",
        "SENS",
        "StateRepository",
        "TextInputManagementService",
        "UserManager",
    ] {
        env.fake.put_service(service, StartType::Manual);
        let off = Change::ServiceStart {
            service: service.to_owned(),
            start: StartType::Disabled,
        };
        let refused = Action::Refused(Refusal::Protected);
        assert_eq!(action(&engine, off), refused, "{service}");
    }
}

/// Windows starts what a service needs with it, and the undo stops only the one it started.
#[test]
fn a_start_isnt_said_to_be_undone_exactly() {
    let env = world();
    let engine = env.open();
    let undo = |change| engine.preview("Test", vec![change]).items()[0].undo.clone();
    assert_eq!(undo(service_run(false)), Undo::Exact);
    env.fake.alter_service("Boat", |s| s.running = false);
    assert_eq!(undo(service_run(true)), Undo::OnlyItself);
}

/// What another program set since is left until the person says that it may go.
#[test]
fn an_undo_asks_when_something_newer_is_there() {
    type Newer = fn(&FakeSystem);
    let cases: [(Change, Newer); 3] = [
        (start(StartType::Disabled), |f| {
            f.alter_service("Boat", |s| s.start = StartType::Manual);
        }),
        (delete(), |f| {
            f.put_task(TASK, false);
            f.alter_task(TASK, |t| t.copy.xml.push_str("<!-- newer -->"));
        }),
        (delete(), |f| f.put_task(TASK, false)),
    ];
    for (failed, (change, newer)) in cases.iter().flat_map(|c| [(false, c), (true, c)]) {
        let env = world();
        let before = env.fake.snapshot();
        let mut engine = match failed {
            false => made(&env, change),
            // Also of one that never reached the disk.
            true => {
                env.fake.fail(Op::FlushService, 0, no());
                env.fake.fail(Op::FlushTask, 0, no());
                let mut engine = env.open();
                assert_eq!(run(&mut engine, vec![change.clone()]).done, vec![]);
                engine
            }
        };
        newer(&env.fake);
        let theirs = env.fake.snapshot();
        let e = undo(&mut engine, false).expect_err("asks");
        assert!(matches!(e, UndoError::Drifted(_)), "{e}");
        assert_eq!(env.fake.snapshot(), theirs, "left as it is: {change:?}");
        // (The failure not used by this kind is still waiting.)
        if !failed {
            undo(&mut engine, true).expect("undone");
            assert_eq!(env.fake.snapshot(), before, "{change:?}");
        }
    }
}

/// Another program's step between the undo's last look and its call.
#[test]
fn a_task_made_again_in_that_very_moment_stays() {
    let env = world();
    let mut engine = made(&env, &delete());
    env.fake
        .before_op(Op::PutTaskBack, 0, |f| f.put_task(TASK, false));
    undo(&mut engine, false).expect_err("one is there");
    assert_eq!(env.fake.task(TASK), Some(false));
    assert_eq!(status(&engine), Status::Done, "it can still be put back");
}

/// A task that changed between the engine's last look and the call isn't deleted.
#[test]
fn a_task_changed_as_it_was_to_be_deleted_stays() {
    let env = world();
    let mut engine = env.open();
    env.fake.before_op(Op::DeleteTask, 0, |f| {
        f.alter_task(TASK, |t| t.copy.xml.push_str("<!-- newer -->"));
    });
    let report = run(&mut engine, vec![delete()]);
    assert_eq!(report.done, vec![]);
    assert_eq!(report.left, vec![(1, Left::Changed)]);
    assert_eq!(env.fake.task(TASK), Some(true));
}

/// A cut in the middle of a removal can leave a task that can't be read: with the person's word, the
/// whole one goes over it.
#[test]
fn a_task_removed_in_part_can_be_put_back() {
    let env = world();
    let before = env.fake.snapshot();
    env.fake.crash_before(Op::DeleteTask);
    dying(env.open(), |e| {
        run(e, vec![delete()]);
    });
    env.fake.break_task(TASK);
    let (mut engine, recovery) = env.reopen();
    assert!(matches!(recovery.found[..], [(1, 1, Found::Unknown(_))]));
    let e = undo(&mut engine, false).expect_err("asks");
    assert!(matches!(e, UndoError::Drifted(_)), "{e}");
    undo(&mut engine, true).expect("undone");
    assert_eq!(env.fake.snapshot(), before);
}

/// Stopped and then disabled; the undo sets the start type first, and can start it.
#[test]
fn a_service_switched_off_runs_again_after_the_undo() {
    let env = world();
    let before = env.fake.snapshot();
    let mut engine = env.open();
    let report = run(
        &mut engine,
        vec![service_run(false), start(StartType::Disabled)],
    );
    assert_eq!(report.done, vec![1, 2], "{report:?}");
    assert_eq!(env.fake.runs("Boat"), Some(false));
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{undo:?}");
    assert_eq!(env.fake.snapshot(), before);
}

/// Switched on and started in one batch, though it is disabled at the preview.
#[test]
fn a_disabled_service_is_switched_on_and_started() {
    let env = Env::new();
    env.fake.put_service("Boat", StartType::Disabled);
    let before = env.fake.snapshot();
    let mut engine = env.open();
    let report = run(
        &mut engine,
        vec![start(StartType::Manual), service_run(true)],
    );
    assert_eq!(report.done, vec![1, 2], "{report:?}");
    assert_eq!(env.fake.runs("Boat"), Some(true));
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{undo:?}");
    assert_eq!(env.fake.snapshot(), before);
}

/// That a service was stopped isn't on the disk. After Windows started again it runs as its start type
/// says, and the undo finds it as it was.
#[test]
fn a_stop_lasts_until_windows_starts_again() {
    let env = world();
    let before = env.fake.snapshot();
    drop(made(&env, &service_run(false)));
    env.fake.power_cut();
    assert_eq!(env.fake.runs("Boat"), Some(true));
    let mut engine = env.open();
    undo(&mut engine, false).expect("undone");
    assert_eq!(env.fake.snapshot(), before);
}

#[test]
fn what_may_not_be_changed_is_refused_in_the_preview() {
    let env = world();
    let engine = env.open();
    for (why, refusal) in [
        (Stays::Protected, Refusal::Protected),
        (Stays::Deleted, Refusal::BeingDeleted),
        (Stays::Driver, Refusal::Driver),
        (Stays::PerUser, Refusal::PerUser),
    ] {
        env.fake.alter_service("Boat", |s| s.stays = Some(why));
        for change in [start(StartType::Disabled), service_run(false)] {
            assert_eq!(action(&engine, change), Action::Refused(refusal.clone()));
        }
    }
    // Windows doesn't start without it.
    env.fake.put_service("RpcSs", StartType::Automatic);
    let core = Change::ServiceStart {
        service: "rpcss".to_owned(),
        start: StartType::Disabled,
    };
    assert_eq!(action(&engine, core), Action::Refused(Refusal::Protected));
    // A task whose rule keeps us out, and paths that aren't one task's.
    env.fake.alter_task(TASK, |t| t.writable = false);
    for change in [enabled(false), delete()] {
        let refused = Action::Refused(Refusal::NotWritable);
        assert_eq!(action(&engine, change), refused);
    }
    for (task, refusal) in [
        ("Update", Refusal::NotAbsolute),
        (r"\a\..\Update", Refusal::DotPart),
    ] {
        let task = task.to_owned();
        let change = Change::DeleteTask { task };
        assert_eq!(action(&engine, change), Action::Refused(refusal));
    }
}

#[test]
fn only_a_task_that_can_come_back_is_deleted() {
    let env = world();
    let engine = env.open();
    env.fake.alter_task(TASK, |t| t.comes_back = false);
    let refused = Action::Refused(Refusal::NoWayBack);
    assert_eq!(action(&engine, delete()), refused);
    assert_eq!(action(&engine, enabled(false)), Action::Apply);
    // Windows' own are switched, not deleted.
    let task = r"\Microsoft\Windows\Boats\Row".to_owned();
    env.fake.put_task(&task, true);
    let gone = Change::DeleteTask { task: task.clone() };
    assert_eq!(action(&engine, gone), Action::Refused(Refusal::WindowsTask));
    let off = Change::Task {
        task,
        enabled: false,
    };
    assert_eq!(action(&engine, off), Action::Apply);
}

#[test]
fn a_service_is_stopped_only_when_it_can_be_and_can_start_again() {
    let env = world();
    let engine = env.open();
    let stop = |f: fn(&mut crate::ServiceInfo)| {
        env.fake.put_service("Boat", StartType::Automatic);
        env.fake.alter_service("Boat", |s| s.running = true);
        env.fake.alter_service("Boat", f);
        action(&engine, service_run(false))
    };
    assert_eq!(stop(|_| {}), Action::Apply);
    let refused = Action::Refused;
    assert_eq!(stop(|s| s.between = true), refused(Refusal::Between));
    assert_eq!(
        stop(|s| s.stoppable = false),
        refused(Refusal::NotStoppable)
    );
    assert_eq!(
        stop(|s| s.start = StartType::Disabled),
        refused(Refusal::StartsNever)
    );
    assert_eq!(
        stop(|s| s.needed_by = vec!["Oar".to_owned()]),
        refused(Refusal::NeededRunning)
    );
    // Those that need it are stopped before it, in the same batch.
    env.fake.put_service("Oar", StartType::Manual);
    env.fake.alter_service("Oar", |s| s.running = true);
    let oar = Change::ServiceRun {
        service: "oar".to_owned(),
        run: false,
    };
    let preview = engine.preview("Test", vec![oar, service_run(false)]);
    assert_eq!(preview.to_apply().count(), 2);
    // Disabled first, it couldn't be started again by the undo.
    env.fake.alter_service("Boat", |s| s.needed_by.clear());
    let preview = engine.preview("Test", vec![start(StartType::Disabled), service_run(false)]);
    assert_eq!(preview.items()[1].action, refused(Refusal::StartsNever));
}

/// What came up since the preview is asked again right before the stop.
#[test]
fn a_service_that_others_need_by_now_isnt_stopped() {
    let env = world();
    let mut engine = env.open();
    let preview = engine.preview("Test", vec![service_run(false)]);
    env.fake
        .alter_service("Boat", |s| s.needed_by = vec!["Oar".to_owned()]);
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.left, vec![(1, Left::Changed)]);
    assert_eq!(env.fake.runs("Boat"), Some(true));
}

/// Off, then deleted, in two batches: the later one is undone first.
#[test]
fn two_changes_of_one_task_are_undone_in_their_order() {
    let env = world();
    let before = env.fake.snapshot();
    let mut engine = env.open();
    assert_eq!(run(&mut engine, vec![enabled(false)]).done, vec![1]);
    assert_eq!(run(&mut engine, vec![delete()]).done, vec![1]);
    let e = undo(&mut engine, false).expect_err("the later one stands");
    assert!(matches!(e, UndoError::Conflict { batch: 2, seq: 1 }), "{e}");
    let undone = engine.undo_since(std::time::UNIX_EPOCH, UndoOptions::default());
    assert_eq!(undone.undone, vec![(2, 1), (1, 1)], "{undone:?}");
    assert_eq!(env.fake.snapshot(), before);
}

/// The definition of a deleted task is only in the journal, and goes from there with the batch.
#[test]
fn a_deleted_tasks_definition_goes_when_it_is_cleared() {
    let env = world();
    let mut engine = env.open();
    let preview = engine
        .preview("Test", vec![delete()])
        .made_by(BatchKind::Tweak);
    engine.run(&preview, &mut yes).expect("batch runs");
    let told = |env: &Env| format!("{:?}", env.journal()).contains("RegistrationInfo");
    assert!(told(&env));
    env.fake.advance(std::time::Duration::from_secs(9));
    let now = engine.system().now();
    let purged = engine.purge(BatchKind::Tweak, now).expect("purge");
    assert_eq!((purged.purged, purged.still_told), (vec![(1, 1)], false));
    assert!(!told(&env));
}

/// The person's own engine changes neither.
#[test]
fn services_and_tasks_are_the_computers() {
    let env = world();
    let config = Config {
        side: Side::Person {
            places: Vec::new(),
            personal: Vec::new(),
        },
        ..env.config()
    };
    let engine = Engine::open(env.fake.clone(), config).expect("opens").0;
    for change in [
        start(StartType::Manual),
        service_run(false),
        enabled(false),
        delete(),
    ] {
        assert_eq!(action(&engine, change), Action::Refused(Refusal::NotTheirs));
    }
}
