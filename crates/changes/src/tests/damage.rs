//! A journal that was damaged: a write a power cut left unfinished is told from damage, nothing
//! of it is lost without a word, and what is held can still be put back.

use super::holding::forge;
use super::*;
use crate::journal::{FILE, JournalError};
use crate::{BatchKind, EngineError, ErrorKind, FileId, RegValue, Status, UndoError, UndoOptions};
use std::fs;
use std::time::Duration;

const DAY: Duration = Duration::from_secs(24 * 3600);
const A: &str = r"D:\Junk\a.tmp";
const B: &str = r"D:\Junk\b.tmp";
const C: &str = r"D:\Junk\c.tmp";

/// Three files held, one of them put back again.
fn three_held() -> Env {
    let env = Env::new();
    env.fake.put_dir(&p(r"D:\Junk"));
    let mut engine = env.open();
    let files = [A, B, C].map(|f| {
        env.fake.put_file(&p(f), 5);
        Change::remove(p(f))
    });
    assert_eq!(run(&mut engine, files.to_vec()).done, vec![1, 2, 3]);
    engine
        .undo_change(1, 2, UndoOptions::default())
        .expect("undo");
    env
}

fn bytes(env: &Env) -> Vec<u8> {
    fs::read(env.dir().join(FILE)).expect("journal")
}

fn write(env: &Env, bytes: &[u8]) {
    fs::write(env.dir().join(FILE), bytes).expect("journal written");
}

fn lines(env: &Env) -> Vec<Vec<u8>> {
    let all = bytes(env);
    all.split_inclusive(|&b| b == b'\n')
        .map(<[u8]>::to_vec)
        .collect()
}

/// The line `open` calls damaged; the journal is left as it was.
fn damaged_line(env: &Env) -> usize {
    let before = bytes(env);
    let line = match Engine::open(env.fake.clone(), env.config()) {
        Err(EngineError::Journal(JournalError::Corrupt { line })) => line,
        Err(e) => panic!("{e}"),
        Ok(_) => panic!("opened a damaged journal"),
    };
    assert_eq!(bytes(env), before);
    line
}

/// What was cut off the journal's end, saved beside it.
fn saved(env: &Env) -> Vec<Vec<u8>> {
    let mut found: Vec<PathBuf> = fs::read_dir(env.dir())
        .expect("folder")
        .map(|e| e.expect("entry").path())
        .filter(|f| {
            f.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("journal.cut-"))
        })
        .collect();
    found.sort();
    found.iter().map(|f| fs::read(f).expect("saved")).collect()
}

fn repaired(env: &Env) -> Engine<FakeSystem> {
    match Engine::open_damaged(env.fake.clone(), env.config()) {
        Ok((engine, _)) => engine,
        Err(e) => panic!("{e}"),
    }
}

/// Damages a line's record, its line end left.
fn spoil(line: &mut [u8]) {
    let middle = line.len() / 2;
    line[middle] ^= 1;
}

#[test]
fn whole_lines_at_the_end_that_dont_read_are_damage() {
    let env = three_held();
    let good = bytes(&env);
    let count = lines(&env).len();
    write(&env, &[&good[..], b"{not json\n{nor this\n"].concat());
    assert_eq!(damaged_line(&env), count + 1);
}

#[test]
fn one_changed_character_in_the_last_line_is_damage() {
    let env = three_held();
    let count = lines(&env).len();
    let mut all = bytes(&env);
    // A digit of its time: as JSON it still reads.
    let at = all.iter().rposition(u8::is_ascii_digit).expect("a digit");
    all[at] ^= 1;
    write(&env, &all);
    assert_eq!(damaged_line(&env), count);
}

#[test]
fn a_line_that_is_gone_or_there_twice_is_damage() {
    let env = three_held();
    let good = lines(&env);
    let mut gone = good.clone();
    gone.remove(3);
    write(&env, &gone.concat());
    assert_eq!(damaged_line(&env), 4);
    let mut twice = good.clone();
    twice.insert(4, good[3].clone());
    write(&env, &twice.concat());
    assert_eq!(damaged_line(&env), 5);
}

/// What a cut write leaves: part of a line. It is taken off, and saved first.
#[test]
fn what_a_power_cut_leaves_at_the_end_is_saved_and_taken_off() {
    let env = three_held();
    let good = bytes(&env);
    let part = lines(&env)[3][..20].to_vec();
    let tails = [part.clone(), part[..1].to_vec()];
    for (n, tail) in tails.iter().enumerate() {
        write(&env, &[&good[..], tail].concat());
        drop(env.open());
        assert_eq!(bytes(&env), good, "tail {n}");
        let saved = saved(&env);
        assert_eq!((saved.len(), &saved[n]), (n + 1, tail));
    }
}

/// A line far longer than what is read from the disk at a time: read whole, and one that was cut
/// is still told from it.
#[test]
fn a_very_long_line_is_read_whole() {
    let env = three_held();
    let title = "long ".repeat(20_000);
    let mut engine = env.open();
    env.fake.put_file(&p(r"D:\Junk\d.tmp"), 5);
    let preview = engine.preview(&title, vec![Change::remove(p(r"D:\Junk\d.tmp"))]);
    engine.run(&preview, &mut yes).expect("batch runs");
    drop(engine);
    let batch = env
        .open()
        .batch(2)
        .map(|b| (b.title.clone(), b.steps.len()));
    assert_eq!(batch, Some((title.clone(), 1)));
    let good = bytes(&env);
    let long = lines(&env).into_iter().find(|l| l.len() > title.len());
    let part = &long.expect("the long line")[..50_000];
    write(&env, &[&good[..], part].concat());
    drop(env.open());
    assert_eq!(bytes(&env), good);
    assert_eq!(saved(&env), vec![part.to_vec()]);
}

/// A power cut can leave zeros in the place of a write that never arrived, at the very end. Zeros
/// anywhere else are damage, and so are zeros at the end where finished lines stood: something is
/// held then that no line tells of. Never an empty journal, and never one that just ends there.
#[test]
fn zeros_are_damage_where_lines_were_lost() {
    let count = lines(&three_held()).len();
    let mut cases = Vec::new();
    for from in 0..count {
        // This record, with its line end and without, and all from here on.
        cases.extend([
            (from, 1, true),
            (from, 1, false),
            (from, count - from, false),
        ]);
    }
    for (from, n, end) in cases {
        let env = three_held();
        // What is held is on the fake's disk only; the look for what no line tells of reads the real one.
        for seq in ["1", "3"] {
            let item = env.dir().join(crate::HOLDING).join("b1").join(seq);
            fs::write(item, b"held").expect("item");
        }
        let mut all = lines(&env);
        for line in &mut all[from..from + n] {
            let kept = line.len() - usize::from(end);
            line[..kept].fill(0);
        }
        let damaged = all.concat();
        write(&env, &damaged);
        let what = format!("{n} from line {from}, line end kept: {end}");
        // The first six lines tell of all that is held: the rest is outcomes, looked up again.
        if !end && from + n == count && from >= 6 {
            let engine = env.reopen().0;
            for seq in [1, 3] {
                let step = &engine.batch(1).expect("batch").steps[&seq];
                assert_eq!(step.status, Status::Done, "{what}, {seq}");
            }
            assert_eq!(saved(&env).len(), 1, "{what}");
            continue;
        }
        assert_eq!(damaged_line(&env), from + 1, "{what}");
        let before = env.fake.paths();
        let engine = repaired(&env);
        assert_eq!(env.fake.paths(), before, "{what}");
        let aside = env.dir().join("journal.damaged-1.jsonl");
        assert_eq!(fs::read(aside).expect("kept"), damaged, "{what}");
        // What was held is held, whatever the lines that are left say.
        for seq in [1, 3] {
            if let Some(step) = engine.batch(1).and_then(|b| b.steps.get(&seq)) {
                assert_eq!(step.status, Status::Done, "{what}, {seq}");
            }
        }
    }
}

/// A journal none of whose lines is whole isn't a new one.
#[test]
fn a_journal_without_one_whole_line_is_damage() {
    let env = three_held();
    let first = lines(&env)[0].clone();
    write(&env, &first[..first.len() - 1]);
    assert_eq!(damaged_line(&env), 1);
}

/// Whichever line is lost, the journal opens on demand: nothing is deleted or moved by that, what
/// is held is shown with its old place, and goes back there.
#[test]
fn a_damaged_journal_opens_from_its_good_lines() {
    let count = lines(&three_held()).len();
    for lost in 0..count {
        let env = three_held();
        let mut all = lines(&env);
        let text = String::from_utf8_lossy(&all[lost]).into_owned();
        spoil(&mut all[lost]);
        let damaged = all.concat();
        write(&env, &damaged);
        assert_eq!(damaged_line(&env), lost + 1);
        let before = env.fake.paths();
        let mut engine = repaired(&env);
        assert_eq!(env.fake.paths(), before, "line {lost}: {text}");
        // The damaged one is kept as it was.
        let aside = env.dir().join("journal.damaged-1.jsonl");
        assert_eq!(fs::read(aside).expect("kept"), damaged);
        // Without its intent, a change's place isn't known any more.
        let unknown =
            |seq: u32| text.contains("\"intent\"") && text.contains(&format!("\"seq\":{seq},"));
        for (seq, path) in [(1, A), (3, C)] {
            let step = engine.batch(1).and_then(|b| b.steps.get(&seq));
            if unknown(seq) {
                assert!(step.is_none(), "line {lost}: {text}");
                continue;
            }
            let step = step.unwrap_or_else(|| panic!("line {lost}: {text}"));
            assert_eq!(step.step.change, Change::remove(p(path)));
            assert_eq!(step.status, Status::Done, "line {lost}: {text}");
            engine
                .undo_change(1, seq, UndoOptions { force: true })
                .unwrap_or_else(|e| panic!("line {lost}, {seq}: {e}"));
            assert!(exists(&env, &p(path)));
        }
        if let Some(step) = engine.batch(1).and_then(|b| b.steps.get(&2)) {
            assert_eq!(step.status, Status::Undone, "line {lost}: {text}");
        }
        drop(engine);
        // From here on it is a journal like any other.
        let after = env.fake.paths();
        drop(env.open());
        assert_eq!(env.fake.paths(), after);
    }
}

/// A deletion that had begun is finished by a usual start, but not from a damaged journal: not
/// then, and not at the next start either.
#[test]
fn a_damaged_journal_deletes_nothing() {
    let env = three_held();
    forge(&env, |lines| {
        let mut purge = lines.last().cloned().expect("a line");
        purge["t"] = "purge_intent".into();
        purge["seq"] = 1.into();
        lines.push(purge);
    });
    let mut all = lines(&env);
    // The restore point's line, or whichever comes third: not one of file 1.
    spoil(&mut all[2]);
    write(&env, &all.concat());
    let before = env.fake.paths();
    drop(repaired(&env));
    assert_eq!(env.fake.paths(), before);
    let mut engine = env.open();
    assert_eq!(env.fake.paths(), before);
    engine
        .undo_change(1, 1, UndoOptions::default())
        .expect("undo");
    assert!(exists(&env, &p(A)));
}

/// The line that says whose batch it was is lost: nobody's in particular isn't "mine". The person
/// can still say so.
#[test]
fn a_batch_of_an_unknown_account_is_undone_only_when_told_to() {
    let env = three_held();
    let mut all = lines(&env);
    let batch = all
        .iter()
        .position(|l| String::from_utf8_lossy(l).contains("\"t\":\"batch\""))
        .expect("the batch's line");
    spoil(&mut all[batch]);
    write(&env, &all.concat());
    let mut engine = repaired(&env);
    assert_eq!(engine.batch(1).expect("batch").account, None);
    let refused = engine.undo_change(1, 1, UndoOptions::default());
    assert_eq!(refused, Err(UndoError::OtherAccount));
    let purge = engine
        .purge(crate::BatchKind::Other, env.fake.now())
        .expect("purge");
    assert_eq!(purge.purged, vec![]);
    engine
        .undo_change(1, 1, UndoOptions { force: true })
        .expect("undo");
    assert!(exists(&env, &p(A)));
}

/// A held item whose change isn't in the journal is shown, not passed over.
#[test]
fn a_held_item_without_a_change_is_shown() {
    let env = three_held();
    let folder = env.dir().join(crate::HOLDING).join("b1");
    let stray = folder.join("7");
    fs::write(&stray, b"held").expect("item");
    fs::write(folder.join("1"), b"held").expect("item");
    let engine = env.open();
    assert_eq!(engine.stray_items(), vec![(1, stray.clone())]);
    assert!(stray.exists());
}

/// Windows 7 gives a drive a number of 32 bits, later ones 64 with the same low half: a file held
/// before an upgrade is known after it.
#[test]
fn a_file_is_known_again_after_an_upgrade_from_windows_7() {
    let id = |volume, id| FileId {
        volume,
        id,
        links: 1,
    };
    let now = id(0x1234_5678_9ABC_DEF0, 42);
    assert!(now.same(&now));
    assert!(now.same(&id(0x9ABC_DEF0, 42)) && id(0x9ABC_DEF0, 42).same(&now));
    assert!(!now.same(&id(0x9ABC_DEF0, 43)));
    assert!(!now.same(&id(0x9ABC_DEF1, 42)));
    // Both 64 bits: all of them count.
    assert!(!now.same(&id(0x1234_5679_9ABC_DEF0, 42)));

    // The whole way: held on Windows 7, put back and deleted on Windows 10.
    let env = three_held();
    let long = 0x1234_5678 << 32 | FakeSystem::drive('D');
    let temp = env.tmp.path().parent().unwrap_or(env.tmp.path());
    env.fake.set_volume(&p(r"D:\"), long);
    env.fake.set_volume(temp, long);
    let mut engine = env.open();
    engine
        .undo_change(1, 1, UndoOptions::default())
        .expect("undo");
    assert!(exists(&env, &p(A)));
    env.fake.advance(std::time::Duration::from_secs(60));
    let purge = engine
        .purge(crate::BatchKind::Other, env.fake.now())
        .expect("purge");
    assert_eq!((purge.purged, purge.failed), (vec![(1, 3)], vec![]));
}

/// Wherever the journal is cut or changed, it opens, by itself or on demand, and each file that is
/// held is shown: with its old place, or by where it lies when no line names it any more. What
/// was taken off is kept.
#[test]
fn wherever_it_is_damaged_every_held_file_is_shown() {
    let whole = lines(&three_held());
    let mut places = Vec::new();
    let mut start = 0;
    for line in &whole {
        let end = start + line.len();
        // Its first characters, its middle, its last one and its line end.
        places.extend([start, start + 1, start + line.len() / 2, end - 2, end - 1]);
        start = end;
    }
    for cut in [true, false] {
        for &at in &places {
            let env = three_held();
            let holding = env.dir().join(crate::HOLDING);
            // (The fake's held files, on the disk too, where the engine lists its own folder.)
            for name in ["1", "3"] {
                fs::write(holding.join("b1").join(name), b"held").expect("item");
            }
            let mut all = bytes(&env);
            match cut {
                true => all.truncate(at),
                false => all[at] ^= 1,
            }
            write(&env, &all);
            let what = format!("cut: {cut}, at {at}");
            let before = env.fake.paths();
            let engine = match Engine::open(env.fake.clone(), env.config()) {
                Ok((engine, _)) => engine,
                Err(EngineError::Journal(JournalError::Corrupt { .. })) => repaired(&env),
                Err(e) => panic!("{what}: {e}"),
            };
            assert_eq!(env.fake.paths(), before, "{what}");
            for (seq, name, path) in [(1, "1", A), (3, "3", C)] {
                let named = engine
                    .batch(1)
                    .and_then(|b| b.steps.get(&seq))
                    .is_some_and(|s| {
                        s.status == Status::Done && s.step.change == Change::remove(p(path))
                    });
                let shown = engine.orphaned() == vec![1]
                    || engine
                        .stray_items()
                        .contains(&(1, holding.join("b1").join(name)));
                assert!(named || shown, "{what}: {path}");
            }
            // What doesn't read any more is still there to look at.
            let kept = fs::read_dir(env.dir()).expect("folder").any(|e| {
                let name = e.expect("entry").file_name();
                let name = name.to_string_lossy().into_owned();
                name.starts_with("journal.cut-") || name.starts_with("journal.damaged-")
            });
            let clean_cut = cut && (at == 0 || all.ends_with(b"\n"));
            assert_eq!(kept, !clean_cut, "{what}");
        }
    }
}

/// The first line's format is believed only when its checksum is right: with one digit changed the
/// journal is a damaged one, not an old or a newer one that nothing could open.
#[test]
fn a_changed_format_digit_is_damage() {
    for digit in *b"27" {
        let env = three_held();
        let mut all = bytes(&env);
        let at = all
            .iter()
            .position(|&b| b == b'}')
            .expect("the header's end")
            - 1;
        assert_eq!(all[at], b'0' + crate::journal::FORMAT as u8);
        all[at] = digit;
        write(&env, &all);
        assert_eq!(damaged_line(&env), 1);
        let engine = repaired(&env);
        for seq in [1, 3] {
            let step = engine.batch(1).and_then(|b| b.steps.get(&seq));
            assert_eq!(step.expect("the change").status, Status::Done);
        }
    }
}

/// A newer format's journal is left alone, also when the line that names the format is lost: its
/// other lines are never read as this format's.
#[test]
fn a_newer_formats_lines_are_never_read_as_ours() {
    use crate::journal::FORMAT;
    let newer = FORMAT + 1;
    for lost in [false, true] {
        let env = three_held();
        let mut all = Vec::new();
        for line in lines(&env) {
            let text = String::from_utf8(line).expect("text");
            let mut parts = text.trim_end().splitn(3, ' ');
            let (n, _, json) = (parts.next(), parts.next(), parts.next());
            let (n, json) = (n.expect("number"), json.expect("record"));
            let json = json.replace(
                &format!("\"format\":{FORMAT}"),
                &format!("\"format\":{newer}"),
            );
            let sum = crate::engine::digest(format!("{newer} {n} {json}").as_bytes());
            all.push(format!("{n} {sum} {json}\n").into_bytes());
        }
        if lost {
            spoil(&mut all[0]);
        }
        let all = all.concat();
        write(&env, &all);
        for damaged in [false, true] {
            let opened = match damaged {
                false => Engine::open(env.fake.clone(), env.config()),
                true => Engine::open_damaged(env.fake.clone(), env.config()),
            };
            match opened {
                Err(EngineError::Journal(JournalError::NewerFormat(n))) if n == newer => {}
                Err(e) => panic!("header lost: {lost}: {e}"),
                Ok(_) => panic!("header lost: {lost}: opened a newer journal"),
            }
            assert_eq!(bytes(&env), all, "header lost: {lost}");
        }
    }
}

/// A line with a right checksum and the highest number there is: damage like any other.
#[test]
fn a_line_with_the_highest_number_is_damage() {
    let env = three_held();
    let count = lines(&env).len();
    let last = crate::journal::line(u64::MAX, r#"{"t":"purged","batch":1,"seq":1,"time":0}"#);
    write(&env, &[&bytes(&env)[..], last.as_bytes()].concat());
    assert_eq!(damaged_line(&env), count + 1);
}

/// Spoils the first line that has `text` in it.
fn lose(env: &Env, text: &str) {
    let mut all = lines(env);
    let at = all
        .iter()
        .position(|l| String::from_utf8_lossy(l).contains(text))
        .expect("the line");
    spoil(&mut all[at]);
    write(env, &all.concat());
}

/// Whose batch it was isn't known any more: the person can still have everything back that is told
/// without knowing it. What is each account's own registry isn't.
#[test]
fn what_isnt_an_accounts_own_goes_back_though_the_account_is_lost() {
    let env = Env::new();
    let (log, traces, mine) = (
        p(r"D:\Logs\app.log"),
        hklm(r"SOFTWARE\Traces"),
        hkcu(r"Software\App"),
    );
    env.fake.put_file(&log, 9);
    env.fake.put_value(&traces, "v", RegValue::dword(1));
    env.fake.put_value(&mine, "seen", RegValue::dword(1));
    let mut engine = env.open();
    let changes = vec![
        Change::Truncate {
            path: log.clone(),
            root: None,
        },
        Change::DeleteKey {
            key: traces.clone(),
        },
        Change::DeleteValue {
            key: mine.clone(),
            name: "seen".to_owned(),
        },
    ];
    assert_eq!(run(&mut engine, changes).done, vec![1, 2, 3]);
    drop(engine);
    lose(&env, "\"t\":\"batch\"");
    let mut engine = repaired(&env);
    for seq in [1, 2, 3] {
        let undo = engine.undo_change(1, seq, UndoOptions::default());
        assert_eq!(undo, Err(UndoError::OtherAccount), "{seq}");
    }
    let force = UndoOptions { force: true };
    engine.undo_change(1, 1, force).expect("the emptied file");
    assert_eq!(env.fake.file(&log).expect("the file").size, 9);
    engine.undo_change(1, 2, force).expect("the computer's key");
    assert!(env.fake.key_exists(&traces));
    assert_eq!(
        engine.undo_change(1, 3, force),
        Err(UndoError::OtherAccount)
    );
    assert_eq!(env.fake.value(&mine, "seen"), None);
}

/// An account's own registry isn't compared with this account's to settle a cut change when
/// nobody knows whose it was.
#[test]
fn a_cut_change_of_an_unknown_accounts_registry_stays_unsettled() {
    let env = Env::new();
    let mine = hkcu(r"Software\App");
    env.fake.put_value(&mine, "seen", RegValue::dword(1));
    let mut engine = env.open();
    let change = Change::DeleteValue {
        key: mine,
        name: "seen".to_owned(),
    };
    assert_eq!(run(&mut engine, vec![change]).done, vec![1]);
    drop(engine);
    forge(&env, |lines| {
        lines.retain(|l| l["t"] != "done" && l["t"] != "end");
    });
    lose(&env, "\"t\":\"batch\"");
    let engine = repaired(&env);
    let step = engine.batch(1).and_then(|b| b.steps.get(&1));
    assert_eq!(step.expect("the change").status, Status::Pending);
}

/// A later clean of the same file whose deletion lines are lost is unknown, and nothing of it is
/// held: it doesn't keep the earlier one from going back. What is at the place by then stays.
#[test]
fn a_lost_deletion_doesnt_block_the_file_held_before_it() {
    for taken in [false, true] {
        let env = Env::new();
        let file = p(r"D:\Junk\cache.tmp");
        env.fake.put_dir(&p(r"D:\Junk"));
        let mut engine = env.open();
        env.fake.put_file(&file, 5);
        run(&mut engine, vec![Change::remove(file.clone())]);
        env.fake.put_file(&file, 6);
        let preview = engine
            .preview("Test", vec![Change::remove(file.clone())])
            .deleting_at_once();
        let report = engine.run(&preview, &mut yes).expect("batch runs");
        assert_eq!(report.deleted, vec![1]);
        drop(engine);
        // Zeros over all from the second batch's deletion on.
        let mut all = lines(&env);
        let from = all
            .iter()
            .position(|l| String::from_utf8_lossy(l).contains("\"purge_intent\""))
            .expect("the deletion");
        for line in &mut all[from..] {
            line.fill(0);
        }
        write(&env, &all.concat());
        if taken {
            env.fake.put_file(&file, 7);
        }
        let mut engine = repaired(&env);
        let undo = engine.undo_change(1, 1, UndoOptions { force: true });
        let size = env.fake.file(&file).expect("a file").size;
        let held = env.dir().join(crate::HOLDING).join("b1").join("1");
        if taken {
            // Never over what is there now: this one stays held, and the answer says why.
            assert!(
                matches!(&undo, Err(UndoError::System(e)) if e.kind == ErrorKind::AlreadyExists),
                "{undo:?}"
            );
            assert_eq!((size, exists(&env, &held)), (7, true));
        } else {
            assert_eq!(undo, Ok(()));
            assert_eq!((size, exists(&env, &held)), (5, false));
        }
    }
}

/// What was about to be deleted, when it isn't a file told by its id, is said to be just that.
#[test]
fn a_copy_that_was_about_to_be_deleted_is_told_so() {
    let env = Env::new();
    let log = p(r"D:\Logs\app.log");
    env.fake.put_file(&log, 9);
    let mut engine = env.open();
    run(
        &mut engine,
        vec![Change::Truncate {
            path: log,
            root: None,
        }],
    );
    drop(engine);
    forge(&env, |lines| {
        let mut purge = lines.last().cloned().expect("a line");
        purge["t"] = "purge_intent".into();
        purge["seq"] = 1.into();
        lines.push(purge);
    });
    lose(&env, "\"t\":\"end\"");
    let engine = repaired(&env);
    let step = engine.batch(1).and_then(|b| b.steps.get(&1));
    let told = Status::Unknown("it was about to be deleted".to_owned());
    assert_eq!(step.expect("the change").status, told);
}

/// The app may end right after the start that made the repair: later ones tell it again, until the
/// person has seen it. Only what comes after that is news.
#[test]
fn damage_is_told_at_every_start_until_it_was_seen() {
    let env = three_held();
    let hurt = |env: &Env| {
        let mut all = lines(env);
        spoil(&mut all[1]);
        write(env, &all.concat());
    };
    hurt(&env);
    drop(repaired(&env));
    let (mut engine, told) = env.reopen();
    assert_eq!(told.damage.len(), 1);
    assert_eq!(told.damage[0].lines, 1);
    assert_eq!(told.damage[0].kept, "journal.damaged-1.jsonl");
    assert!(env.dir().join(&told.damage[0].kept).exists());
    // Dropping old batches from the journal doesn't drop it.
    for _ in 0..2 {
        let batch = run(&mut engine, vec![Change::remove(p(B))]).batch;
        let undo = engine.undo_batch(batch.expect("a batch"), UndoOptions::default());
        assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    }
    // A purge takes the undone batch's empty folder, and what is still held.
    env.fake.advance(DAY);
    engine
        .purge(BatchKind::Other, env.fake.now())
        .expect("purge");
    assert!(engine.compact().expect("compact") > 0);
    drop(engine);
    let (mut engine, told) = env.reopen();
    assert_eq!(told.damage.len(), 1);
    engine.damage_seen().expect("written");
    drop(engine);
    let (engine, told) = env.reopen();
    assert_eq!(told.damage, vec![]);
    drop(engine);
    hurt(&env);
    drop(repaired(&env));
    let (_, told) = env.reopen();
    assert_eq!(told.damage.len(), 1);
    assert_eq!(told.damage[0].kept, "journal.damaged-2.jsonl");
}

/// A virus scanner takes a held file away: no undo of it can come first, so an earlier file of the
/// same place isn't held back by it. One that is still held is waited for.
#[test]
fn a_held_file_that_is_gone_doesnt_block_an_earlier_one() {
    let env = Env::new();
    let mut engine = env.open();
    for size in [1, 2] {
        env.fake.put_file(&p(A), size);
        run(&mut engine, vec![Change::remove(p(A))]);
    }
    let undo = |engine: &mut Engine<FakeSystem>, batch| {
        engine.undo_change(batch, 1, UndoOptions::default())
    };
    assert!(undo(&mut engine, 1).is_err(), "the later one comes first");
    let later = env.dir().join(crate::HOLDING).join("b2").join("1");
    assert!(exists(&env, &later) && env.fake.take_away(&later));
    undo(&mut engine, 1).expect("the earlier one goes back");
    assert!(exists(&env, &p(A)));
    assert!(undo(&mut engine, 2).is_err());
}
