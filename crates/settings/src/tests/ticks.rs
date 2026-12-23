//! Custom Clean's ticks in the file (#19): what any program could have put there.

use super::*;
use crate::MOST_TICKS;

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

/// A list longer than Mister Cleaner could have written is not used; the longest it could is.
#[test]
fn a_list_too_long_is_not_used() {
    let list = |n: usize| {
        let ids: Vec<String> = (0..n).map(|i| format!("\"{i}\":\"safe\"")).collect();
        format!("{{{}}}", ids.join(","))
    };
    for (n, used) in [(MOST_TICKS, MOST_TICKS), (MOST_TICKS + 1, 0)] {
        let dir = tempfile::tempdir().unwrap();
        with_ticks(dir.path(), &list(n));
        let s = settings_at(dir.path());
        assert_eq!(s.get().custom_ticks.len(), used);
        assert_eq!(s.get().theme.as_deref(), Some("dark"), "the rest is");
        assert_eq!(s.report().source, Source::File);
    }
}

/// Not a list of ids at all: a damaged file, as with every key. It is kept aside.
#[test]
fn ticks_of_another_type_are_a_damaged_file() {
    for ticks in ["true", "[\"winapp2/A\"]", "7", "null"] {
        let dir = tempfile::tempdir().unwrap();
        with_ticks(dir.path(), ticks);
        let s = settings_at(dir.path());
        assert_eq!(s.get(), &Settings::default(), "{ticks}");
        assert_eq!(corrupt_copies(dir.path()).len(), 1, "{ticks}");
    }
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
