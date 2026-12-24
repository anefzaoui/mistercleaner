//! Files that are worth something only together: a database with its `-wal`. All go or all stay, all come
//! back or none, wherever the program is cut and whatever the browser made meanwhile.

use super::*;
use crate::engine::LOOKED;
use crate::fake::{Head, Op};
use crate::journal::{FILE, room};
use crate::{
    Action, BatchKind, CHUNK, ErrorKind, Found, HOLDING, HalfSet, Left, Named, Names, Outcome,
    Refusal, Status, UndoError, UndoOptions,
};
use std::fs;
use std::time::Duration;

/// The database, its log and its index, in the order they go; and a file before and one after them that
/// have nothing to do with it.
const DB: [&str; 3] = ["a.db", "a.db-wal", "a.db-shm"];
const FIRST: u32 = 2;
const LAST: u32 = 4;

fn at(name: &str) -> PathBuf {
    p(r"D:\Junk").join(name)
}

fn world() -> (Env, Vec<Change>) {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Junk"));
    let mut changes = Vec::new();
    for (size, name) in (1..).zip(["1.tmp", DB[0], DB[1], DB[2], "5.tmp"]) {
        env.fake.put_file(&at(name), size);
        changes.push(Change::Clean {
            path: at(name),
            root: p(r"D:\Junk"),
        });
    }
    (env, changes)
}

fn preview(engine: &Engine<FakeSystem>, changes: Vec<Change>) -> Preview {
    engine.preview("Test", changes).together(FIRST, LAST)
}

fn clean(env: &Env, changes: Vec<Change>) -> (Engine<FakeSystem>, BatchReport) {
    let mut engine = env.open();
    let preview = preview(&engine, changes);
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    (engine, report)
}

/// All of the fake disk, with one name for the data folder: each world has its own temporary one.
fn disk(env: &Env) -> String {
    let data = env.tmp.path().to_string_lossy().to_lowercase();
    let data = data.replace('/', "\\");
    let all = env.fake.snapshot();
    assert!(all.contains(&data), "the data folder is on it");
    all.replace(&data, "<data>")
}

fn held(env: &Env, seq: u32) -> PathBuf {
    env.dir().join(HOLDING).join("b1").join(seq.to_string())
}

/// Which files of the database are at their places, and which are held.
fn stand(env: &Env) -> ([bool; 3], [bool; 3]) {
    let here = DB.map(|name| exists(env, &at(name)));
    let kept = [2, 3, 4].map(|seq| exists(env, &held(env, seq)));
    (here, kept)
}

const ALL_HERE: ([bool; 3], [bool; 3]) = ([true; 3], [false; 3]);
const ALL_HELD: ([bool; 3], [bool; 3]) = ([false; 3], [true; 3]);

fn error(kind: ErrorKind) -> SysError {
    SysError::new(kind, "no")
}

fn force(force: bool) -> UndoOptions {
    UndoOptions { force }
}

// ---- 1. The act ----

/// One that is in use, changed, replaced, gone or refused keeps all of them, whichever it is; what
/// has nothing to do with them goes.
#[test]
fn one_of_a_set_that_cant_go_keeps_all_of_it() {
    type Do = fn(&FakeSystem, &Path);
    let cases: [(&str, Left, Do); 5] = [
        ("in use", Left::InUse, |f, p| f.open_elsewhere(p)),
        ("written", Left::Changed, |f, p| f.touch(p, 99)),
        ("stirred", Left::Changed, |f, p| f.stir(p)),
        ("replaced", Left::Changed, |f, p| {
            f.take_away(p);
            f.put_file(p, 9);
        }),
        ("gone", Left::Gone, |f, p| {
            f.take_away(p);
        }),
    ];
    for (what, left, act) in cases {
        for (n, name) in DB.iter().enumerate() {
            // Since the preview, and between two of the engine's own steps.
            for late in [false, true] {
                let (env, changes) = world();
                let mut engine = env.open();
                let preview = preview(&engine, changes);
                let path = at(name);
                if late {
                    env.fake.before_op(Op::Move, 0, move |f| act(f, &path));
                } else {
                    act(&env.fake, &path);
                }
                let what = format!("{what}, {name}, late {late}");
                let report = engine.run(&preview, &mut yes).expect("batch runs");
                assert_eq!(report.outcome, Outcome::Complete, "{what}");
                assert_eq!(report.done, vec![1, 5], "{what}");
                let mut why = report.left.clone();
                why.sort_unstable();
                assert_eq!(why, vec![(2, left), (3, left), (4, left)], "{what}");
                let mut here = [true; 3];
                here[n] = left != Left::Gone;
                assert_eq!(stand(&env), (here, [false; 3]), "{what}");
                // The reason says which one it was.
                let of = format!("change {}", n + 2);
                for (seq, reason) in &report.skipped {
                    assert_eq!(
                        *seq != n as u32 + 2,
                        reason.contains(&of),
                        "{what}: {reason}"
                    );
                }
            }
        }
    }
}

/// The program starts in the middle of the clean: it has its database open and not yet the log it left.
/// The log holds its newest changes, so it stays with it.
#[test]
fn a_database_opened_in_the_last_moment_keeps_its_log() {
    let (env, changes) = world();
    env.fake
        .before_op(Op::OpenSet, 0, |f| f.open_elsewhere(&at(DB[0])));
    let (_, report) = clean(&env, changes);
    assert_eq!(report.done, vec![1, 5]);
    let in_use = |seq| (seq, Left::InUse);
    assert_eq!(report.left, vec![in_use(2), in_use(3), in_use(4)]);
    assert_eq!(stand(&env), ALL_HERE);
}

/// The preview knows already, and says so of each.
#[test]
fn one_that_the_preview_refuses_keeps_all_of_it() {
    for name in DB {
        for gone in [false, true] {
            let (env, changes) = world();
            match gone {
                true => {
                    env.fake.take_away(&at(name));
                }
                false => env.fake.set_read_only(&at(name)),
            }
            let mut engine = env.open();
            let preview = preview(&engine, changes);
            let left = if gone { Left::Gone } else { Left::ReadOnly };
            for item in &preview.items()[1..4] {
                assert_eq!(item.left(), Some(left), "{name}: {}", item.text());
            }
            let report = engine.run(&preview, &mut yes).expect("batch runs");
            assert_eq!(report.done, vec![1, 5]);
            assert_eq!(stand(&env).1, [false; 3]);
        }
    }
}

// ---- 2. A failure half way ----

/// Any call that fails, at any file: those that moved are back, with their own rights.
#[test]
fn a_failure_half_way_puts_all_of_it_back() {
    let before = disk(&world().0);
    for op in [Op::Move, Op::SetSecurity] {
        // The first call is for the file before the set.
        for n in 1..=3 {
            let (env, changes) = world();
            env.fake.fail(op, n, error(ErrorKind::AccessDenied));
            let (mut engine, report) = clean(&env, changes);
            assert_eq!(report.outcome, Outcome::Complete, "{op:?} {n}");
            assert_eq!(report.done, vec![1, 5], "{op:?} {n}");
            assert_eq!(stand(&env), ALL_HERE, "{op:?} {n}");
            assert_eq!(report.left.len(), 3, "{op:?} {n}");
            let undo = engine.undo_batch(1, force(false));
            assert_eq!(undo.undone, vec![(1, 5), (1, 1)]);
            assert_eq!(disk(&env), before, "{op:?} {n}");
        }
    }
}

/// A drive that takes nothing more stops the batch, and the set is still whole.
#[test]
fn a_full_drive_leaves_the_set_whole_and_stops() {
    let (env, changes) = world();
    let full = SysError::new(ErrorKind::Other, "full").with_code(112);
    env.fake.fail(Op::Move, 2, full);
    let (_, report) = clean(&env, changes);
    assert!(matches!(report.outcome, Outcome::Halted { at: 3, .. }));
    assert_eq!(report.done, vec![1]);
    assert_eq!(stand(&env), ALL_HERE);
    assert!(exists(&env, &at("5.tmp")));
}

/// The way back fails too: the batch stops and says so, nothing calls the set done, and the next start
/// makes it whole.
#[test]
fn half_a_set_that_cant_go_back_is_told_and_settled_at_the_next_start() {
    let (env, changes) = world();
    // The second file doesn't move, and the first doesn't move back.
    env.fake.fail(Op::Move, 2, error(ErrorKind::AccessDenied));
    // Counted from the first failure on: the very next move.
    env.fake.fail(Op::Move, 0, error(ErrorKind::AccessDenied));
    let (mut engine, report) = clean(&env, changes);
    assert!(matches!(report.outcome, Outcome::Halted { .. }));
    assert_eq!(report.done, vec![1]);
    let unknown: Vec<u32> = report.unknown.iter().map(|(seq, _)| *seq).collect();
    assert_eq!(unknown, vec![2, 3, 4]);
    assert_eq!(stand(&env), ([false, true, true], [true, false, false]));
    // Not taken for something it isn't, nor deleted.
    let undo = engine.undo_change(1, 3, force(true));
    assert_eq!(undo, Err(UndoError::Pending));
    let freed = engine.purge_batch(1).expect("deletes");
    assert_eq!(freed.purged, vec![(1, 1)]);
    drop(engine);
    let (_engine, recovery) = env.reopen();
    assert_eq!(recovery.found.len(), 3, "{recovery:?}");
    assert_eq!(stand(&env), ALL_HERE);
}

// ---- 3. A crash or a power cut ----

/// What the journal has after a cut in `act`, with `calls` calls to the system done: up to each end of a
/// line of the next write, and to the middle of each line.
fn cuts(act: &dyn Fn(usize) -> (Env, bool)) -> Vec<(Env, String)> {
    let journal = |env: &Env| fs::read(env.dir().join(FILE)).expect("journal");
    let mut all = Vec::new();
    for calls in 0.. {
        let (env, died) = act(calls);
        let this = journal(&env);
        all.push((env, format!("after {calls} calls")));
        if !died {
            return all;
        }
        let next = journal(&act(calls + 1).0);
        assert!(next.starts_with(&this));
        let mut end = this.len();
        for line in next[this.len()..].split_inclusive(|b| *b == b'\n') {
            for to in [end + line.len() / 2, end + line.len()] {
                let env = act(calls).0;
                fs::write(env.dir().join(FILE), &next[..to]).expect("journal");
                all.push((env, format!("after {calls} calls, journal to {to}")));
            }
            end += line.len();
        }
    }
    all
}

/// The clean, cut after `calls` calls; whether it was.
fn cut_clean(calls: usize) -> (Env, bool) {
    let (env, changes) = world();
    let mut engine = env.open();
    let preview = preview(&engine, changes);
    if calls == 0 {
        env.fake.crash_before(Op::RestorePoint);
    } else {
        env.fake.crash_after(calls - 1);
    }
    let died = catch_unwind(AssertUnwindSafe(|| engine.run(&preview, &mut yes))).is_err();
    (env, died)
}

/// The undo of the whole clean, cut the same way.
fn cut_undo(calls: usize) -> (Env, bool) {
    let (env, changes) = world();
    let (mut engine, _) = clean(&env, changes);
    if calls == 0 {
        env.fake.crash_before(Op::SetSecurity);
    } else {
        env.fake.crash_after(calls - 1);
    }
    let undo = || engine.undo_batch(1, force(false));
    let died = catch_unwind(AssertUnwindSafe(undo)).is_err();
    (env, died)
}

type Act = fn(usize) -> (Env, bool);
const ACTS: [(&str, Act); 2] = [("clean", cut_clean), ("undo", cut_undo)];

/// Wherever it is cut, the next start has it whole, and a start cut in its turn too; what is held
/// comes back exactly.
#[test]
fn every_cut_leaves_a_set_whole_after_the_next_start() {
    let before = disk(&world().0);
    let (mut looked, mut halves) = (0, 0);
    for (what, act) in ACTS {
        for (env, cut) in cuts(&act) {
            let what = format!("{what}, {cut}");
            let was = stand(&env);
            assert!((0..3).all(|i| was.0[i] != was.1[i]), "{what}: {was:?}");
            halves += usize::from(![ALL_HERE, ALL_HELD].contains(&was));
            looked += 1;
            let (mut engine, _) = env.reopen();
            let now = stand(&env);
            assert!([ALL_HERE, ALL_HELD].contains(&now), "{what}: {now:?}");
            drop(engine);
            engine = env.open();
            assert_eq!(stand(&env), now, "{what}: the start after it");
            let undo = engine.undo_batch(1, force(false));
            assert!(undo.failed.is_empty(), "{what}: {:?}", undo.failed);
            assert_eq!(disk(&env), before, "{what}");
        }
    }
    println!("{looked} cuts, {halves} of them inside the set");
    assert!(looked > 60 && halves >= 10, "{looked} {halves}");
}

/// The start that makes it whole is cut too, after each of its calls: the one after it goes on.
#[test]
fn a_cut_in_the_start_that_makes_it_whole_is_made_good() {
    let mut cut_again = 0;
    for (what, act) in ACTS {
        for calls in 0..30 {
            // Only those that leave two halves.
            let (env, died) = act(calls);
            let was = stand(&env);
            if !died || [ALL_HERE, ALL_HELD].contains(&was) {
                continue;
            }
            // Free way back, and one that is closed: then it goes on forward.
            for taken in [false, true] {
                for again in 0.. {
                    let env = act(calls).0;
                    let gone = (0..3).find(|i| !was.0[*i]).expect("one that is held");
                    if taken {
                        env.fake.put_file(&at(DB[gone]), 77);
                    }
                    env.fake.crash_after(again);
                    let open = || drop(Engine::open(env.fake.clone(), env.config()));
                    let died = catch_unwind(AssertUnwindSafe(open)).is_err();
                    // One that is made here has nothing left of its cut.
                    env.fake.crash_after(usize::MAX);
                    let (engine, _) = env.reopen();
                    drop(engine);
                    let what = format!("{what}, {calls}, taken {taken}, again {again}");
                    let now = stand(&env);
                    match taken {
                        false => {
                            assert!([ALL_HERE, ALL_HELD].contains(&now), "{what}: {now:?}")
                        }
                        true => assert_eq!(now.1, [true; 3], "{what}"),
                    }
                    if !died {
                        break;
                    }
                    cut_again += 1;
                }
            }
        }
    }
    assert!(cut_again > 20, "{cut_again}");
}

/// The journal can be written again when this ends.
struct Hindered;

impl Drop for Hindered {
    fn drop(&mut self) {
        room::set(None);
        room::refuse_flush(None);
    }
}

/// The drive refuses to flush one of the journal's writes, or has no room for it, whichever it is: at once
/// and after the next start the set is whole, in a clean, one that deletes at once and an undo.
#[test]
fn a_journal_that_cant_be_written_leaves_the_set_whole() {
    let before = disk(&world().0);
    let gone = ([false; 3], [false; 3]);
    for act in ["clean", "delete", "undo"] {
        // How the act is hindered; what it left, and whether it was hindered at all.
        let run = |hinder: &dyn Fn(&Env)| {
            let (env, changes) = world();
            let mut engine = env.open();
            let mut preview = preview(&engine, changes);
            if act == "delete" {
                preview = preview.deleting_at_once();
            }
            if act == "undo" {
                engine.run(&preview, &mut yes).expect("batch runs");
            }
            let _hindered = Hindered;
            hinder(&env);
            if act == "undo" {
                drop(engine.undo_batch(1, force(false)));
            } else {
                drop(engine.run(&preview, &mut yes));
            }
            (env, !room::to_refuse())
        };
        let whole = |env: &Env, what: &str| {
            let now = stand(env);
            let ok = [ALL_HERE, ALL_HELD].contains(&now) || (act == "delete" && now == gone);
            assert!(ok, "{act}, {what}: {now:?}");
        };
        let look = |env: &Env, what: &str| {
            whole(env, what);
            drop(env.reopen());
            whole(env, what);
            if act != "delete" {
                let mut undo = env.open().undo_batch(1, force(false));
                // Not even the line that begins the batch could be written.
                undo.failed.retain(|f| f.2 != UndoError::NoSuchChange);
                assert!(undo.failed.is_empty(), "{act}, {what}: {:?}", undo.failed);
                assert_eq!(disk(env), before, "{act}, {what}");
            }
        };
        let mut flushes = 0;
        loop {
            let (env, refused) = run(&|_| room::refuse_flush(Some(flushes)));
            look(&env, &format!("flush {flushes}"));
            if !refused {
                break;
            }
            flushes += 1;
        }
        assert!(flushes >= 3, "{act}: {flushes}");
        // The room, up to more than the whole act writes.
        let size = |env: &Env| fs::metadata(env.dir().join(FILE)).expect("journal").len();
        let all = size(&run(&|_| {}).0);
        for left in (0..all + 200).step_by(97) {
            let (env, _) = run(&|env| {
                fs::remove_file(env.dir().join("journal.spare")).expect("spare room");
                room::set(Some(left));
            });
            look(&env, &format!("room for {left}"));
        }
    }
}

/// After a power cut any of the moves can be there and any other not, whatever their order was: the next
/// start still makes one whole of them.
#[test]
fn whichever_moves_a_power_cut_kept_the_set_is_whole() {
    let before = disk(&world().0);
    for back in 0..8_u8 {
        let (env, changes) = world();
        let rights = DB.map(|name| env.fake.security(&at(name)).expect("rights"));
        let mut engine = env.open();
        let preview = preview(&engine, changes);
        // All of the set has moved, and nothing about it is in the journal but the intents.
        env.fake.before_op(Op::Move, 4, |_| panic!("cut"));
        let died = catch_unwind(AssertUnwindSafe(|| engine.run(&preview, &mut yes)));
        assert!(died.is_err());
        drop(engine);
        assert_eq!(stand(&env), ALL_HELD);
        let mut disk_itself = env.fake.clone();
        for n in (0..3).filter(|n| back & (1 << n) != 0) {
            let (from, to) = (held(&env, n as u32 + FIRST), at(DB[n]));
            let id = |p: &Path| env.fake.file_id(p).expect("read").expect("there");
            let (file, folder) = (id(&from), id(&p(r"D:\Junk")));
            let own = &rights[n];
            disk_itself.set_file_security(&from, file, own).expect("ok");
            disk_itself.move_path(&from, &to, file, folder).expect("ok");
        }
        assert_eq!(stand(&env).0, [0, 1, 2].map(|n| back & (1 << n) != 0));
        let (mut engine, _) = env.reopen();
        let now = stand(&env);
        assert!([ALL_HERE, ALL_HELD].contains(&now), "{back:03b}: {now:?}");
        let undo = engine.undo_batch(1, force(false));
        assert!(undo.failed.is_empty(), "{back:03b}: {:?}", undo.failed);
        assert_eq!(disk(&env), before, "{back:03b}");
    }
}

/// Its program started before Mister Cleaner and made a new database: none of the old files lies beside
/// it after the start. (What was changed since is the program's own now.)
#[test]
fn an_old_log_never_stays_beside_a_new_database() {
    for (what, act) in ACTS {
        for calls in 0..30 {
            let (env, died) = act(calls);
            let was = stand(&env);
            if !died || was.0[0] || was == ALL_HELD {
                continue;
            }
            env.fake.put_file(&at(DB[0]), 77);
            let (mut engine, _) = env.reopen();
            let what = format!("{what}, {calls}");
            assert_eq!(stand(&env), ([true, false, false], [true; 3]), "{what}");
            for forced in [false, true] {
                let undo = engine.undo_batch(1, force(forced));
                assert!(undo.undone.iter().all(|(_, seq)| [1, 5].contains(seq)));
                assert_eq!(stand(&env), ([true, false, false], [true; 3]), "{what}");
            }
            assert_eq!(env.fake.file(&at(DB[0])).expect("the new one").size, 77);
        }
    }
}

/// The program went on with what was left of it, so neither way is open: nothing is moved, and each
/// file is written down as what it is.
#[test]
fn half_a_set_that_cant_be_made_whole_is_written_down_as_that() {
    let (env, _) = cut_clean(4);
    assert_eq!(stand(&env), ([false, true, true], [true, false, false]));
    env.fake.put_file(&at(DB[0]), 77);
    env.fake.touch(&at(DB[1]), 78);
    let (mut engine, recovery) = env.reopen();
    assert_eq!(stand(&env), ([true; 3], [true, false, false]));
    let found = |seq| recovery.found.iter().find(|f| f.1 == seq).map(|f| &f.2);
    assert_eq!(found(2), Some(&Found::Applied));
    assert_eq!(found(3), Some(&Found::NotApplied));
    // `force` doesn't write over the new one either.
    for forced in [false, true] {
        assert!(engine.undo_change(1, 2, force(forced)).is_err());
        assert_eq!(stand(&env), ([true; 3], [true, false, false]));
    }
}

/// The way back is free later: the undo makes it whole, also after one that failed at the move itself.
#[test]
fn half_a_set_comes_back_once_its_place_is_free() {
    let (env, _) = cut_clean(4);
    env.fake.put_file(&at(DB[0]), 77);
    env.fake.set_read_only(&at(DB[1]));
    let (mut engine, _) = env.reopen();
    assert_eq!(stand(&env), ([true; 3], [true, false, false]));
    env.fake.take_away(&at(DB[0]));
    env.fake.fail(Op::Move, 0, error(ErrorKind::AccessDenied));
    assert!(engine.undo_change(1, 2, force(false)).is_err());
    assert_eq!(stand(&env), ([false, true, true], [true, false, false]));
    assert_eq!(engine.undo_change(1, 2, force(false)), Ok(()));
    assert_eq!(stand(&env), ALL_HERE);
}

/// One that a program has open at the start is left for the next one, and nothing is said of it that
/// isn't so.
#[test]
fn half_a_set_in_use_waits_for_the_next_start() {
    let (env, _) = cut_clean(4);
    let half = stand(&env);
    // One that never went.
    env.fake.open_elsewhere(&at(DB[2]));
    let (engine, recovery) = env.reopen();
    assert_eq!(stand(&env), half);
    assert!(recovery.found.iter().all(|f| ![2, 3, 4].contains(&f.1)));
    let steps = &engine.batch(1).expect("the batch").steps;
    assert!((2..=4).all(|seq| steps[&seq].status == Status::Pending));
    drop(engine);
    env.fake.close_elsewhere(&at(DB[2]));
    drop(env.reopen());
    assert_eq!(stand(&env), ALL_HERE);
}

// ---- 4. Undo ----

/// Asked for one of them, all come back, and none when a place is taken, `force` or not.
#[test]
fn a_set_comes_back_whole_or_not_at_all() {
    let before = disk(&world().0);
    for asked in FIRST..=LAST {
        for forced in [false, true] {
            let (env, changes) = world();
            let (mut engine, _) = clean(&env, changes);
            assert_eq!(stand(&env), ALL_HELD);
            for name in DB {
                env.fake.put_file(&at(name), 77);
                let now = stand(&env);
                match engine.undo_change(1, asked, force(forced)) {
                    Err(UndoError::InTheWay(what)) => assert!(what.ends_with(name), "{what}"),
                    r => panic!("{name}: {r:?}"),
                }
                assert_eq!(stand(&env), now);
                assert_eq!(env.fake.file(&at(name)).expect("there").size, 77);
                env.fake.take_away(&at(name));
            }
            assert_eq!(engine.undo_change(1, asked, force(forced)), Ok(()));
            assert_eq!(stand(&env), ALL_HERE);
            engine.undo_batch(1, force(false));
            assert_eq!(disk(&env), before);
        }
    }
}

/// A saved copy that is gone keeps the others: half a database isn't put back.
#[test]
fn a_set_with_a_copy_missing_doesnt_come_back() {
    for seq in FIRST..=LAST {
        for forced in [false, true] {
            let (env, changes) = world();
            let (mut engine, _) = clean(&env, changes);
            env.fake.take_away(&held(&env, seq));
            let undo = engine.undo_batch(1, force(forced));
            assert_eq!(undo.undone, vec![(1, 5), (1, 1)]);
            assert_eq!(undo.failed.len(), 3);
            for (_, _, e) in &undo.failed {
                assert!(matches!(e, UndoError::HoldingMissing(_)), "{e:?}");
            }
            assert_eq!(stand(&env).0, [false; 3]);
        }
    }
}

/// An undo that fails at any file leaves all held, locked down, and can be made later. A place taken
/// between the look and the move is found by the move.
#[test]
fn an_undo_that_fails_half_way_takes_all_of_it_back() {
    let before = disk(&world().0);
    for op in [Op::Move, Op::SetSecurity] {
        // The first call is for the last file, which has nothing to do with the set.
        for n in 1..=3 {
            for taken in [false, true] {
                if taken && op != Op::Move {
                    continue;
                }
                let (env, changes) = world();
                let (mut engine, _) = clean(&env, changes);
                let rights = |env: &Env| [2, 3, 4].map(|s| env.fake.security(&held(env, s)));
                let locked = rights(&env);
                // Back in the order last to first.
                let place = at(DB[3 - n]);
                let new = place.clone();
                match taken {
                    true => env.fake.before_op(op, n, move |f| f.put_file(&new, 77)),
                    false => env.fake.fail(op, n, error(ErrorKind::AccessDenied)),
                }
                let undo = engine.undo_batch(1, force(false));
                assert_eq!(undo.undone, vec![(1, 5), (1, 1)], "{op:?} {n} {taken}");
                assert_eq!(stand(&env).1, [true; 3], "{op:?} {n} {taken}");
                assert_eq!(rights(&env), locked, "{op:?} {n} {taken}");
                if taken {
                    env.fake.take_away(&place);
                }
                drop(engine);
                let undo = env.open().undo_batch(1, force(false));
                assert!(undo.failed.is_empty(), "{:?}", undo.failed);
                assert_eq!(disk(&env), before);
            }
        }
    }
}

/// Neither forward nor back in the middle of an undo: said, and settled at the next start.
#[test]
fn an_undo_in_two_halves_is_settled_at_the_next_start() {
    let (env, changes) = world();
    let (mut engine, _) = clean(&env, changes);
    env.fake.fail(Op::Move, 2, error(ErrorKind::AccessDenied));
    // Counted from the first failure on: the very next move.
    env.fake.fail(Op::Move, 0, error(ErrorKind::AccessDenied));
    let undo = engine.undo_batch(1, force(false));
    assert_eq!(undo.failed.len(), 3);
    for (_, seq, why) in &undo.failed {
        assert!(matches!(why, UndoError::Apart(_)), "{seq}: {why:?}");
    }
    assert_eq!(engine.half_sets().len(), 1);
    assert_eq!(stand(&env), ([false, false, true], [true, true, false]));
    assert_eq!(
        engine.undo_change(1, 2, force(true)),
        Err(UndoError::Pending)
    );
    drop(engine);
    drop(env.reopen());
    assert_eq!(stand(&env), ALL_HERE);
}

/// The same set cleaned twice: the later one first, and never the one over the other.
#[test]
fn two_cleans_of_a_set_come_back_in_their_order() {
    let (env, changes) = world();
    let (mut engine, _) = clean(&env, changes.clone());
    for name in DB {
        env.fake.put_file(&at(name), 50);
    }
    let again = preview(&engine, changes);
    assert_eq!(engine.run(&again, &mut yes).expect("runs").done.len(), 3);
    let undo = engine.undo_change(1, 3, force(true));
    assert!(matches!(undo, Err(UndoError::Conflict { batch: 2, .. })));
    let since = std::time::SystemTime::UNIX_EPOCH;
    let undo = engine.undo_since(since, force(false));
    assert_eq!(undo.undone.len(), 5, "{undo:?}");
    assert_eq!(env.fake.file(&at(DB[0])).expect("the later one").size, 50);
}

/// A set at the end of a chunk, both ways: it is never cut in two there.
#[test]
fn a_set_across_the_end_of_a_chunk_stays_whole() {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Junk"));
    let count = CHUNK as u32 + 40;
    let mut changes = Vec::new();
    for n in 1..=count {
        env.fake.put_file(&at(&format!("{n}.tmp")), 1);
        changes.push(Change::Clean {
            path: at(&format!("{n}.tmp")),
            root: p(r"D:\Junk"),
        });
    }
    let mut engine = env.open();
    // Undone last first, the first chunk ends inside the first one, and made, inside the second one.
    let preview = engine
        .preview("Test", changes)
        .together(39, 45)
        .together(CHUNK as u32 - 2, CHUNK as u32 + 3);
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.done.len(), count as usize);
    env.fake.put_file(&at("42.tmp"), 9);
    let undo = engine.undo_batch(1, force(false));
    let mut kept: Vec<u32> = undo.failed.iter().map(|f| f.1).collect();
    kept.sort_unstable();
    assert_eq!(kept, (39..=45).collect::<Vec<_>>());
    assert_eq!(undo.undone.len(), count as usize - 7);
}

/// Deleted for good, a set still goes whole after a cut and never in part.
#[test]
fn a_set_deleted_at_once_is_whole_wherever_it_is_cut() {
    let act = |calls: usize| {
        let (env, changes) = world();
        let mut engine = env.open();
        let preview = preview(&engine, changes).deleting_at_once();
        env.fake.crash_after(calls);
        let died = catch_unwind(AssertUnwindSafe(|| engine.run(&preview, &mut yes))).is_err();
        (env, died)
    };
    for (env, what) in cuts(&act) {
        drop(env.reopen());
        let now = stand(&env);
        let gone = ([false; 3], [false; 3]);
        assert!([ALL_HERE, ALL_HELD, gone].contains(&now), "{what}: {now:?}");
    }
}

/// A clean of a year ago is deleted whole.
#[test]
fn a_set_is_freed_whole() {
    let (env, changes) = world();
    let (mut engine, _) = clean(&env, changes);
    env.fake.advance(Duration::from_secs(9));
    let freed = engine.purge(BatchKind::Other, env.fake.now()).expect("ok");
    assert_eq!(freed.purged.len(), 5);
    let undo = engine.undo_change(1, 3, force(true));
    assert_eq!(undo, Err(UndoError::Purged));
}

// ---- What else belongs to it ----

/// The names of the database, as the finder of sets gives them.
fn names() -> Vec<Names> {
    let is = |end: &str| Named::Is(format!("A.db{end}"));
    vec![Names {
        folder: p(r"D:\Junk"),
        below: false,
        which: vec![
            is(""),
            is("-journal"),
            is("-wal"),
            is("-shm"),
            Named::Starts("a.db-mj".to_owned()),
        ],
    }]
}

fn told(engine: &Engine<FakeSystem>, changes: Vec<Change>) -> Preview {
    let preview = preview(engine, changes).belongs(FIRST, names());
    preview.known_database(FIRST, LAST)
}

/// A file of the database that came since the preview, also in the very last moment.
#[test]
fn a_file_that_came_since_keeps_the_set() {
    for late in [false, true] {
        for (new, stays) in [
            ("a.db-journal", true),
            ("a.db-mj5C2E1A90F", true),
            ("a.dbx", false),
        ] {
            let (env, changes) = world();
            let mut engine = env.open();
            let preview = told(&engine, changes);
            match late {
                true => env
                    .fake
                    .before_op(Op::OpenSet, 0, move |f| f.put_file(&at(new), 1)),
                false => env.fake.put_file(&at(new), 1),
            }
            let report = engine.run(&preview, &mut yes).expect("runs");
            assert_eq!(report.outcome, Outcome::Complete);
            assert_eq!(report.done.len(), if stays { 2 } else { 5 }, "{new} {late}");
            assert_eq!(stand(&env), if stays { ALL_HERE } else { ALL_HELD });
            let left = if stays {
                vec![Left::Changed; 3]
            } else {
                vec![]
            };
            assert_eq!(report.left.iter().map(|l| l.1).collect::<Vec<_>>(), left);
        }
    }
}

/// A new log beside the free place of the old database, which the set never had: also after a restart,
/// also with `force`.
#[test]
fn a_set_doesnt_come_back_beside_a_file_it_never_had() {
    for late in [false, true] {
        for forced in [false, true] {
            let (env, changes) = world();
            let mut engine = env.open();
            let preview = told(&engine, changes);
            engine.run(&preview, &mut yes).expect("runs");
            drop(engine);
            let mut engine = env.open();
            let new = at("a.db-journal");
            let put = new.clone();
            match late {
                true => env
                    .fake
                    .before_op(Op::OpenSet, 0, move |f| f.put_file(&put, 1)),
                false => env.fake.put_file(&new, 1),
            }
            match engine.undo_change(1, 2, force(forced)) {
                Err(UndoError::InTheWay(what)) => assert!(what.ends_with("a.db-journal")),
                r => panic!("{r:?}"),
            }
            assert_eq!(stand(&env), ALL_HELD);
            env.fake.take_away(&new);
            assert_eq!(engine.undo_change(1, 2, force(forced)), Ok(()));
            assert_eq!(stand(&env), ALL_HERE);
        }
    }
}

/// After a crash too: a new log beside a database that was cut in two closes the way back.
#[test]
fn a_start_puts_nothing_back_beside_a_file_the_set_never_had() {
    let (env, changes) = world();
    let engine = env.open();
    let preview = told(&engine, changes);
    // The restore point, the first file with its lock, and one of the set.
    env.fake.crash_after(3);
    run_crashing(engine, &preview);
    assert_eq!(stand(&env), ([false, true, true], [true, false, false]));
    env.fake.put_file(&at("a.db-journal"), 1);
    drop(env.reopen());
    assert_eq!(stand(&env), ALL_HELD);
}

/// Everything below a folder is one set: a new file in it counts, a new folder alone doesn't.
#[test]
fn names_below_a_folder_are_looked_for_in_all_of_it() {
    for (new, folder, stays) in [("sub\\new", false, true), ("sub\\new", true, false)] {
        let (env, changes) = world();
        env.fake.put_dir(&at("sub"));
        let mut engine = env.open();
        let all = Names {
            folder: p(r"D:\Junk"),
            below: true,
            which: vec![Named::Any],
        };
        let changes = changes[1..4].to_vec();
        env.fake.take_away(&at("1.tmp"));
        env.fake.take_away(&at("5.tmp"));
        let preview = engine.preview("Test", changes).together(1, 3);
        let preview = preview.belongs(1, vec![all]);
        match folder {
            true => env.fake.put_dir(&at(new)),
            false => env.fake.put_file(&at(new), 1),
        }
        let report = engine.run(&preview, &mut yes).expect("runs");
        assert_eq!(report.done.is_empty(), stays, "{report:?}");
    }
}

/// A database whose names weren't told stays: nothing would notice what came beside it.
#[test]
fn a_database_whose_names_werent_told_stays() {
    for set in [false, true] {
        let (env, changes) = world();
        let mut engine = env.open();
        let preview = engine.preview("Test", changes);
        let preview = if set {
            preview.together(FIRST, LAST)
        } else {
            preview
        };
        let preview = preview.known_database(FIRST, LAST);
        let report = engine.run(&preview, &mut yes).expect("runs");
        assert_eq!(report.done, vec![1, 5]);
        assert_eq!(report.left.len(), 3);
        assert_eq!(stand(&env), ALL_HERE);
    }
}

// ---- What keeps its program away ----

/// The lock file of the set's program.
fn lock() -> PathBuf {
    at("parent.lock")
}

/// [`world`] with that file, and what the preview says of it.
fn locked_world() -> (Env, Vec<Change>) {
    let (env, changes) = world();
    env.fake.put_file(&lock(), 0);
    (env, changes)
}

fn locked(engine: &Engine<FakeSystem>, changes: Vec<Change>) -> Preview {
    preview(engine, changes).locked_by(FIRST, vec![lock()])
}

/// Its program is kept closed before anything of the set is opened, until the last file has moved, and no
/// longer; so in a clean, an undo, and a start that makes the set whole.
#[test]
fn the_program_is_kept_closed_while_the_set_moves() {
    let look = |env: &Env, op, n, want: bool| {
        let looked = move |f: &FakeSystem| assert_eq!(f.keeps_closed(), want, "{op:?} {n}");
        env.fake.before_op(op, n, looked);
    };
    let (env, changes) = locked_world();
    let mut engine = env.open();
    let preview = locked(&engine, changes);
    // Each counted from the one before it of its kind: the first file's move, the set's last and the one
    // after it.
    look(&env, Op::Move, 0, false);
    look(&env, Op::OpenSet, 0, true);
    look(&env, Op::Move, 2, true);
    look(&env, Op::Move, 0, false);
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.done.len(), 5);
    // The undo begins with the last file.
    look(&env, Op::Move, 0, false);
    look(&env, Op::OpenSet, 0, true);
    look(&env, Op::Move, 2, true);
    assert!(engine.undo_batch(1, force(false)).failed.is_empty());
    assert!(!env.fake.keeps_closed());

    let env = locked_half();
    look(&env, Op::OpenSet, 0, true);
    drop(env.reopen());
    assert_eq!(stand(&env), ALL_HERE);
    assert!(!env.fake.keeps_closed());
}

/// Its browser runs: all of it stays, with that reason, and nothing was opened.
#[test]
fn a_set_whose_program_runs_stays() {
    let (env, changes) = locked_world();
    let mut engine = env.open();
    let preview = locked(&engine, changes);
    env.fake.open_elsewhere(&lock());
    env.fake.before_op(Op::OpenSet, 0, |_| panic!("opened"));
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert_eq!(report.done, vec![1, 5]);
    assert_eq!(
        report.left,
        vec![(2, Left::InUse), (3, Left::InUse), (4, Left::InUse)]
    );
    assert_eq!(stand(&env), ALL_HERE);
}

/// Nor does it come back while its browser runs, `force` or not.
#[test]
fn a_set_whose_program_runs_doesnt_come_back() {
    let (env, changes) = locked_world();
    let mut engine = env.open();
    let preview = locked(&engine, changes);
    engine.run(&preview, &mut yes).expect("runs");
    env.fake.open_elsewhere(&lock());
    for forced in [false, true] {
        match engine.undo_change(1, 2, force(forced)) {
            Err(UndoError::System(e)) => assert_eq!(e.kind, ErrorKind::InUse),
            r => panic!("{r:?}"),
        }
        assert_eq!(stand(&env), ALL_HELD);
    }
    env.fake.take_away(&lock());
    assert_eq!(engine.undo_change(1, 2, force(false)), Ok(()));
}

/// The clean of a set with a lock file, cut when its first file has moved.
fn locked_half() -> Env {
    let (env, changes) = locked_world();
    let mut engine = env.open();
    let preview = locked(&engine, changes);
    env.fake.before_op(Op::Move, 2, |_| panic!("cut"));
    let died = catch_unwind(AssertUnwindSafe(|| engine.run(&preview, &mut yes)));
    assert!(died.is_err());
    assert_eq!(stand(&env), ([false, true, true], [true, false, false]));
    env
}

/// The browser started before Mister Cleaner: no start moves anything of its database, neither back nor on,
/// and each says that the set waits. The first start after the browser has closed makes it whole.
#[test]
fn a_start_moves_nothing_while_the_program_runs() {
    for new in [false, true] {
        let env = locked_half();
        if new {
            env.fake.put_file(&at(DB[0]), 77);
        }
        env.fake.open_elsewhere(&lock());
        let was = stand(&env);
        for _ in 0..2 {
            let (_, recovery) = env.reopen();
            assert_eq!(stand(&env), was, "new {new}");
            assert_eq!(recovery.halves.len(), 1, "new {new}");
            assert!(recovery.halves[0].waiting, "new {new}");
        }
        env.fake.take_away(&lock());
        let (_, recovery) = env.reopen();
        assert!(recovery.halves.is_empty(), "new {new}: {recovery:?}");
        match new {
            false => assert_eq!(stand(&env), ALL_HERE),
            true => assert_eq!(stand(&env), ([true, false, false], [true; 3])),
        }
    }
}

// ---- Two halves that stay ----

/// The power goes after `a.db` moved. Its browser starts first, makes a new one and deletes the old log, as
/// SQLite does: from now on the old one can't come back.
fn left_in_halves() -> Env {
    let (env, _) = cut_clean(4);
    assert_eq!(stand(&env), ([false, true, true], [true, false, false]));
    env.fake.put_file(&at(DB[0]), 77);
    env.fake.take_away(&at(DB[1]));
    env
}

/// It is said at every start, no purge deletes what is held of it, and the person can take it out: into
/// an empty folder only, and the new files stay as they are.
#[test]
fn a_set_that_stays_in_halves_is_told_kept_and_can_be_taken_out() {
    let env = left_in_halves();
    let half = HalfSet {
        batch: 1,
        set: FIRST,
        held: vec![at(DB[0])],
        not_held: vec![at(DB[1]), at(DB[2])],
        waiting: false,
    };
    for _ in 0..2 {
        let (_, recovery) = env.reopen();
        assert_eq!(recovery.halves, vec![half.clone()]);
    }
    let mut engine = env.open();
    env.fake.advance(Duration::from_secs(9));
    let later = env.fake.now();
    let freed = engine.purge(BatchKind::Other, later).expect("purges");
    assert!(freed.purged.iter().all(|at| at.1 != FIRST), "{freed:?}");
    assert!(freed.kept.contains(&(1, FIRST)), "{freed:?}");
    engine.purge_batch(1).expect("purges");
    assert!(stand(&env).1[0], "the held part is all there is of it");
    for forced in [false, true] {
        assert!(engine.undo_change(1, FIRST, force(forced)).is_err());
    }

    // Not where the new files are, nor anywhere with something in it.
    let new = env.fake.file(&at(DB[0]));
    let full = p(r"D:\Full");
    env.fake.put_dir(&full);
    env.fake.put_file(&full.join("mine"), 5);
    for folder in [p(r"D:\Junk"), full] {
        match engine.take_out(1, FIRST, &folder) {
            Err(UndoError::InTheWay(_)) => {}
            r => panic!("{r:?}"),
        }
    }
    let relative = engine.take_out(1, FIRST, &p("out"));
    assert_eq!(relative, Err(UndoError::Refused(Refusal::NotAbsolute)));
    assert!(stand(&env).1[0]);

    let out = p(r"D:\Out");
    let copies = engine.take_out(1, FIRST, &out).expect("taken out");
    assert_eq!(copies, vec![out.join(DB[0])]);
    assert_eq!(env.fake.file(&copies[0]).expect("there").size, 2);
    assert_eq!(env.fake.file(&at(DB[0])), new);
    assert_eq!(stand(&env).1, [false; 3]);
    assert!(engine.half_sets().is_empty());
    drop(engine);
    let (_, recovery) = env.reopen();
    assert!(recovery.halves.is_empty() && recovery.found.is_empty());
}

/// Taken out, a file is held or its copy is whole, wherever it is cut; and a copy that fails leaves all
/// held and no copy.
#[test]
fn a_set_is_taken_out_whole_or_not_at_all() {
    let out = p(r"D:\Out");
    let blocked = || {
        let (env, changes) = world();
        drop(clean(&env, changes));
        env.fake.put_file(&at(DB[0]), 77);
        env
    };
    let copied = |env: &Env| DB.map(|name| exists(env, &out.join(name)));
    for n in 0..3 {
        let env = blocked();
        let mut engine = env.open();
        env.fake.fail(Op::Copy, n, error(ErrorKind::Other));
        assert!(engine.take_out(1, FIRST, &out).is_err());
        assert_eq!((copied(&env), stand(&env).1), ([false; 3], [true; 3]));
        assert_eq!(engine.take_out(1, FIRST, &out).expect("later").len(), 3);
        assert_eq!((copied(&env), stand(&env).1), ([true; 3], [false; 3]));
    }
    let mut cut = 0;
    loop {
        let env = blocked();
        let mut engine = env.open();
        env.fake.crash_after(cut);
        let take = || engine.take_out(1, FIRST, &out).map(drop);
        let died = catch_unwind(AssertUnwindSafe(take)).is_err();
        env.fake.crash_after(usize::MAX);
        drop(engine);
        drop(env.reopen());
        let (copies, held) = (copied(&env), stand(&env).1);
        let whole = held == [true; 3] || copies == [true; 3];
        assert!(whole, "cut {cut}: copies {copies:?}, held {held:?}");
        if !died {
            break;
        }
        cut += 1;
    }
    assert!(cut >= 6, "{cut}");
}

/// Files of several folders keep them, below the one they share.
#[test]
fn what_is_taken_out_keeps_its_folders() {
    let env = Env::new();
    let places = [r"D:\Junk\db\CURRENT", r"D:\Junk\db\more\1.ldb"].map(p);
    let mut changes = Vec::new();
    for path in &places {
        env.fake.put_dir(path.parent().expect("a folder"));
        env.fake.put_file(path, 3);
        changes.push(Change::Clean {
            path: path.clone(),
            root: p(r"D:\Junk"),
        });
    }
    let mut engine = env.open();
    let preview = engine.preview("Test", changes).together(1, 2);
    engine.run(&preview, &mut yes).expect("runs");
    let copies = engine.take_out(1, 1, &p(r"D:\Out")).expect("taken out");
    let want = [r"D:\Out\CURRENT", r"D:\Out\more\1.ldb"].map(p);
    assert_eq!(copies, want);
}

/// The journal's lines reached the disk and some of the moves didn't: the lines say "done", or "undone", of
/// files that aren't there. The start asks the disk, and a purge deletes no half of anything.
#[test]
fn moves_lost_after_their_lines_are_found() {
    let before = disk(&world().0);
    let id = |env: &Env, p: &Path| env.fake.file_id(p).expect("read").expect("there");
    for lost in 1..8_u8 {
        let (env, changes) = world();
        let rights = DB.map(|name| env.fake.security(&at(name)).expect("rights"));
        drop(clean(&env, changes));
        let mut sys = env.fake.clone();
        let of = |n: &usize| lost & (1 << *n) != 0;
        for n in (0..3).filter(of) {
            let (from, to) = (held(&env, n as u32 + FIRST), at(DB[n]));
            let (file, folder) = (id(&env, &from), id(&env, &p(r"D:\Junk")));
            sys.set_file_security(&from, file, &rights[n]).expect("ok");
            sys.move_path(&from, &to, file, folder).expect("ok");
        }
        // One that nothing settles: its new database is there before the start.
        let taken = lost & 1 == 0;
        if taken {
            env.fake.put_file(&at(DB[0]), 77);
        }
        let (mut engine, recovery) = env.reopen();
        let now = stand(&env).1;
        assert!(
            [[true; 3], [false; 3]].contains(&now),
            "{lost:03b}: {now:?}"
        );
        assert!(recovery.halves.is_empty(), "{lost:03b}");
        // Made as the lines say after all, there is nothing to be told.
        assert_eq!(recovery.found.is_empty(), taken, "{lost:03b}");
        if taken {
            env.fake.take_away(&at(DB[0]));
        }
        let undo = engine.undo_batch(1, force(false));
        assert!(undo.failed.is_empty(), "{lost:03b}: {:?}", undo.failed);
        assert_eq!(disk(&env), before, "{lost:03b}");
    }
    // The other way round: undone, and a file is still held.
    for lost in 1..8_u8 {
        let (env, changes) = world();
        let (mut engine, _) = clean(&env, changes);
        assert!(engine.undo_batch(1, force(false)).failed.is_empty());
        drop(engine);
        let mut sys = env.fake.clone();
        let of = |n: &usize| lost & (1 << *n) != 0;
        for n in (0..3).filter(of) {
            let (from, to) = (at(DB[n]), held(&env, n as u32 + FIRST));
            let folder = to.ancestors().skip(1).find(|a| exists(&env, a));
            let folder = id(&env, folder.expect("the engine's folder"));
            sys.move_path(&from, &to, id(&env, &from), folder)
                .expect("ok");
        }
        drop(env.reopen());
        assert_eq!(stand(&env), ALL_HERE, "{lost:03b}");
    }
}

/// Sets that share a file, whichever way: none of both goes, and what is in neither does.
#[test]
fn sets_that_share_a_file_stay() {
    for (one, two) in [
        ((2, 3), (3, 4)),
        ((3, 4), (2, 3)),
        ((2, 4), (3, 3)),
        ((3, 3), (2, 4)),
        ((2, 4), (2, 4)),
        ((2, 3), (2, 4)),
    ] {
        let (env, changes) = world();
        let mut engine = env.open();
        let preview = engine
            .preview("Test", changes)
            .together(one.0, one.1)
            .together(two.0, two.1);
        for item in &preview.items()[1..4] {
            assert_eq!(item.action, Action::Refused(Refusal::TwoSets), "{one:?}");
        }
        let report = engine.run(&preview, &mut yes).expect("runs");
        assert_eq!(report.done, vec![1, 5], "{one:?} {two:?}");
        assert_eq!(stand(&env), ALL_HERE);
    }
}

/// Only files to clean can be a set.
#[test]
fn a_set_with_something_that_is_no_file_stays() {
    let (env, mut changes) = world();
    env.fake.put_dir(&at("folder"));
    changes[2] = Change::Clean {
        path: at("folder"),
        root: p(r"D:\Junk"),
    };
    let engine = env.open();
    let preview = preview(&engine, changes);
    let action = |n: usize| preview.items()[n].action.clone();
    assert_eq!(action(2), Action::Refused(Refusal::NotAFile));
    for n in [1, 3] {
        assert!(matches!(action(n), Action::Refused(Refusal::OfSet(3, _))));
    }
}

/// An item's age limit, whether it is told before or after what belongs together.
#[test]
fn one_that_is_too_recent_keeps_all_of_it() {
    for set_first in [false, true] {
        let (env, changes) = world();
        env.fake.advance(Duration::from_secs(3600));
        let limit = env.fake.now();
        env.fake.advance(Duration::from_secs(1));
        env.fake.stir(&at(DB[1]));
        let engine = env.open();
        let preview = engine.preview("Test", changes);
        let preview = match set_first {
            true => preview.together(FIRST, LAST).settled_before(1, 5, limit),
            false => preview.settled_before(1, 5, limit).together(FIRST, LAST),
        };
        let left: Vec<_> = preview.items().iter().map(|i| i.left()).collect();
        let recent = Some(Left::Recent);
        assert_eq!(left, vec![None, recent, recent, recent, None]);
    }
}

/// Any line about one of its files lost: what is left of the set isn't taken for all of it, and nothing
/// is put back in part.
#[test]
fn a_set_with_a_line_lost_doesnt_come_back_in_part() {
    for lost in FIRST..=LAST {
        let (env, changes) = world();
        drop(clean(&env, changes));
        let file = env.dir().join(FILE);
        let all = fs::read_to_string(&file).expect("journal");
        let kept: String = all
            .split_inclusive('\n')
            .filter(|l| !(l.contains(r#""intent""#) && l.contains(&format!(r#""seq":{lost},"#))))
            .collect();
        assert!(kept.len() < all.len());
        fs::write(&file, kept).expect("journal");
        let (mut engine, _) =
            Engine::open_damaged(env.fake.clone(), env.config()).expect("repaired");
        for forced in [false, true] {
            let undo = engine.undo_batch(1, force(forced));
            for (_, seq, why) in &undo.failed {
                assert!((FIRST..=LAST).contains(seq), "{seq}: {why:?}");
                assert!(matches!(why, UndoError::HoldingMissing(_)), "{why:?}");
            }
            assert_eq!(undo.failed.len(), 2, "{lost}");
            assert_eq!(stand(&env), ALL_HELD, "{lost}");
        }
    }
}

/// Every reason for which one file stays, whichever file it is and whenever it shows: before the
/// preview, at the second look before the first change is made, or when the set is opened. All of the set
/// stays, each file with a reason, and the others go.
#[test]
fn whatever_keeps_one_keeps_all_of_it() {
    type Do = fn(&FakeSystem, &Path);
    // The last: whether the opened file tells it too, or only the looks before.
    let reasons: [(&str, Do, bool); 13] = [
        ("too recent", |f, p| f.stir(p), true),
        ("in use", |f, p| f.open_elsewhere(p), true),
        ("written", |f, p| f.touch(p, 99), true),
        ("read-only", |f, p| f.set_read_only(p), true),
        ("in the cloud", |f, p| f.keep_in_cloud(p), true),
        ("a database", |f, p| f.starts(p, Head::Database), true),
        ("unreadable", |f, p| f.starts(p, Head::Unreadable), true),
        (
            "gone",
            |f, p| {
                f.take_away(p);
            },
            true,
        ),
        (
            "another file",
            |f, p| {
                f.take_away(p);
                f.put_file(p, 9);
                f.stir(p);
            },
            true,
        ),
        (
            "a folder",
            |f, p| {
                f.take_away(p);
                f.put_dir(p);
            },
            true,
        ),
        (
            "a link",
            |f, p| {
                f.take_away(p);
                f.junction(p, &at("elsewhere"));
            },
            true,
        ),
        (
            "on another drive",
            |f, p| f.set_volume(p, FakeSystem::drive('X')),
            false,
        ),
        ("without an identity", |f, p| f.without_ids(p), false),
    ];
    for (what, act, at_the_open) in reasons {
        for name in DB {
            for when in ["preview", "second look", "open"] {
                if when == "open" && !at_the_open {
                    continue;
                }
                let what = format!("{what}, {name}, {when}");
                let (env, changes) = world();
                env.fake.put_dir(&at("elsewhere"));
                env.fake.advance(Duration::from_secs(60));
                let limit = env.fake.now();
                env.fake.advance(Duration::from_secs(60));
                let mut engine = env.open();
                let path = at(name);
                if when == "preview" {
                    act(&env.fake, &path);
                }
                // The limit last, as a caller may.
                let preview = preview(&engine, changes).settled_before(1, 5, limit);
                match when {
                    "second look" => act(&env.fake, &path),
                    "open" => env.fake.before_op(Op::OpenSet, 0, move |f| act(f, &path)),
                    _ => {}
                }
                let report = engine.run(&preview, &mut yes).expect("batch runs");
                assert_eq!(report.outcome, Outcome::Complete, "{what}");
                assert_eq!(report.done, vec![1, 5], "{what}");
                assert_eq!(stand(&env).1, [false; 3], "{what}");
                let told = |seq: u32| {
                    let item = &preview.items()[seq as usize - 1];
                    item.left().is_some() || report.left.iter().any(|l| l.0 == seq)
                };
                assert!((FIRST..=LAST).all(told), "{what}: {:?}", report.left);
            }
        }
    }
}

/// The reasons that lie in what was asked for, not in the file: excluded, outside its item's folder, a path
/// that is never followed, and one that an earlier change has already.
#[test]
fn whatever_the_caller_got_wrong_for_one_keeps_all_of_it() {
    let clean_of = |path: PathBuf, root: PathBuf| Change::Clean { path, root };
    for n in 1..=3 {
        for what in ["excluded", "outside", "dots", "relative", "twice"] {
            let (env, mut changes) = world();
            env.fake.put_dir(&p(r"D:\Other"));
            let path = at(DB[n - 1]);
            let mut exclusions = crate::Exclusions::default();
            match what {
                "excluded" => exclusions.paths.push(path),
                "outside" => changes[n] = clean_of(path, p(r"D:\Other")),
                "dots" => {
                    changes[n] = clean_of(p(r"D:\Junk\.").join(DB[n - 1]), p(r"D:\Junk"));
                }
                "relative" => changes[n] = clean_of(p(DB[n - 1]), p(r"D:\Junk")),
                // The first change has it: that one goes by itself only when it isn't in the set.
                _ => changes[n] = changes[0].clone(),
            }
            let mut engine = env.open();
            let preview = engine
                .preview_excluding("Test", changes, exclusions)
                .together(FIRST, LAST);
            for item in &preview.items()[1..4] {
                assert!(matches!(item.action, Action::Refused(_)), "{what} {n}");
            }
            let report = engine.run(&preview, &mut yes).expect("batch runs");
            assert_eq!(report.done, vec![1, 5], "{what} {n}");
            assert_eq!(stand(&env), ALL_HERE, "{what} {n}");
        }
    }
}

/// Thousands of sets in one clean: each is found by its number, not by going through all of them.
#[test]
fn a_set_is_found_without_going_through_all_files() {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Junk"));
    let mut changes = Vec::new();
    for n in 1..=9_000 {
        env.fake.put_file(&at(&n.to_string()), 1);
        changes.push(Change::Clean {
            path: at(&n.to_string()),
            root: p(r"D:\Junk"),
        });
    }
    let engine = env.open();
    let mut preview = engine.preview("Test", changes);
    LOOKED.set(0);
    for first in (1..=9_000).step_by(3) {
        preview = preview.together(first, first + 2);
    }
    // Each file once, and not all files for each set.
    assert_eq!(LOOKED.get(), 9_000);
    assert_eq!(preview.items().len(), 9_000);
}
