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
use std::path::{Path, PathBuf};

use super::command;
use super::lnk;
use super::plain::plain;
use super::{
    Data, Found, Hive, MOST_COMMAND, MOST_ITEMS, Pc, Stored, local_dir, local_file, variables,
};
use crate::appicons::Known;

pub mod exact;
pub mod switch;

use exact::{Exact, Holds};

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
    /// Whether it is switched on; none when Windows' record of it couldn't be read.
    pub on: Option<bool>,
    pub name: String,
    /// What it starts, as written there; for a file in a Startup folder, the file.
    pub command: String,
    source: Source,
    /// The entry as Windows has it, for switching it; none for one that System Configuration took out.
    exact: Option<Exact>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    Command(String),
    /// A file in a Startup folder.
    File(PathBuf),
    /// One whose name Windows would take for another's: never opened.
    Misread(PathBuf),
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
        Entry {
            exact: Some(Exact {
                place,
                name: name.encode_utf16().collect(),
                holds: Holds::Value(Stored::Whole {
                    kind: Stored::TEXT,
                    data: command
                        .encode_utf16()
                        .chain(Some(0))
                        .flat_map(u16::to_le_bytes)
                        .collect(),
                }),
                alone: true,
            }),
            ..entry(place, Some(on), name, Source::Command(command.into()))
        }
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
pub(super) const FOLDERS: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\Shell Folders";
const MSCONFIG: &str = r"SOFTWARE\Microsoft\Shared Tools\MSConfig";

/// Everything found, and the places that couldn't be read, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listed {
    pub entries: Vec<Entry>,
    pub unread: Vec<&'static str>,
    /// The places that hold more than is read ([`MOST_ITEMS`]).
    pub cut: Vec<&'static str>,
    /// Whose entries these are: the account Mister Cleaner runs as.
    pub account: Option<String>,
}

/// Whether an entry is on, by Windows' own record of it; none when that isn't known.
fn is_on(pc: &dyn Pc, e: &Exact) -> Option<bool> {
    match exact::record(pc, e).ok()? {
        None => Some(true),
        Some(Stored::TooLong) => None,
        Some(record) => match record.says() {
            Data::Bytes(b) => Some(!is_off(&b)),
            // Not a record of Windows' kind.
            _ => Some(true),
        },
    }
}

/// Whether a `StartupApproved` record says off: its first byte is odd (2 and 6: on; 3 and 7: off).
fn is_off(record: &[u8]) -> bool {
    record.first().is_some_and(|b| b & 1 == 1)
}

/// What starts with Windows, from the registry and the names in the Startup folders; no program's
/// file is looked at.
pub fn entries(pc: &dyn Pc) -> Listed {
    let mut out = Listed {
        account: pc.account().map(|a| plain(&a)).filter(|a| !a.is_empty()),
        ..Listed::default()
    };
    for place in [
        Place::AccountRun,
        Place::AccountRunOnce,
        Place::MachineRun,
        Place::MachineRunOnce,
        Place::MachineRun32,
        Place::MachineRunOnce32,
        Place::AccountFolder,
        Place::EveryonesFolder,
    ] {
        let Ok(held) = held(pc, place) else {
            out.unread.push(place.label());
            continue;
        };
        if held.cut {
            out.cut.push(place.label());
        }
        out.entries
            .extend(held.entries.iter().filter_map(|e| listed(pc, e)));
    }
    if pc.windows() < (6, 2) {
        taken_out(pc, &mut out);
    }
    out.entries
        .sort_by_key(|e| (e.place, e.name.to_lowercase()));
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

/// An entry as the list shows it; none for a value that starts nothing.
pub(crate) fn listed(pc: &dyn Pc, e: &Exact) -> Option<Entry> {
    let source = match &e.holds {
        Holds::File(dir) if e.misread() => Source::Misread(pc.at(dir, &e.name)),
        Holds::File(dir) => Source::File(pc.at(dir, &e.name)),
        Holds::Value(v) => match v.says() {
            Data::Text(t) if !t.trim().is_empty() => Source::Command(t),
            Data::TooLong => Source::TooLong,
            _ => return None,
        },
    };
    let mut shown = entry(
        e.place,
        is_on(pc, e),
        &String::from_utf16_lossy(&e.name),
        source,
    );
    shown.id = e.id();
    shown.exact = Some(e.clone());
    if matches!(e.holds, Holds::File(_)) {
        without_lnk(&mut shown.name);
    }
    Some(shown)
}

fn entry(place: Place, on: Option<bool>, name: &str, source: Source) -> Entry {
    let shown = plain(name);
    Entry {
        id: format!("{}\n{name}", place.label()),
        place,
        on,
        // A key's unnamed value starts a program as well.
        name: if shown.is_empty() {
            "(no name)".into()
        } else {
            shown
        },
        command: match &source {
            Source::Command(c) => plain(c),
            Source::File(p) | Source::Misread(p) => plain(&p.to_string_lossy()),
            Source::TooLong => String::new(),
        },
        source,
        exact: None,
    }
}

/// What the Startup folder `dir` holds. One that isn't on this PC (a profile kept on a server)
/// isn't opened, and counts as not read.
fn folder(pc: &dyn Pc, place: Place, dir: Option<PathBuf>) -> Result<exact::Held, String> {
    let dir = dir.ok_or("it isn't on this PC")?;
    exact::in_folder(pc, place, &dir)
}

/// What a place holds.
fn held(pc: &dyn Pc, place: Place) -> Result<exact::Held, String> {
    match place {
        Place::AccountFolder => folder(pc, place, accounts_folder(pc)),
        Place::EveryonesFolder => folder(pc, place, pc.everyones_folder()),
        _ => exact::in_key(pc, place),
    }
}

/// The account's Startup folder, where its registry says it is.
fn accounts_folder(pc: &dyn Pc) -> Option<PathBuf> {
    let dir = pc
        .values(Hive::Account, FOLDERS)
        .ok()?
        .into_iter()
        .find(|v| v.name.eq_ignore_ascii_case("Startup"))?;
    let Data::Text(dir) = dir.data else {
        return None;
    };
    local_dir(Path::new(&variables(&dir, pc)?), pc)
}

/// A shortcut goes by its name, as Explorer shows it.
fn without_lnk(name: &mut String) {
    if name.len() > 4 && name.to_lowercase().ends_with(".lnk") {
        name.truncate(name.len() - 4);
    }
}

/// The place that is told when what System Configuration took out can't be read.
const TAKEN_OUT: &str = "System Configuration's list";

/// Windows 7: what System Configuration took out of its place, each kept in a key of its own.
fn taken_out(pc: &dyn Pc, out: &mut Listed) {
    let mut unread = false;
    for (kind, in_folder) in [("startupreg", false), ("startupfolder", true)] {
        let key = format!(r"{MSCONFIG}\{kind}");
        let names = pc.keys(Hive::Machine, &key);
        unread |= names.is_err();
        let names = names.unwrap_or_default();
        if names.len() >= MOST_ITEMS {
            out.cut.push(TAKEN_OUT);
        }
        for name in names {
            let values = pc.values(Hive::Machine, &format!(r"{key}\{name}"));
            unread |= values.is_err();
            let values = values.unwrap_or_default();
            let text = |want: &str| {
                values.iter().find_map(|v| match &v.data {
                    Data::Text(t) if v.name.eq_ignore_ascii_case(want) => Some(t.as_str()),
                    _ => None,
                })
            };
            // A key whose name isn't valid text can't be opened by it, and seems to hold nothing.
            let Some(command) = text("command") else {
                unread = true;
                continue;
            };
            if command.trim().is_empty() {
                continue;
            }
            let account = text("hkey").is_some_and(|h| h.eq_ignore_ascii_case("HKCU"));
            let place = if in_folder {
                // The folder's path is written there too, and names it in no fixed way.
                let ending = text("backupExtension").or(text("location"));
                if ending.is_some_and(|e| e.to_lowercase().contains("common")) {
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
            let mut e = entry(place, Some(false), shown, Source::Command(command.into()));
            if in_folder {
                without_lnk(&mut e.name);
            }
            e.id = format!("taken out\n{kind}\n{}", name.to_lowercase());
            out.entries.push(e);
        }
    }
    if unread {
        out.unread.push(TAKEN_OUT);
    }
}

/// What the File column says of a file there is nothing to tell about.
fn why(found: &Found) -> Option<&'static str> {
    match found {
        Found::File(_) => None,
        Found::Missing => Some("file not found"),
        Found::NoSuchName => Some("no program of this name found"),
        Found::Folder => Some("a folder"),
        Found::Unread | Found::Misread => Some("couldn't be read"),
        Found::Elsewhere => Some("not on this PC's drives, not looked at"),
        Found::Online => Some("kept online only, not opened"),
        Found::NoFile => Some("names no file"),
        Found::TooLong => Some("too long to be a command, not read"),
    }
}

/// What entry `e`'s file tells: read on the reading's thread only.
pub fn details(e: &Entry, pc: &dyn Pc) -> Details {
    let Behind {
        file,
        found,
        icon,
        index,
    } = match &e.source {
        Source::TooLong => Behind::of(String::new(), Found::TooLong),
        Source::Command(c) => Behind::of(e.command.clone(), command::program(c, pc)),
        Source::Misread(_) => Behind::of(e.command.clone(), Found::Unread),
        Source::File(path) => behind(path, pc),
    };
    let publisher = match &found {
        Found::File(p) => pc.company(p).map(|c| plain(&c)).filter(|c| !c.is_empty()),
        _ => None,
    };
    let own = match &found {
        Found::File(p) => Some((p.clone(), index)),
        _ => None,
    };
    Details {
        file,
        publisher,
        why: why(&found),
        icon: Known {
            name: e.name.clone(),
            files: icon.into_iter().chain(own).collect(),
            ..Known::default()
        },
    }
}

/// What is behind an entry.
struct Behind {
    /// What the File column shows.
    file: String,
    found: Found,
    /// A shortcut's own icon, and which one of its target's when it has none.
    icon: Option<(PathBuf, i32)>,
    index: i32,
}

impl Behind {
    fn of(file: String, found: Found) -> Behind {
        Behind {
            file,
            found,
            icon: None,
            index: 0,
        }
    }
}

/// What a file in a Startup folder starts: a shortcut's target, else the file itself.
fn behind(path: &Path, pc: &dyn Pc) -> Behind {
    let as_text = plain(&path.to_string_lossy());
    let here = local_file(path, pc);
    let p = match &here {
        Found::File(p) if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) => p,
        _ => return Behind::of(as_text, here),
    };
    let shortcut = pc
        .read(p, lnk::MOST_BYTES)
        .and_then(|b| lnk::parse(&b, &|t| pc.ansi(t)));
    let Some(shortcut) = shortcut else {
        return Behind::of(as_text, Found::Unread);
    };
    let icon = shortcut
        .icon
        .as_deref()
        .and_then(|i| variables(i.trim(), pc))
        .and_then(|i| match local_file(Path::new(&i), pc) {
            Found::File(p) => Some((p, shortcut.icon_index)),
            _ => None,
        });
    let index = match shortcut.icon {
        Some(_) => 0,
        None => shortcut.icon_index,
    };
    let (file, found) = match shortcut.target {
        // Windows Installer's own, a page of Settings.
        None => (as_text, Found::NoFile),
        Some(target) => {
            let target = if shortcut.variables {
                variables(&target, pc)
            } else {
                Some(target).filter(|t| t.chars().count() <= MOST_COMMAND)
            };
            match target {
                None => (as_text, Found::TooLong),
                Some(target) => (
                    plain(&format!("{target} {}", shortcut.arguments)),
                    command::of_shortcut(&target, &shortcut.arguments, pc),
                ),
            }
        }
    };
    Behind {
        file,
        found,
        icon,
        index,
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
            .map(|e| (e.place.label(), e.on.unwrap(), e.name))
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
            .filter(|e| e.on == Some(false))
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
            .map(|e| {
                (
                    e.place.label(),
                    e.on.unwrap(),
                    e.name.as_str(),
                    e.command.as_str(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                ("HKCU:Run", true, "Player", r"C:\new\p.exe"),
                ("HKCU:Run", false, "Player", r"C:\p.exe -t"),
                ("Startup Common", false, "All", r"C:\all.exe"),
            ]
        );
        assert_ne!(listed[0].id, listed[1].id);
        let pc = pc.refuse(Hive::Machine, &reg);
        assert_eq!(entries(&pc).unread, ["System Configuration's list"]);
    }

    /// The values as System Configuration itself wrote them on Windows 7: an entry's folder is told
    /// by its path and by the ending of the file it is kept as.
    #[test]
    fn windows_7_tells_whose_folder_an_entry_was_in() {
        let mut pc = pc();
        for (name, folder, ending) in [
            ("T everyone.lnk", EVERYONES, ".CommonStartup"),
            ("T shortcut.lnk", ACCOUNTS, ".Startup"),
        ] {
            let kept = format!(r"{folder}\{name}").replace('\\', "^");
            let key = format!(r"{MSCONFIG}\startupfolder\{kept}");
            for (value, text) in [
                ("path", format!(r"{folder}\{name}")),
                ("backup", format!(r"C:\Windows\pss\{name}{ending}")),
                ("location", folder.to_string()),
                ("backupExtension", ending.to_string()),
                ("command", r"C:\Windows\explorer.exe ".to_string()),
            ] {
                pc = pc.text(Hive::Machine, &key, value, &text);
            }
        }
        pc.seven = true;
        let off = |k, n: &str| (k, false, n.to_string());
        assert_eq!(
            rows(&pc),
            [
                off("Startup User", "T shortcut"),
                off("Startup Common", "T everyone"),
            ]
        );
    }

    /// An entry of that list whose command can't be read isn't left out without a word.
    #[test]
    fn windows_7_says_when_a_taken_out_entry_cant_be_read() {
        let reg = format!(r"{MSCONFIG}\startupreg");
        let seven = |pc: FakePc| {
            let mut pc = pc.text(
                Hive::Machine,
                &format!(r"{reg}\Good"),
                "command",
                r"C:\g.exe",
            );
            pc.seven = true;
            let listed = entries(&pc);
            assert_eq!(listed.entries.len(), 1);
            listed.unread
        };
        let bad = format!(r"{reg}\Bad");
        let told = ["System Configuration's list"];
        // Its name has broken UTF-16: Windows finds no key by the name as text.
        assert_eq!(seven(pc().unopened_key(Hive::Machine, &bad)), told);
        for data in [Data::TooLong, Data::Number(1)] {
            let pc = pc().value(Hive::Machine, &bad, "command", data);
            assert_eq!(seven(pc), told);
        }
        // An empty command starts nothing, and nothing is unread.
        let pc = pc().text(Hive::Machine, &bad, "command", " ");
        assert_eq!(seven(pc), Vec::<&str>::new());
    }

    /// Windows' record can't be read: an entry isn't called on for that.
    #[test]
    fn without_windows_record_on_or_off_is_unknown() {
        let mut pc = pc()
            .text(Hive::Account, RUN, "Chat", r"C:\c.exe")
            .text(Hive::Account, RUN_ONCE, "Once", r"C:\c.exe")
            .file(&format!(r"{EVERYONES}\Notes.lnk"))
            .text(Hive::Machine, RUN, "Off", r"C:\c.exe")
            .text(Hive::Machine, RUN, "Past the end", r"C:\c.exe")
            .value(Hive::Machine, &approved("Run"), "Off", record(3))
            .refuse(Hive::Account, &approved("Run"))
            .refuse(Hive::Machine, &approved("StartupFolder"));
        for i in 0..MOST_ITEMS {
            pc = pc.value(Hive::Machine, &approved("Run"), &format!("{i}"), record(2));
        }
        let got: Vec<_> = entries(&pc)
            .entries
            .into_iter()
            .map(|e| (e.name, e.on))
            .collect();
        assert_eq!(
            got,
            [
                ("Chat".to_string(), None),
                ("Once".to_string(), Some(true)),
                ("Off".to_string(), Some(false)),
                // Asked for by its name, so found out however many there are.
                ("Past the end".to_string(), Some(true)),
                ("notes".to_string(), None),
            ]
        );
    }

    #[test]
    fn a_place_with_too_many_entries_is_told_as_cut() {
        let mut pc = pc().text(Hive::Machine, RUN, "Sound", r"C:\s.exe");
        for i in 0..MOST_ITEMS {
            pc = pc.text(Hive::Account, RUN, &format!("{i}"), r"C:\c.exe");
        }
        let listed = entries(&pc);
        assert_eq!(listed.cut, ["HKCU:Run"]);
        assert_eq!(listed.account.as_deref(), Some("someone"));
    }

    /// A shortcut's own icon comes before its target's, and only from a drive of this PC.
    #[test]
    fn a_shortcuts_own_icon_is_the_rows() {
        let at = |n: &str| format!(r"{ACCOUNTS}\{n}.lnk");
        let app = r"C:\100%systemroot%\app.exe";
        let link = |icon| lnk::made_with(app, false, "", icon);
        let pc = pc()
            .program(app, "Example Ltd")
            .file(r"C:\Windows\web.ico")
            .holding(&at("a own"), link(Some((r"%SystemRoot%\web.ico", 2))))
            .holding(&at("b far"), link(Some((r"\\server\share\x.ico", 0))))
            .holding(&at("c gone"), link(Some((r"C:\gone.ico", 0))))
            .holding(&at("d none"), link(None));
        let own = (PathBuf::from(app), 0);
        let got: Vec<Details> = entries(&pc)
            .entries
            .iter()
            .map(|e| details(e, &pc))
            .collect();
        let web = (PathBuf::from(r"C:\Windows\web.ico"), 2);
        assert_eq!(got[0].icon.files, [web, own.clone()]);
        for d in &got[1..] {
            // The % in its path is the path's: found, and not read as a variable.
            assert_eq!(d.icon.files, std::slice::from_ref(&own));
            assert_eq!(d.publisher.as_deref(), Some("Example Ltd"));
        }
        pc.only_local_paths_were_asked();
    }

    /// "File not found" is said of nothing that is there or may be.
    #[test]
    fn what_is_there_is_not_called_gone() {
        let at = |n: &str| format!(r"{ACCOUNTS}\{n}");
        let pc = pc()
            .dir(&at("a folder"))
            .dir(r"C:\Music")
            .holding(&at("b to a folder.lnk"), lnk::made(r"C:\Music", ""))
            .denied(&at("c locked.exe"))
            .denied(r"C:\Locked")
            .holding(
                &at("d to a locked one.lnk"),
                lnk::made(r"C:\Locked\a.exe", ""),
            )
            // A shortcut that is there but can't be read.
            .file(&at("e unread.lnk"))
            .holding(&at("f gone.lnk"), lnk::made(r"C:\gone.exe", ""));
        let whys: Vec<_> = entries(&pc)
            .entries
            .iter()
            .map(|e| details(e, &pc).why.unwrap())
            .collect();
        assert_eq!(
            whys,
            [
                "a folder",
                "a folder",
                "couldn't be read",
                "couldn't be read",
                "couldn't be read",
                "file not found",
            ]
        );
    }

    /// Values and shortcuts made to grow without end: each a row that says so.
    #[test]
    fn a_few_long_variables_dont_fill_the_memory() {
        let at = |n: &str| format!(r"{ACCOUNTS}\{n}.lnk");
        let pc = pc()
            .variable("v", &"x".repeat(30_000))
            .text(Hive::Account, RUN, "a", &"%v%".repeat(10_000))
            .holding(&at("b"), lnk::made(&"%v%".repeat(80), ""))
            .holding(
                &at("c"),
                lnk::made_with(&"%v%".repeat(100_000), false, "", None),
            );
        let listed = entries(&pc).entries;
        assert_eq!(listed.len(), 3);
        for e in &listed {
            let d = details(e, &pc);
            assert_eq!(
                d.why,
                Some("too long to be a command, not read"),
                "{}",
                e.name
            );
            assert!(d.file.chars().count() <= 1001);
        }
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
        let chat = PathBuf::from(r"C:\Program Files\Chat\chat.exe");
        assert_eq!(got[0].icon.files, [(chat, 0)]);
        assert_eq!(got[1].file, r"C:\Notes\notes.exe /min");
        assert_eq!(got[1].publisher.as_deref(), Some("Notes Inc."));
        assert_eq!((got[1].why, got[2].why), (None, Some("couldn't be read")));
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
        let away = Some("not on this PC's drives, not looked at");
        assert_eq!(
            got,
            [
                (
                    "a long".to_string(),
                    Some("too long to be a command, not read")
                ),
                (
                    "b b".to_string(),
                    Some("too long to be a command, not read")
                ),
                ("c share".to_string(), away),
                ("d gone".to_string(), Some("file not found")),
                ("far".to_string(), away),
            ]
        );
        // Nothing on another computer is handed to the icon loader either.
        assert!(listed.iter().all(|e| details(e, &pc).icon.files.is_empty()));
        pc.only_local_paths_were_asked();
    }
}
