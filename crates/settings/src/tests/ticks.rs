//! Custom Clean's ticks in the file (#19): what any program could have put there.

use super::*;
use crate::{MOST_TICKS, NoTicks};

fn with_ticks(dir: &Path, ticks: &str) -> PathBuf {
    let p = dir.join(Settings::FILE);
    let json = format!(r#"{{ "version": 1, "theme": "dark", "custom_ticks": {ticks} }}"#);
    std::fs::write(&p, json).unwrap();
    p
}

/// Ids and values nobody here knows stay in the file, whatever else is changed.
#[test]
fn what_is_not_known_in_the_ticks_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let p = with_ticks(
        dir.path(),
        r#"{ "winapp2/Of Later": "safe", "a\u0000\u202eb": "x", "": 7, "x": ["y"], "z": null }"#,
    );
    let ticks = |p: &Path| {
        let bytes = std::fs::read(p).unwrap();
        serde_json::from_slice::<Object>(&bytes).unwrap()["custom_ticks"].clone()
    };
    let before = ticks(&p);
    let mut s = settings_at(dir.path());
    assert_eq!(s.report().source, Source::File);
    s.edit(|s| s.theme = None).unwrap();
    drop(s);
    assert_eq!(ticks(&p), before);
    assert_eq!(before.as_object().unwrap().len(), 5);
}

/// A list longer than Mister Cleaner could have written is not used, and stays as it is when
/// something else is saved; the longest it could write is used.
#[test]
fn a_list_too_long_is_not_used_and_kept() {
    let list = |n: usize| {
        let ids: Vec<String> = (0..n).map(|i| format!("\"{i}\":\"off\"")).collect();
        format!("{{{}}}", ids.join(","))
    };
    for n in [MOST_TICKS, MOST_TICKS + 1] {
        let dir = tempfile::tempdir().unwrap();
        with_ticks(dir.path(), &list(n));
        let mut s = settings_at(dir.path());
        let used = s.get().ticks().map(Object::len);
        let wanted = if n == MOST_TICKS {
            Ok(n)
        } else {
            Err(NoTicks::TooMany(n))
        };
        assert_eq!(used, wanted);
        assert_eq!(s.get().theme.as_deref(), Some("dark"), "the rest is");
        assert_eq!(s.report().source, Source::File);
        s.edit(|s| s.theme = None).unwrap();
        drop(s);
        let s = settings_at(dir.path());
        assert_eq!(s.get().custom_ticks.as_object().map(Object::len), Some(n));
    }
}

/// Not a list of ids at all: only the ticks are lost, not the other settings.
#[test]
fn ticks_of_another_type_cost_nothing_else() {
    for ticks in ["true", "[\"winapp2/A\"]", "7", "null", "\"on\""] {
        let dir = tempfile::tempdir().unwrap();
        with_ticks(dir.path(), ticks);
        let s = settings_at(dir.path());
        assert_eq!(s.report().source, Source::File, "{ticks}");
        assert_eq!(s.get().theme.as_deref(), Some("dark"), "{ticks}");
        assert_eq!(s.get().ticks(), Err(NoTicks::NotAList), "{ticks}");
        assert!(corrupt_copies(dir.path()).is_empty(), "{ticks}");
    }
}

/// Whether the values are an earlier copy's is told, by a copy that only looks as well.
#[test]
fn an_earlier_copy_is_told_from_the_file_itself() {
    let dir = tempfile::tempdir().unwrap();
    let p = with_ticks(dir.path(), "{}");
    let earlier = || {
        let (_, source) = Store::<Settings>::look_where(dir.path()).unwrap();
        source.is_earlier(&p)
    };
    assert!(!earlier());
    std::fs::copy(&p, backup_path(&p)).unwrap();
    assert!(!earlier(), "the file itself reads");
    std::fs::write(&p, [0; 64]).unwrap();
    assert!(earlier());
    assert!(settings_at(dir.path()).report().source.is_earlier(&p));
    // A newer version's file, read in part, and one like it in a backup's place.
    let newer = r#"{ "version": 9, "theme": 4 }"#;
    std::fs::write(&p, newer).unwrap();
    assert!(!earlier());
    std::fs::remove_file(&p).unwrap();
    std::fs::write(backup_path(&p), newer).unwrap();
    assert!(earlier());
}

/// A file far too large isn't read whole: set aside, though it would read, and the backup used.
#[test]
fn a_file_too_large_is_set_aside() {
    let dir = tempfile::tempdir().unwrap();
    let p = with_ticks(dir.path(), "{}");
    let good = std::fs::read(&p).unwrap();
    let pad = |to: u64| {
        let mut bytes = good.clone();
        bytes.resize(usize::try_from(to).unwrap(), b' ');
        bytes
    };
    std::fs::write(&p, pad(file::MOST)).unwrap();
    assert_eq!(settings_at(dir.path()).report().source, Source::File);

    let backup = br#"{ "version": 1, "theme": "light" }"#;
    std::fs::write(backup_path(&p), backup).unwrap();
    std::fs::write(&p, pad(file::MOST + 1)).unwrap();
    let s = settings_at(dir.path());
    assert_eq!(s.get().theme.as_deref(), Some("light"));
    assert_eq!(corrupt_copies(dir.path()).len(), 1);
}
