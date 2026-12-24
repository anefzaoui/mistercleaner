use super::super::changes::tests::{TestKey, rules};
use super::super::tests::scratch;
use super::*;

const ONE: &str = "Mister Cleaner-0123456789abcdef";
const TWO: &str = "Mister Cleaner-fedcba9876543210";

/// Names given out in turn, `ONE` then `TWO`; a third is a failure.
fn in_turn() -> impl FnMut() -> String {
    let mut names = [ONE, TWO].into_iter();
    move || names.next().expect("no third name").to_owned()
}

/// Everybody may change it from now on.
fn loosen(dir: &Path) {
    super::super::set_rule(dir, "D:(A;OICI;FA;;;WD)").unwrap();
}

#[test]
fn the_folder_is_made_once_and_written_down() {
    let (tmp, key) = (scratch(), TestKey::new());
    let (rules, record) = (rules(tmp.path()), Record(key.0.clone()));
    assert_eq!(find_in(tmp.path(), &record), Ok(Found::default()));
    let mut name = in_turn();
    let home = take_in(&rules, &record, None, &mut name).unwrap();
    assert_eq!(home.dir(), tmp.path().join(ONE));
    assert_eq!(home.refused(), None);
    assert_eq!(home.changes(), home.dir().join("changes"));
    assert_eq!(home.account("S-1-5-21-7"), home.dir().join("S-1-5-21-7"));
    // Held: nobody renames it. Shared for what is done in it.
    let moved = std::fs::rename(home.dir(), tmp.path().join("moved"));
    assert_eq!(moved.unwrap_err().raw_os_error(), Some(32));
    std::fs::write(home.dir().join("x"), b"").unwrap();
    // Another copy meanwhile, and the next start: the same one.
    let again = take_in(&rules, &record, None, &mut name).unwrap();
    assert_eq!(again.dir(), home.dir());
    drop((home, again));
    let next = take_in(&rules, &record, None, &mut name).unwrap();
    assert_eq!(next.dir(), tmp.path().join(ONE));
    // One that was there is held as a new one is.
    let moved = std::fs::rename(next.dir(), tmp.path().join("moved"));
    assert_eq!(moved.unwrap_err().raw_os_error(), Some(32));
    let found = find_in(tmp.path(), &record).unwrap();
    assert_eq!(found.now, Some(tmp.path().join(ONE)));
    assert!(found.before.is_empty());
}

/// The folder has its rule from the moment it is there, and gives no one else any right, reading
/// included.
#[test]
fn a_new_folder_is_open_to_nobody_else() {
    let (tmp, key) = (scratch(), TestKey::new());
    let rules = rules(tmp.path());
    let home = take_in(&rules, &Record(key.0.clone()), None, &mut in_turn()).unwrap();
    let theirs = super::super::changes::sids_in_rule(home.dir());
    let mut wanted = vec![
        "S-1-5-18".to_owned(),
        "S-1-5-32-544".to_owned(),
        super::super::user_sid().unwrap(),
    ];
    wanted.sort();
    assert_eq!(theirs, wanted);
    // The real one: no account but these two, not even this one.
    assert_eq!(
        Rules::default().make(),
        "O:S-1-5-32-544D:P(A;OICI;RC;;;S-1-3-4)(A;OICI;FA;;;S-1-5-32-544)(A;OICI;FA;;;S-1-5-18)"
    );
}

/// A name that is taken is never taken over, whoever made what has it.
#[test]
fn what_has_the_name_already_is_left_alone() {
    let (tmp, key) = (scratch(), TestKey::new());
    std::fs::create_dir(tmp.path().join(ONE)).unwrap();
    std::fs::write(tmp.path().join(ONE).join("theirs"), b"x").unwrap();
    let record = Record(key.0.clone());
    let home = take_in(&rules(tmp.path()), &record, None, &mut in_turn()).unwrap();
    assert_eq!(home.dir(), tmp.path().join(TWO));
    assert_eq!(std::fs::read_dir(home.dir()).unwrap().count(), 0);
    assert!(tmp.path().join(ONE).join("theirs").exists());
    let found = find_in(tmp.path(), &record).unwrap();
    assert_eq!(found.all().count(), 1, "theirs isn't ours: {found:?}");
}

/// A folder others can change by now is left with all it holds, and named; the new one is the one
/// from then on, and both stay Mister Cleaner's own.
#[test]
fn a_loosened_folder_is_left_and_stays_known() {
    let (tmp, key) = (scratch(), TestKey::new());
    let (rules, record) = (rules(tmp.path()), Record(key.0.clone()));
    let mut name = in_turn();
    let old = take_in(&rules, &record, None, &mut name)
        .unwrap()
        .dir()
        .to_owned();
    std::fs::write(old.join("held"), b"kept").unwrap();
    loosen(&old);
    let home = take_in(&rules, &record, None, &mut name).unwrap();
    assert_eq!(home.dir(), tmp.path().join(TWO));
    let (left, why) = home.refused().unwrap();
    assert_eq!(left, &old);
    assert!(why.contains("change it"), "{why}");
    assert_eq!(std::fs::read(old.join("held")).unwrap(), b"kept");
    let found = find_in(tmp.path(), &record).unwrap();
    assert_eq!(found.now.as_deref(), Some(home.dir()));
    assert_eq!(found.before, [old]);
    assert_eq!(found.all().count(), 2);
    // The next start has nothing to say any more, and makes no third.
    drop(home);
    assert_eq!(
        take_in(&rules, &record, None, &mut name).unwrap().refused(),
        None
    );
}

/// When it is `%ProgramData%` itself that others can change, no folder in it can be trusted: none is
/// left behind, at this start or the next, and the record stays as it was.
#[test]
fn nothing_is_made_where_nothing_can_be_kept() {
    let (tmp, key) = (scratch(), TestKey::new());
    let (rules, record) = (rules(tmp.path()), Record(key.0.clone()));
    loosen(tmp.path());
    for _ in 0..2 {
        assert!(take_in(&rules, &record, None, &mut in_turn()).is_err());
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
        assert_eq!(find_in(tmp.path(), &record), Ok(Found::default()));
    }
}

/// A link where `%ProgramData%` should be: nothing is made in it or where it leads, not for a moment
/// either, at this start or the next.
#[test]
fn nothing_is_made_through_a_link() {
    let (tmp, key) = (scratch(), TestKey::new());
    let (target, link) = (tmp.path().join("target"), tmp.path().join("link"));
    std::fs::create_dir(&target).unwrap();
    super::super::tests::junction(&link, &target);
    let (rules, record) = (rules(&link), Record(key.0.clone()));
    let mut none = || -> String { panic!("a folder is being made") };
    for _ in 0..2 {
        let why = take_in(&rules, &record, None, &mut none).unwrap_err();
        assert!(why.contains("a link"), "{why}");
        assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0);
        assert_eq!(find_in(&link, &record), Ok(Found::default()));
    }
}

/// `%ProgramData%` kept open by a program that lets nobody else in: this start goes without a folder,
/// says so, and nothing is made or lost; the next one has it.
#[test]
fn while_another_program_keeps_what_is_above_there_is_no_folder() {
    use std::os::windows::fs::OpenOptionsExt;
    let (tmp, key) = (scratch(), TestKey::new());
    let (rules, record) = (rules(tmp.path()), Record(key.0.clone()));
    let keep = || {
        let mut alone = std::fs::File::options();
        alone.access_mode(1).share_mode(0).custom_flags(0x0200_0000);
        alone.open(tmp.path()).unwrap()
    };
    let mut none = || -> String { panic!("a folder is being made") };
    let kept = keep();
    let why = take_in(&rules, &record, None, &mut none).unwrap_err();
    assert!(why.contains("(error 0x20)"), "{why}");
    drop(kept);
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    let dir = take_in(&rules, &record, None, &mut in_turn())
        .unwrap()
        .dir()
        .to_owned();
    let kept = keep();
    take_in(&rules, &record, None, &mut none).unwrap_err();
    drop(kept);
    let again = take_in(&rules, &record, None, &mut none).unwrap();
    assert_eq!((again.dir(), again.refused()), (&*dir, None));
}

/// And one that is written down isn't blamed for it: it isn't used, and stays the one written down.
#[test]
fn a_folder_is_not_left_for_what_is_above_it() {
    let (tmp, key) = (scratch(), TestKey::new());
    let (rules, record) = (rules(tmp.path()), Record(key.0.clone()));
    let mut name = in_turn();
    let home = take_in(&rules, &record, None, &mut name).unwrap();
    let dir = home.dir().to_owned();
    drop(home);
    // For the folder above alone: nothing of it is passed on.
    super::super::set_rule(tmp.path(), "D:(A;;FA;;;WD)").unwrap();
    let judged = secure_folder(&dir, &rules);
    assert!(matches!(judged, Err(NotSecure::Above(_))), "{judged:?}");
    let mut none = || -> String { panic!("a folder is being made") };
    take_in(&rules, &record, None, &mut none).unwrap_err();
    let found = find_in(tmp.path(), &record).unwrap();
    assert_eq!(found.all().collect::<Vec<_>>(), [&dir]);
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
}

/// A folder that is only busy is no reason to leave it for a new one.
#[test]
fn a_busy_folder_is_not_replaced() {
    use std::os::windows::fs::OpenOptionsExt;
    let (tmp, key) = (scratch(), TestKey::new());
    let (rules, record) = (rules(tmp.path()), Record(key.0.clone()));
    let mut name = in_turn();
    let dir = take_in(&rules, &record, None, &mut name)
        .unwrap()
        .dir()
        .to_owned();
    let alone = std::fs::File::options()
        .access_mode(1)
        .share_mode(0)
        .custom_flags(0x0200_0000)
        .open(&dir)
        .unwrap();
    take_in(&rules, &record, None, &mut name).unwrap_err();
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
    drop(alone);
    assert_eq!(
        take_in(&rules, &record, None, &mut name).unwrap().dir(),
        dir
    );
}

/// What is written down can name nothing but these folders.
#[test]
fn a_damaged_record_names_no_other_place() {
    for bad in [
        "",
        "Mister Cleaner",
        "Mister Cleaner-",
        "Mister Cleaner-0123456789abcde",
        "Mister Cleaner-0123456789abcdef0",
        "Mister Cleaner-0123456789abcdeg",
        r"Mister Cleaner-..\..\..\Windows\Syst",
        r"C:\Windows",
        "Microsoft",
    ] {
        assert!(!is_name(bad), "{bad}");
        let (tmp, key) = (scratch(), TestKey::new());
        let record = Record(key.0.clone());
        let now = Some(bad.to_owned());
        let before = vec![bad.to_owned(), TWO.to_owned()];
        record.write(&Names { now, before }).unwrap();
        let found = find_in(tmp.path(), &record).unwrap();
        assert_eq!(found.now, None, "{bad}");
        assert_eq!(found.before, [tmp.path().join(TWO)], "{bad}");
    }
    assert!(is_name(&new_name()));
    assert_ne!(new_name(), new_name());
    // A number where the name should be.
    let key = TestKey::new();
    let value = RegValue {
        kind: 4,
        data: vec![1, 0, 0, 0],
    };
    Win32System::new()
        .reg_set_value(&key.0, NOW, &value)
        .unwrap();
    assert_eq!(Record(key.0.clone()).read(), Ok(Names::default()));
}

/// A folder Windows doesn't let us look at now isn't judged: it stays the one written down, with what
/// it holds, and is used again once it can be looked at.
#[test]
fn a_folder_that_cannot_be_looked_at_is_not_replaced() {
    let (tmp, key) = (scratch(), TestKey::new());
    let (rules, record) = (rules(tmp.path()), Record(key.0.clone()));
    let mut name = in_turn();
    let home = take_in(&rules, &record, None, &mut name).unwrap();
    let dir = home.dir().to_owned();
    drop(home);
    let sddl = |rule: &str| super::super::set_rule(&dir, rule).unwrap();
    // A rule with no entry: nobody may look, not an administrator either.
    sddl("D:P");
    let looked = secure_folder(&dir, &rules);
    assert!(matches!(looked, Err(NotSecure::Refused(_))), "{looked:?}");
    let why = take_in(&rules, &record, None, &mut name).unwrap_err();
    assert!(why.contains("(error 0x5)"), "{why}");
    let found = find_in(tmp.path(), &record).unwrap();
    assert_eq!(found.all().collect::<Vec<_>>(), [&dir]);
    let own = super::super::user_sid().unwrap();
    sddl(&format!(
        "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{own})"
    ));
    let again = take_in(&rules, &record, None, &mut name).unwrap();
    assert_eq!((again.dir(), again.refused()), (&*dir, None));
}

/// A copy without its turn makes no folder: another copy is just making one, and one of the two would
/// be lost from the record with all it holds. The one written down it uses all the same.
#[test]
fn without_a_turn_no_folder_is_made() {
    let (tmp, key) = (scratch(), TestKey::new());
    let (rules, record) = (rules(tmp.path()), Record(key.0.clone()));
    let mut none = || -> String { panic!("a folder is being made") };
    let mut second = None;
    // The second copy comes after the first has read that there is none, before it makes one.
    let first = take_in(&rules, &record, None, &mut || {
        second = Some(take_in(&rules, &record, Some(NoTurn::Late), &mut none));
        ONE.to_owned()
    })
    .unwrap();
    let why = second.unwrap().unwrap_err();
    assert!(why.contains("another copy is still at it"), "{why}");
    let found = find_in(tmp.path(), &record).unwrap();
    assert_eq!(found.all().collect::<Vec<_>>(), [first.dir()]);
    let again = take_in(&rules, &record, Some(NoTurn::Taken), &mut none).unwrap();
    assert_eq!(again.dir(), first.dir());
    // One that others can change isn't used without a turn either, and stays written down.
    drop((first, again));
    loosen(&tmp.path().join(ONE));
    let why = take_in(&rules, &record, Some(NoTurn::Taken), &mut none).unwrap_err();
    assert!(
        why.contains("change it") && why.contains("taken the name"),
        "{why}"
    );
    assert_eq!(find_in(tmp.path(), &record), Ok(found));
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
}

/// Two copies at once: one after the other. A lock another account's program made under the name isn't
/// waited for, nor another copy for ever.
#[test]
fn two_copies_take_turns() {
    use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
    // Only a hang gets there.
    let long = std::time::Duration::from_secs(60);
    let name = format!(r"Local\MisterCleanerTest-{}", new_name());
    let own = [super::super::user_sid().unwrap()];
    let first = Turn::wait(&name, &own, long).unwrap();
    let let_go = AtomicBool::new(false);
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::scope(|s| {
        let second = s.spawn(|| {
            tell.send(()).unwrap();
            let turn = Turn::wait(&name, &own, long).map(drop);
            (turn, let_go.load(SeqCst))
        });
        told.recv().unwrap();
        // Time for one that doesn't wait to get through: it finds the first not let go.
        std::thread::sleep(std::time::Duration::from_millis(200));
        let_go.store(true, SeqCst);
        drop(first);
        assert_eq!(second.join().unwrap(), (Ok(()), true), "waits for its turn");
    });
    let _theirs = Turn::wait(&name, &own, long).unwrap();
    let from_another_thread = |more: &[String], limit| {
        std::thread::scope(|s| {
            let got = s.spawn(|| Turn::wait(&name, more, limit).map(drop));
            got.join().unwrap()
        })
    };
    let short = std::time::Duration::from_millis(100);
    assert_eq!(from_another_thread(&own, short), Err(NoTurn::Late));
    // Had it been waited for, it would be late.
    let other = ["S-1-5-21-1-2-3-1001".to_owned()];
    assert_eq!(from_another_thread(&other, long), Err(NoTurn::Taken));
}

/// In the real places, against the account's own programs: they can read where the folder is and
/// nothing in it, and can't change where it is said to be; a folder one of them made, or one that
/// others can change, is left for a new one.
#[test]
#[ignore = "test machines only: makes folders in %ProgramData% and a key in HKLM"]
fn vm_the_accounts_programs_get_neither_in_nor_in_its_place() {
    use crate::win32::{as_unelevated, set_rule};
    use std::io::ErrorKind::PermissionDenied;
    use std::os::windows::fs::OpenOptionsExt;
    assert_eq!(crate::win32::is_elevated(), Some(true), "run it elevated");
    let home = take().unwrap();
    let dir = home.dir().to_owned();
    let top = dir.parent().unwrap().to_owned();
    let inside = dir.join("inside.txt");
    std::fs::write(&inside, "x").unwrap();
    // What an elevated program makes may be the account's own, and an owner may change the rule but
    // for the folder's first entry.
    crate::win32::set_owner_restoring(&inside, &crate::win32::user_sid().unwrap()).unwrap();
    let rule_of = |path: &Path| {
        const WRITE_DAC: u32 = 0x0004_0000;
        let mut file = std::fs::File::options();
        file.access_mode(WRITE_DAC).open(path).map(drop)
    };
    // Held or not.
    for held in [Some(home), None] {
        let when = if held.is_some() { "held" } else { "let go" };
        as_unelevated(|| {
            assert_eq!(find().unwrap().now.as_deref(), Some(&*dir), "{when}");
            for (what, got) in [
                ("listed", std::fs::read_dir(&dir).map(drop)),
                ("read by its path", std::fs::read(&inside).map(drop)),
                ("written in", std::fs::write(dir.join("new.txt"), "x")),
                ("removed", std::fs::remove_file(&inside)),
                ("given another rule", rule_of(&inside)),
            ] {
                assert_eq!(got.unwrap_err().kind(), PermissionDenied, "{when}: {what}");
            }
            assert!(std::fs::rename(&dir, top.join("moved")).is_err(), "{when}");
            let elsewhere = Names {
                now: Some(new_name()),
                before: Vec::new(),
            };
            assert!(Record::real().write(&elsewhere).is_err(), "{when}");
        });
    }
    std::fs::remove_file(&inside).unwrap();

    // One of their folders, even under a name that is written down.
    let planted = new_name();
    let theirs = top.join(&planted);
    as_unelevated(|| std::fs::create_dir(&theirs).unwrap());
    let old = Record::real().read().unwrap();
    let names = Names {
        now: Some(planted),
        ..old.clone()
    };
    Record::real().write(&names).unwrap();
    let held = take().unwrap();
    eprintln!("left: {:?}", held.refused());
    assert_eq!(held.refused().unwrap().0, theirs);
    let second = held.dir().to_owned();
    assert_ne!(second, theirs);
    // Let go of, or it can't be removed below.
    drop(held);

    // One whose rule was loosened since.
    set_rule(
        &second,
        "O:BAD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;OICI;FA;;;BU)",
    )
    .unwrap();
    let third = take().unwrap();
    eprintln!("left: {:?}", third.refused());
    assert_eq!(third.refused().unwrap().0, second);
    assert!(theirs.is_dir() && second.is_dir(), "left as they are");
    let found = find().unwrap();
    assert_eq!(found.now.as_deref(), Some(third.dir()));
    assert!(found.before.ends_with(&[theirs.clone(), second.clone()]));
    // Cleaning leaves out all of them.
    let own = crate::own_places::own_places().unwrap();
    for folder in [third.dir(), &*theirs, &*second] {
        assert!(
            own.paths().contains(&folder.to_owned()),
            "{}",
            folder.display()
        );
    }

    let third_dir = third.dir().to_owned();
    drop(third);
    Record::real().write(&old).unwrap();
    for made in [&theirs, &second, &third_dir] {
        std::fs::remove_dir(made).unwrap();
    }
}

/// The change engine, given the list of Mister Cleaner's own places (own_places.rs), refuses a file
/// in each, whatever asks for it: by its path, in capitals, through a junction. It never empties one by a
/// second name either (removing that name alone leaves the file as it is). Another program's file
/// passes.
#[test]
fn the_change_engine_refuses_a_file_in_each_own_place() {
    use super::super::changes::Win32System;
    use super::super::tests::junction;
    use mcl_changes::{Action, Change, Config, Engine, Refusal, Side};
    for portable in [false, true] {
        let (tmp, engines) = (scratch(), scratch());
        let root = mcl_cleaners::real_path(tmp.path()).unwrap();
        let (places, files) = crate::own_places::tests::made_up(&root, portable);
        let config = Config {
            side: Side::Windows,
            dir: engines.path().join("Mister Cleaner").join("changes"),
            protected_paths: places.paths().to_vec(),
            protected_keys: Vec::new(),
        };
        let sys = Win32System::with_rules(rules(engines.path()));
        let (engine, _) = Engine::open(sys, config).unwrap();
        let theirs = root.join("theirs.log");
        std::fs::write(&theirs, b"x").unwrap();
        let asked = |change: Change| {
            engine.preview("a clean", vec![change]).items()[0]
                .action
                .clone()
        };
        assert_eq!(asked(Change::remove(theirs)), Action::Apply);
        for (i, file) in files.iter().enumerate() {
            let link = root.join(format!("to{i}"));
            junction(&link, file.parent().unwrap());
            let second = root.join(format!("second{i}.log"));
            std::fs::hard_link(file, &second).unwrap();
            let capitals = PathBuf::from(file.display().to_string().to_uppercase());
            let emptied = Change::Truncate {
                path: second,
                root: None,
            };
            assert_eq!(asked(emptied), Action::Refused(Refusal::HardLinks));
            for path in [file.clone(), capitals, link.join("own.log")] {
                let got = asked(Change::remove(path.clone()));
                assert_eq!(
                    got,
                    Action::Refused(Refusal::OwnFiles),
                    "{}",
                    path.display()
                );
            }
        }
    }
}

/// All the folders written down go with what they hold, the earlier ones too, then the key; what is
/// beside them stays.
#[test]
fn a_removal_takes_the_folders_and_the_key() {
    let (tmp, key) = (scratch(), TestKey::new());
    let (rules, record) = (rules(tmp.path()), Record(key.0.clone()));
    assert!(!any_in(tmp.path(), &record));
    let home = take_in(&rules, &record, None, &mut in_turn()).unwrap();
    std::fs::create_dir_all(home.changes().join("held")).unwrap();
    std::fs::write(home.changes().join("journal.jsonl"), b"x").unwrap();
    drop(home);
    // An earlier one, and one that is gone already: it isn't made again to be judged.
    let gone = "Mister Cleaner-00000000000000aa";
    let above = secure_top(&rules).unwrap();
    make_new(above.last().unwrap(), TWO, &rules).unwrap();
    drop(above);
    let now = Some(ONE.to_owned());
    let before = vec![TWO.to_owned(), gone.to_owned()];
    record.write(&Names { now, before }).unwrap();
    let beside = tmp.path().join("Mister Cleaner-1111111111111111");
    std::fs::create_dir(&beside).unwrap();
    assert!(any_in(tmp.path(), &record));

    assert_eq!(remove_in(&rules, &record), Ok(Left::new()));
    let names: Vec<_> = std::fs::read_dir(tmp.path()).unwrap().flatten().collect();
    assert_eq!(names.len(), 1, "{names:?}");
    assert!(beside.is_dir(), "no record names it");
    assert_eq!(Win32System::new().reg_key(&key.0).unwrap(), None);
    assert!(!any_in(tmp.path(), &record));
    // Again: nothing to do, and nothing made.
    assert_eq!(remove_in(&rules, &record), Ok(Left::new()));
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
}

/// A folder others can change is left with all it holds, and stays written down, as an earlier one.
#[test]
fn a_removal_leaves_a_folder_that_fails_the_check() {
    let (tmp, key) = (scratch(), TestKey::new());
    let (rules, record) = (rules(tmp.path()), Record(key.0.clone()));
    let mut name = in_turn();
    let old = take_in(&rules, &record, None, &mut name).unwrap();
    let old = old.dir().to_owned();
    std::fs::write(old.join("x"), b"kept").unwrap();
    loosen(&old);
    drop(take_in(&rules, &record, None, &mut name).unwrap());
    let left = remove_in(&rules, &record).unwrap();
    assert_eq!(left.len(), 1, "{left:?}");
    assert_eq!(left[0].0, old);
    assert!(left[0].1.contains("change it"), "{left:?}");
    assert_eq!(std::fs::read(old.join("x")).unwrap(), b"kept");
    assert!(!tmp.path().join(TWO).exists());
    let found = find_in(tmp.path(), &record).unwrap();
    assert_eq!((found.now, found.before), (None, vec![old]));
    assert!(any_in(tmp.path(), &record));
}

/// A link under the name of one: neither it nor where it leads is touched.
#[test]
fn a_removal_follows_no_link() {
    let (tmp, key) = (scratch(), TestKey::new());
    let (rules, record) = (rules(tmp.path()), Record(key.0.clone()));
    let theirs = tmp.path().join("theirs");
    std::fs::create_dir(&theirs).unwrap();
    std::fs::write(theirs.join("x"), b"kept").unwrap();
    super::super::tests::junction(&tmp.path().join(ONE), &theirs);
    let (now, before) = (Some(ONE.to_owned()), Vec::new());
    record.write(&Names { now, before }).unwrap();
    let left = remove_in(&rules, &record).unwrap();
    assert_eq!(left.len(), 1, "{left:?}");
    assert!(left[0].1.contains("a link"), "{left:?}");
    assert_eq!(std::fs::read(theirs.join("x")).unwrap(), b"kept");
}

/// A running copy holds its folder: nothing goes then, an earlier folder neither.
#[test]
fn a_removal_waits_for_a_running_copy() {
    let (tmp, key) = (scratch(), TestKey::new());
    let (rules, record) = (rules(tmp.path()), Record(key.0.clone()));
    let home = take_in(&rules, &record, None, &mut in_turn()).unwrap();
    let above = secure_top(&rules).unwrap();
    make_new(above.last().unwrap(), TWO, &rules).unwrap();
    drop(above);
    let (now, before) = (Some(ONE.to_owned()), vec![TWO.to_owned()]);
    record.write(&Names { now, before }).unwrap();
    let why = remove_in(&rules, &record).unwrap_err();
    assert!(why.starts_with("nothing was removed: "), "{why}");
    assert_eq!(find_in(tmp.path(), &record).unwrap().all().count(), 2);
    assert!(home.dir().is_dir() && tmp.path().join(TWO).is_dir());
    drop(home);
    assert_eq!(remove_in(&rules, &record), Ok(Left::new()));
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
}
