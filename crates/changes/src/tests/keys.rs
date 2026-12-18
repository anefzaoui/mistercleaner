//! Registry keys are compared in one spelling: Mister Cleaner's own keys, the person's
//! exclusions and a batch's overlaps hold whatever name a change gives a key, the merged views
//! are refused, and a hive or a key Windows can't do without is never removed whole.

use super::*;
use crate::fake::SID;
use crate::{Action, Exclusions, Refusal, RegValue, RegView};

fn hku(path: &str) -> RegKey {
    RegKey::new(RegRoot::Users, path)
}

/// An engine whose own keys are spelled one way, on a system whose `CurrentControlSet` is
/// `ControlSet002`.
fn engine_with_own_keys(env: &Env) -> Engine<FakeSystem> {
    env.fake
        .put_value(&hklm(r"SYSTEM\Select"), "Current", RegValue::dword(2));
    let mut config = env.config();
    config.protected_keys = vec![
        hkcu(r"Software\Mister Cleaner"),
        hklm(r"SOFTWARE\Mister Cleaner").in_view(RegView::Bits32),
        hklm(r"SYSTEM\CurrentControlSet\Services\MisterCleaner"),
        hkcu(r"Software\Classes\MisterCleaner.Report"),
    ];
    let (engine, _) = Engine::open(env.fake.clone(), config).expect("opens");
    engine
}

#[test]
fn its_own_keys_are_found_under_every_name() {
    let env = Env::new();
    let engine = engine_with_own_keys(&env);
    let set = |key: RegKey| Change::SetValue {
        key,
        name: "x".to_owned(),
        value: RegValue::dword(1),
    };
    let preview = engine.preview(
        "Test",
        vec![
            Change::DeleteKey {
                key: hku(&format!(r"{SID}\Software\Mister Cleaner")),
            },
            // HKCU\Software is the same key in the 32-bit view.
            set(hkcu(r"Software\Mister Cleaner").in_view(RegView::Bits32)),
            // The 32-bit view's key, spelled with WOW6432Node in the 64-bit view.
            Change::DeleteKey {
                key: hklm(r"SOFTWARE\WOW6432Node\Mister Cleaner"),
            },
            Change::DeleteValue {
                key: hklm(r"SYSTEM\ControlSet002\Services\MisterCleaner"),
                name: "Start".to_owned(),
            },
            Change::DeleteKey {
                key: hku(&format!(r"{SID}_Classes\MisterCleaner.Report")),
            },
        ],
    );
    for item in preview.items() {
        assert_eq!(
            item.action,
            Action::Refused(Refusal::OwnFiles),
            "{:?}",
            item.change
        );
    }
}

#[test]
fn exclusions_hold_under_every_name() {
    let env = Env::new();
    let keep = hkcu(r"Software\Keep");
    env.fake.put_value(&keep, "v", RegValue::dword(1));
    let engine = env.open();
    let preview = engine.preview_excluding(
        "Test",
        vec![Change::DeleteKey {
            key: hku(&format!(r"{SID}\Software\Keep")),
        }],
        Exclusions {
            paths: Vec::new(),
            keys: vec![keep],
        },
    );
    assert_eq!(
        preview.items()[0].action,
        Action::Refused(Refusal::Excluded)
    );
}

#[test]
fn two_names_of_one_key_overlap_in_a_batch() {
    let env = Env::new();
    let engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![
            Change::SetValue {
                key: hkcu(r"Software\App"),
                name: "v".to_owned(),
                value: RegValue::dword(1),
            },
            Change::SetValue {
                key: hku(&format!(r"{SID}\Software\App")),
                name: "V".to_owned(),
                value: RegValue::dword(2),
            },
        ],
    );
    assert_eq!(
        preview.items()[1].action,
        Action::Refused(Refusal::Overlaps(1))
    );
}

#[test]
fn the_merged_views_are_refused() {
    let env = Env::new();
    let engine = env.open();
    let preview = engine.preview(
        "Test",
        vec![
            Change::DeleteKey {
                key: RegKey::new(RegRoot::ClassesRoot, r".oldext"),
            },
            Change::SetValue {
                key: RegKey::new(RegRoot::CurrentConfig, r"Software\X"),
                name: "v".to_owned(),
                value: RegValue::dword(1),
            },
        ],
    );
    for item in preview.items() {
        assert_eq!(item.action, Action::Refused(Refusal::MergedView));
    }
}

/// Not only an empty path: every hive, control set and trunk is refused, under any name.
#[test]
fn hives_and_trunks_are_never_removed_whole() {
    let env = Env::new();
    let engine = env.open();
    let trunks = [
        hklm(""),
        hklm("SYSTEM"),
        hklm("SAM"),
        hklm("SECURITY"),
        hklm("HARDWARE"),
        hklm("BCD00000000"),
        hklm("COMPONENTS"),
        hklm(r"SYSTEM\CurrentControlSet"),
        hklm(r"SYSTEM\ControlSet001"),
        hklm(r"SYSTEM\CurrentControlSet\Services"),
        hklm(r"SOFTWARE\Microsoft"),
        hklm(r"SOFTWARE\Classes"),
        hklm(r"SOFTWARE\WOW6432Node"),
        hklm("SOFTWARE").in_view(RegView::Bits32),
        hku(SID),
        hku(&format!("{SID}_Classes")),
        hku(".DEFAULT"),
        hkcu(""),
        hkcu("Software"),
        hkcu(r"Software\Classes"),
    ];
    let preview = engine.preview(
        "Test",
        trunks
            .iter()
            .map(|key| Change::DeleteKey { key: key.clone() })
            .collect(),
    );
    for item in preview.items() {
        assert!(
            matches!(
                item.action,
                Action::Refused(Refusal::SystemKey | Refusal::OwnFiles)
            ),
            "{:?}: {:?}",
            item.change,
            item.action
        );
    }
}

/// An exclusion given through `HKCR` holds for both keys that view shows.
#[test]
fn an_exclusion_through_hkcr_holds_for_both_classes_keys() {
    let env = Env::new();
    let engine = env.open();
    let preview = engine.preview_excluding(
        "Test",
        vec![
            Change::DeleteKey {
                key: hklm(r"SOFTWARE\Classes\.keep"),
            },
            Change::DeleteKey {
                key: hkcu(r"Software\Classes\.keep"),
            },
        ],
        Exclusions {
            paths: Vec::new(),
            keys: vec![RegKey::new(RegRoot::ClassesRoot, ".keep")],
        },
    );
    for item in preview.items() {
        assert_eq!(item.action, Action::Refused(Refusal::Excluded));
    }
}

/// `/` is a character of a key's name, not a separator: `…\Content Type\text/html` is one key,
/// not `text` holding `html`.
#[test]
fn a_slash_is_part_of_a_keys_name() {
    let html = hklm(r"SOFTWARE\Classes\MIME\Database\Content Type\text/html");
    assert_eq!(
        html.path,
        r"SOFTWARE\Classes\MIME\Database\Content Type\text/html"
    );
    let env = Env::new();
    env.fake.put_value(&html, "Extension", RegValue::sz(".htm"));
    let text = hklm(r"SOFTWARE\Classes\MIME\Database\Content Type\text");
    env.fake.put_value(&text, "v", RegValue::dword(1));
    let engine = env.open();
    let preview = engine.preview_excluding(
        "Test",
        vec![
            Change::DeleteKey { key: html },
            Change::DeleteKey { key: text },
        ],
        Exclusions {
            paths: Vec::new(),
            keys: vec![RegKey::new(
                RegRoot::ClassesRoot,
                r"MIME\Database\Content Type\text/html",
            )],
        },
    );
    assert_eq!(
        preview.items()[0].action,
        Action::Refused(Refusal::Excluded)
    );
    assert_eq!(preview.items()[1].action, Action::Apply);
}

/// The trunks of the 32-bit view and the other keys of that rank: what every program's class
/// ids, interfaces, app ids, startup entries and uninstall entries hang from.
#[test]
fn the_32_bit_trunks_and_their_kin_are_never_removed_whole() {
    let env = Env::new();
    let engine = env.open();
    let bits32 = |key: RegKey| key.in_view(RegView::Bits32);
    let trunks = [
        bits32(hklm(r"SOFTWARE\Classes\CLSID")),
        bits32(hklm(r"SOFTWARE\Classes\Interface")),
        hklm(r"SOFTWARE\Classes\Wow6432Node\CLSID"),
        hklm(r"SOFTWARE\Classes\Wow6432Node\Interface"),
        hklm(r"SOFTWARE\WOW6432Node\Classes\CLSID"),
        hklm(r"SOFTWARE\WOW6432Node\Classes\Interface"),
        hku(&format!(r"{SID}_Classes\Wow6432Node\CLSID")),
        bits32(hkcu(r"Software\Classes\CLSID")),
        hklm(r"SOFTWARE\Classes\AppID"),
        hkcu(r"Software\Classes\AppID"),
        hklm(r"SOFTWARE\Classes\*"),
        hklm(r"SOFTWARE\Classes\Directory"),
        hklm(r"SOFTWARE\Classes\Folder"),
        hklm(r"SOFTWARE\Microsoft\Windows"),
        hklm(r"SOFTWARE\Microsoft\Windows\CurrentVersion"),
        bits32(hklm(r"SOFTWARE\Microsoft\Windows\CurrentVersion")),
        hklm(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
        bits32(hklm(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall")),
        hklm(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run"),
        hklm(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer"),
        hklm(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"),
        hklm(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon"),
        hkcu(r"Software\Microsoft\Windows\CurrentVersion"),
        hkcu(r"Software\Microsoft\Windows\CurrentVersion\Run"),
        hkcu("Environment"),
        hkcu("Control Panel"),
        hklm(r"SYSTEM\CurrentControlSet\Control\Class"),
        hklm(r"SYSTEM\ControlSet001\Control\Class"),
        hklm(r"SYSTEM\CurrentControlSet\Control\SafeBoot"),
        hklm(r"SYSTEM\CurrentControlSet\Control\Session Manager"),
        hklm(r"SYSTEM\MountedDevices"),
        hklm(r"SYSTEM\Setup"),
    ];
    let preview = engine.preview(
        "Test",
        trunks
            .iter()
            .map(|key| Change::DeleteKey { key: key.clone() })
            .collect(),
    );
    let wrong: Vec<String> = preview
        .items()
        .iter()
        .filter(|i| i.action != Action::Refused(Refusal::SystemKey))
        .map(|i| format!("{:?}: {:?}", i.change, i.action))
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Without the control set Windows started with, `CurrentControlSet` has no spelling: the
/// engine doesn't guess one, it doesn't open.
#[test]
fn an_unreadable_control_set_keeps_the_engine_closed() {
    let env = Env::new();
    let mut fake = env.fake.clone();
    fake.reg_delete_value(&hklm(r"SYSTEM\Select"), "Current")
        .expect("removed");
    match Engine::open(env.fake.clone(), env.config()) {
        Err(crate::EngineError::System(_)) => {}
        Err(e) => panic!("another error: {e}"),
        Ok(_) => panic!("the engine opened with a guessed control set"),
    }
}

const RUN: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";

/// What the machine's Run key holds: names of values and subkeys.
fn run_key(env: &Env) -> String {
    format!("{:?}", env.fake.export(&hklm(RUN)))
}

/// A link key the account made in its own hive, pointing at the machine's Run key, is never
/// written through: not when the preview sees it, not when it is made between the preview and
/// the batch, not by an undo, not by a key's import.
#[test]
fn a_link_key_on_the_way_is_never_written_through() {
    let env = Env::new();
    env.fake
        .put_value(&hklm(RUN), "Existing", RegValue::sz("ok.exe"));
    env.fake
        .put_value(&hkcu(r"Software\App"), "v", RegValue::dword(7));
    env.fake
        .put_value(&hkcu(r"Software\App2\Sub"), "w", RegValue::dword(8));
    let run_before = run_key(&env);
    let mut engine = env.open();
    let set = |key: &str| Change::SetValue {
        key: hkcu(key),
        name: "evil".to_owned(),
        value: RegValue::sz(r"C:\evil.exe"),
    };

    // 1. There at the preview.
    env.fake.link_key(&hkcu(r"Software\Linked"), &hklm(RUN));
    let preview = engine.preview("Test", vec![set(r"Software\Linked")]);
    assert_eq!(preview.items()[0].action, Action::Refused(Refusal::KeyLink));

    // 2. Made between the preview and the change.
    let preview = engine.preview("Test", vec![set(r"Software\Later")]);
    assert_eq!(preview.items()[0].action, Action::Apply);
    env.fake.before_op(crate::fake::Op::SetValue, 0, |f| {
        f.link_key(&hkcu(r"Software\Later"), &hklm(RUN));
    });
    let report = engine.run(&preview, &mut yes).expect("runs");
    assert!(report.done.is_empty(), "{report:?}");

    // 3. and 4. Made after the changes, before their undo.
    let report = run(
        &mut engine,
        vec![
            Change::DeleteValue {
                key: hkcu(r"Software\App"),
                name: "v".to_owned(),
            },
            Change::DeleteKey {
                key: hkcu(r"Software\App2\Sub"),
            },
        ],
    );
    assert_eq!(report.done, vec![1, 2]);
    let batch = report.batch.expect("a batch");
    env.fake.link_key(&hkcu(r"Software\App"), &hklm(RUN));
    env.fake.link_key(&hkcu(r"Software\App2"), &hklm(RUN));
    let undo = engine.undo_batch(batch, crate::UndoOptions { force: true });
    assert!(undo.undone.is_empty(), "{undo:?}");
    for (_, _, e) in &undo.failed {
        assert_eq!(*e, crate::UndoError::Refused(Refusal::KeyLink));
    }

    assert_eq!(run_key(&env), run_before, "the Run key is as it was");
}

/// `HKCC` is `Hardware Profiles\Current`, itself a link to the profile `0001`: an exclusion
/// given through it holds for the key under its own name.
#[test]
fn an_exclusion_through_hkcc_holds_for_the_profiles_own_key() {
    let env = Env::new();
    let own = hklm(r"SYSTEM\CurrentControlSet\Hardware Profiles\0001\Software\Keep");
    env.fake.put_value(&own, "v", RegValue::dword(1));
    let engine = env.open();
    let preview = engine.preview_excluding(
        "Test",
        vec![
            Change::DeleteKey { key: own },
            Change::DeleteKey {
                key: hklm(r"SYSTEM\ControlSet001\Hardware Profiles\0001\Software\Keep"),
            },
        ],
        Exclusions {
            paths: Vec::new(),
            keys: vec![RegKey::new(RegRoot::CurrentConfig, r"Software\Keep")],
        },
    );
    for item in preview.items() {
        assert_eq!(item.action, Action::Refused(Refusal::Excluded));
    }
}

/// On 32-bit Windows the 32-bit view is the registry itself: a key named in it is changed at
/// its native path, not under a `WOW6432Node` that isn't there.
#[test]
fn on_32_bit_windows_the_32_bit_view_is_the_registry_itself() {
    let env = Env::new();
    env.fake.one_registry_view();
    let key = hklm(r"SOFTWARE\Vendor\App");
    env.fake.put_value(&key, "v", RegValue::dword(1));
    let mut engine = env.open();
    let change = Change::DeleteKey {
        key: key.clone().in_view(RegView::Bits32),
    };
    let preview = engine.preview("Test", vec![change.clone()]);
    assert_eq!(preview.items()[0].action, Action::Apply);
    let report = run(&mut engine, vec![change]);
    assert_eq!(report.done, vec![1], "{report:?}");
    assert_eq!(env.fake.reg_key(&key).unwrap(), None);
    // The same key is the native view's too: one spelling, so an overlap is found.
    let preview = engine.preview(
        "Again",
        vec![
            Change::SetValue {
                key: key.clone(),
                name: "v".to_owned(),
                value: RegValue::dword(2),
            },
            Change::SetValue {
                key: key.in_view(RegView::Bits32),
                name: "v".to_owned(),
                value: RegValue::dword(3),
            },
        ],
    );
    assert!(
        matches!(
            preview.items()[1].action,
            Action::Refused(Refusal::Overlaps(_))
        ),
        "{:?}",
        preview.items()[1].action
    );
}
