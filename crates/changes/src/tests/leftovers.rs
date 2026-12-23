//! What a cut before the lines leaves: copies of keys that no line of the journal tells of. The next
//! start removes one only when its key is as the copy has it.

use super::*;
use crate::journal::{FILE, JournalError};
use crate::{EngineError, HOLDING, RegValue};
use std::fs;

fn key(i: u32) -> RegKey {
    hkcu(&format!(r"Software\Left\k{i}"))
}

fn copy(env: &Env, name: &str) -> PathBuf {
    env.dir().join(HOLDING).join("b1").join(name)
}

/// Two keys saved, a third half saved, and then the program was cut: no line but the batch's first ones.
fn cut_while_saving() -> Env {
    let env = Env::new();
    for i in 1..=2 {
        env.fake.put_value(&key(i), "number", RegValue::dword(i));
    }
    let engine = env.open();
    let changes = (1..=2).map(|i| Change::DeleteKey { key: key(i) }).collect();
    let preview = engine.preview("Test", changes);
    env.fake.crash_after(0);
    run_crashing(engine, &preview);
    // The copies as the engine writes them, from the same run in a world of its own.
    let twin = Env::new();
    for i in 1..=2 {
        twin.fake.put_value(&key(i), "number", RegValue::dword(i));
    }
    let changes = (1..=2).map(|i| Change::DeleteKey { key: key(i) }).collect();
    run(&mut twin.open(), changes);
    for i in 1..=2 {
        let name = format!("{i}.key.json");
        fs::copy(copy(&twin, &name), copy(&env, &name)).expect("copy");
    }
    fs::write(copy(&env, "3.key.tmp"), b"{\"key\"").expect("half");
    env
}

fn names(engine: &Engine<FakeSystem>) -> Vec<String> {
    let name = |p: PathBuf| p.file_name().map(|n| n.to_string_lossy().into_owned());
    let left = engine.stray_items().into_iter();
    left.filter_map(|(_, p)| name(p)).collect()
}

#[test]
fn copies_saved_before_a_cut_go_at_the_next_start() {
    let env = cut_while_saving();
    let mut engine = env.reopen().0;
    assert_eq!(names(&engine), Vec::<String>::new());
    assert!(engine.compact().is_ok());
    assert!(!copy(&env, "").exists(), "its empty folder goes too");
}

#[test]
fn a_copy_whose_key_is_gone_or_different_stays() {
    let env = cut_while_saving();
    env.fake.clone().reg_delete_key(&key(1)).expect("goes");
    env.fake.put_value(&key(2), "number", RegValue::dword(9));
    let engine = env.reopen().0;
    assert_eq!(names(&engine), ["1.key.json", "2.key.json"]);
    drop(engine);
    assert_eq!(names(&env.reopen().0), ["1.key.json", "2.key.json"]);
}

/// Not of a cut batch, not behind its last line, another file, or a copy that doesn't say whose it is.
#[test]
fn what_no_cut_explains_stays() {
    let env = Env::new();
    for i in 1..=2 {
        env.fake.put_value(&key(i), "number", RegValue::dword(i));
    }
    let mut engine = env.open();
    let changes = (1..=2).map(|i| Change::DeleteKey { key: key(i) }).collect();
    run(&mut engine, changes);
    engine.undo_batch(1, crate::UndoOptions::default());
    drop(engine);
    fs::copy(copy(&env, "1.key.json"), copy(&env, "9.key.json")).expect("copy");
    assert_eq!(names(&env.reopen().0), ["9.key.json"]);

    let env = cut_while_saving();
    fs::write(copy(&env, "4"), b"held").expect("item");
    let saved = fs::read_to_string(copy(&env, "1.key.json")).expect("copy");
    let tree: crate::RegTree = serde_json::from_str(&saved).expect("a tree");
    let nameless = serde_json::to_vec(&tree).expect("json");
    fs::write(copy(&env, "1.key.json"), nameless).expect("copy");
    assert_eq!(names(&env.reopen().0), ["1.key.json", "4"]);
}

/// Zeros where the last write was to go: a write that never arrived, taken off like half a line. With
/// something held that no line tells of, lines were lost: damage.
#[test]
fn zeros_after_the_last_line_are_a_write_that_never_arrived() {
    for part in ["", "7 0123"] {
        let env = cut_while_saving();
        let good = fs::read(env.dir().join(FILE)).expect("journal");
        let tail = [part.as_bytes(), &[0; 700]].concat();
        fs::write(env.dir().join(FILE), [&good[..], &tail].concat()).expect("journal");
        drop(env.reopen());
        let now = fs::read(env.dir().join(FILE)).expect("journal");
        assert!(now.starts_with(&good) && !now.contains(&0));
        let cut = fs::read(env.dir().join("journal.cut-1.txt")).expect("saved first");
        assert_eq!(cut, tail);

        fs::write(copy(&env, "4"), b"held").expect("item");
        let all = [&now[..], &tail].concat();
        fs::write(env.dir().join(FILE), &all).expect("journal");
        let opened = Engine::open(env.fake.clone(), env.config());
        assert!(matches!(
            opened,
            Err(EngineError::Journal(JournalError::Corrupt { .. }))
        ));
        drop(opened);
        assert_eq!(fs::read(env.dir().join(FILE)).expect("journal"), all);
        // Asked for, it opens from its good lines, the file kept.
        let engine = Engine::open_damaged(env.fake.clone(), env.config());
        assert_eq!(engine.map(|(_, r)| r.damage.len()).ok(), Some(1));
    }
}

/// Zeros anywhere else, or something after them, stay damage.
#[test]
fn zeros_before_anything_else_stay_damage() {
    let env = cut_while_saving();
    let good = fs::read(env.dir().join(FILE)).expect("journal");
    let tails: [&[u8]; 4] = [b"\0\0\0\n", b"\0\0\0x", b"7 01\0\0x", b"\0\0\n7 0123"];
    for tail in tails {
        fs::write(env.dir().join(FILE), [&good[..], tail].concat()).expect("journal");
        let opened = Engine::open(env.fake.clone(), env.config());
        assert!(
            matches!(
                opened,
                Err(EngineError::Journal(JournalError::Corrupt { .. }))
            ),
            "{tail:?}"
        );
    }
}

/// The folder a cut left before the batch's first line goes; one with anything in it stays.
#[test]
fn an_empty_folder_without_a_batch_goes() {
    let env = Env::new();
    drop(env.open());
    let folder = |b: u32| env.dir().join(HOLDING).join(format!("b{b}"));
    for b in [1, 2] {
        fs::create_dir(folder(b)).expect("folder");
    }
    fs::write(folder(2).join("1"), b"held").expect("item");
    let engine = env.open();
    assert!(!folder(1).exists());
    assert_eq!(engine.orphaned(), vec![2]);
    assert!(folder(2).join("1").exists());
}

/// A finished copy whose key is gone behind zeros: the line of its removal had arrived, and was lost.
/// In the folder of a batch whose own first line was lost too.
#[test]
fn zeros_that_hide_a_removed_key_are_damage() {
    for own_line in [true, false] {
        let env = cut_while_saving();
        env.fake.clone().reg_delete_key(&key(1)).expect("goes");
        let mut all = fs::read(env.dir().join(FILE)).expect("journal");
        if !own_line {
            let first = all.iter().position(|b| *b == b'\n').expect("a line") + 1;
            all[first..].fill(0);
        }
        all.extend([0; 700]);
        fs::write(env.dir().join(FILE), &all).expect("journal");
        let opened = Engine::open(env.fake.clone(), env.config());
        assert!(
            matches!(
                opened,
                Err(EngineError::Journal(JournalError::Corrupt { .. }))
            ),
            "{own_line}"
        );
        drop(opened);
        assert_eq!(fs::read(env.dir().join(FILE)).expect("journal"), all);
        let engine = Engine::open_damaged(env.fake.clone(), env.config());
        assert_eq!(engine.map(|(_, r)| r.damage.len()).ok(), Some(1));
        assert!(copy(&env, "1.key.json").exists());
    }
}

/// A finished copy is whole and says whose it is before it has its name: behind zeros, one that isn't
/// or doesn't is damage too.
#[test]
fn zeros_beside_a_copy_that_cant_be_read_are_damage() {
    for spoiled in [
        &b"{\"key\""[..],
        b"{\"name\":\"k1\",\"values\":[],\"subkeys\":[]}",
    ] {
        let env = cut_while_saving();
        fs::write(copy(&env, "1.key.json"), spoiled).expect("copy");
        let mut all = fs::read(env.dir().join(FILE)).expect("journal");
        all.extend([0; 700]);
        fs::write(env.dir().join(FILE), &all).expect("journal");
        let opened = Engine::open(env.fake.clone(), env.config());
        assert!(matches!(
            opened,
            Err(EngineError::Journal(JournalError::Corrupt { .. }))
        ));
    }
}

/// Another program may have changed the key since: that doesn't lock the journal.
#[test]
fn zeros_beside_a_changed_key_open() {
    let env = cut_while_saving();
    env.fake.put_value(&key(2), "number", RegValue::dword(9));
    let mut all = fs::read(env.dir().join(FILE)).expect("journal");
    all.extend([0; 700]);
    fs::write(env.dir().join(FILE), &all).expect("journal");
    assert_eq!(names(&env.reopen().0), ["2.key.json"]);
}
