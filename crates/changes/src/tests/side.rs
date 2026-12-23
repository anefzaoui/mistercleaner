//! The person's own engine: their files and registry, with their own rights, from a journal their
//! other programs can change.

use super::holding::forge;
use super::*;
use crate::fake::{Op, PLAIN_SDDL, SID};
use crate::{
    Action, BatchKind, EngineError, Outcome, PackageId, PackageKind, Refusal, RegValue, StartType,
    Status, UndoError, UndoOptions,
};
use std::time::Duration;

const OTHER: &str = "S-1-5-21-1111111111-2222222222-3333333333-1002";

const HOME: &str = r"D:\Users\me";
const STARTUP: &str = r"AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup";

/// The account's cache folder, the one place the tests' engine may change.
const PLACE: &str = r"D:\Users\me\AppData\Local\Temp";

fn open(env: &Env) -> Result<Engine<FakeSystem>, EngineError> {
    let config = Config {
        side: Side::Person {
            places: vec![p(PLACE)],
            personal: Vec::new(),
        },
        ..env.config()
    };
    Engine::open(env.fake.clone(), config).map(|(engine, _)| engine)
}

/// The engine as the app opens it: the whole profile is the account's, some folders in it are for
/// its own things, and one cache lies in one of those.
fn with_personal_folders(env: &Env) -> Engine<FakeSystem> {
    if !exists(env, &p(HOME)) {
        env.fake.put_dir(&p(HOME));
    }
    let config = Config {
        side: Side::Person {
            places: vec![p(HOME), p(HOME).join(r"Documents\Game\Cache")],
            personal: ["Documents", "Downloads", STARTUP]
                .map(|f| p(HOME).join(f))
                .to_vec(),
        },
        ..env.config()
    };
    match Engine::open(env.fake.clone(), config) {
        Ok((engine, _)) => engine,
        Err(e) => panic!("{e}"),
    }
}

fn theirs(env: &Env) -> Engine<FakeSystem> {
    open(env).unwrap_or_else(|e| panic!("{e}"))
}

/// A file in the account's cache folder, and its removal.
fn file(env: &Env, name: &str) -> (PathBuf, Change) {
    if !exists(env, &p(PLACE)) {
        env.fake.put_dir(&p(PLACE));
    }
    let path = p(PLACE).join(name);
    env.fake.put_file(&path, 5);
    let clean = Change::Clean {
        path: path.clone(),
        root: p(PLACE),
    };
    (path, clean)
}

fn value(key: RegKey) -> Change {
    Change::SetValue {
        key,
        name: "v".to_owned(),
        value: RegValue::dword(1),
    }
}

/// A journal any program of the account can write, read by a process with more rights than those
/// programs, would lend them its rights: it isn't opened, not even made.
#[test]
fn a_raised_process_never_opens_the_persons_journal() {
    let env = Env::new();
    env.fake.raise();
    assert!(matches!(open(&env), Err(EngineError::Raised)));
    assert!(!env.dir().join(crate::journal::FILE).exists());
    // The administrators' own is another matter.
    env.open();
}

#[test]
fn a_folder_other_people_can_write_isnt_used() {
    let env = Env::new();
    env.fake.make_insecure(&env.dir());
    assert!(matches!(open(&env), Err(EngineError::Insecure(_))));
}

/// A virus scanner reads the engine's folder just then: that isn't a folder others can write, and
/// a moment later it opens.
#[test]
fn a_folder_a_scanner_is_reading_is_in_use_not_unsafe() {
    let env = Env::new();
    drop(theirs(&env));
    for folder in [env.dir(), env.dir().join(crate::HOLDING)] {
        env.fake.scan_folder(&folder, true);
        assert!(matches!(open(&env), Err(EngineError::InUse(_))));
        env.fake.scan_folder(&folder, false);
        drop(theirs(&env));
    }
}

/// Held, a file keeps its rights: nothing is set, so nothing has to be given back. And no restore
/// point is asked for: that needs an administrator.
#[test]
fn held_files_keep_their_rights_and_come_back_whole() {
    let env = Env::new();
    let (_, one) = file(&env, "1.tmp");
    let (path, two) = file(&env, "2.tmp");
    let before = env.fake.snapshot();
    let mut engine = theirs(&env);
    let report = run(&mut engine, vec![one, two]);
    assert_eq!(report.outcome, Outcome::Complete);
    assert_eq!(report.done, vec![1, 2]);
    assert_eq!(report.restore_point, None);
    assert!(!exists(&env, &path));
    let held = engine.holding_dir().join("b1").join("2");
    assert_eq!(env.fake.security(&held).as_deref(), Some(PLAIN_SDDL));
    let batch = engine.batch(1).expect("batch");
    assert_eq!(batch.steps[&2].step.security, None);
    let undo = engine.undo_batch(1, UndoOptions::default());
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(env.fake.snapshot(), before);
    let ops = env.fake.ops();
    assert!(!ops.contains(&Op::SetSecurity) && !ops.contains(&Op::RestorePoint));
}

/// Settled after a crash too, by its id, without touching its rights.
#[test]
fn a_crash_leaves_the_rights_alone() {
    let env = Env::new();
    let (path, clean) = file(&env, "1.tmp");
    let engine = theirs(&env);
    let preview = engine.preview("Test", vec![clean]);
    env.fake.crash_after(0);
    run_crashing(engine, &preview);
    env.fake.put_file(&path, 9);
    let engine = theirs(&env);
    let step = &engine.batch(1).expect("batch").steps[&1];
    assert_eq!((&step.status, step.unlocked), (&Status::Done, false));
    assert!(!env.fake.ops().contains(&Op::SetSecurity));
}

/// It changes the account's own places and registry, and nothing else, whoever asks.
#[test]
fn only_what_is_the_accounts_own_is_changed() {
    let env = Env::new();
    let (_, own) = file(&env, "1.tmp");
    let documents = p(r"D:\Users\me\Documents\letter.txt");
    let program = p(r"D:\Program Files\Tool\tool.exe");
    env.fake.put_file(&documents, 1);
    env.fake.put_file(&program, 1);
    env.fake.put_service("Svc", StartType::Automatic);
    let log = p(PLACE).join("a.log");
    env.fake.put_file(&log, 5);
    let hku = |path: String| RegKey::new(RegRoot::Users, &path);
    let changes = vec![
        own,
        value(hkcu(r"Software\Recent")),
        value(hkcu(r"Software\Classes\Recent")),
        value(hku(format!(r"{SID}\Software\Recent2"))),
        // Not theirs, or not something this side does.
        Change::remove(documents),
        Change::remove(program),
        Change::remove(p(PLACE)),
        value(hklm(r"SOFTWARE\Recent")),
        value(hku(format!(r"{OTHER}\Software\Recent"))),
        value(hku(format!(r"{SID}9\Software\Recent"))),
        value(hku(r".DEFAULT\Software\Recent".to_owned())),
        Change::Truncate {
            path: log,
            root: None,
        },
        Change::ServiceStart {
            service: "Svc".to_owned(),
            start: StartType::Disabled,
        },
        Change::RemovePackage {
            package: PackageId {
                kind: PackageKind::Provisioned,
                id: "Some.App".to_owned(),
            },
        },
    ];
    let engine = theirs(&env);
    let preview = engine.preview("Test", changes);
    for item in preview.items() {
        let wanted = match item.seq {
            1..=4 => Action::Apply,
            _ => Action::Refused(Refusal::NotTheirs),
        };
        assert_eq!(item.action, wanted, "{}: {:?}", item.seq, item.change);
    }
}

/// Any program of the account can rewrite the journal. An undo from it stays in the account's own
/// places, forced or not, and never replaces a file.
#[test]
fn a_forged_journal_sends_an_undo_nowhere_else() {
    let env = Env::new();
    let (_, one) = file(&env, "1.tmp");
    let (two_path, two) = file(&env, "2.tmp");
    let mut engine = theirs(&env);
    let changes = vec![one, two, value(hkcu(r"Software\Recent"))];
    run(&mut engine, changes);
    drop(engine);
    let elsewhere = p(r"D:\Users\me\Documents\planted.txt");
    env.fake.put_dir(&p(r"D:\Users\me\Documents"));
    let text = elsewhere.to_string_lossy().into_owned();
    forge(&env, |lines| {
        for l in lines.iter_mut().filter(|l| l["t"] == "intent") {
            let seq = l["seq"].as_u64();
            let change = &mut l["step"]["change"];
            if seq == Some(1) {
                change["path"] = text.clone().into();
                change["root"] = r"D:\Users\me\Documents".into();
            } else if seq == Some(3) {
                change["key"] = serde_json::to_value(hklm(r"SOFTWARE\Recent")).expect("key");
            }
        }
    });
    env.fake.put_file(&two_path, 77);
    let before = env.fake.snapshot();
    let mut engine = theirs(&env);
    for force in [false, true] {
        let undo = engine.undo_batch(1, UndoOptions { force });
        assert!(undo.undone.is_empty(), "{:?}", undo.undone);
        assert_eq!(undo.failed.len(), 3);
        for (_, seq, why) in &undo.failed {
            if *seq != 2 {
                assert_eq!(*why, UndoError::Refused(Refusal::NotTheirs), "{seq}");
            }
        }
        assert_eq!(env.fake.snapshot(), before);
    }
}

/// The profile is the account's, but the folders of its own things in it are left alone, unless
/// what is cleaned lies in one of them: then only there.
#[test]
fn documents_and_the_like_are_left_alone() {
    let env = Env::new();
    let home = p(HOME);
    let engine = with_personal_folders(&env);
    let cases = [
        (r"AppData\Local\App\log.txt", true),
        (r"Documents\Game\Cache\1.tmp", true),
        (r"Documents2\1.tmp", true),
        (r"Documents\letter.txt", false),
        (r"Documents\Game\save.dat", false),
        (r"Downloads\deep\er\setup.exe", false),
        (r"DOWNLOADS\Setup.exe", false),
    ];
    for folder in ["Documents", r"Documents\Game\Cache", "Downloads"] {
        env.fake.put_dir(&home.join(folder));
    }
    let mut changes = Vec::new();
    for (name, _) in cases {
        env.fake.put_file(&home.join(name), 5);
        changes.push(Change::remove(home.join(name)));
    }
    // Another spelling of Documents, and the folder itself.
    env.fake
        .short_name(&home.join("DOCUME~1"), &home.join("Documents"));
    changes.push(Change::remove(home.join(r"DOCUME~1\letter2.txt")));
    env.fake.put_file(&home.join(r"Documents\letter2.txt"), 5);
    changes.push(Change::remove(home.join("Downloads")));
    let preview = engine.preview("Test", changes);
    for item in preview.items() {
        let ours = cases.get(item.seq as usize - 1).is_some_and(|c| c.1);
        let wanted = match ours {
            true => Action::Apply,
            false => Action::Refused(Refusal::Personal),
        };
        assert_eq!(item.action, wanted, "{}: {:?}", item.seq, item.change);
    }
}

/// What holds one of these folders would take it along: the folder above Documents or Startup, by
/// any name of it, also where Documents really is once it was moved behind a link.
#[test]
fn a_folder_that_holds_documents_is_left_alone_too() {
    let env = Env::new();
    let home = p(HOME);
    let engine = with_personal_folders(&env);
    let moved = home.join(r"OneDrive\Papers");
    env.fake.put_dir(&home.join("OneDrive"));
    env.fake.put_dir(&moved);
    env.fake
        .put_file(&home.join(r"OneDrive\Papers\letter.txt"), 5);
    assert!(env.fake.junction(&home.join("Documents"), &moved));
    env.fake
        .short_name(&home.join("ONEDRI~1"), &home.join("OneDrive"));
    env.fake
        .put_dir(&home.join(r"AppData\Roaming\Microsoft\Windows\Start Menu"));
    env.fake.put_dir(&home.join(STARTUP));
    env.fake.put_dir(&home.join("Other"));
    let holders = [
        "OneDrive",
        "ONEDRI~1",
        r"OneDrive\Papers",
        r"AppData\Roaming\Microsoft\Windows\Start Menu",
        r"AppData\Roaming",
    ];
    for name in holders {
        for change in [
            Change::remove(home.join(name)),
            Change::Clean {
                path: home.join(name),
                root: home.clone(),
            },
        ] {
            let preview = engine.preview("Test", vec![change]);
            let action = &preview.items()[0].action;
            assert_eq!(*action, Action::Refused(Refusal::Personal), "{name}");
        }
    }
    // Beside them, and a file next to Documents, as ever.
    env.fake.put_file(&home.join(r"OneDrive\cache.tmp"), 5);
    for name in ["Other", r"OneDrive\cache.tmp"] {
        let preview = engine.preview("Test", vec![Change::remove(home.join(name))]);
        assert_eq!(preview.items()[0].action, Action::Apply, "{name}");
    }
}

/// Where Documents really is can't be told: what holds it can't be either, so nothing goes.
#[test]
fn nothing_goes_while_documents_cant_be_found() {
    let env = Env::new();
    let home = p(HOME);
    let engine = with_personal_folders(&env);
    let papers = home.join(r"OneDrive\Papers");
    env.fake.put_dir(&home.join("OneDrive"));
    env.fake.put_dir(&papers);
    assert!(env.fake.junction(&home.join("Documents"), &papers));
    env.fake.unresolved(&home.join("Documents"));
    let preview = engine.preview("Test", vec![Change::remove(home.join("OneDrive"))]);
    let action = &preview.items()[0].action;
    assert!(
        matches!(action, Action::Refused(Refusal::Unchecked(_))),
        "{action:?}"
    );
}

/// A program of the account that can't write to Documents (Windows' controlled folder access)
/// can't have an undo do it by naming it in the journal; nor have it make the Startup folder where
/// there is none.
#[test]
fn a_forged_journal_puts_nothing_in_documents_or_startup() {
    for (folder, there) in [("Documents", true), (STARTUP, false), (STARTUP, true)] {
        let env = Env::new();
        let (_, one) = file(&env, "1.tmp");
        let mut engine = with_personal_folders(&env);
        assert_eq!(run(&mut engine, vec![one]).done, vec![1]);
        drop(engine);
        let folder = p(HOME).join(folder);
        if there {
            env.fake.put_dir(&folder);
        }
        let planted = folder.join("planted.cmd").to_string_lossy().into_owned();
        forge(&env, |lines| {
            for l in lines.iter_mut().filter(|l| l["t"] == "intent") {
                l["step"]["change"]["path"] = planted.clone().into();
                l["step"]["change"]["root"] = HOME.into();
            }
        });
        let before = env.fake.snapshot();
        let mut engine = with_personal_folders(&env);
        for force in [false, true] {
            let undo = engine.undo_batch(1, UndoOptions { force });
            let refused = UndoError::Refused(Refusal::Personal);
            assert_eq!(
                undo.failed,
                vec![(1, 1, refused)],
                "{planted}, there: {there}"
            );
            assert_eq!(env.fake.snapshot(), before);
        }
    }
}

/// A profile copied to another account brings its journal along: shown, but neither undone nor
/// deleted, as the files' own account isn't this one.
#[test]
fn another_accounts_journal_is_only_shown() {
    let env = Env::new();
    let (_, clean) = file(&env, "1.tmp");
    let mut engine = theirs(&env);
    let preview = engine
        .preview("Test", vec![clean])
        .made_by(BatchKind::Clean);
    engine.run(&preview, &mut yes).expect("batch runs");
    drop(engine);
    env.fake.run_as(OTHER);
    env.fake.advance(Duration::from_secs(30 * 24 * 3600));
    let before = env.fake.snapshot();
    let mut engine = theirs(&env);
    let batch = engine.batch(1).expect("batch");
    assert_eq!(batch.account.as_deref(), Some(SID));
    let undo = engine.undo_batch(1, UndoOptions { force: true });
    assert_eq!(undo.failed, vec![(1, 1, UndoError::OtherAccount)]);
    let purge = engine
        .purge(BatchKind::Clean, env.fake.now())
        .expect("purge");
    assert_eq!((purge.purged, purge.kept), (vec![], vec![(1, 1)]));
    assert_eq!(env.fake.snapshot(), before);
}

/// The two halves of one run are found again by the number they share.
#[test]
fn both_sides_of_a_run_share_its_number() {
    const RUN: u64 = 7_000_000_000_000_000_001;
    let env = Env::new();
    let (_, clean) = file(&env, "1.tmp");
    let mut engine = theirs(&env);
    let preview = engine.preview("Test", vec![clean]).of_run(RUN);
    engine.run(&preview, &mut yes).expect("batch runs");
    drop(engine);
    assert_eq!(theirs(&env).batch(1).expect("batch").run, Some(RUN));
}

/// The folder of the held files is checked and held as the engine's own is: one that leads
/// elsewhere, or that others can write, and nothing is opened.
#[test]
fn a_holding_folder_others_can_write_isnt_used() {
    let env = Env::new();
    env.fake.make_insecure(&env.dir().join(crate::HOLDING));
    assert!(matches!(open(&env), Err(EngineError::Insecure(_))));
}
