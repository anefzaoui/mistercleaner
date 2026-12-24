//! A newer version's file, or one a migration left in a wrong shape, is never lost to the
//! defaults ([#49](https://github.com/anefzaoui/mistercleaner/issues/49)).

use serde_json::json;

use super::*;

/// Every file in `dir` by name, with its bytes.
fn all_files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    names_in(dir)
        .into_iter()
        .map(|name| {
            let bytes = std::fs::read(dir.join(&name)).unwrap();
            (name, bytes)
        })
        .collect()
}

fn write_json(p: &Path, json: &serde_json::Value) {
    std::fs::write(p, serde_json::to_vec_pretty(json).unwrap()).unwrap();
}

fn read_json(p: &Path) -> serde_json::Value {
    serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap()
}

/// A newer version's settings this version can't read as a whole: `check_updates_at_start` is a
/// word there.
fn newer_unfit(section: &str) -> serde_json::Value {
    json!({
        "version": Settings::VERSION + 1,
        "language": "de",
        "check_updates_at_start": "weekly",
        "last_section": section,
        "scan_depth": 3
    })
}

/// Open the settings in `dir`, change one, and close them: every file is as it was, byte for
/// byte. The values it opened with.
fn opened_and_left_alone(dir: &Path) -> Settings {
    let before = all_files(dir);
    let mut s = settings_at(dir);
    let opened = s.get().clone();
    assert!(s.report().read_only, "{:?}", s.report());
    assert!(s.report().set_aside.is_empty(), "{:?}", s.report());
    assert!(
        s.edit(|s| s.language = Some("fr".into())).is_err(),
        "the change is refused, not lost without a word"
    );
    assert!(s.flush(None));
    drop(s);
    assert!(all_files(dir) == before, "changed: {:?}", names_in(dir));
    opened
}

#[test]
fn a_newer_file_that_does_not_fit_is_left_alone_with_its_backups() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    write_json(&p, &newer_unfit("registry"));
    write_json(&backup_path(&p), &newer_unfit("tools"));
    write_json(&generation_path(&p, 1), &json!({ "version": 1 }));
    std::fs::write(generation_path(&p, 2), b"damaged").unwrap();
    let opened = opened_and_left_alone(dir.path());
    // What can be read is used, from the file itself; the rest has its default.
    assert_eq!(opened.language.as_deref(), Some("de"));
    assert_eq!(opened.last_section.as_deref(), Some("registry"));
    assert!(opened.check_updates_at_start);
    assert_eq!(opened.extra["scan_depth"], 3);
}

#[test]
fn a_version_number_too_large_to_hold_is_a_newer_ones() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    write_json(
        &p,
        &json!({ "version": 5_000_000_000_u64, "language": "de" }),
    );
    let opened = opened_and_left_alone(dir.path());
    assert_eq!(opened.language.as_deref(), Some("de"));
}

/// The file is gone or damaged and its newest backup is a newer version's: that backup is the
/// only good copy, and the next saves would rotate it away.
#[test]
fn a_newer_backup_that_does_not_fit_is_left_alone_too() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    write_json(&backup_path(&p), &newer_unfit("registry"));
    write_json(&generation_path(&p, 1), &json!({ "version": 1 }));
    let opened = opened_and_left_alone(dir.path());
    assert_eq!(opened.last_section.as_deref(), Some("registry"));
    // Damaged: set aside as ever, and the backup still left alone.
    std::fs::write(&p, b"{ not json").unwrap();
    let backup = std::fs::read(backup_path(&p)).unwrap();
    let mut s = settings_at(dir.path());
    assert_eq!(s.report().set_aside.len(), 1, "{:?}", s.report());
    assert_eq!(s.get().last_section.as_deref(), Some("registry"));
    assert!(s.edit(|s| s.language = None).is_err());
    drop(s);
    assert_eq!(std::fs::read(backup_path(&p)).unwrap(), backup);
    assert!(!p.exists());
}

/// A document whose migration to format 2 is wrong: `size` ends up a text.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct BadlyMigrated {
    version: u32,
    name: String,
    size: u64,
    #[serde(flatten)]
    extra: Object,
}

impl Document for BadlyMigrated {
    const FILE: &'static str = "two.json";
    const VERSION: u32 = 2;

    fn migrate(json: &mut Object, _from: u32) {
        json.insert("size".into(), "3 KB".into());
    }
}

#[test]
fn a_migration_that_leaves_a_wrong_shape_loses_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(BadlyMigrated::FILE);
    write_json(&p, &json!({ "version": 1, "name": "mine", "size": 3 }));
    write_json(&backup_path(&p), &json!({ "version": 1, "name": "older" }));
    let before = all_files(dir.path());
    let mut s: Store<BadlyMigrated> = Store::open_timed(dir.path(), PATIENT);
    assert_eq!((s.get().name.as_str(), s.get().size), ("mine", 0));
    assert!(s.report().read_only);
    assert!(s.edit(|s| s.size = 9).is_err());
    drop(s);
    assert!(all_files(dir.path()) == before);
    // The version whose migration is right finds the original.
    let s: Store<Two> = Store::open_timed(dir.path(), PATIENT);
    assert_eq!(s.get().size, 3 * 1024);
}

/// Whatever a newer version did to one key, the file is either kept as it is or saved with
/// everything this version didn't change.
#[test]
fn no_change_to_a_newer_file_loses_a_key() {
    let kinds = [
        json!(null),
        json!(true),
        json!(7),
        json!(1.5),
        json!("text"),
        json!([1, "a"]),
        json!({ "a": { "b": null } }),
    ];
    for key in ["language", "check_updates_at_start", "last_section", "new"] {
        for kind in &kinds {
            let dir = tempfile::tempdir().unwrap();
            let p = dir.path().join(Settings::FILE);
            let mut newer = json!({
                "version": Settings::VERSION + 1,
                "language": "de",
                "check_updates_at_start": false,
                "last_section": "tools",
                "scan_depth": 3
            });
            newer[key] = kind.clone();
            write_json(&p, &newer);
            let bytes = std::fs::read(&p).unwrap();
            let mut s = settings_at(dir.path());
            let saved = s.edit(|s| s.last_section = Some("health".into())).is_ok();
            drop(s);
            if saved {
                newer["last_section"] = json!("health");
                assert_holds(&read_json(&p), &newer);
            } else {
                assert_eq!(std::fs::read(&p).unwrap(), bytes, "{key} = {kind}");
            }
            assert!(corrupt_copies(dir.path()).is_empty(), "{key} = {kind}");
        }
    }
}

/// The next version's settings: a new key (`scan_depth`), and `check_updates_at_start` with
/// another type, which the rule on [`Settings`] forbids and an older version must survive.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Next {
    version: u32,
    language: Option<String>,
    check_updates_at_start: serde_json::Value,
    last_section: Option<String>,
    scan_depth: u32,
    #[serde(flatten)]
    extra: Object,
}

impl Default for Next {
    fn default() -> Self {
        Next {
            version: Next::VERSION,
            language: None,
            check_updates_at_start: true.into(),
            last_section: None,
            scan_depth: 1,
            extra: Object::new(),
        }
    }
}

impl Document for Next {
    const FILE: &'static str = Settings::FILE;
    const VERSION: u32 = Settings::VERSION + 1;
}

fn next_at(dir: &Path) -> Store<Next> {
    Store::open_timed(dir, PATIENT)
}

/// This version, the next one, this one again, then the next one: nothing is lost, whether the
/// next version's file fits this one or not.
#[test]
fn an_older_version_between_two_runs_of_a_newer_one_loses_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    let mut older = settings_at(dir.path());
    older.edit(|s| s.language = Some("de".into())).unwrap();
    drop(older);

    // Updated: the newer version saves a file that fits.
    let mut newer = next_at(dir.path());
    assert_eq!(newer.get().language.as_deref(), Some("de"));
    newer.edit(|s| s.scan_depth = 4).unwrap();
    drop(newer);

    // Back to the older one: it saves its own change and keeps the newer one's key.
    let mut older = settings_at(dir.path());
    assert!(!older.report().read_only);
    older
        .edit(|s| s.last_section = Some("tools".into()))
        .unwrap();
    drop(older);

    // The newer one again: both are there. Now it saves a file that doesn't fit.
    let mut newer = next_at(dir.path());
    assert_eq!(newer.get().scan_depth, 4);
    assert_eq!(newer.get().last_section.as_deref(), Some("tools"));
    newer
        .edit(|s| s.check_updates_at_start = "weekly".into())
        .unwrap();
    let kept = newer.get().clone();
    drop(newer);

    // The older one, started twice, uses what it can read and leaves every file alone.
    for _ in 0..2 {
        let opened = opened_and_left_alone(dir.path());
        assert_eq!(opened.language.as_deref(), Some("de"));
        assert_eq!(opened.last_section.as_deref(), Some("tools"));
    }

    // The newer one finds everything.
    let newer = next_at(dir.path());
    assert_eq!(newer.report().source, Source::File);
    assert_eq!(newer.get(), &kept);
    assert_eq!(read_json(&p)["check_updates_at_start"], "weekly");
}

/// A file of format 1 as the first version writes it. Each key keeps its type and its meaning
/// for good (the rule on [`Settings`]): if this fails, add a new key instead.
#[test]
fn the_keys_of_format_1_keep_their_types() {
    let file = br#"{
  "version": 1,
  "language": "pt-br",
  "check_updates_at_start": false,
  "last_section": "tools/startup",
  "theme": "dark",
  "custom_ticks": { "winapp2/Some App": "on:0123456789abcdef", "mcl/system/dns-cache": "off" },
  "exclude": [{ "type": "folder", "path": "D:\\Work" }],
  "include": [{ "type": "file", "path": "D:\\old.log" }],
  "kept_cookies": ["example.com"],
  "lists_unsure": true,
  "schedule": { "often": "day", "hour": 12, "minute": 0, "on_battery": false, "catch_up": true }
}"#;
    let s = file::decode::<Settings>(file).expect("a format 1 file reads");
    assert_eq!(s.language.as_deref(), Some("pt-br"));
    assert!(!s.check_updates_at_start);
    assert_eq!(s.last_section.as_deref(), Some("tools/startup"));
    assert_eq!(s.theme.as_deref(), Some("dark"));
    assert_eq!(s.custom_ticks["winapp2/Some App"], "on:0123456789abcdef");
    assert_eq!(s.custom_ticks["mcl/system/dns-cache"], "off");
    assert_eq!(s.exclude[0]["path"], "D:\\Work");
    assert_eq!(s.include[0]["type"], "file");
    assert_eq!(s.kept_cookies[0], "example.com");
    assert!(s.lists_unsure);
    assert_eq!(s.schedule["often"], "day");
    assert!(s.extra.is_empty(), "a key was renamed: {:?}", s.extra);
    // Written back under the same names, with the same types.
    let written = serde_json::from_slice(&file::encode(&s).unwrap()).unwrap();
    assert_holds(&written, &serde_json::from_slice(file).unwrap());
}

// ---- What the app is told ----

#[test]
fn the_report_says_whose_the_file_is_and_the_words_say_what_to_do() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    write_json(&p, &newer_unfit("tools"));
    let s = settings_at(dir.path());
    let Source::Partly { path, why } = &s.report().source else {
        panic!("{:?}", s.report());
    };
    assert_eq!((path, *why), (&p, Unfit::Newer));
    let words = why.notice(path);
    for part in [
        p.display().to_string().as_str(),
        "newer version of Mister Cleaner",
        "nothing in it is lost",
        "changes to the settings aren't kept",
        "install the newer version again",
    ] {
        assert!(words.contains(part), "{part:?} is not in: {words}");
    }

    let p = dir.path().join(BadlyMigrated::FILE);
    write_json(&p, &json!({ "version": 1 }));
    let s: Store<BadlyMigrated> = Store::open_timed(dir.path(), PATIENT);
    let why = Unfit::Migration;
    assert_eq!(
        s.report().source,
        Source::Partly {
            path: p.clone(),
            why
        }
    );
    let words = why.notice(&p);
    assert!(words.contains("older version of Mister Cleaner"), "{words}");
}

/// The file can't be read at all and its backup is a newer version's: what fits of the backup is
/// used.
#[test]
fn an_unreadable_file_uses_what_fits_of_a_newer_backup() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    std::fs::create_dir(&p).unwrap();
    write_json(&backup_path(&p), &newer_unfit("registry"));
    let backup = std::fs::read(backup_path(&p)).unwrap();
    let mut s = settings_at(dir.path());
    assert_eq!(s.get().last_section.as_deref(), Some("registry"));
    assert!(s.edit(|s| s.language = None).is_err());
    drop(s);
    assert!(p.is_dir());
    assert_eq!(std::fs::read(backup_path(&p)).unwrap(), backup);
}

#[test]
fn a_file_without_a_version_is_not_said_to_be_an_older_versions() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    write_json(&p, &json!({ "language": 7, "last_section": "tools" }));
    let opened = opened_and_left_alone(dir.path());
    assert_eq!(opened.last_section.as_deref(), Some("tools"));
    let s = settings_at(dir.path());
    let words = s.report().notice(&p).unwrap();
    assert!(words.contains("no version number"), "{words}");
    assert!(!words.contains("older version"), "{words}");
}

/// An older backup that doesn't fit, behind one that does, is set aside: the next saves would
/// rotate it away.
#[test]
fn an_older_backup_that_does_not_fit_is_set_aside() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    write_json(&backup_path(&p), &json!({ "version": 1, "language": "de" }));
    write_json(&generation_path(&p, 1), &newer_unfit("tools"));
    let unfit = std::fs::read(generation_path(&p, 1)).unwrap();
    let mut s = settings_at(dir.path());
    assert_eq!(s.get().language.as_deref(), Some("de"));
    assert!(!s.report().read_only);
    assert_eq!(corrupt_copies(dir.path()), s.report().set_aside);
    for k in 0..4 {
        s.edit(|s| s.last_section = n(k)).unwrap();
        assert!(s.flush(None));
    }
    assert_eq!(std::fs::read(&s.report().set_aside[0]).unwrap(), unfit);
}

/// A backup held by another program when it is needed: held for good, an older one is used and
/// nothing is saved, so it isn't written over; let go of after a moment, it is read.
#[test]
fn a_backup_that_can_not_be_read_is_never_saved_over() {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join(Settings::FILE);
        std::fs::write(&p, b"{ damaged").unwrap();
        write_json(
            &backup_path(&p),
            &json!({ "version": 1, "last_section": "newest" }),
        );
        write_json(
            &generation_path(&p, 1),
            &json!({ "version": 1, "last_section": "older" }),
        );
        let hold = || {
            let mut o = std::fs::File::options();
            o.read(true).share_mode(0).open(backup_path(&p)).unwrap()
        };
        let held = hold();
        let mut s = settings_at(dir.path());
        assert_eq!(s.get().last_section.as_deref(), Some("older"));
        assert!(s.report().read_only);
        let words = s.report().notice(&p).unwrap();
        assert!(words.contains("couldn't be read"), "{words}");
        assert!(s.edit(|s| s.language = Some("fr".into())).is_err());
        drop(s);
        drop(held);
        assert_eq!(read_json(&backup_path(&p))["last_section"], "newest");
        let held = hold();
        let let_go = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(held);
        });
        let s = settings_at(dir.path());
        let_go.join().unwrap();
        assert_eq!(s.get().last_section.as_deref(), Some("newest"));
        assert!(!s.report().read_only);
    }
}

// ---- Starting anew ----

/// The way out of a file that is never saved over: every old file is kept under another name, the
/// choices in use go on, and saves work, at the next start too.
#[test]
fn starting_anew_keeps_every_old_file_and_saves_again() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    write_json(&p, &newer_unfit("registry"));
    write_json(&backup_path(&p), &newer_unfit("tools"));
    write_json(&generation_path(&p, 1), &json!({ "version": 1 }));
    let bytes = |files: Vec<(String, Vec<u8>)>| {
        let mut all: Vec<Vec<u8>> = files.into_iter().map(|f| f.1).collect();
        all.sort();
        all
    };
    let before = bytes(all_files(dir.path()));
    let mut s = settings_at(dir.path());
    assert!(s.edit(|s| s.theme = Some("dark".into())).is_err());
    s.start_fresh().unwrap();
    assert!(s.flush(None));
    let kept = s.fresh_outcome().unwrap().unwrap();
    assert_eq!(kept.len(), 3);
    assert!(!s.report().read_only);
    let mut old = all_files(dir.path());
    old.retain(|(name, _)| name.contains(".old-"));
    assert_eq!(bytes(old), before, "kept byte for byte");
    // The file named first is the settings' own.
    assert_eq!(read_json(&kept[0])["last_section"], "registry");
    s.edit(|s| s.last_section = n(1)).unwrap();
    drop(s);
    let s = settings_at(dir.path());
    assert_eq!(s.report().source, Source::File);
    assert_eq!(s.report().notice(&p), None);
    assert_eq!(s.get().version, Settings::VERSION);
    assert_eq!(s.get().language.as_deref(), Some("de"));
    assert_eq!(s.get().theme.as_deref(), Some("dark"));
    assert_eq!(s.get().last_section, n(1));
    assert!(
        s.get().extra.is_empty(),
        "the newer version's keys stay in its file"
    );
}

/// A new start that can't be done changes nothing: every file has its name and its bytes, and
/// nothing is saved over them.
#[test]
fn a_new_start_that_fails_puts_everything_back() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    write_json(&p, &newer_unfit("registry"));
    write_json(&backup_path(&p), &newer_unfit("tools"));
    let before = all_files(dir.path());
    let faulty = Faulty {
        fail_sync: true,
        ..Faulty::default()
    };
    let mut s: Store<Settings> = Store::open_on(dir.path(), PATIENT, Box::new(faulty));
    s.start_fresh().unwrap();
    assert!(s.flush(None));
    let why = s.fresh_outcome().unwrap().unwrap_err();
    assert!(why.contains("the disk went away"), "{why}");
    assert!(s.report().read_only);
    assert!(s.edit(|s| s.language = None).is_err());
    drop(s);
    assert!(
        all_files(dir.path()) == before,
        "{:?}",
        names_in(dir.path())
    );
}

/// A change made while the new file is being written, and the window closed at once: kept.
#[test]
fn a_change_during_a_new_start_is_kept_when_the_store_goes() {
    let dir = tempfile::tempdir().unwrap();
    write_json(&dir.path().join(Settings::FILE), &newer_unfit("registry"));
    let mut s = settings_at(dir.path());
    s.start_fresh().unwrap();
    s.get_mut().theme = Some("light".into());
    drop(s);
    let s = settings_at(dir.path());
    assert_eq!(s.get().theme.as_deref(), Some("light"));
}

/// A save that failed is made again when asked, without another change; whoever waits is told.
#[test]
fn a_failed_save_can_be_made_again() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::write(&data, b"a file where the folder should be").unwrap();
    let mut s = settings_at(&data.join("in"));
    let (told, tell) = mpsc::channel();
    s.on_outcome(move || {
        let _ = told.send(());
    });
    let was_read_only = s.report().read_only;
    assert!(!was_read_only, "{:?}", s.report());
    s.edit(|s| s.theme = Some("dark".into())).unwrap();
    assert!(s.flush(None));
    tell.recv_timeout(Duration::from_secs(60)).unwrap();
    assert!(s.outcome().unwrap().is_err());
    std::fs::remove_file(&data).unwrap();
    s.save_again().unwrap();
    assert!(s.flush(None));
    assert_eq!(s.outcome(), Some(Ok(())));
    drop(s);
    let s = settings_at(&data.join("in"));
    assert_eq!(s.get().theme.as_deref(), Some("dark"));
}

/// A new start cut short (the power went) after the last rename, before the new file: not a
/// first start. The person is told where the old settings are, and changes are saved again.
#[test]
fn a_new_start_cut_short_is_not_a_first_start() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    let main = dir.path().join("settings.json.old-1797000002.bak");
    write_json(&main, &newer_unfit("registry"));
    // Its backup, and an earlier new start's file.
    let named = |n: &str| dir.path().join(format!("settings.json.old-{n}.bak"));
    write_json(&named("1797000002.gen0"), &newer_unfit("tools"));
    write_json(&named("1797000001"), &newer_unfit("custom"));
    let mut s = settings_at(dir.path());
    assert!(!s.report().first_start);
    assert_eq!(s.report().renamed.as_ref(), Some(&main));
    let words = s.report().notice(&p).unwrap();
    assert!(words.contains("cut short"), "{words}");
    assert!(words.contains(&main.display().to_string()), "{words}");
    s.edit(|s| s.theme = Some("dark".into())).unwrap();
    drop(s);
    let s = settings_at(dir.path());
    assert_eq!(s.report().notice(&p), None, "said once");
    assert_eq!(s.get().theme.as_deref(), Some("dark"));
    assert!(main.exists());
    // Without any of them it is a first start.
    let empty = tempfile::tempdir().unwrap();
    assert!(settings_at(empty.path()).report().first_start);
}

/// A new start that fails and can't be undone: the reason names the file that keeps its new name,
/// and so does the next start.
#[cfg(windows)]
#[test]
fn a_new_start_that_can_not_be_undone_says_where_the_file_is() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    write_json(&p, &newer_unfit("registry"));
    let bytes = std::fs::read(&p).unwrap();
    // The new file's flush fails, and by then a folder has the old file's name.
    let faulty = Faulty {
        fail_sync: true,
        in_the_way: Some(p.clone()),
        ..Faulty::default()
    };
    let mut s: Store<Settings> = Store::open_on(dir.path(), PATIENT, Box::new(faulty));
    s.start_fresh().unwrap();
    assert!(s.flush(None));
    let why = s.fresh_outcome().unwrap().unwrap_err();
    assert!(why.contains("keep their new names"), "{why}");
    drop(s);
    let old = file::newest_old(&p).unwrap();
    assert!(why.contains(&old.display().to_string()), "{why}");
    assert_eq!(std::fs::read(&old).unwrap(), bytes);
    std::fs::remove_dir_all(&p).unwrap();
    let s = settings_at(dir.path());
    assert!(!s.report().first_start);
    assert_eq!(s.report().renamed.as_ref(), Some(&old));
}

/// This version's own file, marked read-only in Windows: used, said, and the way out works.
#[cfg(windows)]
#[test]
fn a_file_marked_read_only_is_said_and_has_the_way_out() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join(Settings::FILE);
    write_json(&p, &json!({ "version": 1, "theme": "dark" }));
    let mark = |p: &Path, on: bool| {
        let mut rights = std::fs::metadata(p).unwrap().permissions();
        rights.set_readonly(on);
        std::fs::set_permissions(p, rights).unwrap();
    };
    mark(&p, true);
    let mut s = settings_at(dir.path());
    assert_eq!(s.get().theme.as_deref(), Some("dark"));
    let words = s.report().notice(&p).unwrap();
    assert!(words.contains("marked read-only"), "{words}");
    assert!(s.edit(|s| s.theme = Some("light".into())).is_err());
    s.start_fresh().unwrap();
    assert!(s.flush(None));
    let kept = s.fresh_outcome().unwrap().unwrap();
    drop(s);
    assert_eq!(read_json(&p)["theme"], "light");
    assert_eq!(read_json(&kept[0])["theme"], "dark");
    // For the folder to be removed.
    mark(&kept[0], false);
}

/// The end of the session: what waits is written at once, and so is what a failed save left; a
/// disk that holds its writes is waited for no longer than the limit.
#[test]
fn the_last_call_saves_what_is_left_within_its_limit() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::write(&data, b"in the way").unwrap();
    let slow = Timing {
        settle: Duration::from_secs(3600),
        longest: Duration::from_secs(3600),
    };
    let mut s: Store<Settings> = Store::open_timed(&data, slow);
    let last = s.last_call();
    let minute = Duration::from_secs(60);
    assert!(last.save(minute), "nothing to write");
    s.edit(|s| s.theme = Some("dark".into())).unwrap();
    assert!(!last.save(minute), "it can't be written");
    std::fs::remove_file(&data).unwrap();
    assert!(last.save(minute), "the failed one, again");
    assert_eq!(read_json(&data.join(Settings::FILE))["theme"], "dark");
    s.edit(|s| s.theme = Some("light".into())).unwrap();
    assert!(last.save(minute));
    assert_eq!(read_json(&data.join(Settings::FILE))["theme"], "light");
}
