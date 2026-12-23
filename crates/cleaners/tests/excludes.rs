//! What an item leaves alone, asked about one file or key: what the page asks before it cleans.
//! The folders are made up, and none of them has to be there.

use std::path::PathBuf;

use mcl_cleaners::{Definitions, Env, Excludes, RegKey};

const MADE_UP: &str = r"C:\Made up for a test";

/// What an item with these `ExcludeKey` lines leaves alone.
fn excludes(lines: &[&str]) -> Result<Excludes, Vec<String>> {
    let mut text = String::from("[Demo *]\r\nLangSecRef=3021\r\nFileKey1=%AppData%\\X|*.tmp\r\n");
    for (n, line) in lines.iter().enumerate() {
        text += &format!("ExcludeKey{}={line}\r\n", n + 1);
    }
    let parsed = mcl_cleaners::winapp2::parse("test", &text);
    assert!(parsed.problems.is_empty(), "{:?}", parsed.problems);
    assert_eq!(parsed.items[0].excludes.len(), lines.len());
    Excludes::of(&parsed.items[0], &Env::new().with("AppData", MADE_UP))
}

#[test]
fn a_file_is_kept_by_its_name_its_folder_or_a_pattern() {
    for (line, kept, goes) in [
        (
            r"FILE|%AppData%\X\|a.ini;b.ini",
            r"X\B.INI",
            r"X\deep\a.ini",
        ),
        (r"FILE|%AppData%\X\|*.ini", r"X\a.ini", r"X\a.log"),
        (r"FILE|%AppData%\X\", r"X\a", r"X\deep\a"),
        (r"FILE|%AppData%\X\*\|a.ini", r"X\1\a.ini", r"X\a.ini"),
        (r"PATH|%AppData%\X\Keep\", r"X\Keep\deep\1", r"X\Kept\1"),
        (r"PATH|%AppData%\X\Keep\|*", r"X\Keep\1", r"X\1"),
        (r"PATH|%AppData%\X\|a.ini", r"X\deep\a.ini", r"X\b.ini"),
        (
            r"PATH|%AppData%\X\|*.dat.LOG*",
            r"X\a\s.dat.LOG1",
            r"X\a.log",
        ),
        (r"PATH|%AppData%\X*\save\|*", r"X2\save\1", r"X2\1"),
    ] {
        let x = excludes(&[line]).unwrap();
        let at = |rest: &str| PathBuf::from(MADE_UP).join(rest);
        assert!(x.keeps(&at(kept)), "{line}: {kept}");
        assert!(!x.keeps(&at(goes)), "{line}: {goes}");
    }
}

#[test]
fn a_key_is_kept_with_what_is_in_it() {
    let x = excludes(&[
        r"REG|HKCU\Software\X\Keep",
        r"REG|HKCU\Software\X\Some|Value",
    ])
    .unwrap();
    let keeps = |key: &str, value| x.keeps_key(&RegKey::parse(key).unwrap(), value);
    // The key, one below it, and their values.
    assert!(keeps(r"HKCU\Software\X\Keep", None));
    assert!(keeps(r"HKCU\software\x\keep\Deep", None));
    assert!(keeps(r"HKCU\Software\X\Keep\Deep", Some("a")));
    // One value.
    assert!(keeps(r"HKCU\Software\X\Some", Some("VALUE")));
    assert!(!keeps(r"HKCU\Software\X\Some", Some("other")));
    // A key that would take an excluded key or value with it.
    assert!(keeps(r"HKCU\Software\X\Some", None));
    assert!(keeps(r"HKCU\Software\X", None));
    // A value of it takes nothing else along.
    assert!(!keeps(r"HKCU\Software\X", Some("a")));
    assert!(!keeps(r"HKCU\Software\X\Keeper", None));
    assert!(!keeps(r"HKLM\Software\X\Keep", None));
}

#[test]
fn one_that_cant_be_placed_says_why() {
    for line in [
        r"PATH|%NoSuchVariable%\X\",
        r"FILE|X\relative\|a.ini",
        r"FILE|\\server\share\|a.ini",
    ] {
        // Also beside one that can.
        let why = excludes(&[r"FILE|%AppData%\X\|a.ini", line]).unwrap_err();
        assert_eq!(why.len(), 1, "{line}: {why:?}");
    }
}

/// With every variable there, no item that ships is left out because of its exclusions.
#[test]
fn every_items_exclusions_can_be_placed() {
    let mut env = Env::new();
    for name in [
        "AppData",
        "LocalAppData",
        "LocalLowAppData",
        "UserProfile",
        "ProgramData",
        "CommonAppData",
        "AllUsersProfile",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramW6432",
        "CommonProgramFiles",
        "CommonProgramFiles(x86)",
        "SystemRoot",
        "WinDir",
        "SystemDrive",
        "Public",
        "Documents",
        "Music",
        "Pictures",
        "Video",
        "Temp",
        "Tmp",
    ] {
        env = env.with(name, format!(r"{MADE_UP}\{name}"));
    }
    let (mut with, mut wrong) = (0, Vec::new());
    for item in &Definitions::load().items {
        with += usize::from(!item.excludes.is_empty());
        if let Err(why) = Excludes::of(item, &env) {
            wrong.push(format!("{}: {why:?}", item.id));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(with > 40, "only {with} items exclude anything");
}
