//! The ways a wrong program's data, or a person's, could be caught: a test for each.

use mcl_changes::{RegKey, RegRoot};

use super::{
    DATA, HOME, ROAMING, around, at, first, hkcu, hklm, installed, level, second, uninstall,
};
use crate::fake::FakePc;
use crate::{Doubt, Found, Left, Level, UNINSTALL};

/// What is listed around Foo's uninstall while another program with these values is installed.
fn beside(values: &[(&str, &str)]) -> Found {
    around(
        |pc| {
            pc.program("{00000000-0000-0000-0000-000000000001}", values);
        },
        |_| {},
    )
}

/// Nothing in, or leading into, Foo's folder is listed.
fn home_is_left(found: &Found) -> bool {
    at(found, HOME).is_none() && !found.leftovers.iter().any(crate::Leftover::ticked)
}

#[test]
fn another_program_in_the_same_folder() {
    for (value, text) in [
        ("InstallLocation", r"C:\Program Files\Foo"),
        ("InstallLocation", r#""C:\Program Files\Foo\""#),
        ("InstallLocation", r"C:\Program Files\Foo\Plugins\Bar"),
        ("InstallLocation", r"c:/program files/FOO"),
        ("InstallLocation", r"%ProgramFiles%\Foo"),
        ("InstallLocation", r"C:\Program Files\Bar\..\Foo"),
        ("DisplayIcon", r"C:\Program Files\Foo\bar.exe,0"),
        ("UninstallString", r"C:\Program Files\Foo\bar\un.exe /S"),
        (
            "UninstallString",
            r"rundll32.exe C:\Program Files\Foo\bar.dll,Remove",
        ),
        ("ModifyPath", r#""C:\Program Files\Foo\bar.exe" /modify"#),
    ] {
        let found = beside(&[("DisplayName", "Bar"), (value, text)]);
        assert!(home_is_left(&found), "{value} {text}");
        assert_eq!(found.left, [(HOME.to_owned(), Left::Shared)], "{text}");
    }
}

#[test]
fn another_program_around_the_folder() {
    let found = around(
        |pc| {
            pc.program(
                "Suite",
                &[("DisplayName", "Suite"), ("InstallLocation", r"D:\Suite")],
            );
            pc.folder(r"D:\Suite\Foo");
            let entry = hklm(UNINSTALL).child("Foo_is1");
            pc.text(&entry, "InstallLocation", r"D:\Suite\Foo");
        },
        |_| {},
    );
    assert_eq!(at(&found, r"D:\Suite\Foo"), None);
}

/// By a short name, or through a link.
#[test]
fn another_program_by_another_path() {
    for path in [r"C:\PROGRA~1\Foo\bar.exe", r"C:\Link\bar.exe"] {
        let found = around(
            |pc| {
                pc.short(r"C:\PROGRA~1", r"C:\Program Files");
                pc.link(r"C:\Link", HOME);
                pc.program("Bar", &[("DisplayName", "Bar"), ("UninstallString", path)]);
            },
            |_| {},
        );
        assert!(home_is_left(&found), "{path}");
    }
    // A short name nobody can tell the folder of could be any folder's of that drive.
    let found = around(
        |pc| {
            pc.cant_look(r"C:\CLOSED~1");
            let closed = [
                ("DisplayName", "Bar"),
                ("DisplayIcon", r"C:\CLOSED~1\bar.exe"),
            ];
            pc.program("Bar", &closed);
        },
        |_| {},
    );
    assert!(home_is_left(&found));
}

/// Windows' own list doesn't show these entries, and they count all the same.
#[test]
fn hidden_and_nameless_programs_count() {
    let found = beside(&[("InstallLocation", HOME)]);
    assert!(home_is_left(&found), "no name");
    let found = around(
        |pc| {
            let part = pc.program(
                "Part",
                &[
                    ("DisplayName", "Part"),
                    ("DisplayIcon", r"C:\Program Files\Foo\p.exe"),
                ],
            );
            pc.text(&part, "ParentKeyName", "Foo_is1");
            pc.value(&part, "SystemComponent", mcl_changes::RegValue::dword(1));
        },
        |_| {},
    );
    assert!(home_is_left(&found), "a hidden part");
}

/// It is installed for this account, or as a 32-bit program.
#[test]
fn every_list_of_programs_counts() {
    let bits32 = hklm(UNINSTALL).in_view(mcl_changes::RegView::Bits32);
    for list in [hkcu(UNINSTALL), bits32] {
        let found = around(
            |pc| pc.text(&list.child("Bar"), "InstallLocation", HOME),
            |_| {},
        );
        assert!(home_is_left(&found), "{list}");
    }
}

/// It came while Foo was being uninstalled: a newer Foo, or something put in its place.
#[test]
fn a_program_installed_meanwhile_counts() {
    let found = around(
        |_| {},
        |pc| {
            let new = [("DisplayName", "Foo 3.0"), ("InstallLocation", HOME)];
            pc.program("Foo3", &new);
        },
    );
    assert!(found.leftovers.is_empty(), "{:?}", found.leftovers);
}

#[test]
fn a_name_that_could_mean_two_programs_means_none() {
    let by_name = [
        DATA,
        ROAMING,
        r"HKLM\Software\Acme\Foo",
        r"HKCU\Software\Acme\Foo",
    ];
    for other in ["Foo", "Foo 1.0", "FOO (32-bit)", "Foo Pro", "Foo-Player"] {
        let found = beside(&[("DisplayName", other)]);
        for place in by_name {
            assert_eq!(at(&found, place), None, "{other}: {place}");
        }
        // It doesn't say where it is: it could be in the same folder.
        let home = at(&found, HOME).unwrap();
        assert!(home.doubts.contains(&Doubt::SilentSibling), "{other}");
        assert!(
            !found.leftovers.iter().any(crate::Leftover::ticked),
            "{other}"
        );
    }
    // By another program's publisher, and by its entry's own name.
    let found = beside(&[("DisplayName", "Bar"), ("Publisher", "Foo Ltd.")]);
    assert_eq!(at(&found, ROAMING), None);
    let found = around(|pc| pc.key(&hklm(UNINSTALL).child("Foo2_is1")), |_| {});
    assert_eq!(at(&found, ROAMING), None);
    // A name that only looks alike takes nothing away.
    let found = beside(&[("DisplayName", "Bar for Foo")]);
    assert!(at(&found, ROAMING).is_some());
}

/// A publisher's folder and key belong to all its programs.
#[test]
fn a_publishers_folder_is_never_listed() {
    let shared = |found: &Found| {
        let mut places = found.leftovers.iter().map(|l| l.what.place());
        places.any(|p| p.ends_with("Acme"))
    };
    let found = around(
        |pc| {
            pc.file(r"C:\ProgramData\Acme\shared.dat", 1);
            pc.file(r"C:\Program Files\Acme\common.dll", 1);
            pc.text(&hklm(r"Software\Acme"), "Licence", "x");
        },
        |_| {},
    );
    assert!(!shared(&found));
    // Also when the program says that it is installed there.
    let (mut pc, entry) = installed();
    pc.file(r"C:\Program Files\Acme\foo.exe", 1);
    pc.text(&entry, "InstallLocation", r"C:\Program Files\Acme");
    pc.take(HOME);
    let seen = first(&pc, &entry);
    assert_eq!(seen.folder(), None);
    uninstall(&mut pc, &entry);
    assert!(!shared(&second(&pc, &seen)));
}

/// A sibling that doesn't say where it is could be in the same folder.
#[test]
fn a_silent_program_of_the_publisher_unticks() {
    let doubted = |values: &[(&str, &str)]| {
        let found = beside(values);
        let home = at(&found, HOME).unwrap();
        assert_eq!(home.ticked(), !home.doubts.contains(&Doubt::SilentSibling));
        !home.ticked()
    };
    for publisher in ["Acme", "Acme Software GmbH", "ACME, Inc."] {
        assert!(
            doubted(&[("DisplayName", "Bar"), ("Publisher", publisher)]),
            "{publisher}"
        );
    }
    // Where it was installed from, and where its installer is kept, isn't where it is.
    for (value, text) in [
        (
            "UninstallString",
            "MsiExec.exe /X{00000000-0000-0000-0000-000000000001}",
        ),
        ("UninstallString", r"C:\Windows\System32\msiexec.exe /X{1}"),
        ("DisplayIcon", r"C:\Windows\Installer\{1}\icon.exe"),
        ("InstallSource", r"D:\Setup"),
        (
            "BundleCachePath",
            r"C:\ProgramData\Package Cache\{1}\setup.exe",
        ),
    ] {
        for publisher in ["Acme", "Other"] {
            let values = [
                ("DisplayName", "Foo"),
                ("Publisher", publisher),
                (value, text),
            ];
            assert!(doubted(&values), "{text}");
        }
    }
    // One that has nothing to do with it, and one that is elsewhere, until its folder is gone.
    assert!(!doubted(&[("DisplayName", "Bar"), ("Publisher", "Other")]));
    for there in [true, false] {
        let found = around(
            |pc| {
                let folder = r"C:\Program Files\Bar";
                pc.program("Bar", &[("Publisher", "Acme"), ("InstallLocation", folder)]);
                if there {
                    pc.folder(folder);
                }
            },
            |_| {},
        );
        assert_eq!(at(&found, HOME).unwrap().ticked(), there);
    }
}

/// Only what is known to be worth nothing goes unasked: any other file may be a person's.
#[test]
fn a_file_of_no_known_kind_unticks_its_folder() {
    for file in [
        "notes.txt",
        "a.zip",
        "b.xlsm",
        "my.conf",
        "old.db",
        "x.dat",
        "README",
        r"a\b.ini",
    ] {
        let found = around(|pc| pc.file(&format!(r"{HOME}\{file}"), 1), |_| {});
        let home = at(&found, HOME).unwrap();
        assert!(home.doubts.contains(&Doubt::UnknownFiles), "{file}");
        assert_eq!(home.level(), Level::Likely, "{file}");
    }
    let found = around(|pc| pc.file(r"C:\Program Files\Foo\x.dmp", 1), |_| {});
    assert_eq!(level(&found, HOME), Some(Level::Sure));
}

/// `Acme Player` by `Acme Software`, in the folder `Acme`: more of theirs may come there.
#[test]
fn a_folder_with_nearly_the_publishers_name_isnt_ticked() {
    let (mut pc, entry) = installed();
    let folder = r"C:\Program Files\Acme";
    pc.file(&format!(r"{folder}\a.log"), 1);
    pc.text(&entry, "DisplayName", "Acme Player");
    pc.text(&entry, "Publisher", "Acme Software");
    pc.text(&entry, "InstallLocation", folder);
    let seen = first(&pc, &entry);
    uninstall(&mut pc, &entry);
    let found = second(&pc, &seen);
    let own = at(&found, folder).unwrap();
    assert!(own.doubts.contains(&Doubt::PublishersName) && !own.ticked());
}

/// A key of everyone's may hold a licence: it is never ticked, and the less when its folder is used.
#[test]
fn a_programs_own_key_is_never_ticked() {
    let place = r"HKLM\Software\Acme\Foo";
    assert_eq!(level(&around(|_| {}, |_| {}), place), Some(Level::Likely));
    let used = around(|_| {}, |pc| pc.file(r"C:\Program Files\Foo\foo.exe", 1));
    assert_eq!(level(&used, place), Some(Level::LookYourself));
}

/// Windows shows an account without administrator rights not every task, and doesn't say so.
#[test]
fn tasks_that_may_be_hidden_untick_the_folders() {
    let found = around(|pc| pc.hides_tasks = true, |_| {});
    assert!(found.tasks_hidden);
    let folders = found.leftovers.iter().filter(|l| l.what.kind() == "Folder");
    for l in folders {
        assert!(
            l.doubts.contains(&Doubt::TasksHidden) && !l.ticked(),
            "{l:?}"
        );
    }
    assert_eq!(found.limits().len(), 2);
    assert_eq!(
        around(|_| {}, |_| {}).limits().len(),
        1,
        "other accounts, always"
    );
}

#[test]
fn a_persons_files_are_never_listed() {
    for file in [
        "letter.docx",
        r"saves\slot1.dat",
        r"a\b\c\photo.JPG",
        "keys.kdbx",
        "mail.pst",
    ] {
        for folder in [HOME, DATA, ROAMING] {
            let found = around(|pc| pc.file(&format!(r"{folder}\{file}"), 1), |_| {});
            assert_eq!(at(&found, folder), None, "{folder} {file}");
            let told =
                |(path, why): &(String, Left)| path == folder && matches!(why, Left::Personal(_));
            assert!(found.left.iter().any(told), "{folder} {file}");
        }
    }
}

#[test]
fn a_folder_that_isnt_seen_whole_is_never_listed() {
    let found = around(|_| {}, |pc| pc.cant_look(r"C:\Program Files\Foo\logs"));
    assert_eq!(at(&found, HOME), None);
    assert_eq!(found.left, [(HOME.to_owned(), Left::NotLookedThrough)]);
}

/// An entry can name any folder: Windows' own, a person's, one that holds many programs, a drive.
#[test]
fn a_folder_an_entry_has_no_right_to() {
    for folder in [
        r"C:\",
        r"D:\",
        r"C:\Windows",
        r"C:\Windows\System32",
        r"C:\Program Files",
        r"C:\Program Files (x86)",
        r"C:\Program Files\Common Files",
        r"C:\Program Files\Common Files\Foo",
        r"C:\Program Files\WindowsApps\Foo",
        r"C:\ProgramData",
        r"C:\ProgramData\Microsoft\Foo",
        r"C:\Users",
        r"C:\Users\someone",
        r"C:\Users\someone\AppData",
        r"C:\Users\someone\AppData\Local",
        r"C:\Users\someone\AppData\Local\Programs",
        r"C:\Users\someone\AppData\Local\Temp\Foo",
        r"C:\Users\someone\Desktop\Foo",
        r"C:\Users\someone\Documents\Foo",
        r"C:\Users\someone\Foo",
        r"C:\Users\somebody\AppData\Local\Foo",
        r"D:\Mine",
        r"D:\Mine\Foo",
        r"C:\Program Files\Foo\..",
        r"C:\Windows.\Foo",
    ] {
        let (mut pc, entry) = installed();
        pc.personal.as_mut().unwrap().push(r"D:\Mine".into());
        pc.file(&format!(r"{}\foo.log", folder.trim_end_matches('\\')), 1);
        pc.text(&entry, "InstallLocation", folder);
        let seen = first(&pc, &entry);
        assert_eq!(seen.folder(), None, "{folder}");
    }
}

/// The entry names a folder that has nothing of the program's name, or lies in an odd place.
#[test]
fn a_folder_that_doesnt_fit_isnt_ticked() {
    for (folder, doubt) in [
        (r"C:\Program Files\Bar", Doubt::OtherName),
        (r"D:\Things\Foo", Doubt::OddPlace),
        (r"C:\Foo", Doubt::OddPlace),
    ] {
        let (mut pc, entry) = installed();
        pc.file(&format!(r"{folder}\x.log"), 1);
        pc.text(&entry, "InstallLocation", folder);
        let seen = first(&pc, &entry);
        uninstall(&mut pc, &entry);
        let found = second(&pc, &seen);
        let own = at(&found, folder).unwrap();
        assert!(own.doubts.contains(&doubt), "{folder}");
        assert_eq!(own.level(), Level::LookYourself, "{folder}");
    }
}

/// A folder was put behind a link, or a link in its place, between the two looks.
#[test]
fn a_link_is_never_followed() {
    let found = around(
        |pc| pc.file(r"D:\Else\precious.dat", 1),
        |pc| {
            pc.take(HOME);
            pc.link(HOME, r"D:\Else");
            pc.take(ROAMING);
            pc.link(ROAMING, r"D:\Else");
        },
    );
    for place in [HOME, ROAMING, r"D:\Else"] {
        assert_eq!(at(&found, place), None, "{place}");
    }
    let found = around(|pc| pc.link(r"C:\Program Files\Foo\To", r"D:\Else"), |_| {});
    assert_eq!(level(&found, HOME), Some(Level::LookYourself));
}

/// Something with no entry of its own still starts from the folder.
#[test]
fn a_folder_in_use_isnt_ticked() {
    let run = hkcu(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let library = r#"rundll32.exe "C:\Program Files\Foo\plug.dat",Start"#;
    let found = around(
        |pc| {
            pc.file(r"C:\Program Files\Foo\plug.dat", 1);
            pc.text(&run, "Plug", library);
        },
        |_| {},
    );
    let home = at(&found, HOME).unwrap();
    assert!(home.doubts.contains(&Doubt::InUse) && !home.ticked());
    // Its own command runs a file of Windows: it isn't Foo's to take.
    let plug = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run: Plug";
    assert_eq!(at(&found, plug), None);
}

/// What starts another program, or that and Foo, isn't Foo's.
#[test]
fn what_starts_something_else_isnt_listed() {
    let foo = r"C:\Program Files\Foo\foo.exe";
    let bar = r"C:\Program Files\Foobar\bar.exe";
    let found = around(
        |pc| {
            pc.file(bar, 1);
            pc.task(r"\Both", &[foo, bar]);
            pc.task(r"\Other", &[bar]);
            pc.task(r"\Microsoft\Windows\Foo", &[foo]);
            pc.task(r"\Nothing", &[]);
            let unclear = crate::Task {
                path: r"\Unclear".into(),
                on: true,
                starts: vec![Some(foo.into()), None],
            };
            pc.tasks.as_mut().unwrap().push(unclear);
            pc.service("Bar", bar, false);
            pc.service("FooDriver", r"\??\C:\Program Files\Foo\foo.sys", true);
        },
        |_| {},
    );
    let kinds = |kind: &str| {
        let of = found.leftovers.iter().filter(|l| l.what.kind() == kind);
        of.map(|l| l.what.place()).collect::<Vec<_>>()
    };
    assert_eq!(kinds("Scheduled task"), [r"\Foo Update"]);
    assert_eq!(kinds("Service"), ["FooService service (FooService)"]);
}

/// A key with the program's name that names another program's folder.
#[test]
fn a_key_that_names_another_program_isnt_listed() {
    let found = around(
        |pc| {
            let bar = [
                ("DisplayName", "Bar"),
                ("InstallLocation", r"C:\Program Files\Bar"),
            ];
            pc.program("Bar", &bar);
            let deep = hklm(r"Software\Acme\Foo\Plugins\1");
            pc.text(&deep, "Host", r"C:\Program Files\Bar\bar.exe");
        },
        |_| {},
    );
    assert_eq!(at(&found, r"HKLM\Software\Acme\Foo"), None);
}

#[test]
fn a_key_that_cant_be_read_whole_isnt_listed() {
    let found = around(
        |pc| {
            let deep = hklm(r"Software\Acme\Foo\Closed");
            pc.key(&deep);
            pc.cant_read(&deep);
        },
        |_| {},
    );
    assert_eq!(at(&found, r"HKLM\Software\Acme\Foo"), None);
    assert_eq!(found.unread, [r"HKLM\Software\Acme\Foo"]);
}

/// Names that say nothing: a program called "Update", "Data" or "R".
#[test]
fn a_common_name_finds_nothing() {
    for name in [
        "Update",
        "Data",
        "R",
        "Microsoft",
        "Common Files",
        "Setup 2.0",
    ] {
        let mut pc = FakePc::new();
        let entry = pc.program("x", &[("DisplayName", name), ("Publisher", "Microsoft")]);
        let short = name.trim_end_matches(" 2.0");
        for top in [
            r"C:\ProgramData",
            r"C:\Program Files",
            r"C:\ProgramData\Microsoft",
        ] {
            pc.file(&format!(r"{top}\{short}\a.log"), 1);
        }
        pc.text(&hklm("Software").child(short), "a", "b");
        pc.text(&hklm(r"Software\Microsoft").child(short), "a", "b");
        let seen = first(&pc, &entry);
        pc.take_key(&entry);
        assert_eq!(second(&pc, &seen), Found::default(), "{name}");
    }
}

/// A program of one account says nothing of what is everyone's.
#[test]
fn what_other_accounts_may_use_isnt_ticked() {
    let (mut pc, _) = installed();
    let entry = RegKey::new(RegRoot::CurrentUser, UNINSTALL).child("Foo");
    pc.take_key(&hklm(UNINSTALL).child("Foo_is1"));
    pc.text(&entry, "DisplayName", "Foo");
    pc.text(&entry, "InstallLocation", HOME);
    let seen = first(&pc, &entry);
    uninstall(&mut pc, &entry);
    let found = second(&pc, &seen);
    assert!(at(&found, HOME).is_some());
    for l in found.leftovers.iter().filter(|l| l.everyones) {
        assert_eq!(l.level(), Level::LookYourself, "{l:?}");
    }
}
