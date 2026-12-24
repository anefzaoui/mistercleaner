//! An entry's Rename and Delete.

use mcl_changes::{Change, RegValue};

use super::{HOME, hklm, installed};
use crate::UNINSTALL;
use crate::entry::{Cant, Entry, LONGEST, remove, rename};
use crate::fake::FakePc;

const LINE: &str = r#""C:\Program Files\Foo\unins.exe" /x"#;

fn foo() -> (FakePc, Entry) {
    let (pc, key) = installed();
    let entry = Entry {
        key,
        name: "Foo 2.1 (64-bit)".into(),
        uninstaller: Some(LINE.into()),
    };
    (pc, entry)
}

#[test]
fn a_rename_changes_the_shown_name_only() {
    let (pc, entry) = foo();
    let change = rename(&pc, &entry, "  My Foo 100% ").unwrap();
    let value = RegValue::sz("My Foo 100%");
    let (key, name) = (entry.key.clone(), "DisplayName".to_owned());
    assert_eq!(change, Change::SetValue { key, name, value });
}

#[test]
fn a_name_nobody_could_read_is_refused() {
    let (pc, entry) = foo();
    let long = "x".repeat(LONGEST + 1);
    for (name, why) in [
        ("", Cant::Empty),
        ("   ", Cant::Empty),
        (long.as_str(), Cant::TooLong),
        ("a\nb", Cant::Unseen),
        ("a\u{202E}b", Cant::Unseen),
        ("\u{3164}", Cant::Unseen),
        ("Foo 2.1 (64-bit)", Cant::SameName),
    ] {
        assert_eq!(rename(&pc, &entry, name), Err(why), "{name:?}");
    }
    assert!(rename(&pc, &entry, &long[1..]).is_ok());
}

/// Both read the entry again: what the person saw is what is changed, or nothing.
#[test]
fn an_entry_that_isnt_what_was_shown_stays() {
    let both = |pc: &FakePc, entry: &Entry| {
        let renamed = rename(pc, entry, "New").unwrap_err();
        assert_eq!(remove(pc, entry).unwrap_err(), renamed);
        renamed
    };
    let (mut pc, entry) = foo();
    pc.text(&entry.key, "UninstallString", r"C:\else.exe");
    assert_eq!(both(&pc, &entry), Cant::Changed);
    let (mut pc, entry) = foo();
    pc.text(&entry.key, "DisplayName", "Bar");
    assert_eq!(both(&pc, &entry), Cant::Changed);
    pc.cant_read(&entry.key);
    assert_eq!(both(&pc, &entry), Cant::Unread);
    pc = FakePc::new();
    assert_eq!(both(&pc, &entry), Cant::Gone);
    // Windows' own installer needs both the entry and its name.
    let (mut pc, entry) = foo();
    pc.value(&entry.key, "WindowsInstaller", RegValue::dword(1));
    assert_eq!(both(&pc, &entry), Cant::Installers);
    // No other key is ever changed: not the list itself, nor one under an entry or elsewhere.
    let (pc, mut entry) = foo();
    let elsewhere = [
        hklm(UNINSTALL),
        entry.key.child("Deeper"),
        hklm(r"Software\Acme\Foo"),
    ];
    for key in elsewhere {
        entry.key = key;
        assert_eq!(both(&pc, &entry), Cant::NoEntry, "{}", entry.key);
    }
}

#[test]
fn only_an_entry_without_an_uninstaller_goes() {
    let (mut pc, entry) = foo();
    assert_eq!(remove(&pc, &entry), Err(Cant::HasUninstaller));
    pc.take(r"C:\Program Files\Foo\unins.exe");
    let removal = remove(&pc, &entry).unwrap();
    let key = entry.key.clone();
    assert_eq!(removal.change, Change::DeleteKey { key });
    assert_eq!(
        removal.folder.as_deref(),
        Some(HOME),
        "the program is still there"
    );
    pc.take(HOME);
    assert_eq!(remove(&pc, &entry).unwrap().folder, None);
    // Another way to uninstall or change it that works.
    pc.file(r"C:\Else\un.exe", 1);
    pc.text(&entry.key, "QuietUninstallString", r"C:\Else\un.exe /S");
    assert_eq!(remove(&pc, &entry), Err(Cant::HasUninstaller));
}

/// "It couldn't be looked at" is never "gone".
#[test]
fn an_uninstaller_that_isnt_known_to_be_gone_keeps_its_entry() {
    let (mut pc, entry) = foo();
    pc.cant_look(HOME);
    assert_eq!(remove(&pc, &entry), Err(Cant::NotKnown));
    for line in [
        r"X:\Foo\un.exe",
        r"\\server\foo\un.exe",
        "un.exe /x",
        "MsiExec.exe /X{1}",
    ] {
        let (mut pc, mut entry) = foo();
        pc.text(&entry.key, "UninstallString", line);
        entry.uninstaller = Some(line.into());
        assert_eq!(remove(&pc, &entry), Err(Cant::NotKnown), "{line}");
    }
}
