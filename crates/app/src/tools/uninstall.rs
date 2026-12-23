//! The installed programs (#21): the Uninstall keys of the computer (for 64-bit and 32-bit
//! programs) and of the account, with the filters Windows' own list uses. Reading only.
//!
//! Left out, as Windows leaves them out: entries marked `SystemComponent`, parts of another entry
//! (`ParentKeyName`), updates (`ReleaseType`, or a name that is a KB number), entries with no name, and those
//! that name no way to uninstall them. Store apps aren't in these keys.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use super::plain::plain;
use super::{Data, Found, Hive, MOST_ITEMS, Pc, Value, command, local_dir, local_file, variables};
use crate::appicons::{Known, main_program, parse_icon_location};

const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

/// A day, as an entry's `InstallDate` tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

impl std::fmt::Display for Day {
    /// As the app writes dates: `2026-12-18`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

/// One installed program, as its entry tells it.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    /// The entry's own id: its hive and key. It stays with it from one reading to the next.
    pub id: String,
    pub name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    pub installed: Option<Day>,
    /// In bytes: what the installer wrote down, which nobody keeps up to date.
    pub size: Option<u64>,
    /// Where its icon may be, as the entry has it.
    pub icon: IconAt,
}

/// What an entry says of where its program's icon is. Any program can write it: [`icon`] judges it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IconAt {
    pub display_icon: Option<String>,
    pub install_location: Option<String>,
    pub uninstaller: Option<String>,
}

/// Everything found; the places, or how many of their entries, that couldn't be read; and the
/// places that hold more than is read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listed {
    pub programs: Vec<Program>,
    pub unread: Vec<String>,
    pub cut: Vec<&'static str>,
}

struct Values(Vec<Value>);

impl Values {
    fn text(&self, name: &str) -> Option<&str> {
        self.0.iter().find_map(|v| match &v.data {
            Data::Text(t) if v.name.eq_ignore_ascii_case(name) => {
                Some(t.trim()).filter(|t| !t.is_empty())
            }
            _ => None,
        })
    }

    fn number(&self, name: &str) -> Option<u32> {
        self.0.iter().find_map(|v| match v.data {
            Data::Number(n) if v.name.eq_ignore_ascii_case(name) => Some(n),
            _ => None,
        })
    }

    /// Whether a value is there, longer than anything that is read.
    fn too_long(&self, name: &str) -> bool {
        self.0
            .iter()
            .any(|v| v.data == Data::TooLong && v.name.eq_ignore_ascii_case(name))
    }

    fn shown(&self, name: &str) -> Option<String> {
        self.text(name).map(plain).filter(|s| !s.is_empty())
    }
}

/// `20240131`, or none for anything that isn't a day.
fn day(s: &str) -> Option<Day> {
    if s.len() != 8 || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (year, month, day) = (
        s[..4].parse().ok()?,
        s[4..6].parse().ok()?,
        s[6..].parse().ok()?,
    );
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    (year >= 1980 && (1..=days).contains(&day)).then_some(Day { year, month, day })
}

/// Whether an entry is an update of Windows or of a program, not a program.
fn is_update(key: &str, v: &Values) -> bool {
    let kb = |s: &str| {
        s.get(..2).is_some_and(|k| k.eq_ignore_ascii_case("kb"))
            && s.len() >= 8
            && s[2..8].bytes().all(|b| b.is_ascii_digit())
    };
    kb(key)
        || v.text("ReleaseType").is_some_and(|r| {
            let r = r.to_lowercase();
            ["update", "hotfix", "service pack"]
                .iter()
                .any(|w| r.contains(w))
        })
}

/// The program an entry describes, or none when Windows' own list leaves it out.
fn program(place: &str, key: &str, v: Values) -> Option<Program> {
    if v.number("SystemComponent") == Some(1) || v.text("ParentKeyName").is_some() {
        return None;
    }
    if is_update(key, &v) {
        return None;
    }
    // Windows Installer's own programs are uninstalled by their product code, the key's name.
    let by_code = v.number("WindowsInstaller") == Some(1);
    if v.text("UninstallString").is_none() && !v.too_long("UninstallString") && !by_code {
        return None;
    }
    // A name too long to read still is a program: it goes by its key's.
    let name = match v.shown("DisplayName") {
        Some(name) => name,
        None if v.too_long("DisplayName") => plain(key),
        None => return None,
    };
    Some(Program {
        id: format!("{place}\n{}", key.to_lowercase()),
        publisher: v.shown("Publisher"),
        version: v.shown("DisplayVersion"),
        installed: v.text("InstallDate").and_then(day),
        size: v
            .number("EstimatedSize")
            .filter(|kb| *kb > 0)
            .map(|kb| u64::from(kb) * 1024),
        icon: IconAt {
            display_icon: v.text("DisplayIcon").map(str::to_string),
            install_location: v.text("InstallLocation").map(str::to_string),
            uninstaller: v.text("UninstallString").map(str::to_string),
        },
        name,
    })
}

/// The installed programs, by name. One that an installer wrote down twice alike (in both views
/// of the registry) is listed once.
pub fn programs(pc: &dyn Pc) -> Listed {
    let mut out = Listed::default();
    let mut seen = HashSet::new();
    for (hive, place) in [
        (Hive::Machine, "HKLM"),
        (Hive::Machine32, "HKLM (32-bit)"),
        (Hive::Account, "HKCU"),
    ] {
        if hive == Hive::Machine32 && !pc.has_32_bit_view() {
            continue;
        }
        let Ok(keys) = pc.keys(hive, UNINSTALL) else {
            out.unread.push(place.into());
            continue;
        };
        if keys.len() >= MOST_ITEMS {
            out.cut.push(place);
        }
        let mut refused = 0;
        for key in keys {
            // One entry that can't be read doesn't hide the others, and is told.
            let Ok(values) = pc.values(hive, &format!(r"{UNINSTALL}\{key}")) else {
                refused += 1;
                continue;
            };
            let Some(p) = program(place, &key, Values(values)) else {
                continue;
            };
            let same = (p.name.clone(), p.version.clone(), p.publisher.clone());
            if seen.insert(same) {
                out.programs.push(p);
            }
        }
        match refused {
            0 => {}
            1 => out.unread.push(format!("1 entry of {place}")),
            n => out.unread.push(format!("{n} entries of {place}")),
        }
    }
    out.programs
        .sort_by_cached_key(|p| (p.name.to_lowercase(), p.id.clone()));
    out
}

/// The files program `p`'s own icon may be read from, best first: the icon its entry names, its
/// install folder's main program, its uninstaller. Each is judged before it is opened. Read on
/// the reading's thread only.
pub fn icon(p: &Program, pc: &dyn Pc) -> Known {
    let mut files: Vec<(PathBuf, i32)> = Vec::new();
    let named = p
        .icon
        .display_icon
        .as_deref()
        .and_then(|d| variables(d, pc))
        .and_then(|d| parse_icon_location(&d, &|_| None));
    if let Some((path, index)) = named
        && let Found::File(file) = local_file(&path, pc)
    {
        files.push((file, index));
    }
    let folder = p
        .icon
        .install_location
        .as_deref()
        .and_then(|d| variables(d.trim().trim_matches('"'), pc))
        .and_then(|d| local_dir(Path::new(d.trim()), pc));
    if let Some(dir) = folder
        && let Some(exe) = main_program(&pc.exes_in(&dir), &p.name)
        && let Found::File(file) = local_file(&exe, pc)
    {
        files.push((file, 0));
    }
    // Windows' own programs that uninstall others' have an icon that says nothing of this one.
    let windows = pc.env("SystemRoot").map(|w| w.to_lowercase() + "\\");
    if let Some(Found::File(file)) = p
        .icon
        .uninstaller
        .as_deref()
        .map(|u| command::program(u, pc))
        && windows.is_some_and(|w| !file.to_string_lossy().to_lowercase().starts_with(&w))
    {
        files.push((file, 0));
    }
    Known {
        name: p.name.clone(),
        files,
        ..Known::default()
    }
}

#[cfg(test)]
mod tests {
    use super::super::fake::FakePc;
    use super::*;

    /// An entry `key` with a name and an uninstaller, and `more` text values.
    fn with(pc: FakePc, hive: Hive, key: &str, more: &[(&str, &str)]) -> FakePc {
        let path = format!(r"{UNINSTALL}\{key}");
        let has = |n: &str| more.iter().any(|(name, _)| *name == n);
        let mut pc = pc;
        if !has("DisplayName") {
            pc = pc.text(hive, &path, "DisplayName", key);
        }
        if !has("UninstallString") {
            pc = pc.text(hive, &path, "UninstallString", r"C:\gone.exe");
        }
        for (name, text) in more {
            pc = pc.text(hive, &path, name, text);
        }
        pc
    }

    fn number(pc: FakePc, key: &str, name: &str, n: u32) -> FakePc {
        let path = format!(r"{UNINSTALL}\{key}");
        pc.value(Hive::Machine, &path, name, Data::Number(n))
    }

    fn names(pc: &FakePc) -> Vec<String> {
        programs(pc).programs.into_iter().map(|p| p.name).collect()
    }

    /// One line for each rule: what is listed, and what Windows' own list leaves out too.
    #[test]
    fn what_isnt_a_program_is_left_out() {
        let m = Hive::Machine;
        let mut pc = with(FakePc::new(), m, "Plain", &[]);
        pc = number(
            with(pc, m, "System part", &[]),
            "System part",
            "SystemComponent",
            1,
        );
        pc = number(
            with(pc, m, "Not a system part", &[]),
            "Not a system part",
            "SystemComponent",
            0,
        );
        pc = with(pc, m, "Part of another", &[("ParentKeyName", "Plain")]);
        pc = with(pc, m, "Hotfix", &[("ReleaseType", "Hotfix")]);
        pc = with(pc, m, "Patch", &[("ReleaseType", "Security Update")]);
        pc = with(pc, m, "KB5001234", &[]);
        pc = with(pc, m, "KBase Writer", &[]);
        pc = with(pc, m, "No name", &[("DisplayName", " ")]);
        pc = with(pc, m, "No uninstaller", &[("UninstallString", "")]);
        pc = with(pc, m, "By its code", &[("UninstallString", "")]);
        pc = number(pc, "By its code", "WindowsInstaller", 1);
        assert_eq!(
            names(&pc),
            ["By its code", "KBase Writer", "Not a system part", "Plain"]
        );
    }

    #[test]
    fn every_place_is_read_and_a_double_is_listed_once() {
        let same = [("DisplayName", "Twice"), ("DisplayVersion", "1.0")];
        let mut pc = with(FakePc::new(), Hive::Machine, "a", &same);
        pc = with(pc, Hive::Machine32, "a", &same);
        pc = with(
            pc,
            Hive::Machine32,
            "b",
            &[("DisplayName", "Twice"), ("DisplayVersion", "2.0")],
        );
        pc = with(pc, Hive::Account, "mine", &[]);
        assert_eq!(names(&pc), ["mine", "Twice", "Twice"]);
        let ids: HashSet<String> = programs(&pc).programs.into_iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), 3, "each its own id");
        pc.only_32_bit = true;
        assert_eq!(names(&pc), ["mine", "Twice"]);
    }

    #[test]
    fn values_of_an_entry() {
        let values = [
            ("DisplayName", "Example\r\n Writer\u{202E}"),
            ("Publisher", "Example Ltd"),
            ("DisplayVersion", "12.4.1"),
            ("InstallDate", "20260229"),
            ("DisplayIcon", r"C:\w.exe,0"),
            ("InstallLocation", r"C:\Writer"),
        ];
        let mut pc = with(FakePc::new(), Hive::Machine, "w", &values);
        pc = number(pc, "w", "EstimatedSize", u32::MAX);
        let p = programs(&pc).programs.remove(0);
        assert_eq!(p.name, "Example Writer");
        assert_eq!(p.publisher.as_deref(), Some("Example Ltd"));
        assert_eq!(p.version.as_deref(), Some("12.4.1"));
        assert_eq!(p.installed, None, "2026 had no 29 February");
        assert_eq!(p.size, Some(u64::from(u32::MAX) * 1024));
        assert_eq!(p.icon.display_icon.as_deref(), Some(r"C:\w.exe,0"));
        assert_eq!(p.icon.uninstaller.as_deref(), Some(r"C:\gone.exe"));
        // The list itself looks at no file.
        assert!(pc.opened().is_empty());
        pc.only_local_paths_were_asked();
    }

    #[test]
    fn dates_that_are_days() {
        let text = |s| day(s).map(|d| d.to_string());
        assert_eq!(text("20260131").as_deref(), Some("2026-01-31"));
        assert_eq!(text("20240229").as_deref(), Some("2024-02-29"));
        for no in [
            "",
            "2026",
            "20261301",
            "20260431",
            "20260100",
            "12/18/2026",
            "0000\u{661}\u{661}",
            "00010101",
        ] {
            assert_eq!(text(no), None, "{no:?}");
        }
    }

    /// A value of another kind or far too long: the entry stays, without it.
    #[test]
    fn odd_values_dont_hide_an_entry() {
        let mut pc = with(FakePc::new(), Hive::Machine, "odd", &[]);
        let path = format!(r"{UNINSTALL}\odd");
        pc = pc
            .value(Hive::Machine, &path, "Publisher", Data::TooLong)
            .value(Hive::Machine, &path, "DisplayVersion", Data::Number(7))
            .text(Hive::Machine, &path, "EstimatedSize", "big");
        let p = programs(&pc).programs.remove(0);
        assert_eq!((p.publisher, p.version, p.size), (None, None, None));
    }

    #[test]
    fn a_name_or_an_uninstaller_too_long_to_read_is_still_a_program() {
        let path = |key: &str| format!(r"{UNINSTALL}\{key}");
        let pc = FakePc::new()
            .value(
                Hive::Machine,
                &path("Long name"),
                "DisplayName",
                Data::TooLong,
            )
            .text(
                Hive::Machine,
                &path("Long name"),
                "UninstallString",
                "u.exe",
            )
            .text(Hive::Machine, &path("b"), "DisplayName", "Long uninstaller")
            .value(Hive::Machine, &path("b"), "UninstallString", Data::TooLong);
        assert_eq!(names(&pc), ["Long name", "Long uninstaller"]);
    }

    /// What isn't in the list is told: an entry that can't be read, and more than is read.
    #[test]
    fn what_is_missing_is_told() {
        let mut pc = FakePc::new();
        for key in ["a", "b", "c"] {
            pc = with(pc, Hive::Machine, key, &[]);
        }
        pc = with(pc, Hive::Account, "d", &[]);
        pc = pc
            .refuse(Hive::Machine, &format!(r"{UNINSTALL}\a"))
            .refuse(Hive::Machine, &format!(r"{UNINSTALL}\b"))
            .refuse(Hive::Account, &format!(r"{UNINSTALL}\d"));
        assert_eq!(names(&pc), ["c"]);
        let listed = programs(&pc);
        assert_eq!(listed.unread, ["2 entries of HKLM", "1 entry of HKCU"]);
        assert!(listed.cut.is_empty());
        let none = programs(&FakePc::new().refuse(Hive::Machine32, UNINSTALL));
        assert_eq!(none.unread, ["HKLM (32-bit)"]);
        let mut many = FakePc::new();
        for i in 0..MOST_ITEMS {
            many = many.text(Hive::Account, &format!(r"{UNINSTALL}\k{i}"), "x", "");
        }
        assert_eq!(programs(&many).cut, ["HKCU"]);
    }

    fn files(pc: &FakePc) -> Vec<(String, i32)> {
        let p = programs(pc).programs.remove(0);
        let files = icon(&p, pc).files;
        pc.only_local_paths_were_asked();
        files
            .into_iter()
            .map(|(p, i)| (p.to_string_lossy().into_owned(), i))
            .collect()
    }

    #[test]
    fn the_icon_comes_from_the_entry_its_folder_then_its_uninstaller() {
        let values = [
            ("DisplayName", "Writer"),
            ("DisplayIcon", r#""%ProgramFiles%\Writer\art.dll",-7"#),
            ("InstallLocation", r#""C:\Program Files\Writer\""#),
            (
                "UninstallString",
                r#""C:\Program Files\Writer\unins000.exe" /x"#,
            ),
        ];
        let pc = with(FakePc::new(), Hive::Machine, "w", &values)
            .file(r"C:\Program Files\Writer\art.dll")
            .file(r"C:\Program Files\Writer\writer.exe")
            .file(r"C:\Program Files\Writer\unins000.exe");
        let at = |f: &str| format!(r"C:\Program Files\Writer\{f}");
        assert_eq!(
            files(&pc),
            [
                (at("art.dll"), -7),
                (at("writer.exe"), 0),
                (at("unins000.exe"), 0)
            ]
        );
    }

    /// Windows' installer uninstalls most programs: its icon isn't theirs.
    #[test]
    fn windows_own_uninstallers_icon_isnt_the_programs() {
        let by = [("UninstallString", r"C:\Windows\System32\msiexec.exe /X{1}")];
        let pc =
            with(FakePc::new(), Hive::Machine, "w", &by).file(r"C:\Windows\System32\msiexec.exe");
        assert!(files(&pc).is_empty());
    }

    /// An entry leads to another computer in every way it can: nothing there is asked for.
    #[test]
    fn no_icon_is_taken_from_another_computer() {
        for to in [
            r"\\server\share\a.exe",
            r"\\?\UNC\server\share\a.exe",
            r"N:\a.exe",
            r"C:\Link\a.exe",
            r"%SHARE%\a.exe",
        ] {
            let folder = to.trim_end_matches(r"\a.exe");
            let values = [
                ("DisplayIcon", to),
                ("InstallLocation", folder),
                ("UninstallString", to),
            ];
            let pc = with(FakePc::new(), Hive::Account, "w", &values)
                .network_drive('N')
                .variable("SHARE", r"\\server\share")
                .link(r"C:\Link", r"\\server\share");
            assert!(files(&pc).is_empty(), "{to}");
        }
    }

    #[test]
    fn an_icon_whose_variables_grow_without_end_is_left_alone() {
        let icon = "%BIG%".repeat(200);
        let values = [("DisplayIcon", icon.as_str()), ("InstallLocation", &icon)];
        let pc =
            with(FakePc::new(), Hive::Account, "w", &values).variable("BIG", &"x".repeat(30_000));
        assert!(files(&pc).is_empty());
    }
}
