//! A plan carried out by the change engine on made-up systems: the one with the files' bytes
//! ([`FakeDisk`]) and the engine's own ([`FakeSystem`]), with the same files on both. Only the
//! engine's journal is a real file, in a temporary folder.

use mcl_changes::fake::{FakeSystem, Op};
use mcl_changes::{Config, Engine, Left, RunProgress, Side, SysError, System, UndoOptions};
use tempfile::TempDir;

use super::*;
use crate::choice::{Choice, Plan};
use crate::remove::{Removed, Why, remove};

struct World {
    disk: FakeDisk,
    windows: FakeSystem,
    engine: Engine<FakeSystem>,
    found: Found,
    // The engine's folder goes last.
    _tmp: TempDir,
}

const ALL: [&str; 3] = [r"D:\Docs\a", r"D:\Docs\b", r"D:\Docs\c"];

/// Three equal files, found by a search.
fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let windows = FakeSystem::new();
    windows.put_dir(tmp.path());
    let temp = tmp.path().parent().unwrap_or(tmp.path());
    windows.set_volume(temp, FakeSystem::drive('D'));
    windows.put_dir(Path::new(r"D:\Docs"));
    let mut disk = FakeDisk::new();
    for path in ALL {
        disk = disk.file(path, "12345");
        windows.put_file(Path::new(path), 5);
    }
    let config = Config {
        side: Side::Windows,
        dir: tmp.path().join("changes"),
        protected_paths: vec![tmp.path().to_owned()],
        protected_keys: Vec::new(),
    };
    let (engine, _) = Engine::open(windows.clone(), config).unwrap();
    let found = find(&disk, &by_content(&[r"D:\Docs"]));
    World {
        disk,
        windows,
        engine,
        found,
        _tmp: tmp,
    }
}

impl World {
    fn plan(&self, files: &[usize]) -> Plan {
        let mut c = Choice::default();
        let files: Vec<_> = files.iter().map(|f| (0, *f)).collect();
        assert_eq!(c.tick(&self.found.groups, &files).done, files.len());
        c.plan(&self.found.groups).unwrap()
    }

    fn remove(&mut self, plan: &Plan) -> Removed {
        self.remove_until(plan, &mut |_| true)
    }

    fn remove_until(&mut self, plan: &Plan, tell: &mut dyn FnMut(u64) -> bool) -> Removed {
        let mut yes = |_: &SysError| true;
        let progress = RunProgress::default();
        remove(
            &mut self.engine,
            plan,
            &self.disk,
            &mut yes,
            &progress,
            tell,
        )
        .unwrap()
    }

    /// The files the engine's system still has.
    fn there(&self) -> Vec<&'static str> {
        let there = |p: &&str| self.windows.path_info(Path::new(p)).unwrap().is_some();
        ALL.into_iter().filter(there).collect()
    }
}

fn whys(r: &Removed) -> Vec<(&str, Why)> {
    let one = |s: &'_ (crate::Twin, Why)| s.1;
    r.stayed
        .iter()
        .map(|s| (s.0.path.to_str().unwrap(), one(s)))
        .collect()
}

#[test]
fn ticked_files_go_and_the_undo_brings_them_back() {
    let mut w = world();
    let before = w.windows.snapshot();
    let plan = w.plan(&[0, 2]);
    let r = w.remove(&plan);
    assert_eq!((r.gone.len(), r.stayed.len()), (2, 0), "{r:?}");
    assert_eq!(w.there(), [ALL[1]]);
    let batch = r.report.unwrap().batch.unwrap();
    let undone = w.engine.undo_batch(batch, UndoOptions::default());
    assert!(undone.failed.is_empty(), "{undone:?}");
    assert_eq!(w.there(), ALL);
    let paths = |s: &str| s.matches(r"d:\docs").count();
    assert_eq!(paths(&w.windows.snapshot()), paths(&before));
}

/// The file that stays can't be written or deleted while the others go, and can be after.
#[test]
fn the_file_that_stays_is_held_until_the_act_is_over() {
    let mut w = world();
    let disk = w.disk.clone();
    let seen = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ran = seen.clone();
    w.windows.before_op(Op::Move, 0, move |_| {
        assert!(disk.is_held(ALL[1]));
        assert!(!disk.delete(ALL[1]) && !disk.write(ALL[1], "other"));
        ran.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    let plan = w.plan(&[0]);
    let r = w.remove(&plan);
    assert_eq!(r.gone.len(), 1, "{r:?}");
    assert!(seen.load(std::sync::atomic::Ordering::SeqCst));
    assert!(!w.disk.is_held(ALL[1]));
    assert!(w.disk.write(ALL[1], "other"));
}

/// The ones to stay changed or vanished since the search: another that stays stands in, and with
/// none left nothing goes.
#[test]
fn without_a_file_that_stays_nothing_goes() {
    type Act = fn(&FakeDisk, &str);
    let acts: [(&str, Act); 4] = [
        ("deleted", |d, p| assert!(d.delete(p))),
        ("written", |d, p| assert!(d.write(p, "12345"))),
        ("other bytes, same time", |d, p| d.write_unseen(p, "12346")),
        ("locked", |d, p| drop(d.clone().closed(p, Fail::InUse))),
    ];
    for (what, act) in acts {
        let mut w = world();
        act(&w.disk, ALL[1]);
        act(&w.disk, ALL[2]);
        let plan = w.plan(&[0]);
        let r = w.remove(&plan);
        assert!(r.gone.is_empty() && r.report.is_none(), "{what}: {r:?}");
        assert_eq!(r.stayed.len(), 1, "{what}");
        assert_eq!(w.there(), ALL, "{what}");
    }
    let mut w = world();
    assert!(w.disk.delete(ALL[1]));
    let plan = w.plan(&[0]);
    assert_eq!(w.remove(&plan).gone.len(), 1, "c still stays");
}

#[test]
fn a_file_that_changed_since_the_search_stays() {
    let mut w = world();
    assert!(w.disk.write(ALL[0], "12345"), "its time is another");
    w.disk.write_unseen(ALL[2], "12346");
    let plan = w.plan(&[0, 2]);
    let r = w.remove(&plan);
    assert_eq!(whys(&r), [(ALL[0], Why::Changed), (ALL[2], Why::Changed)]);
    assert_eq!(w.there(), ALL);
}

/// The two became names of one file: taking one would leave no second copy, only the plan's word.
#[test]
fn a_file_that_became_the_one_that_stays_isnt_taken() {
    let mut w = world();
    let plan = w.plan(&[0, 1]);
    assert!(w.disk.delete(ALL[0]));
    w.disk = w.disk.clone().hard_link(ALL[2], ALL[0]);
    let r = w.remove(&plan);
    assert!(!r.gone.iter().any(|t| t.path == Path::new(ALL[0])));
}

/// Changed after the comparing: the engine takes only what its preview saw.
#[test]
fn the_engine_leaves_a_file_that_changes_at_the_last_moment() {
    let mut w = world();
    w.windows
        .before_op(Op::Move, 0, |s| s.touch(Path::new(ALL[0]), 6));
    let plan = w.plan(&[0]);
    let r = w.remove(&plan);
    assert!(r.gone.is_empty(), "{r:?}");
    assert_eq!(whys(&r), [(ALL[0], Why::Engine(Left::Changed))]);
    assert_eq!(w.there(), ALL);
}

/// What the engine doesn't take, it says: read-only files, files kept in the cloud.
#[test]
fn the_engines_own_rules_hold() {
    let mut w = world();
    w.windows.set_read_only(Path::new(ALL[0]));
    w.windows.keep_in_cloud(Path::new(ALL[1]));
    let plan = w.plan(&[0, 1]);
    let r = w.remove(&plan);
    assert_eq!(
        whys(&r),
        [
            (ALL[0], Why::Engine(Left::ReadOnly)),
            (ALL[1], Why::Engine(Left::Cloud))
        ]
    );
    assert_eq!(w.there(), ALL);
}

#[test]
fn stopped_before_the_batch_nothing_is_changed() {
    for stop in 0..3 {
        let mut w = world();
        let plan = w.plan(&[0, 2]);
        let mut n = 0;
        let r = w.remove_until(&plan, &mut |_| {
            n += 1;
            n <= stop
        });
        assert!(
            r.cancelled && r.gone.is_empty() && r.report.is_none(),
            "{stop}"
        );
        assert_eq!(w.there(), ALL);
        assert!(!ALL.iter().any(|p| w.disk.is_held(p)), "let go");
    }
}

/// A drive that can't tell one file from another: the file to go could be the one that stays.
#[test]
fn without_identities_nothing_goes() {
    let mut w = world();
    w.disk = w.disk.clone().without_ids("D:");
    w.found = find(&w.disk, &by_content(&[r"D:\Docs"]));
    let plan = w.plan(&[0]);
    let r = w.remove(&plan);
    assert_eq!(whys(&r), [(ALL[0], Why::NoIdentity)]);
}
