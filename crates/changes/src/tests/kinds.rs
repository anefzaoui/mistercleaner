//! Every change kind, made then undone, leaves the system exactly as it was: property-style,
//! over many generated cases (value types and bytes, keys that exist or not, trees, folders).

use std::time::Duration;

use super::*;
use crate::fake::Op;
use crate::{
    Action, Back, MenuHide, Outcome, PackageId, PackageInfo, PackageKind, RegValue, StartType,
    UndoError, UndoOptions,
};

const CASES: u64 = 48;

/// Runs one change as a batch, checks it took effect, undoes the batch, and checks the fake is
/// exactly as before.
fn round_trip(env: &Env, engine: &mut Engine<FakeSystem>, change: Change) {
    let before = env.fake.snapshot();
    let preview = engine.preview("Test", vec![change.clone()]);
    let report = engine.run(&preview, &mut yes).expect("batch runs");
    if preview.items()[0].action == Action::AlreadyDone {
        assert_eq!(report.outcome, Outcome::NothingToDo);
        assert_eq!(env.fake.snapshot(), before);
        return;
    }
    assert_eq!(report.outcome, Outcome::Complete, "{change:?}");
    assert_eq!(report.done, vec![1]);
    assert_ne!(
        env.fake.snapshot(),
        before,
        "the change took effect: {change:?}"
    );
    let undo = engine.undo_batch(report.batch.expect("a batch"), UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before, "undone exactly: {change:?}");
    env.fake.advance(Duration::from_secs(1));
}

fn random_value(rng: &mut Rng) -> RegValue {
    const KINDS: [u32; 9] = [0, 1, 2, 3, 4, 6, 7, 11, 0xdead];
    let kind = KINDS[rng.below(KINDS.len() as u64) as usize];
    match kind {
        4 if rng.coin() => RegValue::dword(rng.next() as u32),
        11 if rng.coin() => RegValue::qword(rng.next()),
        1 if rng.coin() => RegValue::sz(&format!("text {}", rng.below(1000))),
        kind => RegValue {
            kind,
            data: rng.bytes(12),
        },
    }
}

/// `SOFTWARE\Case<i>` plus 0 to 3 levels, some of which may exist.
fn random_key(env: &Env, rng: &mut Rng, i: u64) -> RegKey {
    let mut key = hklm(&format!(r"SOFTWARE\Case{i}"));
    let depth = rng.below(4);
    let exists_to = rng.below(depth + 2);
    for level in 0..=depth {
        if level > 0 {
            key = key.child(&format!("Level{level}"));
        }
        if level < exists_to {
            env.fake.ensure_key(&key);
        }
    }
    key
}

#[test]
fn set_value_round_trips() {
    let env = Env::new();
    let mut engine = env.open();
    let mut rng = Rng::new(0x5e7);
    for i in 0..CASES {
        let key = random_key(&env, &mut rng, i);
        let name = ["", "Value", "Mixed Case Name"][rng.below(3) as usize];
        if rng.coin() {
            env.fake.put_value(&key, name, random_value(&mut rng));
        }
        let value = random_value(&mut rng);
        // Look the name up in another case: the registry doesn't mind.
        let name = if rng.coin() {
            name.to_uppercase()
        } else {
            name.to_owned()
        };
        round_trip(&env, &mut engine, Change::SetValue { key, name, value });
    }
}

#[test]
fn delete_value_round_trips() {
    let env = Env::new();
    let mut engine = env.open();
    let mut rng = Rng::new(0xde1);
    for i in 0..CASES {
        let key = hkcu(&format!(r"Software\Del{i}"));
        let name = format!("v{}", rng.below(3));
        env.fake.put_value(&key, &name, random_value(&mut rng));
        if rng.coin() {
            env.fake
                .put_value(&key, "neighbour", random_value(&mut rng));
        }
        round_trip(&env, &mut engine, Change::DeleteValue { key, name });
    }
}

fn random_tree(env: &Env, rng: &mut Rng, key: &RegKey, depth: u64) {
    env.fake.ensure_key(key);
    if rng.coin() {
        env.fake.set_key_security(
            key,
            &format!("O:BAG:SYD:(A;;KA;;;SY)(A;;KR;;;S-1-5-{})", rng.below(99)),
        );
    }
    for v in 0..rng.below(4) {
        env.fake
            .put_value(key, &format!("Value{v}"), random_value(rng));
    }
    if depth > 0 {
        for s in 0..rng.below(3) {
            random_tree(env, rng, &key.child(&format!("Sub{s}")), depth - 1);
        }
    }
}

#[test]
fn delete_key_round_trips() {
    let env = Env::new();
    let mut engine = env.open();
    let mut rng = Rng::new(0x6e7);
    for i in 0..CASES {
        let key = hkcu(&format!(r"Software\Vendor{i}\App"));
        random_tree(&env, &mut rng, &key, 3);
        round_trip(&env, &mut engine, Change::DeleteKey { key });
    }
}

/// A key goes as the preview saw it, or stays: the preview shows what is in it, and a value written
/// after its export was saved would be in no undo.
#[test]
fn a_key_whose_content_changed_since_the_preview_stays() {
    type Scene = fn(&FakeSystem, &RegKey);
    let scenes: [(&str, Scene); 5] = [
        ("a value added", |f, k| {
            f.put_value(k, "new", RegValue::dword(1))
        }),
        ("a value changed", |f, k| {
            f.put_value(k, "v", RegValue::dword(9))
        }),
        ("a value removed", |f, k| {
            let mut f = f.clone();
            f.reg_delete_value(k, "v").expect("removed");
        }),
        ("a value of a subkey changed", |f, k| {
            f.put_value(&k.child("Sub"), "deep", RegValue::dword(9));
        }),
        ("its rights changed", |f, k| {
            f.set_key_security(k, "O:BAG:BAD:P(A;;KA;;;WD)");
        }),
    ];
    for (what, scene) in scenes {
        for late in [false, true] {
            let env = Env::new();
            let (key, first) = (hkcu(r"Software\Vendor\App"), hkcu(r"Software\First"));
            env.fake.put_value(&key, "v", RegValue::dword(1));
            env.fake
                .put_value(&key.child("Sub"), "deep", RegValue::dword(2));
            env.fake.put_value(&first, "v", RegValue::dword(0));
            let mut engine = env.open();
            let changes = vec![
                Change::SetValue {
                    key: first.clone(),
                    name: "v".to_owned(),
                    value: RegValue::dword(1),
                },
                Change::DeleteKey { key: key.clone() },
            ];
            let preview = engine.preview("Test", changes);
            let k = key.clone();
            if late {
                // Its export is saved with the whole chunk's, before the first change is made.
                env.fake.before_op(Op::SetValue, 0, move |f| scene(f, &k));
            } else {
                scene(&env.fake, &k);
            }
            let report = engine.run(&preview, &mut yes).expect("batch runs");
            assert_eq!(report.done, vec![1], "{what}, late: {late}: {report:?}");
            assert_eq!(report.outcome, Outcome::Complete, "{what}, late: {late}");
            assert!(
                env.fake.value(&key.child("Sub"), "deep").is_some(),
                "{what}, late: {late}"
            );
        }
    }
}

#[test]
fn remove_round_trips() {
    let env = Env::new();
    let mut engine = env.open();
    let mut rng = Rng::new(0xf11e);
    for i in 0..CASES {
        let path = p(&format!(r"D:\Junk\Case{i}"));
        if rng.coin() {
            env.fake.put_file(&path, rng.below(1 << 20));
        } else {
            env.fake.put_dir(&path);
            for f in 0..rng.below(4) {
                env.fake
                    .put_file(&path.join(format!("f{f}.tmp")), rng.below(4096));
            }
            if rng.coin() {
                env.fake.put_dir(&path.join("inner"));
                env.fake.put_file(&path.join(r"inner\deep.log"), 7);
            }
        }
        round_trip(&env, &mut engine, Change::remove(path));
    }
}

#[test]
fn service_round_trips_every_pair() {
    use StartType::*;
    let types = [Boot, System, Automatic, AutomaticDelayed, Manual, Disabled];
    let env = Env::new();
    let mut engine = env.open();
    for (i, old) in types.iter().enumerate() {
        for new in types {
            let service = format!("Svc{i}");
            env.fake.put_service(&service, *old);
            round_trip(
                &env,
                &mut engine,
                Change::ServiceStart {
                    service,
                    start: new,
                },
            );
        }
    }
}

#[test]
fn task_round_trips() {
    let env = Env::new();
    let mut engine = env.open();
    for (i, (old, new)) in [(true, false), (false, true), (true, true)]
        .into_iter()
        .enumerate()
    {
        let task = format!(r"\Microsoft\Windows\Test\Task{i}");
        env.fake.put_task(&task, old);
        round_trip(&env, &mut engine, Change::Task { task, enabled: new });
    }
}

#[test]
fn menu_entry_round_trips() {
    let env = Env::new();
    let mut engine = env.open();
    let mut rng = Rng::new(0x3e2);
    for i in 0..CASES {
        let hide = if rng.coin() {
            let clsid = format!("{{0000{i:04}-0000-0000-0000-000000000000}}");
            if rng.coin() {
                // Blocked before with something else in it.
                let (key, name, _) = MenuHide::Blocked {
                    clsid: clsid.clone(),
                }
                .value();
                env.fake.put_value(&key, &name, RegValue::sz("old"));
            }
            MenuHide::Blocked { clsid }
        } else {
            // Named in the hive it is in: HKCR is a view, refused.
            let verb = hkcu(&format!(r"Software\Classes\*\shell\Verb{i}"));
            env.fake.put_value(&verb, "", RegValue::sz("Do it"));
            MenuHide::LegacyDisable { verb }
        };
        let label = format!("Entry {i}");
        round_trip(&env, &mut engine, Change::HideMenuEntry { label, hide });
    }
}

#[test]
fn package_removal_says_how_it_comes_back() {
    let env = Env::new();
    let mut engine = env.open();
    // A Store app is the account's own side's (tests/apps.rs).
    for kind in [PackageKind::Provisioned, PackageKind::Desktop] {
        let package = PackageId {
            kind,
            id: format!("Vendor.App.{kind:?}"),
        };
        env.fake.put_package(
            &package,
            PackageInfo {
                name: "Some App".to_owned(),
                publisher: "Vendor".to_owned(),
                version: "1.2.3".to_owned(),
                family: (kind != PackageKind::Desktop).then(|| "Vendor.App_abc".to_owned()),
                back: Back::Store,
                needed: false,
                work: None,
            },
        );
        let preview = engine.preview(
            "Apps",
            vec![Change::RemovePackage {
                package: package.clone(),
            }],
        );
        let text = preview.lines().join("\n");
        assert!(
            text.contains("App Some App 1.2.3 (Vendor): remove"),
            "{text}"
        );
        assert!(text.contains("restore point"), "{text}");
        let report = engine.run(&preview, &mut yes).expect("runs");
        assert_eq!(report.outcome, Outcome::Complete);
        assert!(!env.fake.has_package(&package));
        let undo = engine.undo_batch(report.batch.expect("batch"), UndoOptions::default());
        assert!(undo.undone.is_empty());
        assert!(
            matches!(&undo.failed[..], [(_, 1, UndoError::NotUndoable(_))]),
            "{:?}",
            undo.failed
        );
    }
}

/// A desktop program registered for the account (`HKCU\…`): its uninstall command was written
/// by something that ran without administrator rights, and Mister Cleaner runs with them, so it
/// is never run.
#[test]
fn an_uninstaller_registered_for_the_account_is_never_run() {
    let env = Env::new();
    let engine = env.open();
    for id in [r"HKCU\SomeApp", r"hkcu\SomeApp", r"HKCU/SomeApp"] {
        let package = PackageId {
            kind: PackageKind::Desktop,
            id: id.to_owned(),
        };
        env.fake.put_package(
            &package,
            PackageInfo {
                name: "Some App".to_owned(),
                publisher: String::new(),
                version: String::new(),
                family: None,
                back: Back::Nowhere,
                needed: false,
                work: None,
            },
        );
        let preview = engine.preview("Apps", vec![Change::RemovePackage { package }]);
        assert_eq!(
            preview.items()[0].action,
            crate::Action::Refused(crate::Refusal::UserUninstaller),
            "{id}"
        );
    }
}

/// A random mix of every kind across many batches, then "undo everything since" the start: the
/// system is exactly as it was.
#[test]
fn undo_since_restores_everything() {
    let env = Env::new();
    let mut rng = Rng::new(0xa11);
    for i in 0..8 {
        env.fake
            .put_value(&hklm(&format!(r"SOFTWARE\Mix{i}")), "v", RegValue::dword(i));
        random_tree(&env, &mut rng, &hkcu(&format!(r"Software\MixKey{i}")), 2);
        env.fake
            .put_file(&p(&format!(r"D:\Mix\f{i}.tmp")), 100 + i as u64);
        env.fake
            .put_service(&format!("MixSvc{i}"), StartType::Manual);
        env.fake.put_task(&format!(r"\Mix\T{i}"), true);
    }
    let before = env.fake.snapshot();
    let mut engine = env.open();
    let start = env.fake.now();
    for batch in 0..10 {
        let mut changes = Vec::new();
        for _ in 0..1 + rng.below(4) {
            let i = rng.below(8);
            changes.push(match rng.below(6) {
                0 => Change::SetValue {
                    key: hklm(&format!(r"SOFTWARE\Mix{i}")),
                    name: "v".to_owned(),
                    value: RegValue::dword(1000 + batch),
                },
                1 => Change::SetValue {
                    key: hklm(&format!(r"SOFTWARE\Mix{i}\New{batch}")),
                    name: "n".to_owned(),
                    value: random_value(&mut rng),
                },
                2 => Change::DeleteKey {
                    key: hkcu(&format!(r"Software\MixKey{i}")),
                },
                3 => Change::remove(p(&format!(r"D:\Mix\f{i}.tmp"))),
                4 => Change::ServiceStart {
                    service: format!("MixSvc{i}"),
                    start: [StartType::Disabled, StartType::Automatic][rng.below(2) as usize],
                },
                _ => Change::Task {
                    task: format!(r"\Mix\T{i}"),
                    enabled: rng.coin(),
                },
            });
        }
        let report = run(&mut engine, changes);
        assert!(
            matches!(report.outcome, Outcome::Complete | Outcome::NothingToDo),
            "{report:?}"
        );
        env.fake.advance(Duration::from_secs(60));
    }
    assert_ne!(env.fake.snapshot(), before);
    let undo = engine.undo_since(start, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);
}

/// The exact bytes come back, whatever they are: a text value without its ending zero, an
/// unknown type, an empty binary.
#[test]
fn odd_values_come_back_byte_for_byte() {
    let env = Env::new();
    let mut engine = env.open();
    let key = hklm(r"SOFTWARE\Odd");
    let odd = [
        RegValue {
            kind: RegValue::SZ,
            data: vec![0x41, 0x00, 0x42],
        },
        RegValue {
            kind: 0x7fff_ffff,
            data: vec![1, 2, 3],
        },
        RegValue {
            kind: RegValue::BINARY,
            data: vec![],
        },
    ];
    for (i, v) in odd.iter().enumerate() {
        env.fake.put_value(&key, &format!("o{i}"), v.clone());
        round_trip(
            &env,
            &mut engine,
            Change::SetValue {
                key: key.clone(),
                name: format!("o{i}"),
                value: RegValue::dword(0),
            },
        );
        assert_eq!(env.fake.value(&key, &format!("o{i}")).as_ref(), Some(v));
    }
    // And a whole key with such values, by export and import.
    let tree = env.fake.export(&key).expect("key");
    assert_eq!(tree.values.len(), 3);
    round_trip(&env, &mut engine, Change::DeleteKey { key: key.clone() });
    assert_eq!(env.fake.export(&key), Some(tree));
}

/// A key whose security can't be read couldn't come back exactly: it is left as it is, and the
/// batch goes on with its other changes.
#[test]
fn a_key_that_cant_come_back_exactly_is_left_alone() {
    let env = Env::new();
    let locked = hkcu(r"Software\Locked");
    env.fake
        .put_value(&locked.child("Inner"), "v", RegValue::dword(1));
    env.fake.unreadable_security(&locked.child("Inner"));
    let other = hkcu(r"Software\Other");
    env.fake.put_value(&other, "w", RegValue::dword(2));
    let mut engine = env.open();
    let report = run(
        &mut engine,
        vec![
            Change::DeleteKey {
                key: locked.clone(),
            },
            Change::DeleteKey { key: other.clone() },
        ],
    );
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.done, vec![2]);
    assert_eq!(report.skipped.len(), 1, "{:?}", report.skipped);
    assert!(env.fake.key_exists(&locked.child("Inner")));
    assert!(!env.fake.key_exists(&other));
}

/// An administrator's installer makes keys in the account's own registry that belong to the
/// Administrators: the account may remove them and couldn't make them again. Such a key is left, one
/// with such a part too, and the batch goes on.
#[test]
fn a_key_that_couldnt_be_made_again_is_left_alone() {
    const ADMINS: &str = "S-1-5-32-544";
    let env = Env::new();
    env.fake.cant_give(ADMINS);
    let [whole, part, other] = [r"Software\Whole", r"Software\Part", r"Software\Other"].map(hkcu);
    let mine = format!("O:{}D:(A;CI;KA;;;{ADMINS})", crate::fake::SID);
    let theirs = format!("O:{ADMINS}G:{ADMINS}D:(A;CI;KA;;;{ADMINS})");
    for key in [&whole, &part, &other] {
        let sub = key.child("Sub");
        env.fake.put_value(&sub, "v", RegValue::dword(1));
        for k in [key, &sub] {
            env.fake.set_key_security(k, &mine);
        }
    }
    env.fake.set_key_security(&whole, &theirs);
    env.fake.set_key_security(&part.child("Sub"), &theirs);
    let before = env.fake.snapshot();
    let mut engine = env.open();
    let delete = |key: &RegKey| Change::DeleteKey { key: key.clone() };
    let report = run(
        &mut engine,
        vec![delete(&whole), delete(&part), delete(&other)],
    );
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.done, vec![3], "{report:?}");
    assert_eq!(report.skipped.len(), 2);
    for (_, why) in &report.skipped {
        assert!(why.contains("couldn't be made again"), "{why}");
    }
    assert!(env.fake.key_exists(&whole.child("Sub")));
    assert!(env.fake.key_exists(&part.child("Sub")));
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);
}

/// A key's class and a volatile subkey come back as they were.
#[test]
fn a_keys_class_and_volatility_come_back() {
    let env = Env::new();
    let key = hkcu(r"Software\Classy");
    env.fake
        .put_value(&key.child("Session"), "v", RegValue::dword(1));
    env.fake.set_key_class(&key, "OldClass");
    env.fake.set_key_volatile(&key.child("Session"));
    let mut engine = env.open();
    round_trip(&env, &mut engine, Change::DeleteKey { key });
}

/// A desktop program's id names an entry of the computer's Uninstall key and nothing else:
/// `<name>` or `HKLM32\<name>`. Any other spelling (the account's hive however written, a
/// space before it, a path, an empty name) is refused, never guessed at.
#[test]
fn a_desktop_programs_id_is_read_strictly() {
    let env = Env::new();
    let engine = env.open();
    let info = PackageInfo {
        name: "App".to_owned(),
        publisher: String::new(),
        version: String::new(),
        family: None,
        back: Back::Nowhere,
        needed: false,
        work: None,
    };
    let preview_of = |id: &str| {
        let package = PackageId {
            kind: PackageKind::Desktop,
            id: id.to_owned(),
        };
        env.fake.put_package(&package, info.clone());
        engine
            .preview("Apps", vec![Change::RemovePackage { package }])
            .items()[0]
            .action
            .clone()
    };
    for id in [
        r"HKEY_CURRENT_USER\App",
        r"HKU\S-1-5-21-1-2-3-1001\App",
        r" HKCU\App",
        r"HKCU\App",
        r"App\..\..\Other",
        r"HKLM32\Vendor\App",
        "",
        " App",
    ] {
        assert_eq!(
            preview_of(id),
            crate::Action::Refused(crate::Refusal::UserUninstaller),
            "{id:?}"
        );
    }
    for id in ["App", r"HKLM32\App", "{1234-ABCD}"] {
        assert_eq!(preview_of(id), crate::Action::Apply, "{id:?}");
    }
}
