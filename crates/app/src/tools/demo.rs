//! Made-up entries for tests and published pictures (`MCL_TOOLS_DEMO=1`, debug and `dev` builds):
//! what starts on the PC a picture is taken on is nobody else's business. A copy that looks at a
//! test profile (`MCL_TEST_PROFILE`) shows them too: it never reads the account it runs as.
//!
//! `MCL_TOOLS_DEMO=none`, `reading`, `late`, `failed` and `unread` show the page's other states;
//! Software Updater has more ([`updater`]).

use super::startup::{Details, Entry, Listed, Place};
use crate::appicons::{Kind, Known};
use mcl_updater::act::{Answer, Done, Outcome, Status, Wanted};
use mcl_updater::list::{Found, NoList, Program, Terms};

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

/// winget's made-up answer for Software Updater's state `which`: `none` (all up to date), `old`,
/// `missing`, `admin`, `nointerface`, `policy`, `terms`, `offline`, `late`, `error`, or the list.
/// (`ask`, `question` and `results` are the page's own.)
pub fn updater(which: &str) -> Result<Found, NoList> {
    let no = match which {
        "old" => NoList::OldWindows,
        "missing" => NoList::NoWinget,
        "admin" => NoList::Administrator,
        "nointerface" => NoList::NoInterface,
        "policy" => NoList::SwitchedOff,
        "terms" => NoList::Terms(vec![Terms {
            label: "Terms of Use".into(),
            text: String::new(),
            url: "https://example.com/terms".into(),
        }]),
        "offline" => NoList::Source(0x8007_2EE7_u32 as i32),
        "late" => NoList::Slow,
        "error" => NoList::Failed(0x8A15_0001_u32 as i32),
        _ => {
            let unread = if which == "unread" { 2 } else { 0 };
            let mut found = Found::new(updater_programs(), unread);
            if which == "none" {
                found.updates.clear();
            }
            return Ok(found);
        }
    };
    Err(no)
}

/// Programs that don't exist; one has the id of a browser that updates itself.
fn updater_programs() -> Vec<Program> {
    const STUDIO: &str = "Example Studio 2026 with a Long Name for Its Column (64-bit)";
    // Id, name, publisher, installed version, the one offered, the one held back.
    let rows = [
        [
            "Example.Chat",
            "Example Chat",
            "Example Software Ltd",
            "4.9.1",
            "4.10.0",
            "",
        ],
        [
            "Mozilla.Firefox",
            "Web Browser",
            "Example Browser Project",
            "145.0",
            "146.0.1",
            "",
        ],
        [
            "Sample.Player",
            "Media Player",
            "Sample Audio GmbH",
            "3.0.20",
            "3.0.21",
            "",
        ],
        [
            "Sample.Launcher",
            "Game Launcher",
            "Sample Games",
            "",
            "12.4",
            "",
        ],
        [
            "Archive.Tool",
            "Archive Tool",
            "Archive Tools",
            "24.08",
            "",
            "25.01",
        ],
        ["Notes.Notes", "Sticky Notes", "", "2.1", "2.2.0-beta1", ""],
        [
            "Example.Studio",
            STUDIO,
            "Example Software Ltd",
            "17.2.1.30919",
            "17.10.0.11012",
            "",
        ],
        [
            "Current.Editor",
            "Text Editor",
            "Example Editor Team",
            "8.7",
            "",
            "",
        ],
    ];
    let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    rows.into_iter()
        .map(
            |[id, name, publisher, installed, offered, withheld]| Program {
                id: id.into(),
                name: name.into(),
                publisher: some(publisher),
                installed: some(installed),
                offered: some(offered),
                withheld: some(withheld),
                source: "winget".into(),
                ..Program::default()
            },
        )
        .collect()
}

/// Made-up results for `wanted`: the first works, the second fails, the third waits for a restart,
/// and so on.
pub fn updated(wanted: &[Wanted]) -> Vec<Done> {
    let failed = Answer {
        status: Status::InstallError,
        code: 0x8A15_0006_u32 as i32,
        installer: 1603,
        restart: false,
    };
    let outcomes = [
        Outcome::Updated,
        Outcome::Failed(failed),
        Outcome::AfterRestart,
    ];
    wanted
        .iter()
        .zip(outcomes.iter().cycle())
        .map(|(wanted, outcome)| Done {
            wanted: wanted.clone(),
            restart: *outcome == Outcome::AfterRestart,
            outcome: outcome.clone(),
        })
        .collect()
}

enum Icon {
    Kind(Kind),
    Windows(&'static str),
    Gone,
    Away,
}
