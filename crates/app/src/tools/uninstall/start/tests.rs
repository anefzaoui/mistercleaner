//! What would be started, on a made-up PC. Nothing is: the rules only give a file and a text.

use super::super::super::Data;
use super::super::super::fake::FakePc;
use super::super::programs;
use super::*;

const WINDOWS: &str = r"C:\Windows";
const CODE: &str = "{0A1B2C3D-1111-2222-3333-444455556666}";
/// The same as Windows' installer writes it in its keys.
const PACKED: &str = "D3C2B1A0111122223333444455556666";
const COMPUTER: &str = "S-1-5-18";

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

/// Windows' installer's own record of the product [`CODE`], for the whole computer or an account.
fn known(pc: FakePc, account: &str, name: &str) -> FakePc {
    let key = format!(
        r"Software\Microsoft\Windows\CurrentVersion\Installer\UserData\{account}\Products\{PACKED}\InstallProperties"
    );
    let pc = pc.text(Hive::Machine, &key, "DisplayName", name);
    installed(pc.text(Hive::Machine, &key, "UninstallString", "x"))
}

/// The product [`CODE`] is one Windows' installer knows: without that, its entry isn't listed.
fn installed(pc: FakePc) -> FakePc {
    let key = format!(r"Software\Classes\Installer\Products\{PACKED}");
    pc.text(Hive::Machine, &key, "ProductName", "Example")
}

/// The one program the list shows.
fn listed(pc: &FakePc) -> Program {
    let mut all = programs(pc).programs;
    assert_eq!(all.len(), 1, "{all:?}");
    all.remove(0)
}

/// Two keys that are one in lower case as Unicode has it, and two for Windows: each entry starts its
/// own uninstaller, and has an id of its own.
#[test]
fn the_exact_key_decides_what_is_started() {
    let (plain, kelvin) = ("Kit", "\u{212A}it");
    assert_eq!(plain.to_lowercase(), kelvin.to_lowercase());
    let own = r#""C:\Program Files\Example\un ins.exe" /one"#;
    let other = r#""C:\Program Files\Example\un ins.exe" /two"#;
    let pc = entry(pc(), Hive::Account, plain, own);
    let pc = entry(pc, Hive::Account, kelvin, other);
    let all = programs(&pc).programs;
    assert_eq!(all.len(), 2);
    assert_ne!(all[0].id, all[1].id);
    for p in &all {
        let command = start(p, here(None), &pc).unwrap().command();
        assert_eq!(command, if p.at.1 == plain { own } else { other });
    }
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

const WHOLE: &str = r#""C:\Program Files\Example\un ins.exe" /x _?=C:\a b"#;

#[test]
fn the_uninstaller_goes_by_its_full_path_and_keeps_its_arguments() {
    for command in [
        WHOLE,
        r"C:\Program Files\Example\un ins.exe /x _?=C:\a b",
        r"C:\Program Files\Example\un ins /x _?=C:\a b",
        r#"  "%ProgramFiles%\Example\un ins.exe"  /x _?=C:\a b "#,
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
    let line = r"C:\Program Files\Example\un ins.exe /x";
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
        (r"C:\gone\un.exe /x", Cant::Missing),
        (r"nothing.exe /x", Cant::Missing),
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
    let want = r#""C:\Program Files\Example\un ins.exe" /x _?=C:\a. b"#;
    // Each with a folder that would have the name to the letter.
    for (command, odd) in [
        (
            r#""C:\Program Files\Example.\un ins.exe" /x _?=C:\a. b"#,
            r"C:\Program Files\Example.",
        ),
        (
            r#""C:\Program Files \Example. .\un ins.exe" /x _?=C:\a. b"#,
            r"C:\Program Files ",
        ),
        (
            r#""C:\Program Files \Example. .\un ins.exe" /x _?=C:\a. b"#,
            r"C:\Program Files\Example. .",
        ),
        (
            r"C:\Program Files.\Example\un ins /x _?=C:\a. b",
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
    let command = r#""C:\Short\un ins.exe" /x"#;
    let want = r#""C:\Program Files\Example\un ins.exe" /x"#;
    assert_eq!(there(link(), command).as_deref(), Ok(want));
    let both = link().dir(r"C:\Program Files\Example.");
    assert_eq!(there(both, command), Err(Cant::Misread));
    // A name that is the start of a longer one isn't the program's.
    let long = pc().file(r"C:\Program Files\Example Inc. Tools\un.exe");
    let command = r"C:\Program Files\Example Inc. Tools\un.exe /x";
    let want = r#""C:\Program Files\Example Inc. Tools\un.exe" /x"#;
    assert_eq!(there(long, command).as_deref(), Ok(want));
}

/// Windows starts `un ins.exe` for `un ins.exe.`, and opens the port for `com1.exe`.
#[test]
fn a_program_whose_own_name_is_misread_is_never_started() {
    fn there(pc: FakePc, command: &str) -> Result<String, Cant> {
        command_of(&entry(pc, Hive::Machine, "x", command))
    }
    for command in [
        r#""C:\Program Files\Example\un ins.exe." /x"#,
        r"C:\Program Files\Example\un ins.exe. /x",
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
        let command = format!("\"{port}\" /x");
        assert_eq!(there(pc().file(port), &command), Err(Cant::Elsewhere));
    }
}

/// With an administrator's rights the path that is started is judged, not the one written.
#[test]
fn the_rules_for_an_administrators_rights_see_the_path_that_starts() {
    let command = r#""C:\Program Files\Example.\un ins.exe" /x"#;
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
        Cant::InWindows,
        Cant::NoProgram,
        Cant::Script,
        Cant::Tool,
        Cant::Unshown,
        Cant::TooLong,
        Cant::Silent,
        Cant::NoProduct,
        Cant::OtherProduct,
        Cant::Several,
        Cant::Raised,
        Cant::RaisedArgument,
    ];
    let words: std::collections::HashSet<_> = all.iter().map(|c| c.why()).collect();
    assert_eq!(words.len(), all.len());
}

/// A product of Windows' installer: its own program by its full path, and the product's code.
#[test]
fn a_product_is_uninstalled_by_its_code() {
    let product = |key: &str, line: &str| {
        let pc = known(entry(pc(), Hive::Machine, key, line), COMPUTER, "Example");
        command_of(&number(pc, key, "WindowsInstaller", 1))
    };
    let want = format!(r#""C:\Windows\System32\msiexec.exe" /X{CODE}"#);
    let change = format!("MsiExec.exe /I{CODE}");
    assert_eq!(product(CODE, &change).as_deref(), Ok(want.as_str()));
    // What the entry says isn't used, whatever it is.
    assert_eq!(product(CODE, r"C:\gone.exe").as_deref(), Ok(want.as_str()));
    // An entry of the installer whose key is no code is no product it knows: it isn't listed, so
    // nothing of it is started.
    for key in ["Example", "{0A1B2C3D-1111-2222-3333-44445555666G}"] {
        let pc = known(entry(pc(), Hive::Machine, key, WHOLE), COMPUTER, "Example");
        let pc = number(pc, key, "WindowsInstaller", 1);
        assert!(programs(&pc).programs.is_empty(), "{key}");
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
    let line = "un.exe /x";
    let named = |at: &str| pc().file(at).app_path_of("un.exe", at);
    let before = entry(named(r"C:\One\un.exe"), Hive::Machine, "x", line);
    let shown = listed(&before);
    let was = start(&shown, here(None), &before).unwrap();
    let after = entry(named(r"C:\Two\un.exe"), Hive::Machine, "x", line);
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
    let whole = r#""C:\Program Files\Example\un ins.exe" /x"#;
    assert_eq!(raised(&machine(pc(), whole)).as_deref(), Ok(whole));
    let open = || {
        pc().file(r"C:\Open\un.exe")
            .file(r"C:\Windows\IsUninst.exe")
            .app_path_of("app.exe", r"C:\Program Files\Example\un ins.exe")
    };
    for line in [
        r"C:\Open\un.exe",
        // Variables, and names without a folder, are looked up where the account can write.
        r#""%ProgramFiles%\Example\un ins.exe""#,
        r#""C:\Program Files\Example\un ins.exe" /D=%TEMP%"#,
        "app.exe /x",
        // Windows' own programs only carry another.
        r#"C:\Windows\System32\rundll32.exe "C:\Open\x.dll",Go"#,
        r"C:\Windows\IsUninst.exe",
    ] {
        assert_eq!(raised(&machine(open(), line)), Err(Cant::Raised), "{line}");
    }
    // Windows' installer is Windows' own, and is told a code only.
    let product = known(entry(pc(), Hive::Machine, CODE, "x"), COMPUTER, "Example");
    let product = number(product, CODE, "WindowsInstaller", 1);
    assert!(raised(&product).is_ok());
    let mine = entry(pc(), Hive::Account, CODE, "x");
    assert_eq!(raised(&mine), Err(Cant::Raised));
}

/// With an administrator's rights, a file or folder the arguments name is judged like the program:
/// `java -jar C:\Open\x.jar` runs what is in that file. What can't be judged starts nothing.
#[test]
fn with_an_administrators_rights_the_arguments_are_judged() {
    let own = Path::new(r"C:\Program Files\Example");
    let safe = |p: &Path| p.starts_with(own) && !p.ends_with("open to all.jar");
    let pc = |line: &str| {
        let pc = pc()
            .file(r"C:\Program Files\Example\kept.jar")
            .file(r"C:\Program Files\Example\open to all.jar")
            .dir(r"C:\taken")
            .file(r"C:\Open\x.jar");
        entry(pc, Hive::Machine, "x", line)
    };
    let command = |arguments: &str| format!(r#""{}\un ins.exe" {arguments}"#, own.display());
    let raised = |arguments: &str| {
        let pc = pc(&command(arguments));
        let got = start(&listed(&pc), here(Some(&safe)), &pc);
        pc.only_local_paths_were_asked();
        got.map(|s| s.command())
    };
    for good in [
        "",
        "/remove -all --mode=ask -l0x0409 {0A1B2C3D-1111}",
        "-jar kept.jar",
        r#"-jar "C:\Program Files\Example\kept.jar""#,
        r#"/log="C:\Program Files\Example\kept.jar" /x"#,
        r#""/list:C:\Program Files\Example\kept.jar""#,
    ] {
        assert_eq!(raised(good), Ok(command(good).trim_end().into()), "{good}");
    }
    for bad in [
        // Files and folders the account's programs can change, each way they can be named.
        r"-jar C:\Open\x.jar",
        r#"-jar "C:\Open\x.jar""#,
        r"/dir=C:\Open",
        r"/dir:C:/Open",
        r#"-jar "open to all.jar""#,
        r#""-jar=open to all.jar""#,
        r#""-cp=kept.jar;open to all.jar""#,
        r#""@open to all.jar""#,
        "/taken",
        // Not to be judged: which file it is, or whether it is one.
        r"-jar C:\Program Files\Example\kept.jar",
        r#""C:\Program Files\Example\..\..\Open\x.jar""#,
        r#""C:\Program Files\Example\kept.jar.""#,
        r#""C:\Program Files\Example\kept.jar;C:\Open\x.jar""#,
        r#"-I"C:\Program Files\Example\kept.jar""#,
        r"..\..\Open\x.jar",
        "..",
        r"sub\x.jar",
        r"\Open\x.jar",
        "/Open/x.jar",
        "C:x.jar",
        "*.jar",
        r"\\server\share\x.jar",
        r"N:\x.jar",
        "http://a.example/x.jar",
        r#"-jar "kept.jar"#,
        r#"\"C:\Open\x.jar\""#,
    ] {
        assert_eq!(raised(bad), Err(Cant::RaisedArgument), "{bad}");
        // Without those rights it is the person's own to answer.
        let pc = pc(&command(bad));
        assert!(start(&listed(&pc), here(None), &pc).is_ok(), "{bad}");
    }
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

/// A script, and a program that runs whatever it is told: neither is started, wherever it is.
#[test]
fn no_script_is_started() {
    for (file, why) in [
        (r"C:\Example\remove.bat", Cant::Script),
        (r"C:\Example\remove.CMD", Cant::Script),
        (r"C:\Windows\remove.cmd", Cant::Script),
        (r"C:\Windows\System32\cmd.exe", Cant::Tool),
        (
            r"C:\Windows\System32\WindowsPowerShell\v1.0\PowerShell.exe",
            Cant::Tool,
        ),
        (r"C:\Windows\SysWOW64\wscript.exe", Cant::Tool),
        (r"C:\Windows\explorer.exe", Cant::Tool),
        (r"D:\Copied\cmd.exe", Cant::Tool),
    ] {
        let line = format!("\"{file}\" /c C:\\Example\\remove.bat");
        let pc = entry(pc().file(file), Hive::Machine, "x", &line);
        assert_eq!(command_of(&pc), Err(why), "{file}");
    }
    // Each of them by its name, wherever it is.
    for name in [
        "bash",
        "cmd",
        "cmstp",
        "conhost",
        "control",
        "cscript",
        "explorer",
        "forfiles",
        "hh",
        "installutil",
        "msbuild",
        "msdt",
        "mshta",
        "pcalua",
        "powershell",
        "powershell_ise",
        "pwsh",
        "reg",
        "regasm",
        "regsvcs",
        "regsvr32",
        "runonce",
        "sc",
        "schtasks",
        "wmic",
        "wscript",
        "wsl",
    ] {
        let file = format!(r"C:\Example\{name}.exe");
        let pc = entry(pc().file(&file), Hive::Machine, "x", &format!("{file} a"));
        assert_eq!(command_of(&pc), Err(Cant::Tool), "{name}");
    }
    // Without quotes and without its ending too.
    let short = pc().file(r"C:\Windows\System32\cmd.exe");
    let short = entry(short, Hive::Machine, "x", "cmd /c del x");
    assert_eq!(command_of(&short), Err(Cant::Tool));
    // Its name only has to be another.
    let own = r#""C:\Example\cmdremove.exe" /x"#;
    let pc = entry(
        pc().file(r"C:\Example\cmdremove.exe"),
        Hive::Machine,
        "x",
        own,
    );
    assert_eq!(command_of(&pc).as_deref(), Ok(own));
}

/// In the Windows folder only what is known starts: a program nobody has thought of is refused, and
/// told to be uninstalled through Windows' own list.
#[test]
fn in_the_windows_folder_only_known_programs_start() {
    let of = |file: &str, windows: &str| {
        let line = format!("\"{file}\" /x");
        let pc = entry(pc().file(file), Hive::Machine, "x", &line);
        let here = Here {
            windows: Path::new(windows),
            raised: None,
        };
        start(&listed(&pc), here, &pc).map(|s| s.command() == line)
    };
    for known in [
        r"C:\Windows\IsUninst.exe",
        r"C:\WINDOWS\ISUN0407.EXE",
        r"C:\Windows\IsUn040c.exe",
        r"C:\Windows\unin0409.exe",
        r"C:\Windows\uninst.exe",
        r"C:\Windows\st5unst.exe",
        r"C:\Windows\ST6UNST.EXE",
        r"C:\Windows\unvise32.exe",
        r"C:\Windows\iun506.exe",
        r"C:\Windows\iun6002.exe",
    ] {
        assert_eq!(of(known, WINDOWS), Ok(true), "{known}");
    }
    for other in [
        r"C:\Windows\System32\bitsadmin.exe",
        // Uninstallers too, of makers we don't know.
        r"C:\Windows\UNWISE.EXE",
        r"C:\Windows\System32\nobody-knows.exe",
        r"C:\Windows\un.exe",
        r"C:\Windows\isun04.exe",
        r"C:\Windows\isun04zz.exe",
        // An old uninstaller's name, in a folder that programs of the account may write to.
        r"C:\Windows\Temp\IsUninst.exe",
        r"C:\Windows\Tasks\isun0407.exe",
        // The same for the names of Windows' own two.
        r"C:\Windows\Temp\rundll32.exe",
        r"C:\Windows\Temp\msiexec.exe",
        r"C:\Windows\rundll32.exe",
        r"C:\Windows\System32\Tasks\rundll32.exe",
    ] {
        assert_eq!(of(other, WINDOWS), Err(Cant::InWindows), "{other}");
    }
    // A folder whose name only begins so isn't Windows', and Windows may be somewhere else.
    assert_eq!(of(r"C:\Windows Tools\un.exe", WINDOWS), Ok(true));
    assert_eq!(of(r"D:\WinNT\un.exe", r"D:\WinNT"), Err(Cant::InWindows));
    // Those that do what they are told are said to.
    for tool in [
        r"C:\Windows\Microsoft.NET\Framework64\v4.0.30319\MSBuild.exe",
        r"C:\Windows\System32\reg.exe",
    ] {
        assert_eq!(of(tool, WINDOWS), Err(Cant::Tool), "{tool}");
    }
    for why in [Cant::Tool, Cant::InWindows] {
        assert!(why.why().contains("from Windows' own list"));
    }
}

/// A drive keeps a short name beside a long one, and both open the file: the long one is looked at,
/// shown and started. One that stands for nothing we can find out starts nothing.
#[test]
fn a_short_name_goes_by_the_long_one() {
    let of = |pc: FakePc, line: &str| command_of(&entry(pc, Hive::Machine, "x", line));
    let shell = r"C:\Windows\System32\WindowsPowerShell\v1.0";
    for (short, long) in [
        (
            format!(r"{shell}\POWERS~1.EXE"),
            format!(r"{shell}\powershell.exe"),
        ),
        (
            r"C:\Copied\POWERS~1.EXE".into(),
            r"C:\Copied\powershell.exe".into(),
        ),
        (
            r"C:\Copied\INSTAL~1.EXE".into(),
            r"C:\Copied\InstallUtil.exe".into(),
        ),
        (
            r"D:\WINDOW~1\un.exe".into(),
            r"D:\Windows Old\cmd.exe".into(),
        ),
    ] {
        let pc = pc().short_name(&short, &long);
        assert_eq!(
            of(pc, &format!("{short} -File x")),
            Err(Cant::Tool),
            "{short}"
        );
    }
    // The usual one: a whole path in short names.
    let short = r"C:\PROGRA~1\Example\UNINS~1.EXE";
    let known = || pc().short_name(short, r"C:\Program Files\Example\un ins.exe");
    assert_eq!(
        of(known(), &format!("{short} /x _?=C:\\a b")).as_deref(),
        Ok(WHOLE)
    );
    // Nothing says what these stand for.
    for unknown in [
        r"C:\Example\UNINST~1.EXE",
        r"C:\EXAMPL~2\un.exe",
        r"C:\Example\A~B~10.exe",
    ] {
        let line = format!("{unknown} /x");
        assert_eq!(
            of(pc().file(unknown), &line),
            Err(Cant::Unread),
            "{unknown}"
        );
    }
    let inside = r"C:\Windows\System32\UNKNOW~1.EXE";
    assert_eq!(of(pc().file(inside), inside), Err(Cant::Unread));
    // A long name that only looks like one.
    let own = r#""C:\Example\tool~1 of ours.exe" /x"#;
    let real = r"C:\Example\tool~1 of ours.exe";
    assert_eq!(of(pc().short_name(real, real), own).as_deref(), Ok(own));
    // A drive's letter that stands for the Windows folder, or for another computer's.
    let tool = r"C:\Windows\System32\certutil.exe";
    let by_letter = pc().short_name(r"S:\System32\certutil.exe", tool);
    let line = r"S:\System32\certutil.exe -x";
    assert_eq!(of(by_letter, line), Err(Cant::InWindows));
    let far = pc().short_name(r"S:\un.exe", r"\\server\share\un.exe");
    assert_eq!(of(far, r"S:\un.exe"), Err(Cant::Elsewhere));
    // Not every `~` is one.
    let own = r#""C:\Example~\un~a.exe" /x"#;
    assert_eq!(
        of(pc().file(r"C:\Example~\un~a.exe"), own).as_deref(),
        Ok(own)
    );
}

/// The same for the library `rundll32` carries.
#[test]
fn a_short_name_of_a_library_goes_by_the_long_one() {
    let of = |pc: FakePc, library: &str| {
        let line = format!("rundll32.exe {library},Remove");
        command_of(&entry(pc, Hive::Machine, "x", &line))
    };
    let short = r"C:\PROGRA~1\Example\HELPER~1.DLL";
    let known = pc().short_name(short, r"C:\Program Files\Example\helper one.dll");
    assert!(of(known, short).is_ok());
    assert_eq!(of(pc().file(short), short), Err(Cant::Unread));
    let by_letter = pc().short_name(
        r"S:\System32\shell32.dll",
        r"C:\Windows\System32\shell32.dll",
    );
    assert_eq!(of(by_letter, r"S:\System32\shell32.dll"), Err(Cant::Script));
    let own = pc().short_name(r"D:\OLDWIN~1\x.dll", r"C:\Windows\System32\shell32.dll");
    assert_eq!(of(own, r"D:\OLDWIN~1\x.dll"), Err(Cant::Script));
}

/// `rundll32` would load its library from anywhere: only one that is on this PC.
#[test]
fn a_carried_library_is_on_this_pc() {
    for (library, why) in [
        (r"\\server\share\x.dll,Go", Cant::Elsewhere),
        (r"N:\x.dll,Go", Cant::Elsewhere),
        (r"C:\gone\x.dll,Go", Cant::Missing),
        ("", Cant::NoProgram),
        ("/x", Cant::NoProgram),
    ] {
        assert_eq!(
            of(&format!("rundll32.exe {library}")),
            Err(why),
            "{library}"
        );
    }
}

/// Windows' own libraries start any program they are told; only the one that uninstalls is carried.
/// A copy elsewhere is known by its function.
#[test]
fn a_library_that_starts_anything_isnt_carried() {
    let pc = || {
        [
            "shell32.dll",
            "url.dll",
            "advpack.dll",
            "setupapi.dll",
            "dfshim.dll",
        ]
        .iter()
        .fold(pc(), |pc, n| pc.file(&format!(r"C:\Windows\System32\{n}")))
        .file(r"C:\Windows\SysWOW64\shell32.dll")
    };
    let of = |line: &str| command_of(&entry(pc(), Hive::Machine, "x", line));
    for arguments in [
        r"shell32.dll,ShellExec_RunDLL C:\Example\any.exe",
        r"shell32.dll,#1 C:\Example\any.exe",
        // Windows' own library, whole path, and a function that says nothing.
        r"C:\Windows\System32\shell32.dll,Remove C:\Example\any.exe",
        r"C:\Windows\System32\advpack.dll,DelNodeRunDLL32 C:\Example",
        r"C:\Windows\SysWOW64\shell32.dll,Control_RunDLL C:\Example\any.cpl",
        r"url.dll,FileProtocolHandler C:\Example\any.exe",
        r"advpack.dll,LaunchINFSection C:\Example\any.inf,x",
        r"setupapi.dll,InstallHinfSection DefaultUninstall 132 C:\Example\any.inf",
        r#""C:\Program Files\Example\help.dll",shellexec_rundll C:\Example\any.exe"#,
    ] {
        assert_eq!(
            of(&format!("rundll32.exe {arguments}")),
            Err(Cant::Script),
            "{arguments}"
        );
    }
    assert!(of("rundll32.exe dfshim.dll,ShArpMaintain Example.application").is_ok());
}

/// `dfshim.dll` uninstalls by one function; its others install and open a program from an address. And
/// what Windows' libraries start anything with does so in a copy too.
#[test]
fn a_carried_library_is_known_by_its_function() {
    let pc = || {
        pc().file(r"C:\Windows\System32\dfshim.dll")
            .file(r"C:\Windows\SysWOW64\dfshim.dll")
            .file(r"C:\Windows\SysWOW64\rundll32.exe")
            .file(r"C:\Windows\Temp\dfshim.dll")
            .file(r"C:\Example\dfshim.dll")
            .file(r"C:\Example\copy.dll")
    };
    let of = |line: &str| command_of(&entry(pc(), Hive::Machine, "x", line));
    for good in [
        "rundll32.exe dfshim.dll,ShArpMaintain a.application, Culture=neutral",
        r"C:\Windows\SysWOW64\rundll32.exe dfshim.dll,ShArpMaintain a",
        r"rundll32.exe C:\Windows\SysWOW64\dfshim.dll,ShArpMaintain a",
    ] {
        assert!(of(good).is_ok(), "{good}: {:?}", of(good));
    }
    for arguments in [
        "dfshim.dll,ShOpenVerbApplication https://example.com/a.application",
        r"dfshim.dll,ShOpenVerbShortcut C:\Example\a.appref-ms",
        r"dfshim.dll,ShOpenVerbExtension C:\Example\a.application",
        "dfshim.dll,AnyOther a",
        // To the letter.
        "dfshim.dll,sharpmaintain a",
        "dfshim.dll,ShArpMaintainW a",
        "dfshim.dll,ShArpMaintain,ShOpenVerbApplication a",
        // Not Windows' own, whatever it does.
        r"C:\Windows\Temp\dfshim.dll,ShArpMaintain a",
        r"C:\Example\dfshim.dll,ShOpenVerbApplication https://example.com/a.application",
        r"C:\Example\copy.dll,ShOpenVerbShortcut a",
        r"C:\Example\copy.dll,RegisterOCX C:\Example\any.exe",
        r"C:\Example\copy.dll,SetupInfObjectInstallAction x 128 C:\Example\any.inf",
        r"C:\Example\copy.dll,SHCreateLocalServerRunDll {0A1B2C3D-1111-2222-3333-444455556666}",
    ] {
        let line = format!("rundll32.exe {arguments}");
        assert_eq!(of(&line), Err(Cant::Script), "{arguments}");
    }
}

/// A 32-bit program finds Windows' own folder by another name: it is the same folder.
#[test]
fn windows_own_folder_by_its_other_name() {
    let line = r"C:\Windows\Sysnative\rundll32.exe C:\Example\a.dll,Remove";
    let pc = pc()
        .short_name(
            r"C:\Windows\Sysnative\rundll32.exe",
            r"C:\Windows\System32\rundll32.exe",
        )
        .file(r"C:\Example\a.dll");
    let want = r#""C:\Windows\System32\rundll32.exe" C:\Example\a.dll,Remove"#;
    let got = command_of(&entry(pc, Hive::Machine, "x", line));
    assert_eq!(got.as_deref(), Ok(want));
}

/// The old uninstallers in the Windows folder follow a file they are told, and InstallShield's loads a
/// library too: both are on this PC. Their own options for not asking are other letters.
#[test]
fn what_an_old_uninstaller_is_told_is_judged() {
    let pc = || {
        ["IsUninst", "st6unst", "unvise32"]
            .iter()
            .fold(pc(), |pc, n| pc.file(&format!(r"C:\Windows\{n}.exe")))
            .file(r"C:\Example\any.exe")
    };
    let of = |line: &str| command_of(&entry(pc(), Hive::Machine, "x", line));
    for good in [
        r#"C:\Windows\IsUninst.exe -f"C:\Program Files\Example\Uninst.isu""#,
        r#"C:\Windows\IsUninst.exe -fC:\Example\a.isu -c"C:\Program Files\Example\help.dll""#,
        r#"C:\Windows\IsUninst.exe -f C:\Example\a.isu -c "C:\Program Files\Example\help.dll""#,
        r#"C:\Windows\st6unst.exe -n "C:\Program Files\Example\ST6UNST.LOG""#,
        // As it often stands there, without quotes.
        r"C:\Windows\unvise32.exe C:\Program Files\Example\uninstal.log",
    ] {
        assert!(of(good).is_ok(), "{good}: {:?}", of(good));
    }
    for (arguments, why) in [
        (r"-fN:\a.isu", Cant::Elsewhere),
        (r"-f\\192.0.2.1\share\a.isu", Cant::Elsewhere),
        (r"-f//192.0.2.1/share/a.isu", Cant::Elsewhere),
        (r"-fC:\a.isu -cN:\a.dll", Cant::Elsewhere),
        (r"-fC:\a.isu -c\\192.0.2.1\share\a.dll", Cant::Elsewhere),
        (r"-fC:\a.isu -cC:\Example\gone.dll", Cant::Missing),
        // Looked for in several folders, or no library.
        (r"-fC:\a.isu -chelp.dll", Cant::NoProgram),
        (r"-fC:\a.isu -c help.dll", Cant::NoProgram),
        (r"-fC:\a.isu -c", Cant::NoProgram),
        (r"-fC:\a.isu /CC:\Example\any.exe", Cant::NoProgram),
        (r#"-f"C:\a.isu"#, Cant::NoProgram),
        (r"-y -fC:\a.isu", Cant::Silent),
        (r"-A -fC:\a.isu", Cant::Silent),
        (r"-ya -fC:\a.isu", Cant::Silent),
    ] {
        let line = format!(r"C:\Windows\IsUninst.exe {arguments}");
        assert_eq!(of(&line), Err(why), "{arguments}");
    }
}

/// The library that is judged is the one `rundll32` loads: a full path with its ending, or
/// `dfshim.dll` beside Windows' own `rundll32`. And its function goes by its name.
#[test]
fn the_carried_library_is_surely_the_judged_one() {
    let pc = || {
        pc().file(r"C:\Windows\System32\dfshim.dll")
            .file(r"C:\Windows\System32\help.dll")
            .file(r"C:\Windows\help.exe")
            .file(r"C:\Copied\rundll32.exe")
            .file(r"C:\Program Files\Example\help.exe")
            .file(r"C:\Example\help.dll")
            .link(r"C:\Short", r"C:\Example")
            .app_path_of("help.dll", r"C:\Example\help.dll")
    };
    let of = |line: &str| command_of(&entry(pc(), Hive::Machine, "x", line));
    for good in [
        r#"rundll32.exe "C:\Program Files\Example\help.dll",Remove a"#,
        r"rundll32.exe C:\Example\help.dll,Remove",
        r"rundll32.exe C:/Example/HELP.DLL Remove",
        r"rundll32.exe DFSHIM.dll,ShArpMaintain a",
        r"rundll32.exe C:\Windows\System32\dfshim.dll,ShArpMaintain a",
    ] {
        assert!(of(good).is_ok(), "{good}: {:?}", of(good));
    }
    for (bad, why) in [
        // Looked for elsewhere, or with an ending added.
        ("rundll32.exe help.dll,Remove", Cant::Script),
        ("rundll32.exe help,Remove", Cant::Script),
        (r"rundll32.exe Example\help.dll,Remove", Cant::Script),
        (r"rundll32.exe C:help.dll,Remove", Cant::Script),
        (r"rundll32.exe C:\Example\help,Remove", Cant::Script),
        (
            r#"rundll32.exe "C:\Program Files\Example\help.exe",Remove"#,
            Cant::Script,
        ),
        (
            r"rundll32.exe C:\Program Files\Example\help.dll,Remove",
            Cant::Script,
        ),
        // Not beside Windows' own.
        (r"C:\Copied\rundll32.exe dfshim.dll,Remove", Cant::Script),
        // A number, or no function.
        (r"rundll32.exe C:\Example\help.dll,#1", Cant::Script),
        (r"rundll32.exe C:\Example\help.dll #1", Cant::Script),
        (r#"rundll32.exe "C:\Example\help.dll" , #1"#, Cant::Script),
        (r"rundll32.exe C:\Example\help.dll", Cant::Script),
        (r#"rundll32.exe "C:\Example\help.dll"Go"#, Cant::Script),
        // The link may lead elsewhere by then.
        (r"rundll32.exe C:\Short\help.dll,Remove", Cant::Misread),
    ] {
        assert_eq!(of(bad), Err(why), "{bad}");
    }
}

/// Windows' installer in a command: only told a product's code, never a package or a transform.
#[test]
fn windows_installer_is_only_told_a_product() {
    let of = |line: &str| {
        let pc = entry(pc(), Hive::Machine, "x", line);
        command_of(&known(pc, COMPUTER, "Example"))
    };
    // As it stands, nothing added and nothing left out.
    for arguments in [
        format!("/X{CODE}"),
        format!("/I{CODE}"),
        format!(r#"/x "{CODE}""#),
        format!("-x {CODE}"),
    ] {
        let want = format!(r#""C:\Windows\System32\msiexec.exe" {arguments}"#);
        let line = format!("MsiExec.exe {arguments}");
        assert_eq!(of(&line).as_deref(), Ok(want.as_str()), "{line}");
    }
    for more in [
        "REMOVE=ALL",
        r"TRANSFORMS=\\server\share\a.mst",
        r"/i C:\Example\a.msi",
        "/norestart",
    ] {
        let line = format!("MsiExec.exe /X{CODE} {more}");
        assert_eq!(of(&line), Err(Cant::NoProgram), "{line}");
    }
    for line in [
        r"MsiExec.exe /i \\server\share\a.msi",
        r"MsiExec.exe /x C:\Example\a.msi",
        "MsiExec.exe",
        "MsiExec.exe /X{0A1B2C3D-1111}",
        "MsiExec.exe /X{\u{e9}A1B2C3D-1111-2222-3333-44445555666}",
        "MsiExec.exe {0A1B2C3D-1111-2222-3333-444455556666}",
    ] {
        assert_eq!(of(line), Err(Cant::NoProgram), "{line}");
    }
}

/// The name the person sees is the one Windows' installer has for the code, or nothing starts: an
/// entry can hold any other product's code.
#[test]
fn windows_installer_has_the_name_that_is_shown() {
    let command = format!("MsiExec.exe /X{CODE}");
    let by_command = || entry(pc(), Hive::Account, "x", &command);
    let by_key = || {
        let pc = entry(pc(), Hive::Machine, CODE, &command);
        installed(number(pc, CODE, "WindowsInstaller", 1))
    };
    let asked = |pc: &FakePc| start(&listed(pc), here(None), pc).map(|s| s.product);
    for made in [&by_command as &dyn Fn() -> FakePc, &by_key] {
        let own = "S-1-5-21-1-2-3-1001";
        assert_eq!(asked(&made()), Err(Cant::NoProduct), "no record");
        for account in [COMPUTER, own] {
            let same = known(made(), account, "Example");
            assert_eq!(asked(&same), Ok(Some("Example".into())));
            let other = known(made(), account, "Something Else");
            assert_eq!(asked(&other), Err(Cant::OtherProduct));
        }
        // One of two is enough to doubt it.
        let two = known(known(made(), COMPUTER, "Example"), own, "Something Else");
        assert_eq!(asked(&two), Err(Cant::OtherProduct));
        let nameless = known(made(), COMPUTER, "");
        assert_eq!(asked(&nameless), Err(Cant::OtherProduct));
        // What an account's own part of the registry says counts for nothing.
        let claimed = format!(r"Software\Microsoft\Installer\Products\{PACKED}");
        let claims = made().text(Hive::Account, &claimed, "ProductName", "Example");
        assert_eq!(asked(&claims), Err(Cant::NoProduct));
    }
}

/// An entry that stays behind when Windows' installer no longer knows its product is gone, as in the
/// list, and nothing is started for it.
#[test]
fn an_entry_without_its_product_is_gone() {
    let left = || {
        number(
            entry(pc(), Hive::Machine, CODE, "x"),
            CODE,
            "WindowsInstaller",
            1,
        )
    };
    let there = known(left(), COMPUTER, "Example");
    let program = listed(&there);
    assert_eq!(is_listed(&program, &there), Some(true));
    assert_eq!(is_listed(&program, &left()), Some(false));
    assert_eq!(start(&program, here(None), &left()), Err(Cant::Gone));
}

/// A command that is silent by itself isn't started, nor made to ask by changing it.
#[test]
fn a_silent_command_isnt_started() {
    for option in [
        "/S",
        "/s",
        "-s",
        "/silent",
        "/VERYSILENT",
        "/quiet",
        "/q",
        "/qn",
        "/QB!",
        "/qb-",
        "/passive",
        "--silent",
        "-quiet",
        "--quiet=1",
        "/SILENT:yes",
        "/s/v/qn",
        r#"/v"/qn""#,
        r#"-s -v"\"/qn\"""#,
        "--mode unattended",
        "/SUPPRESSMSGBOXES",
        "--force-uninstall",
        "/SilentUninstall",
        "/x /S /y",
    ] {
        let line = format!("{WHOLE} {option}");
        assert_eq!(of(&line), Err(Cant::Silent), "{line}");
    }
    // Hidden in a variable, and for Windows' installer.
    let hidden = entry(
        pc().variable("how", "/S"),
        Hive::Machine,
        "x",
        &format!("{WHOLE} %how%"),
    );
    assert_eq!(command_of(&hidden), Err(Cant::Silent));
    let line = format!("MsiExec.exe /X{CODE} /qn");
    let installer = known(entry(pc(), Hive::Machine, CODE, &line), COMPUTER, "Example");
    assert_eq!(command_of(&installer), Err(Cant::Silent));
    let marked = number(installer, CODE, "WindowsInstaller", 1);
    assert_eq!(command_of(&marked), Err(Cant::Silent));
    // Others that only look a little like one.
    for option in [
        "/uninstall",
        "-runfromtemp",
        "/setup",
        "/D=C:\\S",
        "S",
        "--system-level",
        "/sq",
    ] {
        let line = format!("{WHOLE} {option}");
        assert_eq!(of(&line).as_deref(), Ok(line.as_str()));
    }
}

/// Windows' own command for silent uninstalls is never the one that is started.
#[test]
fn the_quiet_command_isnt_used() {
    let path = format!(r"{UNINSTALL}\x");
    let quiet = r#""C:\Program Files\Example\un ins.exe" /other"#;
    let both = entry(pc(), Hive::Machine, "x", WHOLE);
    let both = both.text(Hive::Machine, &path, "QuietUninstallString", quiet);
    assert_eq!(command_of(&both).as_deref(), Ok(WHOLE));
    let alone = pc()
        .text(Hive::Machine, &path, "DisplayName", "Example")
        .text(Hive::Machine, &path, "QuietUninstallString", quiet);
    assert!(programs(&alone).programs.is_empty());
}

/// The question shows the whole command, or nothing is started.
#[test]
fn a_command_that_cant_be_shown_whole_isnt_started() {
    let with = |arguments: &str| of(&format!("{WHOLE} {arguments}"));
    for hidden in [
        "\u{202e}cba",
        "a\u{200b}b",
        "a\tb",
        "a\r\nb",
        "a\u{3164}b",
        "a\u{a0}b",
        "a     b",
    ] {
        assert_eq!(with(hidden), Err(Cant::Unshown), "{hidden:?}");
    }
    assert!(with("\u{e9} \u{645}\u{62b}\u{627}\u{644}").is_ok());
    let room = MOST_SHOWN - WHOLE.chars().count() - 1;
    assert!(with(&"x".repeat(room)).is_ok());
    assert_eq!(with(&"x".repeat(room + 1)), Err(Cant::TooLong));
}

/// What is told after an uninstaller has closed.
#[test]
fn an_entry_is_there_gone_or_not_known() {
    let pc_with = |hive, name: &str| {
        let path = format!(r"{UNINSTALL}\x");
        pc().text(hive, &path, "DisplayName", name)
            .text(hive, &path, "UninstallString", WHOLE)
    };
    let old = pc_with(Hive::Machine, "Example");
    let shown = listed(&old);
    let path = format!(r"{UNINSTALL}\x");
    assert_eq!(is_listed(&shown, &old), Some(true));
    assert_eq!(is_listed(&shown, &pc()), Some(false));
    // Only a part of it is left, which Windows' list doesn't show.
    let rest = pc().text(Hive::Machine, &path, "DisplayName", "Example");
    assert_eq!(is_listed(&shown, &rest), Some(false));
    let shut = pc_with(Hive::Machine, "Example").refuse(Hive::Machine, &path);
    assert_eq!(is_listed(&shown, &shut), None);
    // The list shows an entry in both views once: it is still there in the other.
    let twin = pc_with(Hive::Machine32, "Example");
    assert_eq!(is_listed(&shown, &twin), Some(true));
    let another = pc_with(Hive::Machine32, "Another");
    assert_eq!(is_listed(&shown, &another), Some(false));
}
