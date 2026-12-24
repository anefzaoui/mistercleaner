use super::super::tests::{junction, scratch};
use super::*;

fn words(s: &str) -> Vec<String> {
    s.split_whitespace().map(str::to_owned).collect()
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A folder `name` in `top` with a file and a folder in it.
fn filled(top: &Path, name: &str) -> PathBuf {
    let dir = top.join(name);
    std::fs::create_dir_all(dir.join("logs")).unwrap();
    std::fs::write(dir.join("settings.json"), b"{}").unwrap();
    std::fs::write(dir.join("logs").join("mcl.log"), b"x").unwrap();
    dir
}

#[test]
fn only_the_three_words_are_taken() {
    let what = |s: &str| asked(&words(s));
    assert_eq!(what("mcl --remove-kept look"), Some(What::Look));
    assert_eq!(what("mcl --remove-kept account"), Some(What::Account));
    assert_eq!(what("mcl --remove-kept computer"), Some(What::Computer));
    for bad in [
        "mcl --remove-kept",
        "mcl --remove-kept all",
        "mcl --remove-kept Look",
        "mcl --remove-kept account computer",
    ] {
        assert_eq!(what(bad), None, "{bad}");
    }
}

/// The numbers are written in the uninstaller's script too (tools/installer/tests compares them).
#[test]
fn each_answer_has_its_number() {
    assert_eq!(answer(false, false, true), 8);
    assert_eq!(answer(true, false, true), 9);
    assert_eq!(answer(false, true, true), 10);
    assert_eq!(answer(true, true, false), 15);
}

#[test]
fn the_places_go_with_all_they_hold_and_nothing_beside_them() {
    let tmp = scratch();
    let one = filled(tmp.path(), "MisterCleaner");
    let two = filled(tmp.path(), "Mister Cleaner Changes");
    filled(tmp.path(), "Mister Download Manager");
    // Read-only, as a held file can be.
    let locked = two.join("held");
    std::fs::write(&locked, b"x").unwrap();
    let mut rights = std::fs::metadata(&locked).unwrap().permissions();
    rights.set_readonly(true);
    std::fs::set_permissions(&locked, rights).unwrap();
    let missing = tmp.path().join("never made");
    assert!(there(&one) && !there(&missing));
    assert_eq!(remove_places(&[one, two, missing]), Left::new());
    assert_eq!(names(tmp.path()), ["Mister Download Manager"]);
    assert_eq!(names(&tmp.path().join("Mister Download Manager")).len(), 2);
}

/// A link in a place goes as the link, and a place that is one itself too: where it leads stays whole.
#[test]
fn no_link_is_followed() {
    let tmp = scratch();
    let theirs = filled(tmp.path(), "theirs");
    let place = filled(tmp.path(), "MisterCleaner");
    junction(&place.join("backups"), &theirs);
    let link = tmp.path().join("Mister Cleaner Changes");
    junction(&link, &theirs);
    assert_eq!(remove_places(&[place, link]), Left::new());
    assert_eq!(names(tmp.path()), ["theirs"]);
    assert_eq!(names(&theirs), ["logs", "settings.json"]);
    assert_eq!(names(&theirs.join("logs")), ["mcl.log"]);
}

/// A running copy holds its data folder: nothing goes then, in the other places either.
#[test]
fn while_a_copy_runs_nothing_goes() {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    let tmp = scratch();
    let one = filled(tmp.path(), "Mister Cleaner Changes");
    let two = filled(tmp.path(), "MisterCleaner");
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(&two)
        .unwrap();
    let places = [one.clone(), two.clone()];
    let left = remove_places(&places);
    assert_eq!(left.len(), 2, "{left:?}");
    assert!(left[0].1.starts_with("nothing was removed: "), "{left:?}");
    for dir in [&one, &two] {
        assert_eq!(names(dir), ["logs", "settings.json"]);
        assert_eq!(names(&dir.join("logs")), ["mcl.log"]);
    }
    drop(held);
    assert_eq!(remove_places(&places), Left::new());
    assert!(names(tmp.path()).is_empty());
}

#[test]
fn in_the_temporary_folder_only_our_own_names_count() {
    let tmp = scratch();
    let ours = ["MisterCleaner", "MisterCleaner-0123456789abcdef"];
    let others = [
        "MisterCleaner-0123456789abcde",
        "MisterCleaner-0123456789abcdeg",
        "MisterCleaner-0123456789abcdef0",
        "MisterCleaner2",
        "My MisterCleaner",
    ];
    for name in ours.iter().chain(&others) {
        std::fs::create_dir(tmp.path().join(name)).unwrap();
    }
    let mut found = in_temp(tmp.path());
    found.sort();
    assert_eq!(found, ours.map(|n| tmp.path().join(n)));
    assert!(in_temp(&tmp.path().join("missing")).is_empty());
}

/// Off, the switch removes nothing, and says so: the whole program's run is tried in a test machine only.
#[test]
fn what_is_removed_waits_for_its_constant() {
    let source = include_str!("../removal.rs");
    let run = source.split("pub fn main").nth(1).unwrap();
    let run = run.split("\n}\n").next().unwrap();
    let gate = run.find("if abilities::REMOVE_KEPT {").unwrap();
    for act in ["remove_places(", "admin_home::remove("] {
        assert!(run.find(act).unwrap() > gate, "{act} before its constant");
    }
}
