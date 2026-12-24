//! Sessions on the engine's made-up Windows, their journal in a folder of the test: nothing of
//! this PC is changed.

use std::path::PathBuf;

use std::time::{Duration, Instant};

use mcl_changes::fake::{FakeSystem, Op};
use mcl_changes::{Engine, Outcome, RegKey, RegRoot, RegValue, SysError};

use super::door::{STARTUP_RECORDS, finish_one, made_up_config as config};
use super::*;

const LONG: Duration = Duration::from_secs(60);

fn run_key(root: RegRoot, key: &str) -> RegKey {
    RegKey::new(root, &format!(r"{STARTUP_RECORDS}\{key}"))
}

fn off(name: &str) -> Change {
    Change::SetValue {
        key: run_key(RegRoot::CurrentUser, "Run"),
        name: name.into(),
        value: RegValue {
            kind: RegValue::BINARY,
            data: vec![3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        },
    }
}

/// A session with a place of its own, over a made-up Windows `scene` has set up.
fn session(
    one: &'static One,
    dir: &std::path::Path,
    scene: impl FnOnce(&FakeSystem) + Send + 'static,
) -> Result<Session, Refused> {
    let config = config(dir);
    let make = move || {
        let system = FakeSystem::new();
        scene(&system);
        Ok((system, config))
    };
    Session::start(Act::SwitchStartup, None, one, make, || {})
}

/// The next news, waited for.
fn next(s: &mut Session) -> News {
    let until = Instant::now() + LONG;
    loop {
        if let Some(n) = s.look() {
            return n;
        }
        assert!(Instant::now() < until, "no news");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Nothing is there, before and after.
fn nothing() -> Watch {
    Arc::new(|_| Now::Gone)
}

fn agreed(to: u32) -> Agreed {
    (1..=to).map(|n| (n, Now::Gone)).collect()
}

fn previewed(s: &mut Session, changes: Vec<Change>) -> Preview {
    s.preview("Startup", BatchKind::Tweak, changes, Exclusions::default())
        .unwrap();
    match next(s) {
        News::Previewed(p) => *p,
        n => panic!("{n:?}"),
    }
}

#[test]
fn a_change_is_previewed_made_and_undone() {
    static T: One = One::new();
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(&T, dir.path(), |_| {}).unwrap();
    assert!(matches!(next(&mut s), News::Opened(_, b) if b.is_empty()));
    let preview = previewed(&mut s, vec![off("Example")]);
    assert_eq!(preview.to_apply().count(), 1, "{:?}", preview.lines());
    assert_eq!(preview.kind(), BatchKind::Tweak);
    s.run(preview, agreed(1), &nothing()).unwrap();
    let News::Ran(report, _, batches) = next(&mut s) else {
        panic!("not run");
    };
    assert_eq!(report.outcome, Outcome::Complete);
    assert!(
        report.restore_point.is_none(),
        "none without an administrator"
    );
    assert_eq!(batches.len(), 1);
    assert_eq!(standing(&batches[0]), [(1, off("Example"))]);
    s.undo(report.batch.unwrap(), agreed(1), &nothing())
        .unwrap();
    let News::Undone(undo, batches) = next(&mut s) else {
        panic!("not undone");
    };
    assert_eq!(undo, [(1, Undid::Gone)], "nothing() has no entry");
    assert!(matches!(batches[0].steps[&1].status, Status::Undone));
}

/// Only a startup entry's record in the account's own registry passes.
#[test]
fn no_other_change_passes() {
    static T: One = One::new();
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(&T, dir.path(), |_| {}).unwrap();
    next(&mut s);
    let value = |key: RegKey| Change::SetValue {
        key,
        name: "x".into(),
        value: RegValue::dword(1),
    };
    let file = PathBuf::from(r"C:\Users\someone\a.txt");
    let run = r"Software\Microsoft\Windows\CurrentVersion\Run";
    for change in [
        value(run_key(RegRoot::LocalMachine, "Run")),
        value(run_key(RegRoot::CurrentUser, r"Run\Deeper")),
        value(run_key(RegRoot::CurrentUser, "Other")),
        // The computer's 32-bit entries have theirs there; no entry of the account does.
        value(run_key(RegRoot::CurrentUser, "Run32")),
        value(RegKey::new(RegRoot::CurrentUser, STARTUP_RECORDS)),
        value(RegKey::new(RegRoot::CurrentUser, run)),
        Change::DeleteKey {
            key: run_key(RegRoot::CurrentUser, "Run"),
        },
        Change::Clean {
            path: file.clone(),
            root: PathBuf::from(r"C:\Users\someone"),
        },
        Change::Remove {
            path: file.clone(),
            root: None,
        },
        Change::RemoveEmptyFolder {
            path: file,
            root: None,
        },
    ] {
        assert!(!Act::SwitchStartup.allows(&change), "{change:?}");
        let all = vec![off("Example"), change];
        let r = s.preview("x", BatchKind::Tweak, all, Exclusions::default());
        assert_eq!(r, Err(Refused::NotAllowed));
    }
    let delete = Change::DeleteValue {
        key: run_key(RegRoot::CurrentUser, "startupfolder"),
        name: "a.lnk".into(),
    };
    assert!(
        Act::SwitchStartup.allows(&delete),
        "keys are compared as Windows does"
    );
}

/// A batch another program wrote into the journal, or a later Mister Cleaner made, isn't undone.
#[test]
fn an_undo_of_another_kind_of_change_is_refused() {
    static T: One = One::new();
    let dir = tempfile::tempdir().unwrap();
    let foreign = RegKey::new(RegRoot::CurrentUser, r"Software\Example");
    {
        let (mut engine, _) = Engine::open(FakeSystem::new(), config(dir.path())).unwrap();
        let change = Change::SetValue {
            key: foreign,
            name: "x".into(),
            value: RegValue::dword(1),
        };
        let preview = engine.preview("Foreign", vec![change]);
        engine.run(&preview, &mut |_: &SysError| true).unwrap();
    }
    let mut s = session(&T, dir.path(), |_| {}).unwrap();
    let News::Opened(_, batches) = next(&mut s) else {
        panic!("not opened");
    };
    assert!(batches.is_empty(), "it isn't shown either: {batches:?}");
    s.undo(1, agreed(1), &nothing()).unwrap();
    assert!(matches!(next(&mut s), News::Failed(Failure::Other(_))));
}

#[test]
fn a_raised_process_never_opens_it() {
    static T: One = One::new();
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(&T, dir.path(), |w| w.raise()).unwrap();
    assert!(matches!(next(&mut s), News::Failed(Failure::Raised)));
    assert!(matches!(next(&mut s), News::Ended));
    assert!(s.look().is_none());
    assert!(
        !dir.path().join("changes").exists(),
        "nothing was made there"
    );
}

#[test]
fn one_session_at_a_time_and_the_next_once_it_ended() {
    static T: One = One::new();
    let dir = tempfile::tempdir().unwrap();
    let mut first = session(&T, dir.path(), |_| {}).unwrap();
    assert!(matches!(next(&mut first), News::Opened(..)));
    let busy = session(&T, dir.path(), |_| {});
    assert_eq!(busy.err(), Some(Refused::Busy));
    drop(first);
    // It ends by itself, a moment later.
    let until = Instant::now() + LONG;
    let mut second = loop {
        match session(&T, dir.path(), |_| {}) {
            Ok(second) => break second,
            Err(why) => assert_eq!(why, Refused::Busy),
        }
        assert!(Instant::now() < until, "the first one never ended");
        std::thread::sleep(Duration::from_millis(1));
    };
    assert!(matches!(next(&mut second), News::Opened(..)));
}

/// The window is closed while the page still has its session, with a question open: nothing is
/// waited for, and nothing gets the place after it.
#[test]
fn a_session_without_an_order_ends_as_mister_cleaner_does() {
    static T: One = One::new();
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(&T, dir.path(), |_| {}).unwrap();
    next(&mut s);
    let _preview = previewed(&mut s, vec![off("Example")]);
    // Kept by the page: only a hang reaches the limit.
    assert!(finish_one(&T, LONG), "it waited for a session nobody uses");
    assert!(matches!(next(&mut s), News::Ended));
    let after = session(&T, dir.path(), |_| {});
    assert_eq!(after.err(), Some(Refused::Ending));
}

/// Windows ends the session while a change is made. It only asks at first, and nothing is stopped by
/// that: another program may refuse. When it does end, the change at work is made, and none after it.
#[cfg(windows)]
#[test]
fn a_change_at_work_stops_when_the_session_ends_and_not_at_the_question() {
    use crate::win32::SessionEnd;
    static T: One = One::new();
    let ended = |said| session_ends(said, |limit| finish_one(&T, limit));
    let dir = tempfile::tempdir().unwrap();
    let (at_it, seen) = mpsc::channel();
    let (go, wait) = mpsc::channel::<()>();
    let mut s = session(&T, dir.path(), move |w| {
        w.before_op(Op::SetValue, 1, move |_| {
            at_it.send(()).unwrap();
            wait.recv_timeout(LONG).unwrap();
        });
    })
    .unwrap();
    next(&mut s);
    ended(SessionEnd::Asked);
    ended(SessionEnd::CalledOff);
    let all = ["One", "Two", "Three", "Four"].map(off).to_vec();
    let preview = previewed(&mut s, all);
    s.run(preview, agreed(4), &nothing()).unwrap();
    seen.recv_timeout(LONG).unwrap();
    let begun = Instant::now();
    std::thread::scope(|all| {
        all.spawn(|| ended(SessionEnd::Now));
        // Asked to stop by then: it is at the second one.
        std::thread::sleep(Duration::from_millis(300));
        go.send(()).unwrap();
    });
    assert!(begun.elapsed() < AT_THE_END, "it waited to the end");
    let News::Ran(report, ..) = next(&mut s) else {
        panic!("not run");
    };
    assert_eq!(report.done, [1, 2], "{report:?}");
    assert_eq!(report.outcome, Outcome::Stopped);
}

/// The settings are saved after it, with the time that is left: they are told second.
#[test]
fn what_is_at_work_is_told_of_the_sessions_end_before_the_settings() {
    let app = include_str!("../lib.rs");
    let ours = app.find("own_changes::finish_at_session_end();");
    let settings = app.find("prefs.save_at_session_end();");
    assert!(ours.expect("nobody tells it") < settings.expect("nobody saves"));
}

/// Another Mister Cleaner has the journal: said as that.
#[test]
fn a_journal_in_use_is_told_as_that() {
    static T: One = One::new();
    let dir = tempfile::tempdir().unwrap();
    let (_other, _) = Engine::open(FakeSystem::new(), config(dir.path())).unwrap();
    let mut s = session(&T, dir.path(), |_| {}).unwrap();
    assert!(matches!(next(&mut s), News::Failed(Failure::InUse)));
}

/// The page is closed while a change is made: it is finished and journalled, the one after it
/// isn't made, and the next session shows it.
#[test]
fn a_closed_page_leaves_a_finished_change_and_a_whole_journal() {
    static T: One = One::new();
    let dir = tempfile::tempdir().unwrap();
    let (at_it, seen) = mpsc::channel();
    let (go, wait) = mpsc::channel::<()>();
    let mut s = session(&T, dir.path(), move |w| {
        w.before_op(Op::SetValue, 0, move |_| {
            at_it.send(()).unwrap();
            wait.recv_timeout(LONG).unwrap();
        });
    })
    .unwrap();
    next(&mut s);
    let preview = previewed(&mut s, vec![off("One"), off("Two")]);
    s.run(preview, agreed(2), &nothing()).unwrap();
    seen.recv_timeout(LONG).unwrap();
    drop(s);
    assert!(!finish_one(&T, Duration::from_millis(50)), "still at it");
    go.send(()).unwrap();
    assert!(finish_one(&T, LONG));
    // The next start has a place of its own.
    static NEXT: One = One::new();
    let mut s = session(&NEXT, dir.path(), |_| {}).unwrap();
    let News::Opened(recovery, batches) = next(&mut s) else {
        panic!("not opened");
    };
    assert!(recovery.found.is_empty(), "nothing was cut: {recovery:?}");
    assert_eq!(batches.len(), 1);
    let done = |seq: u32| {
        let step = batches[0].steps.get(&seq);
        step.is_some_and(|s| matches!(s.status, Status::Done))
    };
    assert!(done(1), "{batches:?}");
    assert!(!done(2), "{batches:?}");
}

/// A change nobody agreed to isn't made: one that wasn't looked at counts as changed.
#[test]
fn what_nobody_looked_at_isnt_made_or_undone() {
    static T: One = One::new();
    let dir = tempfile::tempdir().unwrap();
    let mut s = session(&T, dir.path(), |_| {}).unwrap();
    next(&mut s);
    let preview = previewed(&mut s, vec![off("One"), off("Two")]);
    s.run(preview, agreed(1), &nothing()).unwrap();
    assert!(matches!(next(&mut s), News::Stale(n) if n == [(2, Now::Gone)]));
    let preview = previewed(&mut s, vec![off("One")]);
    s.run(preview, agreed(1), &nothing()).unwrap();
    let News::Ran(report, _, batches) = next(&mut s) else {
        panic!("not run");
    };
    assert_eq!(batches.len(), 1, "nothing was made before");
    let unread: Watch = Arc::new(|_| Now::Unread);
    s.undo(report.batch.unwrap(), vec![(1, Now::Unread)], &unread)
        .unwrap();
    let News::Undone(undo, _) = next(&mut s) else {
        panic!("not answered");
    };
    assert_eq!(undo, [(1, Undid::Stale(Now::Unread))]);
}
