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
