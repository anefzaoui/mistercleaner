//! The search's thread, saving, and the act that is off, all with a made-up disk.

use super::*;
use mcl_duplicates::rules::Ignore;
use mcl_duplicates::{Choice, Match};

fn settings() -> Settings {
    Settings {
        by: Match::default(),
        ignore: Ignore::default(),
        include: demo::folders(),
        exclude: Vec::new(),
    }
}

fn wait(run: &Running) -> Ended {
    run.end.recv().unwrap()
}

#[test]
fn a_search_runs_on_its_thread_and_tells_how_it_went() {
    let run = Running::start(|tell| search(&demo::disk(), &settings(), &[], tell), || {});
    let run = run.unwrap();
    let Ended::Found(found) = wait(&run) else {
        panic!("it found nothing out")
    };
    assert_eq!(found.groups.len(), 4);
    assert!(!found.cancelled);
    assert!(run.progress().files > 0);
}

/// Cancelled, it stops at the next thing it tells, and says so.
#[test]
fn a_cancelled_search_stops() {
    let (go, wait_for) = channel();
    let run = Running::start(
        move |tell| {
            wait_for.recv().unwrap();
            search(&demo::disk(), &settings(), &[], tell)
        },
        || {},
    );
    let run = run.unwrap();
    run.cancel();
    assert!(run.is_stopping());
    go.send(()).unwrap();
    let Ended::Found(found) = wait(&run) else {
        panic!("a cancelled search tells what it has")
    };
    assert!(found.cancelled);
    assert_eq!(found.groups.len(), 0);
}

#[test]
fn a_page_that_is_gone_stops_its_search() {
    let run = Running::start(|_| Ok(Found::default()), || {}).unwrap();
    let cancel = run.cancel.clone();
    drop(run);
    assert!(cancel.load(Ordering::Relaxed));
}

#[test]
fn a_fault_is_a_failed_search() {
    let run = Running::start(|_| panic!("made up"), || {}).unwrap();
    assert_eq!(wait(&run), Ended::Failed);
}

#[test]
fn saving_never_writes_over_a_file() {
    let tmp = tempfile::tempdir().unwrap();
    let first = save(tmp.path(), "one").unwrap();
    let second = save(tmp.path(), "two").unwrap();
    assert_ne!(first, second);
    assert_eq!(std::fs::read(&first).unwrap(), b"\xEF\xBB\xBFone");
    assert_eq!(std::fs::read(&second).unwrap(), b"\xEF\xBB\xBFtwo");
    assert!(save(&tmp.path().join("missing"), "x").is_err());
}

#[test]
fn a_list_is_saved_on_its_own_thread() {
    let tmp = tempfile::tempdir().unwrap();
    let saving = Saving::start(tmp.path().to_path_buf(), || "list".into(), || {}).unwrap();
    let path = saving.0.recv().unwrap().expect("a file");
    assert!(std::fs::read(path).unwrap().ends_with(b"list"));
    let missing = tmp.path().join("missing");
    let saving = Saving::start(missing, || "list".into(), || {}).unwrap();
    assert_eq!(saving.0.recv().unwrap(), None);
}

fn plan() -> Plan {
    let found = search(&demo::disk(), &settings(), &[], &mut |_| true).unwrap();
    let mut choice = Choice::default();
    let ticked = choice.tick(&found.groups, &[(0, 0), (1, 1)]);
    assert_eq!(ticked.done, 2);
    choice.plan(&found.groups).unwrap()
}

#[test]
fn the_question_names_what_goes_and_what_stays() {
    let plan = plan();
    let (title, words, button) = question(&plan, |b| format!("{b} bytes"));
    assert_eq!(title, "Delete 2 duplicate files?");
    assert_eq!(button, "Delete 2 files");
    assert!(words[0].contains(&format!("{} bytes", plan.bytes())));
    for (go, stay) in plan.lines() {
        let line = format!("{} (stays: {})", go.path.display(), stay.path.display());
        assert!(words.contains(&line), "{line} in {words:?}");
    }
}

/// Off: asked for all the same, nothing is opened, held or handed to the engine.
#[test]
fn deleting_is_refused_while_it_is_off() {
    use mcl_changes::fake::FakeSystem;
    use mcl_changes::{Config, Engine, RunProgress, Side, SysError};
    const { assert!(!crate::abilities::DELETE_DUPLICATES) };
    let tmp = tempfile::tempdir().unwrap();
    let windows = FakeSystem::new();
    windows.put_dir(tmp.path());
    let config = Config {
        side: Side::Windows,
        dir: tmp.path().join("changes"),
        protected_paths: Vec::new(),
        protected_keys: Vec::new(),
    };
    let (mut engine, _) = Engine::open(windows, config).unwrap();
    let disk = demo::disk();
    let done = delete(
        &mut engine,
        &plan(),
        &disk,
        &mut |_: &SysError| panic!("nothing to ask"),
        &RunProgress::default(),
        &mut |_| panic!("nothing to tell"),
    );
    assert!(matches!(done, Err(Off)));
    assert_eq!(disk.opened(), Vec::<PathBuf>::new());
}
