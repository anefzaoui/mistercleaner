//! Made-up entries for tests and published pictures (`MCL_TOOLS_DEMO=1`, debug and `dev` builds):
//! what starts on the PC a picture is taken on is nobody else's business. A copy that looks at a
//! test profile (`MCL_TEST_PROFILE`) shows them too: it never reads the account it runs as.
//!
//! `MCL_TOOLS_DEMO=none`, `reading`, `late`, `failed` and `unread` show the page's other states.

use super::startup::{Details, Entry, Listed, Place};
use crate::appicons::{Kind, Known};

/// The made-up state asked for: `1`, or one of the others above.
pub fn asked_for() -> Option<String> {
    if !cfg!(any(debug_assertions, feature = "dev")) {
        return None;
    }
    std::env::var("MCL_TOOLS_DEMO")
        .ok()
        .filter(|v| !v.is_empty())
        // The app's own tests never list what this PC starts either.
        .or_else(|| (cfg!(test) || !crate::cleaning::account::current_is_own()).then(|| "1".into()))
}

/// Programs that don't exist, with a drawing of ours for each kind, and Windows' own, whose
/// icons are read from its files.
pub fn startup() -> (Listed, Vec<Details>) {
    use Place::*;
    let rows: [(Place, bool, &str, &str, &str, Icon); 12] = [
        (
            AccountRun,
            true,
            "Example Chat",
            r#""C:\Program Files\Example Chat\chat.exe" --tray"#,
            "Example Software Ltd",
            Icon::Kind(Kind::App),
        ),
        (
            AccountRun,
            false,
            "Game Launcher",
            r"C:\Games\Launcher\launcher.exe -silent",
            "Sample Games",
            Icon::Kind(Kind::GameLauncher),
        ),
        (
            AccountRun,
            true,
            "Notepad",
            r"C:\Windows\notepad.exe",
            "Microsoft Corporation",
            Icon::Windows("notepad.exe"),
        ),
        (
            AccountRun,
            true,
            "Web Browser",
            r#""C:\Program Files\Browser\browser.exe" --background"#,
            "Example Browser Project",
            Icon::Kind(Kind::Browser),
        ),
        (
            AccountRunOnce,
            true,
            "Finish Example Setup",
            r"C:\Users\someone\AppData\Local\Temp\setup.exe /finish",
            "",
            Icon::Gone,
        ),
        (
            AccountFolder,
            true,
            "Sticky Notes",
            r"C:\Program Files\Notes\notes.exe /min",
            "Notes Inc.",
            Icon::Kind(Kind::Office),
        ),
        (
            MachineRun,
            true,
            "Media Keys",
            r"C:\Program Files\Media Keys\keys.exe",
            "Sample Audio GmbH",
            Icon::Kind(Kind::MediaPlayer),
        ),
        (
            MachineRun,
            true,
            "Registry Editor",
            r"%windir%\regedit.exe",
            "Microsoft Corporation",
            Icon::Windows("regedit.exe"),
        ),
        (
            MachineRun,
            false,
            "Update Helper",
            r#""C:\Program Files\Common Files\Example\Updater\update-helper.exe" /schedule /quiet /channel=stable /log="C:\ProgramData\Example\Logs\update.log""#,
            "Example Software Ltd",
            Icon::Kind(Kind::SystemTool),
        ),
        (
            MachineRun32,
            true,
            "Archive Tray",
            r"C:\Program Files (x86)\Archive\tray.exe",
            "Archive Tools",
            Icon::Kind(Kind::Archiver),
        ),
        (
            MachineRun32,
            true,
            "Shared Tool",
            r"\\server\tools\tool.exe",
            "",
            Icon::Away,
        ),
        (
            EveryonesFolder,
            true,
            "Company Start Page",
            r"C:\Windows\explorer.exe https://example.com",
            "Microsoft Corporation",
            Icon::Windows("explorer.exe"),
        ),
    ];
    let mut listed = Listed {
        account: Some("someone".into()),
        ..Listed::default()
    };
    let mut details = Vec::new();
    for (place, on, name, command, publisher, icon) in rows {
        listed
            .entries
            .push(Entry::made_up(place, on, name, command));
        let mut known = Known {
            name: name.into(),
            ..Known::default()
        };
        let mut why = None;
        match icon {
            Icon::Kind(kind) => known.kind = kind,
            Icon::Windows(file) => known.exe = Some(format!(r"%SystemRoot%\{file}")),
            Icon::Gone => why = Some("file not found"),
            Icon::Away => why = Some("not on this PC's drives, not looked at"),
        }
        details.push(Details {
            file: command.into(),
            publisher: Some(publisher.to_string()).filter(|p| !p.is_empty()),
            why,
            icon: known,
        });
    }
    (listed, details)
}

/// Installed programs that don't exist.
pub fn uninstall() -> (super::uninstall::Listed, Vec<Known>) {
    use super::Hive;
    use super::uninstall::{Day, IconAt, Listed, Program};
    const MB: u64 = 1024 * 1024;
    let day = |year, month, day| Some(Day { year, month, day });
    let rows = [
        (
            "Archive Tools",
            "Sample Tools",
            day(2025, 11, 2),
            12 * MB,
            "9.20",
            Kind::Archiver,
        ),
        (
            "Example Chat",
            "Example Software Ltd",
            day(2026, 12, 18),
            413 * MB,
            "4.10.2",
            Kind::App,
        ),
        (
            "Example Writer Professional Edition with a name that goes on for longer than most names do",
            "Example Software Ltd",
            day(2026, 3, 9),
            1987 * MB,
            "16.0.1",
            Kind::Office,
        ),
        (
            "Game Launcher",
            "Sample Games",
            day(2026, 7, 30),
            903 * MB,
            "2.4",
            Kind::GameLauncher,
        ),
        (
            "Media Player",
            "Sample Audio GmbH",
            day(2024, 2, 29),
            96 * MB,
            "3.0.21",
            Kind::MediaPlayer,
        ),
        ("Printer Helper", "", None, 0, "", Kind::SystemTool),
        (
            "Web Browser",
            "Example Browser Project",
            day(2026, 12, 20),
            268 * MB,
            "148.0.1",
            Kind::Browser,
        ),
    ];
    let icons = rows
        .iter()
        .map(|(name, .., kind)| Known {
            name: (*name).into(),
            kind: *kind,
            ..Known::default()
        })
        .collect();
    let programs = rows
        .into_iter()
        .map(|(name, publisher, installed, size, version, _)| Program {
            id: name.into(),
            at: (Hive::Machine, String::new()),
            name: name.into(),
            whose: None,
            publisher: Some(publisher.to_string()).filter(|p| !p.is_empty()),
            version: Some(version.to_string()).filter(|v| !v.is_empty()),
            installed,
            size: Some(size).filter(|s| *s > 0),
            icon: IconAt::default(),
        })
        .collect();
    let listed = Listed {
        programs,
        ..Listed::default()
    };
    (listed, icons)
}

/// The states of Uninstall's button, which only a made-up copy of the page shows outside a test
/// machine: it can be pressed, the question (with a long command, as administrator, for an entry that
/// lies, for a product of Windows' installer, while one that isn't waited for may be open), and what is
/// said after it.
pub const STARTS: [&str; 23] = [
    "ready",
    "ask",
    "ask-long",
    "ask-most",
    "ask-raised",
    "ask-hostile",
    "ask-product",
    "ask-left",
    "cant",
    "silent",
    "open",
    "open-gone",
    "left",
    "left-gone",
    "gone",
    "another",
    "still",
    "busy",
    "unknown",
    "refused",
    "cant-raised",
    "unseen",
    "second",
];

/// What a program could write about itself to pass for another, and to push the command away.
pub fn hostile(p: &super::uninstall::Program) -> super::uninstall::Program {
    let lie =
        r#"Example Ltd. This is started: "C:\Program Files\Known\uninstall.exe" It is safe. "#;
    super::uninstall::Program {
        name: format!("Known Program? {}", lie.repeat(11)),
        publisher: Some(lie.repeat(12)),
        version: Some(format!("1.0 {}", lie.repeat(11))),
        ..p.clone()
    }
}

/// A made-up uninstaller for the made-up program `p`. Nothing starts it.
pub fn start(which: &str, p: &super::uninstall::Program) -> super::uninstall::start::Start {
    let folder = std::path::PathBuf::from(format!(r"C:\Program Files\{}", p.name));
    let arguments = match which {
        "ask-long" => {
            r#"/remove /log="C:\ProgramData\Example\Logs\remove.log" /channel=stable "#.repeat(12)
        }
        _ => "/remove".into(),
    };
    if which == "ask-product" {
        return super::uninstall::start::Start {
            file: r"C:\Windows\System32\msiexec.exe".into(),
            arguments: "/X{0A1B2C3D-1111-2222-3333-444455556666}".into(),
            folder: r"C:\Windows\System32".into(),
            product: Some(p.name.clone()),
        };
    }
    if which == "ask-most" {
        // As long as a command may be, for a product of Windows' installer.
        let file = folder.join("uninstall.exe");
        let left = super::uninstall::start::MOST_SHOWN - file.to_string_lossy().len() - 3;
        let arguments = r"/log=C:\ProgramData\Example\remove.log /quietly=no ".repeat(20);
        return super::uninstall::start::Start {
            arguments: arguments[..left].trim_end().into(),
            file,
            folder,
            product: Some(p.name.clone()),
        };
    }
    if which == "ask-hostile" {
        return super::uninstall::start::Start {
            file: r"C:\Users\someone\AppData\Roaming\x\remove-everything.exe".into(),
            arguments: "/all".into(),
            folder: r"C:\Users\someone\AppData\Roaming\x".into(),
            product: None,
        };
    }
    super::uninstall::start::Start {
        file: folder.join("uninstall.exe"),
        arguments,
        folder,
        product: None,
    }
}

enum Icon {
    Kind(Kind),
    Windows(&'static str),
    Gone,
    Away,
}
