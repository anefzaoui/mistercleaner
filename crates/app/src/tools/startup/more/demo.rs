//! Made-up tasks, right-click entries and services for tests and published pictures
//! (`MCL_TOOLS_DEMO`, debug and `dev` builds): `tasks`, `menu` or `services`, then a comma and a
//! state: `own` (with the tick on), `none`, `reading`, `late`, `failed`, `unread`.

use mcl_startup::{Listed, Row, Rule, Runs};

use super::super::Details;
use super::{List, Looked, first_file};
use crate::appicons::{Kind, Known};

enum Icon {
    Kind(Kind),
    /// A file in Windows' folder, whose own icon is read.
    Windows(&'static str),
    /// No file, and why.
    None(&'static str),
}
use Icon::{Kind as K, None as No, Windows as W};

/// A made-up entry: whether it is on, whether it runs, its name, what starts it, its publisher,
/// its file, its icon, whether it is Windows' own.
type Made = (
    Option<bool>,
    Option<bool>,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    Icon,
    bool,
);

const ON: Option<bool> = Some(true);
const OFF: Option<bool> = Some(false);
const MS: &str = "Microsoft Corporation";
const NOTHING: Option<bool> = None;

fn tasks() -> Vec<Made> {
    vec![
        (
            ON,
            NOTHING,
            "Browser Update",
            "When anyone signs in; Every day at 14:20, again every hour",
            "Example Browser Project",
            r"C:\Program Files\Browser\update.exe /machine",
            K(Kind::Browser),
            false,
        ),
        (
            OFF,
            NOTHING,
            "Game Launcher News",
            "Every 3 days at 18:00",
            "Sample Games",
            r"C:\Games\Launcher\news.exe",
            K(Kind::GameLauncher),
            false,
        ),
        (
            ON,
            NOTHING,
            "My Backup",
            "Every week at 21:00",
            MS,
            r"C:\Windows\System32\cmd.exe /c D:\Scripts\backup.cmd",
            W(r"System32\cmd.exe"),
            false,
        ),
        (
            ON,
            NOTHING,
            "Old Printer Helper",
            "When Windows starts",
            "",
            r"C:\Program Files\Printer\helper.exe",
            No("file not found"),
            false,
        ),
        (
            ON,
            NOTHING,
            "Photo Sync",
            "Unknown",
            "",
            "",
            No("damaged, couldn't be read"),
            false,
        ),
        (
            NOTHING,
            NOTHING,
            "Shared Report",
            "Unknown",
            "",
            "",
            No("Windows didn't give this task"),
            false,
        ),
        (
            ON,
            NOTHING,
            "Update Helper",
            "When the PC is idle",
            "Example Software Ltd",
            r"C:\Program Files\Common Files\Example\Updater\update-helper.exe /schedule (and 1 more)",
            K(Kind::SystemTool),
            false,
        ),
        (
            ON,
            NOTHING,
            "ScheduledDefrag",
            "Only when it is asked for",
            MS,
            r"C:\Windows\System32\defrag.exe -c -h -o -$",
            W(r"System32\defrag.exe"),
            true,
        ),
        (
            ON,
            NOTHING,
            "SilentCleanup",
            "Only when it is asked for",
            MS,
            r"C:\Windows\System32\cleanmgr.exe /autoclean /d C:",
            W(r"System32\cleanmgr.exe"),
            true,
        ),
    ]
}

fn menus() -> Vec<Made> {
    vec![
        (
            ON,
            NOTHING,
            "Add to archive",
            "Files",
            "Archive Tools",
            r"C:\Program Files\Archive\menu.dll",
            K(Kind::Archiver),
            false,
        ),
        (
            ON,
            NOTHING,
            "Add to archive",
            "Folders",
            "Archive Tools",
            r"C:\Program Files\Archive\menu.dll",
            K(Kind::Archiver),
            false,
        ),
        (
            ON,
            NOTHING,
            "Edit with Example Paint",
            "Some kinds of files",
            "Example Software Ltd",
            r"C:\Program Files\WindowsApps\Example.Paint_2.1.0.0_x64__abcdefgh12345\menu\paint.dll",
            K(Kind::Office),
            false,
        ),
        (
            OFF,
            NOTHING,
            "Open Code Folder",
            "Inside a folder",
            "Example Editor Project",
            r#""C:\Program Files\Editor\editor.exe" "%V""#,
            K(Kind::Developer),
            false,
        ),
        (
            OFF,
            NOTHING,
            "Play in Media Box",
            "Drives",
            "",
            r"C:\Program Files\Media Box\box.exe /drive %1",
            No("file not found"),
            false,
        ),
        (
            ON,
            NOTHING,
            "Screen Settings Plus",
            "Desktop",
            "Sample Graphics GmbH",
            r"C:\Windows\System32\samplegfx.dll",
            K(Kind::SystemTool),
            false,
        ),
        (
            ON,
            NOTHING,
            "Open command window here",
            "Folders",
            MS,
            r#"cmd.exe /s /k pushd "%V""#,
            W(r"System32\cmd.exe"),
            false,
        ),
        (
            ON,
            NOTHING,
            "Personalize",
            "Desktop",
            MS,
            r"C:\Windows\System32\themecpl.dll",
            W("explorer.exe"),
            true,
        ),
    ]
}

fn services() -> Vec<Made> {
    vec![
        (
            ON,
            ON,
            "Browser Elevation Service",
            "When a program asks for it",
            "Example Browser Project",
            r"C:\Program Files\Browser\elevation.exe",
            K(Kind::Browser),
            false,
        ),
        (
            OFF,
            OFF,
            "Game Anti-Cheat",
            "Never",
            "Sample Games",
            r"C:\Program Files\Anti-Cheat\guard.exe",
            K(Kind::GameLauncher),
            false,
        ),
        (
            ON,
            ON,
            "Media Library",
            "A while after Windows starts",
            "Media Box Project",
            r"C:\Program Files\Media Box\library.dll",
            K(Kind::MediaPlayer),
            false,
        ),
        (
            OFF,
            ON,
            "OldPrinterSvc",
            "Never",
            "",
            r"C:\Program Files\Printer\service.exe",
            No("file not found"),
            false,
        ),
        (
            NOTHING,
            ON,
            "Virus Guard",
            "Unknown",
            "",
            "",
            No("Windows didn't let its settings be read"),
            false,
        ),
        (
            ON,
            OFF,
            "Update Helper Service",
            "When Windows starts, or on a signal",
            "Example Software Ltd",
            r"C:\Program Files\Common Files\Example\Updater\service.exe -run",
            K(Kind::SystemTool),
            false,
        ),
        (
            ON,
            ON,
            "Windows Event Log",
            "When Windows starts",
            MS,
            r"C:\Windows\System32\wevtsvc.dll",
            W(r"System32\eventvwr.exe"),
            true,
        ),
        (
            ON,
            ON,
            "Print Spooler",
            "When Windows starts",
            MS,
            r"C:\Windows\System32\spoolsv.exe",
            W(r"System32\spoolsv.exe"),
            true,
        ),
    ]
}

/// The made-up rows of `which`, and what their files tell.
pub fn rows(which: List) -> (Listed, Vec<Looked>) {
    let made = match which {
        List::Tasks => tasks(),
        List::Menus => menus(),
        List::Services => services(),
    };
    let mut listed = Listed::default();
    let mut looked = Vec::new();
    for (on, running, name, starts, publisher, file, icon, own) in made {
        let mut known = Known {
            name: name.into(),
            ..Known::default()
        };
        let mut why = None;
        match icon {
            K(kind) => known.kind = kind,
            W(file) => known.exe = Some(format!(r"%SystemRoot%\{file}")),
            No(reason) => why = Some(reason),
        }
        let row = Row {
            id: format!("{name}\n{starts}"),
            name: name.into(),
            on,
            starts: starts.into(),
            running,
            notes: match which {
                List::Tasks => vec![r"In Task Scheduler's folder \Example.".into()],
                List::Menus => vec!["For everyone on this PC.".into()],
                List::Services => Vec::new(),
            },
            runs: vec![match why {
                Some(why) if file.is_empty() => Runs::Nothing(why),
                _ => Runs::Command(file.into()),
            }],
            given: Some(Vec::new()),
            icon: None,
            package: None,
            publisher: None,
            rule: match which {
                List::Tasks => Rule::Task {
                    in_windows_folder: own,
                },
                List::Menus => Rule::Menu,
                List::Services => Rule::Service,
            },
        };
        looked.push(Looked {
            details: Details {
                file: first_file(&row),
                publisher: Some(publisher.to_string()).filter(|p| !p.is_empty()),
                why,
                icon: known,
            },
            own,
        });
        listed.rows.push(row);
    }
    if which == List::Tasks {
        listed.notes = vec!["Tasks that only administrators may see aren't here.".into()];
    }
    (listed, looked)
}
