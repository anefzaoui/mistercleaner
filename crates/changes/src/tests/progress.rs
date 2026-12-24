//! A batch's progress and its Cancel.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::*;
use crate::fake::Op;
use crate::journal::{End, RestorePointRecord};
use crate::{
    BatchReport, CancelledPoint, ErrorKind, Outcome, RegValue, RunProgress, RunStage, SysError,
    WITHOUT_POINT,
};

fn task() -> Change {
    Change::Task {
        task: r"\T".to_owned(),
        enabled: false,
    }
}

/// A batch of one task, its progress given to `set` first; nobody may be asked anything.
fn run(env: &Env, set: impl FnOnce(&Arc<RunProgress>)) -> (BatchReport, Arc<RunProgress>) {
    env.fake.put_task(r"\T", true);
    let mut engine = env.open();
    let preview = engine.preview("Test", vec![task()]);
    let progress = RunProgress::new();
    set(&progress);
    let report = engine
        .run_with_progress(
            &preview,
            &mut |e: &SysError| -> bool { panic!("asked about {e}") },
            &progress,
        )
        .expect("runs");
    (report, progress)
}

/// A batch cancelled while its restore point is made changes nothing, whatever became of the
/// point; the report and the journal (read again after a restart) say what.
#[test]
fn a_cancelled_batch_changes_nothing_and_says_what_became_of_its_point() {
    for point in [
        CancelledPoint::NotAsked,
        CancelledPoint::NotMade,
        CancelledPoint::BeingMade { sequence: None },
        CancelledPoint::BeingMade { sequence: Some(7) },
        CancelledPoint::Unknown { sequence: None },
        CancelledPoint::Unknown { sequence: Some(7) },
    ] {
        let env = Env::new();
        env.fake.cancelled_point(point);
        let (report, _) = run(&env, |progress| {
            let progress = progress.clone();
            env.fake.before_op(Op::RestorePoint, 0, move |_| {
                assert!(progress.cancel());
            });
        });
        assert_eq!(report.outcome, Outcome::Cancelled, "{point:?}");
        assert!(report.done.is_empty() && report.skipped.is_empty());
        assert!(env.fake.ops().is_empty(), "{point:?}");
        assert_eq!(env.fake.task(r"\T"), Some(true));
        let said = Some(RestorePointRecord::Cancelled { point });
        assert_eq!(report.restore_point, said);
        let engine = env.open();
        let batch = engine.batch(report.batch.unwrap()).expect("journalled");
        assert_eq!(batch.restore_point, said);
        assert_eq!(batch.end, Some(End::Cancelled));
        assert!(batch.steps.is_empty());
    }
}

/// Cancelled as the point is made: the point is there, and nothing is changed all the same.
#[test]
fn a_cancel_as_the_point_is_made_still_changes_nothing() {
    let env = Env::new();
    let (report, _) = run(&env, |progress| {
        let progress = progress.clone();
        env.fake.after_op(Op::RestorePoint, 0, move |_| {
            assert!(progress.cancel());
        });
    });
    assert_eq!(report.outcome, Outcome::Cancelled);
    assert_eq!(
        report.restore_point,
        Some(RestorePointRecord::Cancelled {
            point: CancelledPoint::Made { sequence: 1 }
        })
    );
    assert_eq!(env.fake.ops(), vec![Op::RestorePoint]);
    assert_eq!(env.fake.restore_points().len(), 1);
    assert_eq!(env.fake.task(r"\T"), Some(true));
}

/// Cancel pressed while the person is asked whether to go on without a restore point: a yes that
/// follows changes nothing.
#[test]
fn a_cancel_while_the_question_is_open_outweighs_a_yes() {
    let env = Env::new();
    env.fake.put_task(r"\T", true);
    env.fake.fail(
        Op::RestorePoint,
        0,
        SysError::new(ErrorKind::Other, "it failed"),
    );
    let mut engine = env.open();
    let preview = engine.preview("Test", vec![task()]);
    let progress = RunProgress::new();
    let mut asked = 0;
    let report = engine
        .run_with_progress(
            &preview,
            &mut |_: &SysError| -> bool {
                asked += 1;
                assert!(progress.can_cancel() && progress.cancel());
                true
            },
            &progress,
        )
        .expect("runs");
    assert_eq!(asked, 1);
    assert_eq!(report.outcome, Outcome::Cancelled);
    assert!(report.done.is_empty() && report.skipped.is_empty());
    assert!(env.fake.ops().is_empty(), "{:?}", env.fake.ops());
    assert_eq!(env.fake.task(r"\T"), Some(true));
    drop(engine);
    let engine = env.open();
    let batch = engine.batch(report.batch.unwrap()).expect("journalled");
    assert_eq!(batch.end, Some(End::Cancelled));
    assert!(batch.steps.is_empty());
}

/// A restore point that failed for its own reasons as the batch was cancelled: nobody is asked
/// whether to go on, and nothing is changed.
#[test]
fn a_cancel_beside_a_failure_asks_nobody() {
    // System Restore off: none was made. Another error may have come once one was begun.
    for (kind, point) in [
        (ErrorKind::Disabled, CancelledPoint::NotMade),
        // An earlier point in the way: Windows wasn't asked.
        (ErrorKind::InUse, CancelledPoint::NotAsked),
        (ErrorKind::Other, CancelledPoint::Unknown { sequence: None }),
    ] {
        let env = Env::new();
        let (report, _) = run(&env, |progress| {
            let progress = progress.clone();
            env.fake.before_op(Op::RestorePoint, 0, move |_| {
                progress.cancel();
            });
            env.fake
                .fail(Op::RestorePoint, 0, SysError::new(kind, "it failed"));
        });
        assert_eq!(report.outcome, Outcome::Cancelled);
        assert_eq!(
            report.restore_point,
            Some(RestorePointRecord::Cancelled { point })
        );
        assert!(env.fake.ops().is_empty());
    }
}

/// Once the changes start, Cancel is refused and says so: the batch is made whole.
#[test]
fn a_cancel_after_the_changes_started_is_refused() {
    let env = Env::new();
    let seen = Arc::new(Mutex::new(None));
    let (report, progress) = run(&env, |progress| {
        assert!(progress.can_cancel());
        let (progress, seen) = (progress.clone(), seen.clone());
        env.fake.before_op(Op::SetTask, 0, move |_| {
            *seen.lock().unwrap() =
                Some((progress.stage(), progress.can_cancel(), progress.cancel()));
        });
    });
    assert_eq!(
        *seen.lock().unwrap(),
        Some((RunStage::Changing, false, false))
    );
    assert_eq!(report.outcome, Outcome::Complete);
    assert!(!progress.is_cancelled());
    assert_eq!(env.fake.task(r"\T"), Some(false));
}

/// The stage never loses a Cancel, and a Cancel never hides the stage.
#[test]
fn a_cancel_and_the_stage_keep_each_other() {
    let progress = RunProgress::new();
    assert_eq!(progress.stage(), RunStage::Asking);
    assert!(progress.cancel());
    for stage in [RunStage::Making, RunStage::Listing] {
        progress.at(stage);
        assert_eq!(progress.stage(), stage);
        assert!(progress.is_cancelled() && !progress.can_cancel());
    }
    // Pressed twice, it is still cancelled.
    assert!(progress.cancel());
}

/// A pause ends soon after a Cancel from another thread, and lasts its time without one.
#[test]
fn a_pause_ends_when_cancelled() {
    let progress = RunProgress::new();
    let started = Instant::now();
    progress.pause(Duration::from_millis(120));
    assert!(started.elapsed() >= Duration::from_millis(120));
    let presser = std::thread::spawn({
        let progress = progress.clone();
        move || progress.cancel()
    });
    // Without the Cancel this would outlast any test run.
    progress.pause(Duration::from_secs(3600));
    assert!(presser.join().unwrap() && progress.is_cancelled());
}

/// Every answer reads as a sentence that claims no more than it knows.
#[test]
fn what_became_of_a_point_is_said_in_words() {
    let said = |p: CancelledPoint| p.to_string();
    assert_eq!(
        said(CancelledPoint::NotAsked),
        "no restore point was asked for"
    );
    assert_eq!(
        said(CancelledPoint::BeingMade { sequence: Some(7) }),
        "Windows was still making the restore point (number 7); once it is finished, Mister \
         Cleaner tries to remove it, unless an older one was lost to it"
    );
    assert_eq!(
        said(CancelledPoint::Made { sequence: 7 }),
        "the restore point was made (number 7) and stays"
    );
    assert!(said(CancelledPoint::Unknown { sequence: None }).contains("isn't known"));
}

/// A page's engine works on a thread of its own, while the page (here: the test) still sees the
/// same system.
#[test]
fn an_engine_works_on_another_thread_against_the_same_made_up_system() {
    let env = Env::new();
    let key = hkcu(r"Software\App");
    env.fake.put_value(&key, "v", RegValue::sz("before"));
    let mut engine = env.open();
    let other = key.clone();
    env.fake.after_op(Op::DeleteValue, 0, move |f| {
        f.put_value(&other, "seen", RegValue::sz("after"));
    });
    let gone = Change::DeleteValue {
        key: key.clone(),
        name: "v".to_owned(),
    };
    let report = std::thread::spawn(move || super::run(&mut engine, vec![gone]))
        .join()
        .expect("the thread ends");
    assert_eq!(report.done.len(), 1, "{report:?}");
    let value = |name| env.fake.value(&key, name);
    assert_eq!(value("v"), None);
    assert_eq!(value("seen"), Some(RegValue::sz("after")));
}

/// The page looks at files while its engine moves them away.
#[test]
fn files_can_be_looked_at_while_an_engine_on_another_thread_moves_them() {
    let env = Env::new();
    let files: Vec<PathBuf> = (0..40).map(|n| p(&format!(r"D:\Cache\{n}.tmp"))).collect();
    env.fake.put_dir(&p(r"D:\Cache"));
    for f in &files {
        env.fake.put_file(f, 10);
    }
    let mut engine = env.open();
    let away = files
        .iter()
        .map(|f| Change::Remove {
            path: f.clone(),
            root: None,
        })
        .collect();
    let work = std::thread::spawn(move || super::run(&mut engine, away));
    for _ in 0..200 {
        for f in &files {
            if let Some(info) = env.fake.file(f) {
                assert_eq!(info.size, 10);
            }
            env.fake.security(f);
        }
    }
    let report = work.join().expect("the thread ends");
    assert_eq!(report.done.len(), files.len(), "{report:?}");
    assert!(files.iter().all(|f| env.fake.file(f).is_none()));
}

/// The person went on without a restore point: Windows isn't asked for one, nobody is asked anything,
/// the change is made, and the journal says why there is none.
#[test]
fn a_batch_without_a_restore_point_asks_windows_for_none() {
    let env = Env::new();
    env.fake.put_task(r"\T", true);
    let mut engine = env.open();
    let preview = engine.preview("Test", vec![task()]);
    let run = |engine: &mut Engine<FakeSystem>, progress: &RunProgress| {
        engine
            .run_with_progress(
                &preview,
                &mut |e: &SysError| -> bool { panic!("asked about {e}") },
                progress,
            )
            .expect("runs")
    };
    // The point took too long: that batch is cancelled, and the same preview run anew.
    let slow = RunProgress::new();
    assert!(slow.cancel());
    assert_eq!(run(&mut engine, &slow).outcome, Outcome::Cancelled);
    assert_eq!(env.fake.task(r"\T"), Some(true));
    let before = env.fake.restore_points().len();

    let report = run(&mut engine, &RunProgress::without_restore_point());
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(env.fake.task(r"\T"), Some(false));
    assert_eq!(env.fake.restore_points().len(), before);
    let said = Some(RestorePointRecord::Failed {
        error: WITHOUT_POINT.to_owned(),
        continued: true,
    });
    assert_eq!(report.restore_point, said);
    drop(engine);
    let batch = report.batch.unwrap();
    assert_eq!(env.open().batch(batch).unwrap().restore_point, said);
}

/// It can still be cancelled before its changes start.
#[test]
fn a_batch_without_a_restore_point_can_be_cancelled() {
    let env = Env::new();
    env.fake.put_task(r"\T", true);
    let mut engine = env.open();
    let preview = engine.preview("Test", vec![task()]);
    let progress = RunProgress::without_restore_point();
    assert!(progress.cancel());
    let report = engine
        .run_with_progress(&preview, &mut |_: &SysError| -> bool { true }, &progress)
        .expect("runs");
    assert_eq!(report.outcome, Outcome::Cancelled);
    assert_eq!(env.fake.task(r"\T"), Some(true));
}
