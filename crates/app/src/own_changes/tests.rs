//! Sessions on the engine's made-up Windows, their journal in a folder of the test: nothing of
//! this PC is changed.

use std::path::PathBuf;

use mcl_changes::fake::{FakeSystem, Op};
use mcl_changes::{Outcome, RegKey, RegValue};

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

fn config(dir: &std::path::Path) -> Config {
    Config {
        side: Side::Person {
            places: Vec::new(),
            personal: Vec::new(),
        },
        dir: dir.join("changes"),
        protected_paths: Vec::new(),
        protected_keys: Vec::new(),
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
    Session::start(one, make, || {})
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
        assert!(!allowed(&change), "{change:?}");
        let all = vec![off("Example"), change];
        let r = s.preview("x", BatchKind::Tweak, all, Exclusions::default());
        assert_eq!(r, Err(Refused::NotAllowed));
    }
    let delete = Change::DeleteValue {
        key: run_key(RegRoot::CurrentUser, "startupfolder"),
        name: "a.lnk".into(),
    };
    assert!(allowed(&delete), "keys are compared as Windows does");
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
    s.undo(batches[0].id, agreed(1), &nothing()).unwrap();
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
    assert!(finish_one(&T, LONG));
    let mut second = session(&T, dir.path(), |_| {}).unwrap();
    assert!(matches!(next(&mut second), News::Opened(..)));
}

/// The window is closed while the page still has its session, with a question open: nothing is
/// waited for, and what comes after finds the place free.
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
    assert!(session(&T, dir.path(), |_| {}).is_ok());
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
    let mut s = session(&T, dir.path(), |_| {}).unwrap();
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
    assert!(matches!(next(&mut s), News::Stale(n) if n == [2]));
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
    assert_eq!(undo, [(1, Undid::Stale)]);
}

/// The door: a release has none, and a test build opens only when asked to, in a test machine.
#[test]
fn it_opens_only_where_a_real_switch_is_allowed() {
    for (built, asked, machine, opens) in [
        (true, true, true, true),
        (true, true, false, false),
        (true, false, true, false),
        (false, true, true, false),
    ] {
        let why = closed_for(built, || asked, || machine);
        assert_eq!(why.is_none(), opens, "{built} {asked} {machine}: {why:?}");
    }
}
