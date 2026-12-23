//! What would be started, on a made-up PC. Nothing is: the rules only give a file and a text.

use super::super::super::Data;
use super::super::super::fake::FakePc;
use super::super::programs;
use super::*;

const WINDOWS: &str = r"C:\Windows";
const CODE: &str = "{0A1B2C3D-1111-2222-3333-444455556666}";

/// A PC with Windows' installer and an uninstaller in its place.
fn pc() -> FakePc {
    FakePc::new()
        .file(r"C:\Windows\System32\msiexec.exe")
        .file(r"C:\Windows\System32\rundll32.exe")
        .file(r"C:\Program Files\Example\un ins.exe")
        .file(r"C:\Program Files\Example\help.dll")
        .network_drive('N')
}

/// `pc` with the entry `key`, named "Example", that has this command.
fn entry(pc: FakePc, hive: Hive, key: &str, command: &str) -> FakePc {
    let path = format!(r"{UNINSTALL}\{key}");
    pc.text(hive, &path, "DisplayName", "Example")
        .text(hive, &path, "UninstallString", command)
}

fn number(pc: FakePc, key: &str, name: &str, n: u32) -> FakePc {
    let path = format!(r"{UNINSTALL}\{key}");
    pc.value(Hive::Machine, &path, name, Data::Number(n))
}

/// The one program the list shows.
fn listed(pc: &FakePc) -> Program {
    let mut all = programs(pc).programs;
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

fn here(raised: Option<&dyn Fn(&Path) -> bool>) -> Here<'_> {
    Here {
        windows: Path::new(WINDOWS),
        raised,
    }
}

/// What is started for the only entry of `pc`: the whole command, or why not.
fn command_of(pc: &FakePc) -> Result<String, Cant> {
    let got = start(&listed(pc), here(None), pc);
    pc.only_local_paths_were_asked();
    got.map(|s| s.command())
}

/// `command` as the uninstaller of a program of the computer.
fn of(command: &str) -> Result<String, Cant> {
    command_of(&entry(pc(), Hive::Machine, "x", command))
}

const WHOLE: &str = r#""C:\Program Files\Example\un ins.exe" /S _?=C:\a b"#;

#[test]
fn the_uninstaller_goes_by_its_full_path_and_keeps_its_arguments() {
    for command in [
        WHOLE,
        r"C:\Program Files\Example\un ins.exe /S _?=C:\a b",
        r"C:\Program Files\Example\un ins /S _?=C:\a b",
        r#"  "%ProgramFiles%\Example\un ins.exe"  /S _?=C:\a b "#,
    ] {
        assert_eq!(of(command).as_deref(), Ok(WHOLE), "{command}");
    }
    let bare = r#""C:\Program Files\Example\un ins.exe""#;
    assert_eq!(of(bare).as_deref(), Ok(bare));
    let pc = entry(pc(), Hive::Account, "x", WHOLE);
    let s = start(&listed(&pc), here(None), &pc).unwrap();
    assert_eq!(s.folder, Path::new(r"C:\Program Files\Example"));
}

/// `rundll32` is what is started, with its library as an argument.
#[test]
fn a_carrier_is_started_itself() {
    let line = r#"rundll32.exe "C:\Program Files\Example\help.dll",Remove"#;
    let want = r#""C:\Windows\System32\rundll32.exe" "C:\Program Files\Example\help.dll",Remove"#;
    assert_eq!(of(line).as_deref(), Ok(want));
}

/// Windows would start the shortest that fits, which may be somebody else's.
#[test]
fn without_quotes_two_programs_that_fit_are_none() {
    let line = r"C:\Program Files\Example\un ins.exe /S";
    for other in [r"C:\Program.exe", r"C:\Program Files\Example\un.exe"] {
        let two = entry(pc().file(other), Hive::Machine, "x", line);
        assert_eq!(command_of(&two), Err(Cant::Several), "{other}");
        // With quotes there is only one.
        let one = entry(pc().file(other), Hive::Machine, "x", WHOLE);
        assert_eq!(command_of(&one).as_deref(), Ok(WHOLE), "{other}");
    }
    let hidden = entry(pc().denied(r"C:\Program.exe"), Hive::Machine, "x", line);
    assert_eq!(command_of(&hidden), Err(Cant::Unread), "it may be there");
}

#[test]
fn what_cant_be_started_says_why() {
    for (command, why) in [
        (r"C:\gone\un.exe /S", Cant::Missing),
        (r"nothing.exe /S", Cant::Missing),
        (r"\\server\share\un.exe", Cant::Elsewhere),
        (r"N:\un.exe", Cant::Elsewhere),
        (r"C:\Program Files\Example", Cant::NoProgram),
        (r#""C:\Program Files\Example\help.dll""#, Cant::NoProgram),
        (r#""""#, Cant::NoProgram),
    ] {
        assert_eq!(of(command), Err(why), "{command}");
    }
    let away = pc().online(r"C:\Away\un.exe").file(r"C:\Away\un.lnk");
    let away = entry(away, Hive::Machine, "x", r"C:\Away\un.exe");
    assert_eq!(command_of(&away), Err(Cant::Online));
    let link = pc().file(r"C:\Away\un.lnk");
    let link = entry(link, Hive::Machine, "x", r"C:\Away\un.lnk");
    assert_eq!(
        command_of(&link),
        Err(Cant::NoProgram),
        "it leads elsewhere"
    );
    let no = number(entry(pc(), Hive::Machine, "x", WHOLE), "x", "NoRemove", 1);
    assert_eq!(command_of(&no), Err(Cant::NoRemove));
    let path = format!(r"{UNINSTALL}\x");
    let long = pc()
        .text(Hive::Machine, &path, "DisplayName", "Example")
        .value(Hive::Machine, &path, "UninstallString", Data::TooLong);
    assert_eq!(command_of(&long), Err(Cant::TooLong));
}

/// `Example Inc.` is a common way to write a folder that Windows made without the dot: the path
/// shown and started is the one Windows opens.
#[test]
fn a_folder_written_with_a_dot_goes_by_the_name_it_has() {
    let there = |pc: FakePc, command| {
        let pc = entry(pc, Hive::Machine, "x", command);
        let got = start(&listed(&pc), here(None), &pc)?;
        assert!(
            got.command()
                .starts_with(&format!("\"{}\"", got.file.display()))
        );
        assert_eq!(Some(got.folder.as_path()), got.file.parent());
        Ok(got.command())
    };
    let want = r#""C:\Program Files\Example\un ins.exe" /S _?=C:\a. b"#;
    // Each with a folder that would have the name to the letter.
    for (command, odd) in [
        (
            r#""C:\Program Files\Example.\un ins.exe" /S _?=C:\a. b"#,
            r"C:\Program Files\Example.",
        ),
        (
            r#""C:\Program Files \Example. .\un ins.exe" /S _?=C:\a. b"#,
            r"C:\Program Files ",
        ),
        (
            r#""C:\Program Files \Example. .\un ins.exe" /S _?=C:\a. b"#,
            r"C:\Program Files\Example. .",
        ),
        (
            r"C:\Program Files.\Example\un ins /S _?=C:\a. b",
            r"C:\Program Files.",
        ),
    ] {
        assert_eq!(there(pc(), command).as_deref(), Ok(want), "{command}");
        // It is there as well, or may be: which one is meant can't be told.
        assert_eq!(
            there(pc().dir(odd), command),
            Err(Cant::Misread),
            "both: {command}"
        );
        assert_eq!(
            there(pc().denied(odd), command),
            Err(Cant::Misread),
            "not known: {command}"
        );
    }
    // Behind a link too.
    let link = || pc().link(r"C:\Short", r"C:\Program Files\Example.");
    let command = r#""C:\Short\un ins.exe" /S"#;
    let want = r#""C:\Program Files\Example\un ins.exe" /S"#;
    assert_eq!(there(link(), command).as_deref(), Ok(want));
    let both = link().dir(r"C:\Program Files\Example.");
    assert_eq!(there(both, command), Err(Cant::Misread));
    // A name that is the start of a longer one isn't the program's.
    let long = pc().file(r"C:\Program Files\Example Inc. Tools\un.exe");
    let command = r"C:\Program Files\Example Inc. Tools\un.exe /S";
    let want = r#""C:\Program Files\Example Inc. Tools\un.exe" /S"#;
    assert_eq!(there(long, command).as_deref(), Ok(want));
}

/// Windows starts `un ins.exe` for `un ins.exe.`, and opens the port for `com1.exe`.
#[test]
fn a_program_whose_own_name_is_misread_is_never_started() {
    fn there(pc: FakePc, command: &str) -> Result<String, Cant> {
        command_of(&entry(pc, Hive::Machine, "x", command))
    }
    for command in [
        r#""C:\Program Files\Example\un ins.exe." /S"#,
        r"C:\Program Files\Example\un ins.exe. /S",
        r"C:\Program Files\Example\un ins.exe.",
    ] {
        assert_eq!(there(pc(), command), Err(Cant::Misread), "{command}");
        let only = pc().file(r"C:\Program Files\Example\un ins.exe.");
        assert_eq!(there(only, command), Err(Cant::Misread), "{command}");
    }
    for port in [
        r"C:\Program Files\Example\com1.exe",
        r"C:\Example\com1.a\un.exe",
    ] {
        let command = format!("\"{port}\" /S");
        assert_eq!(there(pc().file(port), &command), Err(Cant::Elsewhere));
    }
}

/// With an administrator's rights the path that is started is judged, not the one written.
#[test]
fn the_rules_for_an_administrators_rights_see_the_path_that_starts() {
    let command = r#""C:\Program Files\Example.\un ins.exe" /S"#;
    let pc = entry(pc(), Hive::Machine, "x", command);
    let whole = Path::new(r"C:\Program Files\Example\un ins.exe");
    let safe = |p: &Path| p == whole;
    let got = start(&listed(&pc), here(Some(&safe)), &pc).unwrap();
    assert_eq!(got.file, whole);
}

/// Each reason in its own words: beside the button they are all that is seen.
#[test]
fn every_reason_has_its_own_words() {
    let all = [
        Cant::Gone,
        Cant::Changed,
        Cant::EntryUnread,
        Cant::NoRemove,
        Cant::Missing,
        Cant::Unread,
        Cant::Elsewhere,
        Cant::Online,
        Cant::Misread,
        Cant::NoProgram,
        Cant::TooLong,
        Cant::Several,
        Cant::Raised,
    ];
    let words: std::collections::HashSet<_> = all.iter().map(|c| c.why()).collect();
    assert_eq!(words.len(), all.len());
}

/// A product of Windows' installer: its own program by its full path, and the product's code.
#[test]
fn a_product_is_uninstalled_by_its_code() {
    let product = |key: &str, line: &str| {
        let pc = entry(pc(), Hive::Machine, key, line);
        command_of(&number(pc, key, "WindowsInstaller", 1))
    };
    let want = format!(r#""C:\Windows\System32\msiexec.exe" /X{CODE}"#);
    let change = format!("MsiExec.exe /I{CODE}");
    assert_eq!(product(CODE, &change).as_deref(), Ok(want.as_str()));
    // What the entry says isn't used, whatever it is.
    assert_eq!(product(CODE, r"C:\gone.exe").as_deref(), Ok(want.as_str()));
    // A key that is no code goes by its command, like any other.
    for key in ["Example", "{0A1B2C3D-1111-2222-3333-44445555666G}"] {
        assert_eq!(product(key, WHOLE).as_deref(), Ok(WHOLE), "{key}");
    }
}

/// The entry is read again for the start, and once more after the yes.
#[test]
fn an_entry_that_changed_or_went_starts_nothing() {
    let old = entry(pc(), Hive::Machine, "x", WHOLE);
    let shown = listed(&old);
    let was = start(&shown, here(None), &old).unwrap();
    assert_eq!(again(&shown, &was, here(None), &old).as_ref(), Ok(&was));
    let other = r#""C:\Program Files\Example\un ins.exe" /other"#;
    let path = format!(r"{UNINSTALL}\x");
    let renamed = pc()
        .text(Hive::Machine, &path, "DisplayName", "Another")
        .text(Hive::Machine, &path, "UninstallString", WHOLE);
    for (now, why) in [
        (entry(pc(), Hive::Machine, "x", other), Cant::Changed),
        (renamed, Cant::Changed),
        (pc(), Cant::Gone),
        (
            entry(pc(), Hive::Machine, "x", WHOLE).refuse(Hive::Machine, &path),
            Cant::EntryUnread,
        ),
    ] {
        assert_eq!(start(&shown, here(None), &now), Err(why));
        assert_eq!(again(&shown, &was, here(None), &now), Err(why));
    }
    // The same entry, but its command now finds another file.
    let line = "un.exe /S";
    let before = entry(pc().file(r"C:\Windows\un.exe"), Hive::Machine, "x", line);
    let shown = listed(&before);
    let was = start(&shown, here(None), &before).unwrap();
    let after = pc().file(r"C:\Windows\System32\un.exe");
    let after = entry(after, Hive::Machine, "x", line);
    assert_eq!(again(&shown, &was, here(None), &after), Err(Cant::Changed));
}

/// With an administrator's rights, only what no other program of the account can have changed.
#[test]
fn with_an_administrators_rights_only_what_is_safe_is_started() {
    let safe = |p: &Path| p.starts_with(r"C:\Program Files") || p.starts_with(WINDOWS);
    let raised = |pc: &FakePc| {
        let got = start(&listed(pc), here(Some(&safe)), pc);
        got.map(|s| s.command())
    };
    let own = entry(pc(), Hive::Account, "x", WHOLE);
    assert_eq!(
        raised(&own),
        Err(Cant::Raised),
        "anyone writes the account's"
    );
    let machine = |pc, line| entry(pc, Hive::Machine, "x", line);
    assert_eq!(raised(&machine(pc(), WHOLE)).as_deref(), Ok(WHOLE));
    let open = || {
        pc().file(r"C:\Open\un.exe")
            .file(r"C:\Windows\un.exe")
            .app_path_of("app.exe", r"C:\Program Files\Example\un ins.exe")
    };
    for line in [
        r"C:\Open\un.exe",
        // Variables, and names without a folder, are looked up where the account can write.
        r#""%ProgramFiles%\Example\un ins.exe""#,
        r#""C:\Program Files\Example\un ins.exe" /D=%TEMP%"#,
        "app.exe /S",
        // Windows' own programs only carry another.
        r#"C:\Windows\System32\rundll32.exe "C:\Open\x.dll",Go"#,
        r"C:\Windows\un.exe",
    ] {
        assert_eq!(raised(&machine(open(), line)), Err(Cant::Raised), "{line}");
    }
    // Windows' installer is Windows' own, and is told a code only.
    let product = entry(pc(), Hive::Machine, CODE, "x");
    let product = number(product, CODE, "WindowsInstaller", 1);
    assert!(raised(&product).is_ok());
    let mine = entry(pc(), Hive::Account, CODE, "x");
    assert_eq!(raised(&mine), Err(Cant::Raised));
}

/// Anything at all as a command: an answer, and nothing outside this PC asked for.
#[test]
fn odd_commands_get_an_answer() {
    let long = "a ".repeat(40_000);
    for line in [
        long.as_str(),
        "%",
        "\"",
        "\\",
        ":",
        "C:",
        "é:\\x",
        "\u{1}",
        "http://a.example/x.exe",
    ] {
        assert!(of(line).is_err(), "{line:.20}");
    }
}
