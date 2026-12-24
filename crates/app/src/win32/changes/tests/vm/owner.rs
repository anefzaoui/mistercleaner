//! A key of the account's own registry that an administrator's program made: it belongs to the
//! Administrators, the account may remove it, and couldn't make it again. Three runs of one test, in the
//! same account, `MCL_OWNER_STEP` saying which: `make` (elevated), `leave` (the person's own rights: this
//! is what is asked), `remove` (elevated again: takes the key away, by an engine that can put it back).
//!
//! All three in one account, an administrator's with user account control on: else `leave` isn't told
//! apart from the others, and fails. A run of all of these tests (`--include-ignored`) leaves this one out
//! (`--skip vm_a_key_of_the_administrators_is_left`).

use super::super::engine::World;
use super::*;

/// The Administrators' SID.
const ADMINS: &str = "S-1-5-32-544";

fn key() -> RegKey {
    RegKey::new(
        RegRoot::CurrentUser,
        r"Software\MisterCleanerTest-administrators",
    )
}

/// The key as an installer leaves it: `sub` below it the Administrators', or the key itself too.
fn tree(whole: bool) -> RegTree {
    let sid = sid();
    let of = |name: &str, owner: &str, subkeys| RegTree {
        name: name.to_owned(),
        values: vec![NamedValue {
            name: "v".to_owned(),
            value: value(4, &[1, 0, 0, 0]),
        }],
        subkeys,
        security: Some(format!(
            "O:{owner}G:{owner}D:P(A;CI;KA;;;{sid})(A;CI;KA;;;BA)(A;CI;KA;;;SY)"
        )),
        class: None,
        volatile: false,
    };
    let top: &str = if whole { ADMINS } else { &sid };
    of("made", top, vec![of("sub", ADMINS, Vec::new())])
}

fn clean(engine: &mut Engine<Probe>, key: RegKey) -> mcl_changes::BatchReport {
    let preview = engine.preview("Test", vec![Change::DeleteKey { key }]);
    engine
        .run(&preview, &mut |_: &mcl_changes::SysError| true)
        .expect("batch runs")
}

#[test]
#[ignore = "three runs, elevated, not, elevated: test machines only"]
fn vm_a_key_of_the_administrators_is_left() {
    let step = std::env::var("MCL_OWNER_STEP").expect("MCL_OWNER_STEP");
    let person = step == "leave";
    assert_eq!(super::super::super::super::is_elevated(), Some(!person));
    let mut sys = Win32System::new();
    let keys = [key().child("whole"), key().child("part")];
    if step == "make" {
        for (key, whole) in keys.iter().zip([true, false]) {
            sys.reg_import_key(key, &tree(whole), true).unwrap();
        }
        return;
    }
    let w = World::new();
    let (mut engine, _) = Engine::open(w.system(), w.config()).expect("engine opens");
    for made in keys {
        let before = sys.reg_export_key(&made).unwrap().expect("made before");
        let report = clean(&mut engine, made.clone());
        if person {
            assert!(report.done.is_empty(), "{report:?}");
            assert_eq!(report.skipped.len(), 1, "{report:?}");
            println!("left: {}", report.skipped[0].1);
            assert_eq!(sys.reg_export_key(&made).unwrap(), Some(before.clone()));
            // What Windows would have answered to the undo.
            let again = key().child("again");
            assert!(sys.reg_import_key(&again, &before, true).is_err());
            match sys.reg_delete_key(&again) {
                Err(e) if e.kind != ErrorKind::NotFound => panic!("{e}"),
                _ => {}
            }
        } else {
            assert_eq!(report.done, vec![1], "{report:?}");
            let undo = engine.undo_batch(report.batch.unwrap(), UndoOptions::default());
            assert!(undo.failed.is_empty(), "{undo:?}");
            assert_eq!(
                sys.reg_export_key(&made).unwrap().map(sorted),
                Some(sorted(before))
            );
        }
    }
    if !person {
        sys.reg_delete_key(&key()).unwrap();
    }
}
