//! A settings file anybody could have written, and a folder this copy may only read.

use crate::carry::{MOST, Old, old};
use crate::{Settings, Store};

fn some(s: &str) -> Option<String> {
    Some(s.to_owned())
}

#[test]
fn the_three_harmless_settings_are_taken() {
    let file = br#"{ "version": 1, "theme": "dark", "language": "pt-br", "last_section": "tools/startup" }"#;
    let wanted = Old {
        theme: some("dark"),
        language: some("pt-br"),
        last_section: some("tools/startup"),
        ..Old::default()
    };
    assert_eq!(old(file), Some(wanted.clone()));
    // With the byte-order mark an editor adds, and as the app itself writes it.
    let marked = [b"\xef\xbb\xbf", &file[..]].concat();
    assert_eq!(old(&marked), Some(wanted.clone()));
    let own = Settings {
        theme: some("dark"),
        language: some("pt-br"),
        last_section: some("tools/startup"),
        ..Settings::default()
    };
    assert_eq!(old(&serde_json::to_vec_pretty(&own).unwrap()), Some(wanted));
}

/// The settings as they are, nothing picked: nothing to take, nothing to tell.
#[test]
fn the_defaults_have_nothing_to_take_or_to_tell() {
    let own = serde_json::to_vec(&Settings::default()).unwrap();
    assert_eq!(old(&own), Some(Old::default()));
}

#[test]
fn updates_turned_off_are_told_and_nothing_else_is_taken() {
    let off = br#"{ "version": 1, "check_updates_at_start": false }"#;
    let got = old(off).unwrap();
    assert!(got.updates_off && !got.others, "{got:?}");
    // A key this version doesn't know: told, never handed over.
    let got = old(br#"{ "version": 1, "theme": "dark", "exclude": ["C:\\"] }"#).unwrap();
    assert_eq!(got.theme, some("dark"));
    assert!(got.others && !got.updates_off, "{got:?}");
    assert!(!format!("{got:?}").contains("C:"));
}

/// Custom Clean's ticks decide what is cleaned: told, never handed over.
#[test]
fn ticks_are_never_taken() {
    let got =
        old(br#"{ "version": 1, "custom_ticks": { "winapp2/Some App": "on:0123456789abcdef" } }"#);
    let told = Old {
        others: true,
        ..Old::default()
    };
    assert_eq!(got, Some(told));
}

/// A wrong type, or a text no setting has, loses that setting alone.
#[test]
fn a_setting_in_another_form_is_left_and_told() {
    let long = "x".repeat(65);
    for theme in [
        "7".into(),
        r#"["dark"]"#.into(),
        r#"{ "a": 1 }"#.into(),
        r#""da\u0000rk""#.into(),
        r#""da\nrk""#.into(),
        r#""\u202edark""#.into(),
        r#""""#.into(),
        format!("\"{long}\""),
    ] {
        let file = format!(r#"{{ "version": 1, "theme": {theme}, "last_section": "registry" }}"#);
        let got = old(file.as_bytes()).unwrap();
        assert_eq!(got.theme, None, "{theme}");
        assert_eq!(got.last_section, some("registry"), "{theme}");
        assert!(got.others, "{theme}");
    }
}

/// A newer version's file: the same three keys, which mean the same there.
#[test]
fn a_newer_versions_file_gives_the_same_settings() {
    let got = old(br#"{ "version": 9, "theme": "light", "language": ["x"] }"#).unwrap();
    assert_eq!((got.theme, got.language), (some("light"), None));
    assert!(got.others);
}

#[test]
fn what_isnt_a_settings_file_gives_nothing() {
    let deep = [b"[".repeat(5000), b"]".repeat(5000)].concat();
    let deep_inside = [&br#"{ "theme": "dark", "x": "#[..], &deep, b"}"].concat();
    for bytes in [
        &b""[..],
        b"{",
        b"null",
        br#"["theme"]"#,
        b"\0\0\0\0",
        b"\xff\xfe{\0}\0",
        &deep,
        &deep_inside,
    ] {
        assert_eq!(old(bytes), None);
    }
    let mut large = br#"{ "theme": "dark" }"#.to_vec();
    large.resize(MOST as usize, b' ');
    assert!(old(&large).is_some());
    large.push(b' ');
    assert_eq!(old(&large), None);
}

/// What is in `dir`: names and bytes.
fn all(dir: &std::path::Path) -> Vec<(std::ffi::OsString, Vec<u8>)> {
    let mut all: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap())
        .map(|e| (e.file_name(), std::fs::read(e.path()).unwrap()))
        .collect();
    all.sort();
    all
}

/// The settings looked at and nothing touched: the file, a backup in a damaged one's place, what
/// can be read of a newer version's.
#[test]
fn a_look_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let look = || {
        let before = all(dir);
        let got = Store::<Settings>::look(dir);
        assert_eq!(all(dir), before);
        got.map(|s| s.theme)
    };
    assert_eq!(look(), None, "no file");
    let file = dir.join("settings.json");
    std::fs::write(&file, r#"{ "version": 1, "theme": "dark" }"#).unwrap();
    assert_eq!(look(), Some(some("dark")));
    std::fs::write(
        &file,
        r#"{ "version": 9, "theme": "light", "language": 3 }"#,
    )
    .unwrap();
    assert_eq!(look(), Some(some("light")));
    std::fs::write(&file, "{ cut off").unwrap();
    assert_eq!(look(), None);
    std::fs::write(
        dir.join("settings.json.bak"),
        r#"{ "version": 1, "theme": "system" }"#,
    )
    .unwrap();
    assert_eq!(look(), Some(some("system")));
    assert_eq!(Store::<Settings>::look(&dir.join("none")), None);
}
