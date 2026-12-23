//! The programs that start with Windows (#22): the Run and RunOnce keys of the account and of the
//! computer (for 64-bit and 32-bit programs), the account's Startup folder and everyone's, and
//! whether each is switched on, by Windows' own record of it.
//!
//! **On or off.** Since Windows 8, Task Manager and Settings switch an entry off without touching
//! it: they write a record of 12 bytes under `Explorer\StartupApproved`, by the entry's name, whose
//! first byte is odd when the entry is off. No record: on. Windows 7 has no such record: its
//! System Configuration takes an entry out of its place and keeps it under
//! `Shared Tools\MSConfig`; those are listed too, off.
//!
//! The registry is read first ([`entries`]), which is quick; each entry's file is looked at after
//! it ([`details`]), which may take longer.

use std::collections::HashMap;

use super::command;
use super::lnk;
use super::plain::plain;
use super::{Data, Found, Hive, Pc, local_dir, local_file};
use crate::appicons::{Known, expand};

/// Where an entry starts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Place {
    AccountRun,
    AccountRunOnce,
    AccountFolder,
    MachineRun,
    MachineRunOnce,
    MachineRun32,
    MachineRunOnce32,
    EveryonesFolder,
}

impl Place {
    /// As the list's Key column names it.
    pub fn label(self) -> &'static str {
        match self {
            Place::AccountRun => "HKCU:Run",
            Place::AccountRunOnce => "HKCU:RunOnce",
            Place::AccountFolder => "Startup User",
            Place::MachineRun => "HKLM:Run",
            Place::MachineRunOnce => "HKLM:RunOnce",
            Place::MachineRun32 => "HKLM:Run32",
            Place::MachineRunOnce32 => "HKLM:RunOnce32",
            Place::EveryonesFolder => "Startup Common",
        }
    }

    /// In plain words, for the row's note and screen readers.
    pub fn means(self) -> &'static str {
        match self {
            Place::AccountRun => "Starts each time this account signs in",
            Place::AccountRunOnce => "Starts once, the next time this account signs in",
            Place::AccountFolder => "In this account's Startup folder",
            Place::MachineRun => "Starts each time anyone signs in",
            Place::MachineRunOnce => "Starts once, the next time an administrator signs in",
            Place::MachineRun32 => "Starts each time anyone signs in (a 32-bit entry)",
            Place::MachineRunOnce32 => {
                "Starts once, the next time an administrator signs in (a 32-bit entry)"
            }
            Place::EveryonesFolder => "In the Startup folder for everyone",
        }
    }
}

/// One program that starts with Windows, as the registry and the folders tell it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The entry's own id: its place and name. It stays with it from one reading to the next.
    pub id: String,
    pub place: Place,
    pub on: bool,
    pub name: String,
    /// What it starts, as written there; for a file in a Startup folder, the file.
    pub command: String,
    source: Source,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    Command(String),
    /// A file in a Startup folder.
    File(String),
    /// A value longer than what is read.
    TooLong,
}

impl Entry {
    /// Whether `other` starts the same thing: what is known of its file holds for it.
    pub fn same_source(&self, other: &Entry) -> bool {
        self.source == other.source
    }

    /// An entry that is nowhere, for pictures and tests (demo.rs).
    pub fn made_up(place: Place, on: bool, name: &str, command: &str) -> Entry {
        entry(place, on, name, Source::Command(command.into()))
    }
}

/// What an entry's file tells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Details {
    /// What the File column shows: the command, or a shortcut's target.
    pub file: String,
    /// The company the file names.
    pub publisher: Option<String>,
    /// Why there is nothing to tell about the file, in a few words.
    pub why: Option<&'static str>,
    /// For the row's icon.
    pub icon: Known,
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const FOLDERS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders";
const MSCONFIG: &str = r"SOFTWARE\Microsoft\Shared Tools\MSConfig";

/// Everything found, and the places that couldn't be read, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listed {
    pub entries: Vec<Entry>,
    pub unread: Vec<&'static str>,
}

/// The records of what is switched off, by name in lower case: one map for each of
/// `StartupApproved`'s keys.
fn switched_off(pc: &dyn Pc, hive: Hive, key: &str) -> HashMap<String, bool> {
    pc.values(hive, &format!(r"{APPROVED}\{key}"))
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| match v.data {
            Data::Bytes(b) => Some((v.name.to_lowercase(), is_off(&b))),
            _ => None,
        })
        .collect()
}

/// Whether a `StartupApproved` record says off: its first byte is odd (2 and 6: on; 3 and 7: off).
fn is_off(record: &[u8]) -> bool {
    record.first().is_some_and(|b| b & 1 == 1)
}

/// What starts with Windows, from the registry and the names in the Startup folders; no program's
/// file is looked at.
pub fn entries(pc: &dyn Pc) -> Listed {
    let mut out = Listed::default();
    let wide = pc.has_32_bit_view();
    let keys = [
        (Place::AccountRun, Hive::Account, RUN, Some("Run")),
        (Place::AccountRunOnce, Hive::Account, RUN_ONCE, None),
        (Place::MachineRun, Hive::Machine, RUN, Some("Run")),
        (Place::MachineRunOnce, Hive::Machine, RUN_ONCE, None),
        (Place::MachineRun32, Hive::Machine32, RUN, Some("Run32")),
        (Place::MachineRunOnce32, Hive::Machine32, RUN_ONCE, None),
    ];
    for (place, hive, key, record) in keys {
        if hive == Hive::Machine32 && !wide {
            continue;
        }
        // The records of 32-bit entries are kept with the 64-bit ones.
        let records = if hive == Hive::Account {
            Hive::Account
        } else {
            Hive::Machine
        };
        let off = record.map(|r| switched_off(pc, records, r));
        let values = match pc.values(hive, key) {
            Ok(values) => values,
            Err(_) => {
                out.unread.push(place.label());
                continue;
            }
        };
        for v in values {
            let source = match v.data {
                Data::Text(t) if !t.trim().is_empty() => Source::Command(t),
                Data::TooLong => Source::TooLong,
                // Windows starts nothing for these.
                _ => continue,
            };
            let on = !off
                .as_ref()
                .is_some_and(|o| o.get(&v.name.to_lowercase()) == Some(&true));
            out.entries.push(entry(place, on, &v.name, source));
        }
    }
    for (place, hive, folder) in [
        (Place::AccountFolder, Hive::Account, "Startup"),
        (Place::EveryonesFolder, Hive::Machine, "Common Startup"),
    ] {
        match in_folder(pc, place, hive, folder) {
            Ok(found) => out.entries.extend(found),
            Err(()) => out.unread.push(place.label()),
        }
    }
    if pc.windows() < (6, 2) {
        out.entries.extend(taken_out(pc));
    }
    out.entries
        .sort_by(|a, b| (a.place, a.name.to_lowercase()).cmp(&(b.place, b.name.to_lowercase())));
    // Two entries of one name and place (an entry switched off and added again): each its own id.
    let mut seen: HashMap<String, usize> = HashMap::new();
    for e in &mut out.entries {
        let n = seen.entry(e.id.clone()).or_default();
        *n += 1;
        if *n > 1 {
            e.id = format!("{}\n{n}", e.id);
        }
    }
    out
}

fn entry(place: Place, on: bool, name: &str, source: Source) -> Entry {
    let shown = plain(name);
    Entry {
        id: format!("{}\n{}", place.label(), name.to_lowercase()),
        place,
        on,
        // A key's unnamed value starts a program as well.
        name: if shown.is_empty() {
            "(no name)".into()
        } else {
            shown
        },
        command: match &source {
            Source::Command(c) | Source::File(c) => plain(c),
            Source::TooLong => String::new(),
        },
        source,
    }
}

/// What a Startup folder holds. The folder is where the registry says; one that isn't on this PC
/// (a profile kept on a server) isn't opened, and counts as not read.
fn in_folder(pc: &dyn Pc, place: Place, hive: Hive, folder: &str) -> Result<Vec<Entry>, ()> {
    let dir = pc
        .values(hive, FOLDERS)
        .unwrap_or_default()
        .into_iter()
        .find(|v| v.name.eq_ignore_ascii_case(folder));
    let Some(Data::Text(dir)) = dir.map(|v| v.data) else {
        return Err(());
    };
    let dir = std::path::PathBuf::from(expand(&dir, &|n| pc.env(n)));
    let dir = local_dir(&dir, pc).ok_or(())?;
    let off = switched_off(pc, hive, "StartupFolder");
    let names = pc.names_in(&dir).map_err(|_| ())?;
    Ok(names
        .into_iter()
        .filter(|n| !n.eq_ignore_ascii_case("desktop.ini"))
        .map(|n| {
            let on = off.get(&n.to_lowercase()) != Some(&true);
            let path = dir.join(&n).to_string_lossy().into_owned();
            let mut e = entry(place, on, &n, Source::File(path));
            // A shortcut goes by its name, as Explorer shows it.
            if let Some(stem) = e.name.get(..e.name.len().saturating_sub(4))
                && e.name.to_lowercase().ends_with(".lnk")
                && !stem.is_empty()
            {
                e.name = stem.to_string();
            }
            e
        })
        .collect())
}

/// Windows 7: what System Configuration took out of its place, each kept in a key of its own.
fn taken_out(pc: &dyn Pc) -> Vec<Entry> {
    let mut out = Vec::new();
    for (kind, in_folder) in [("startupreg", false), ("startupfolder", true)] {
        let key = format!(r"{MSCONFIG}\{kind}");
        for name in pc.keys(Hive::Machine, &key).unwrap_or_default() {
            let values = pc
                .values(Hive::Machine, &format!(r"{key}\{name}"))
                .unwrap_or_default();
            let text = |want: &str| {
                values.iter().find_map(|v| match &v.data {
                    Data::Text(t) if v.name.eq_ignore_ascii_case(want) => Some(t.as_str()),
                    _ => None,
                })
            };
            let Some(command) = text("command").filter(|c| !c.trim().is_empty()) else {
                continue;
            };
            let account = text("hkey").is_some_and(|h| h.eq_ignore_ascii_case("HKCU"));
            let place = if in_folder {
                if text("location").is_some_and(|l| l.to_lowercase().contains("common")) {
                    Place::EveryonesFolder
                } else {
                    Place::AccountFolder
                }
            } else {
                let from_32 = text("key").is_some_and(|k| k.to_lowercase().contains("wow6432node"));
                match (account, from_32) {
                    (true, _) => Place::AccountRun,
                    (false, true) => Place::MachineRun32,
                    (false, false) => Place::MachineRun,
                }
            };
            // A folder's entry is kept by its whole path, `\` written as `^`.
            let shown = if in_folder {
                name.rsplit('^').next().unwrap_or(&name)
            } else {
                &name
            };
            let mut e = entry(place, false, shown, Source::Command(command.into()));
            e.id = format!("taken out\n{kind}\n{}", name.to_lowercase());
            out.push(e);
        }
    }
    out
}

/// What the File column says of a file there is nothing to tell about.
fn why(found: &Found) -> Option<&'static str> {
    match found {
        Found::File(_) => None,
        Found::Missing => Some("file not found"),
        Found::Elsewhere => Some("on another computer, not looked at"),
        Found::Online => Some("kept online only, not opened"),
        Found::NoFile => Some("names no file"),
    }
}

/// What entry `e`'s file tells: read on the reading's thread only.
pub fn details(e: &Entry, pc: &dyn Pc) -> Details {
    let (file, found) = match &e.source {
        Source::TooLong => {
            return Details {
                file: String::new(),
                publisher: None,
                why: Some("too long to be a command, not read"),
                icon: Known::default(),
            };
        }
        Source::Command(c) => (e.command.clone(), command::program(c, pc)),
        Source::File(path) => behind(path, pc),
    };
    let publisher = match &found {
        Found::File(p) => pc.company(p).map(|c| plain(&c)).filter(|c| !c.is_empty()),
        _ => None,
    };
    let exe = match &found {
        Found::File(p) => p.to_str().map(str::to_string),
        _ => None,
    };
    Details {
        file,
        publisher,
        why: why(&found),
        icon: Known {
            name: e.name.clone(),
            exe,
            ..Known::default()
        },
    }
}

/// What a file in a Startup folder starts: a shortcut's target, else the file itself.
fn behind(path: &str, pc: &dyn Pc) -> (String, Found) {
    let here = local_file(std::path::Path::new(path), pc);
    let Found::File(p) = &here else {
        return (plain(path), here);
    };
    if !p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
        return (plain(path), here);
    }
    let shortcut = pc
        .read(p, lnk::MOST_BYTES)
        .and_then(|b| lnk::parse(&b, &|t| pc.ansi(t)));
    match shortcut {
        Some(lnk::Shortcut {
            target: Some(target),
            arguments,
            ..
        }) => {
            let target = expand(&target, &|n| pc.env(n));
            let found = command::program(&format!("\"{target}\" {arguments}"), pc);
            (plain(&format!("{target} {arguments}")), found)
        }
        // No file is named (Windows Installer's own, a page of Settings), or it can't be read.
        _ => (plain(path), Found::NoFile),
    }
}

#[cfg(test)]
mod tests {
    use super::super::fake::FakePc;
    use super::*;

    const ACCOUNTS: &str = r"C:\Users\someone\Start\Startup";
    const EVERYONES: &str = r"C:\ProgramData\Start\StartUp";

    /// A PC whose two Startup folders are there, and empty.
    fn pc() -> FakePc {
        FakePc::new()
            .text(Hive::Account, FOLDERS, "Startup", ACCOUNTS)
            .text(Hive::Machine, FOLDERS, "Common Startup", EVERYONES)
            .dir(ACCOUNTS)
            .dir(EVERYONES)
    }

    fn rows(pc: &FakePc) -> Vec<(&'static str, bool, String)> {
        entries(pc)
            .entries
            .into_iter()
            .map(|e| (e.place.label(), e.on, e.name))
            .collect()
    }

    fn approved(key: &str) -> String {
        format!(r"{APPROVED}\{key}")
    }

    fn record(first: u8) -> Data {
        let mut b = vec![0; 12];
        b[0] = first;
        Data::Bytes(b)
    }

    #[test]
    fn every_place_is_listed_in_order() {
        let pc = pc()
            .text(Hive::Machine32, RUN, "Old Tray", r"C:\x86\tray.exe")
            .text(Hive::Machine32, RUN_ONCE, "Old Setup", r"C:\x86\setup.exe")
            .text(Hive::Machine, RUN, "Sound", r"C:\Sound\s.exe")
            .text(Hive::Machine, RUN_ONCE, "Setup", r"C:\setup.exe")
            .text(Hive::Account, RUN, "sync", r"C:\sync.exe")
            .text(Hive::Account, RUN, "Chat", r"C:\chat.exe")
            .text(Hive::Account, RUN_ONCE, "Once", r"C:\once.exe")
            .file(&format!(r"{ACCOUNTS}\Notes.lnk"))
            .file(&format!(r"{ACCOUNTS}\desktop.ini"))
            .file(&format!(r"{EVERYONES}\all.bat"));
        let on = |k, n: &str| (k, true, n.to_string());
        assert_eq!(
            rows(&pc),
            [
                on("HKCU:Run", "Chat"),
                on("HKCU:Run", "sync"),
                on("HKCU:RunOnce", "Once"),
                on("Startup User", "notes"),
                on("HKLM:Run", "Sound"),
                on("HKLM:RunOnce", "Setup"),
                on("HKLM:Run32", "Old Tray"),
                on("HKLM:RunOnce32", "Old Setup"),
                on("Startup Common", "all.bat"),
            ]
        );
        assert_eq!(entries(&pc).unread, Vec::<&str>::new());
    }

    #[test]
    fn thirty_two_bit_windows_has_one_view() {
        let mut pc = pc().text(Hive::Machine, RUN, "Sound", r"C:\s.exe").text(
            Hive::Machine32,
            RUN,
            "Sound",
            r"C:\s.exe",
        );
        pc.only_32_bit = true;
        assert_eq!(rows(&pc), [("HKLM:Run", true, "Sound".to_string())]);
    }

    /// The records as Windows 10 and 11 write them: 2 and 6 on, 3 and 7 off (then the time it was
    /// switched off); each kind of entry has its own key of records.
    #[test]
    fn on_or_off_is_windows_own_record() {
        let mut pc = pc()
            .file(&format!(r"{ACCOUNTS}\Notes.lnk"))
            .value(
                Hive::Account,
                &approved("StartupFolder"),
                "Notes.lnk",
                record(3),
            )
            .text(Hive::Machine32, RUN, "Tray", r"C:\t.exe")
            .value(Hive::Machine, &approved("Run32"), "Tray", record(3))
            // The 64-bit key's record isn't the 32-bit entry's, nor the account's.
            .text(Hive::Machine, RUN, "Tray", r"C:\t.exe")
            .value(Hive::Account, &approved("Run"), "Tray", record(3))
            .text(Hive::Account, RUN_ONCE, "Six", r"C:\t.exe");
        for (name, first) in [("Two", 2), ("Three", 3), ("Six", 6), ("Seven", 7)] {
            pc = pc.text(Hive::Account, RUN, name, r"C:\t.exe").value(
                Hive::Account,
                &approved("Run"),
                &name.to_uppercase(),
                record(first),
            );
        }
        pc = pc
            .text(Hive::Account, RUN, "Empty record", r"C:\t.exe")
            .value(
                Hive::Account,
                &approved("Run"),
                "Empty record",
                Data::Bytes(vec![]),
            )
            .text(Hive::Account, RUN, "Odd record", r"C:\t.exe")
            .text(Hive::Account, &approved("Run"), "Odd record", "3");
        let off: Vec<_> = entries(&pc)
            .entries
            .into_iter()
            .filter(|e| !e.on)
            .map(|e| (e.place.label(), e.name))
            .collect();
        assert_eq!(
            off,
            [
                ("HKCU:Run", "Seven".to_string()),
                ("HKCU:Run", "Three".to_string()),
                ("Startup User", "notes".to_string()),
                ("HKLM:Run32", "Tray".to_string()),
            ]
        );
    }

    #[test]
    fn windows_7_lists_what_system_configuration_took_out() {
        let reg = format!(r"{MSCONFIG}\startupreg\Player");
        let folder = format!(r"{MSCONFIG}\startupfolder\C:^ProgramData^Start^All.lnk");
        let mut pc = pc()
            .text(Hive::Account, RUN, "Player", r"C:\new\p.exe")
            .text(Hive::Machine, &reg, "command", r"C:\p.exe -t")
            .text(Hive::Machine, &reg, "hkey", "HKCU")
            .text(Hive::Machine, &reg, "key", RUN)
            .text(Hive::Machine, &folder, "command", r"C:\all.exe")
            .text(Hive::Machine, &folder, "location", "Common Startup");
        assert_eq!(rows(&pc).len(), 1, "later Windows doesn't use that list");
        pc.seven = true;
        let listed = entries(&pc).entries;
        let seen: Vec<_> = listed
            .iter()
            .map(|e| (e.place.label(), e.on, e.name.as_str(), e.command.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                ("HKCU:Run", true, "Player", r"C:\new\p.exe"),
                ("HKCU:Run", false, "Player", r"C:\p.exe -t"),
                ("Startup Common", false, "All.lnk", r"C:\all.exe"),
            ]
        );
        assert_ne!(listed[0].id, listed[1].id);
    }

    #[test]
    fn a_place_that_cant_be_read_is_named_and_the_rest_is_listed() {
        let pc = FakePc::new()
            .text(Hive::Account, RUN, "Chat", r"C:\c.exe")
            .refuse(Hive::Machine, RUN)
            // A profile on a server: its folder isn't opened.
            .text(Hive::Account, FOLDERS, "Startup", r"\\server\p\Startup")
            .text(Hive::Machine, FOLDERS, "Common Startup", EVERYONES)
            .dir(EVERYONES);
        let listed = entries(&pc);
        assert_eq!(listed.entries.len(), 1);
        assert_eq!(listed.unread, ["HKLM:Run", "Startup User"]);
        pc.only_local_paths_were_asked();
    }

    #[test]
    fn values_that_start_nothing_arent_listed() {
        let pc = pc()
            .text(Hive::Account, RUN, "Blank", "  ")
            .value(Hive::Account, RUN, "Number", Data::Number(1))
            .value(Hive::Account, RUN, "Bytes", Data::Bytes(vec![1]))
            .text(Hive::Account, RUN, "", r"C:\c.exe");
        assert_eq!(rows(&pc), [("HKCU:Run", true, "(no name)".to_string())]);
    }

    #[test]
    fn a_rows_file_publisher_and_icon() {
        let pc = pc()
            .program(r"C:\Program Files\Chat\chat.exe", "Example\r\nLtd \u{202E}")
            .program(r"C:\Notes\notes.exe", "Notes Inc.")
            .text(
                Hive::Account,
                RUN,
                "Chat",
                r#""C:\Program Files\Chat\chat.exe" -tray"#,
            )
            .holding(
                &format!(r"{ACCOUNTS}\Notes.lnk"),
                lnk::made(r"C:\Notes\notes.exe", "/min"),
            )
            .holding(
                &format!(r"{EVERYONES}\Broken.lnk"),
                b"not a shortcut".to_vec(),
            );
        let got: Vec<Details> = entries(&pc)
            .entries
            .iter()
            .map(|e| details(e, &pc))
            .collect();
        assert_eq!(got[0].file, r#""C:\Program Files\Chat\chat.exe" -tray"#);
        assert_eq!(got[0].publisher.as_deref(), Some("Example Ltd"));
        assert_eq!(
            got[0].icon.exe.as_deref(),
            Some(r"C:\Program Files\Chat\chat.exe")
        );
        assert_eq!(got[1].file, r"C:\Notes\notes.exe /min");
        assert_eq!(got[1].publisher.as_deref(), Some("Notes Inc."));
        assert_eq!((got[1].why, got[2].why), (None, Some("names no file")));
    }

    /// Odd and hostile entries: each a row in plain words, and nothing asked outside this PC.
    #[test]
    fn hostile_entries_are_rows_in_plain_words() {
        let far = lnk::made(r"\\server\share\a.exe", "");
        let pc = pc()
            .value(Hive::Account, RUN, "a long", Data::TooLong)
            .text(Hive::Account, RUN, "b\u{202E}\n\0b", &"x".repeat(60_000))
            .text(Hive::Account, RUN, "c share", r"\\server\share\a.exe /x")
            .text(Hive::Account, RUN, "d gone", r"C:\gone\a.exe")
            .holding(&format!(r"{ACCOUNTS}\far.lnk"), far);
        let listed = entries(&pc).entries;
        let got: Vec<_> = listed
            .iter()
            .map(|e| (e.name.clone(), details(e, &pc).why))
            .collect();
        let away = Some("on another computer, not looked at");
        assert_eq!(
            got,
            [
                (
                    "a long".to_string(),
                    Some("too long to be a command, not read")
                ),
                ("b b".to_string(), Some("file not found")),
                ("c share".to_string(), away),
                ("d gone".to_string(), Some("file not found")),
                ("far".to_string(), away),
            ]
        );
        // Nothing on another computer is handed to the icon loader either.
        assert!(listed.iter().all(|e| details(e, &pc).icon.exe.is_none()));
        pc.only_local_paths_were_asked();
    }
}
