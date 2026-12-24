//! The two looks, on a made-up PC: what a program leaves, and each way another's data could be
//! taken for it.

mod engine;
mod entries;
mod wrong;

use mcl_changes::{RegKey, RegRoot};

use crate::fake::FakePc;
use crate::{Before, Found, Left, Leftover, Level, Why, after, again, before};

const HOME: &str = r"C:\Program Files\Foo";
const DATA: &str = r"C:\ProgramData\Acme\Foo";
const ROAMING: &str = r"C:\Users\someone\AppData\Roaming\Foo";

fn hklm(path: &str) -> RegKey {
    RegKey::new(RegRoot::LocalMachine, path)
}

fn hkcu(path: &str) -> RegKey {
    RegKey::new(RegRoot::CurrentUser, path)
}

/// `Foo 2.1` by Acme, installed, with something in each place that is looked at.
fn installed() -> (FakePc, RegKey) {
    let mut pc = FakePc::new();
    let entry = pc.program(
        "Foo_is1",
        &[
            ("DisplayName", "Foo 2.1 (64-bit)"),
            ("Publisher", "Acme, Inc."),
            ("InstallLocation", HOME),
            ("UninstallString", r#""C:\Program Files\Foo\unins.exe" /x"#),
        ],
    );
    pc.file(r"C:\Program Files\Foo\foo.exe", 500);
    pc.file(r"C:\Program Files\Foo\unins.exe", 100);
    pc.file(r"C:\Program Files\Foo\logs\a.log", 30);
    pc.file(&format!(r"{DATA}\state.dat"), 7);
    pc.file(&format!(r"{ROAMING}\foo.ini"), 9);
    pc.text(&hklm(r"Software\Acme\Foo"), "Path", HOME);
    pc.text(&hkcu(r"Software\Acme\Foo"), "Colour", "blue");
    let exe = r"C:\Program Files\Foo\foo.exe";
    let run = hklm(r"Software\Microsoft\Windows\CurrentVersion\Run");
    pc.text(&run, "Foo", &format!("\"{exe}\" /tray"));
    let app = r"Software\Microsoft\Windows\CurrentVersion\App Paths\foo.exe";
    pc.text(&hklm(app), "", exe);
    pc.service(
        "FooService",
        r"C:\Program Files\Foo\foo.exe -service",
        false,
    );
    pc.task(r"\Foo Update", &[&format!("\"{exe}\" /update")]);
    let menu = r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Foo\Foo.lnk";
    pc.shortcut(menu, exe);
    (pc, entry)
}

/// What Foo's uninstaller does: the entry and the programs go, the rest stays.
fn uninstall(pc: &mut FakePc, entry: &RegKey) {
    pc.take_key(entry);
    pc.take(r"C:\Program Files\Foo\foo.exe");
    pc.take(r"C:\Program Files\Foo\unins.exe");
}

fn first(pc: &FakePc, entry: &RegKey) -> Before {
    before(pc, entry, &|| true).unwrap()
}

fn second(pc: &FakePc, before: &Before) -> Found {
    after(pc, before, &|| true).unwrap()
}

/// Both looks around an uninstall, with `change` made to the PC before the first and `then` before
/// the second.
fn around(change: impl Fn(&mut FakePc), then: impl Fn(&mut FakePc)) -> Found {
    let (mut pc, entry) = installed();
    change(&mut pc);
    let seen = first(&pc, &entry);
    uninstall(&mut pc, &entry);
    then(&mut pc);
    second(&pc, &seen)
}

fn at<'a>(found: &'a Found, place: &str) -> Option<&'a Leftover> {
    found.leftovers.iter().find(|l| l.what.place() == place)
}

fn level(found: &Found, place: &str) -> Option<Level> {
    at(found, place).map(Leftover::level)
}

#[test]
fn what_a_program_leaves_is_found_with_its_level() {
    let found = around(|_| {}, |_| {});
    let rows: Vec<(&str, Level, String)> = found
        .leftovers
        .iter()
        .map(|l| (l.what.kind(), l.level(), l.what.place()))
        .collect();
    let row = |kind, level, place: &str| (kind, level, place.to_owned());
    use Level::{Likely, LookYourself, Sure};
    let menu = r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Foo\Foo.lnk";
    let version = r"HKLM\Software\Microsoft\Windows\CurrentVersion";
    assert_eq!(
        rows,
        [
            row("Folder", Sure, HOME),
            row("Registry key", Sure, r"HKLM\Software\Acme\Foo"),
            row(
                "Registry key",
                Sure,
                &format!(r"{version}\App Paths\foo.exe")
            ),
            row("Scheduled task", Sure, r"\Foo Update"),
            row("Service", Sure, "FooService service (FooService)"),
            row("Shortcut", Sure, menu),
            row("Startup entry", Sure, &format!(r"{version}\Run: Foo")),
            row("Folder", Likely, DATA),
            row("Registry key", Likely, r"HKCU\Software\Acme\Foo"),
            row("Folder", LookYourself, ROAMING),
        ]
    );
    assert!(found.left.is_empty() && found.unread.is_empty());
    let home = at(&found, HOME).unwrap();
    assert_eq!((home.size, home.files), (Some(30), Some(1)));
    assert!(home.everyones && home.ticked());
    assert!(!at(&found, ROAMING).unwrap().everyones);
    // Only the sure ones are ticked.
    for l in &found.leftovers {
        assert_eq!(l.ticked(), l.level() == Level::Sure);
        assert!(!l.why().is_empty());
    }
}

#[test]
fn nothing_is_left_of_a_clean_uninstall() {
    let mut pc = FakePc::new();
    let entry = pc.program(
        "Bar",
        &[
            ("DisplayName", "Bar"),
            ("InstallLocation", r"C:\Program Files\Bar"),
        ],
    );
    pc.file(r"C:\Program Files\Bar\bar.exe", 1);
    let seen = first(&pc, &entry);
    assert_eq!(seen.folder(), Some(r"C:\Program Files\Bar"));
    pc.take_key(&entry);
    pc.take(r"C:\Program Files\Bar");
    assert_eq!(second(&pc, &seen), Found::default());
}

/// Without the first look's word, or against it, nothing is sure.
#[test]
fn the_two_looks_are_compared() {
    // Something that came between them.
    let run = hkcu(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let late = around(
        |_| {},
        |pc| pc.text(&run, "Late", r"C:\Program Files\Foo\late.exe"),
    );
    let late = level(
        &late,
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run: Late",
    );
    assert_eq!(late, Some(Level::LookYourself));
    // The same entry with another command.
    let run = hklm(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let other = around(
        |_| {},
        |pc| pc.text(&run, "Foo", r"C:\Program Files\Foo\other.exe"),
    );
    let other = level(
        &other,
        r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run: Foo",
    );
    assert_eq!(other, Some(Level::LookYourself));
    // A file somebody put into the folder.
    let more = around(|_| {}, |pc| pc.file(r"C:\Program Files\Foo\new.log", 1));
    assert_eq!(level(&more, HOME), Some(Level::Likely));
}

#[test]
fn what_still_works_isnt_ticked() {
    let found = around(|_| {}, |pc| pc.file(r"C:\Program Files\Foo\foo.exe", 500));
    assert!(!found.leftovers.is_empty());
    for l in &found.leftovers {
        let names_it = l.what.kind() == "Registry key" && !l.what.place().contains("App Paths");
        assert!(names_it || !l.ticked(), "{l:?}");
    }
}

/// Every reason to list nothing at all.
#[test]
fn without_the_facts_there_is_no_list() {
    let (pc, entry) = installed();
    let seen = first(&pc, &entry);
    let why = |change: &dyn Fn(&mut FakePc)| {
        let mut pc = pc.clone();
        uninstall(&mut pc, &entry);
        change(&mut pc);
        after(&pc, &seen, &|| true).unwrap_err()
    };
    let other = hklm(crate::UNINSTALL).child("Other");
    assert_eq!(after(&pc, &seen, &|| true), Err(Why::StillInstalled));
    assert_eq!(why(&|pc| pc.cant_read(&entry)), Why::EntryUnread);
    let unread = why(&|pc| {
        pc.key(&other);
        pc.cant_read(&other);
    });
    assert_eq!(unread, Why::OthersUnread);
    assert_eq!(
        why(&|pc| pc.cant_read(&hkcu(crate::UNINSTALL))),
        Why::OthersUnread
    );
    assert_eq!(why(&|pc| pc.tasks = Err(crate::Unread)), Why::StartsUnread);
    assert_eq!(
        why(&|pc| pc.services = Err(crate::Unread)),
        Why::StartsUnread
    );
    assert_eq!(
        why(&|pc| pc.personal = Err(crate::Unread)),
        Why::FoldersUnread
    );
    let no_profile = why(&|pc| pc.places.retain(|(p, _)| *p != crate::Place::Profile));
    assert_eq!(no_profile, Why::FoldersUnread);
    let gone = hklm(crate::UNINSTALL).child("Gone");
    assert_eq!(before(&pc, &gone, &|| true), Err(Why::NoEntry));
    let mut pc = pc.clone();
    uninstall(&mut pc, &entry);
    assert_eq!(after(&pc, &seen, &|| false), Err(Why::Stopped));
}

/// Right before it goes, each is judged once more.
#[test]
fn what_changed_since_the_list_stays() {
    let (mut pc, entry) = installed();
    let seen = first(&pc, &entry);
    uninstall(&mut pc, &entry);
    let listed = second(&pc, &seen).leftovers;
    let ticked: Vec<Leftover> = listed.into_iter().filter(Leftover::ticked).collect();
    let checked = again(&pc, &seen, &ticked, &|| true).unwrap();
    assert_eq!(checked.same(), ticked);
    // A letter is saved into the folder, and the shortcut goes.
    pc.file(r"C:\Program Files\Foo\letter.docx", 1);
    pc.take(r"C:\ProgramData\Microsoft\Windows\Start Menu\Programs\Foo");
    let checked = again(&pc, &seen, &ticked, &|| true).unwrap();
    let stays: Vec<&str> = checked.stays.iter().map(|l| l.what.kind()).collect();
    assert_eq!(stays, ["Folder", "Shortcut"]);
    // The program is installed again.
    let (pc, _) = installed();
    let again = again(&pc, &seen, &ticked, &|| true);
    assert_eq!(again, Err(Why::StillInstalled));
}

#[test]
fn what_is_found_and_left_is_told() {
    let found = around(|_| {}, |pc| pc.file(r"C:\Program Files\Foo\letter.docx", 1));
    let why = Left::Personal("letter.docx".into());
    assert_eq!(found.left, [(HOME.to_owned(), why)]);
    assert_eq!(at(&found, HOME), None);
}
