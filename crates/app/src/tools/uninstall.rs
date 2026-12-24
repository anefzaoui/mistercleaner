//! The installed programs (#21): the Uninstall keys of the computer (for 64-bit and 32-bit
//! programs) and of the account, with the filters Windows' own list uses. Reading only.
//!
//! Left out, as Windows leaves them out: entries marked `SystemComponent`, parts of another entry
//! (`ParentKeyName`), entries with no name, those that name no way to uninstall them, and those of
//! Windows' installer that it doesn't know (any more). An update that has an entry of its own is
//! listed, as Windows lists it. Store apps aren't in these keys.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use super::plain::plain;
use super::{Data, Found, Hive, MOST_ITEMS, Pc, Value, command, local_dir, local_file, variables};
use crate::appicons::{Known, main_program, parse_icon_location};

pub mod run;
pub mod start;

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
    /// The entry's own id: its hive and key, letter for letter (two keys that only our lower case
    /// makes one are two entries). It stays with it from one reading to the next.
    pub id: String,
    /// Where its entry is: whose registry, and the key's own name.
    pub at: (Hive, String),
    pub name: String,
    /// Whom it is installed for, when another of the same name is installed for others.
    pub whose: Option<&'static str>,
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
    /// For a product of Windows' installer: the name it is kept under there.
    pub product: Option<String>,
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

/// The name Windows' installer keeps a product under: its code's 32 digits, those of each of the
/// first three groups from the last to the first, then each following pair turned round. None for a
/// key that is no such code.
fn product(key: &str) -> Option<String> {
    let groups: Vec<&str> = key
        .strip_prefix('{')?
        .strip_suffix('}')?
        .split('-')
        .collect();
    let digits = |g: &&str| g.bytes().all(|b| b.is_ascii_hexdigit());
    if !groups.iter().map(|g| g.len()).eq([8, 4, 4, 4, 12]) || !groups.iter().all(digits) {
        return None;
    }
    let mut out: String = groups[..3].iter().flat_map(|g| g.chars().rev()).collect();
    for pair in groups[3..].concat().as_bytes().chunks(2) {
        out.extend(pair.iter().rev().map(|b| char::from(*b)));
    }
    Some(out)
}

/// Where Windows' installer keeps the products it installed for the computer, and for the account.
const PRODUCTS: [(Hive, &str); 2] = [
    (Hive::Machine, r"Software\Classes\Installer\Products"),
    (Hive::Account, r"Software\Microsoft\Installer\Products"),
];

/// Where it keeps, for each account, those an administrator had it install for that account.
const MANAGED: &str = r"Software\Microsoft\Windows\CurrentVersion\Installer\Managed";

/// Whether Windows' installer knows `product`. A place that can't be read doesn't say no.
fn known(product: &str, pc: &dyn Pc) -> bool {
    let there = |hive, key: &str| {
        pc.values(hive, &format!(r"{key}\{product}"))
            .map_or(true, |v| !v.is_empty())
    };
    PRODUCTS.iter().any(|(hive, key)| there(*hive, key))
        || pc.keys(Hive::Machine, MANAGED).map_or(true, |accounts| {
            accounts
                .iter()
                .any(|a| there(Hive::Machine, &format!(r"{MANAGED}\{a}\Installer\Products")))
        })
}

/// The icon Windows' installer keeps for a product, as written there.
fn products_icon(product: &str, pc: &dyn Pc) -> Option<String> {
    PRODUCTS.iter().find_map(|(hive, key)| {
        let values = Values(pc.values(*hive, &format!(r"{key}\{product}")).ok()?);
        values.text("ProductIcon").map(str::to_string)
    })
}

/// The program an entry describes, or none when Windows' own list leaves it out.
fn program(hive: Hive, place: &str, key: &str, v: &Values, pc: &dyn Pc) -> Option<Program> {
    if v.number("SystemComponent") == Some(1) || v.text("ParentKeyName").is_some() {
        return None;
    }
    // Windows Installer's own programs are uninstalled by their product code, the key's name.
    let by_code = v.number("WindowsInstaller") == Some(1);
    if v.text("UninstallString").is_none() && !v.too_long("UninstallString") && !by_code {
        return None;
    }
    // One it doesn't know can't be uninstalled by it: what is left of a program that is gone.
    if by_code && !product(key).is_some_and(|p| known(&p, pc)) {
        return None;
    }
    // A name too long to read still is a program: it goes by its key's.
    let name = match v.shown("DisplayName") {
        Some(name) => name,
        None if v.too_long("DisplayName") => plain(key),
        None => return None,
    };
    Some(Program {
        id: format!("{place}\n{key}"),
        at: (hive, key.to_string()),
        whose: None,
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
            product: by_code.then_some(key).and_then(product),
        },
        name,
    })
}

/// The installed programs, by name. One entry that is in both of the computer's views, with the same
/// uninstaller, is listed once; two that only look alike are two installations, and say whose.
pub fn programs(pc: &dyn Pc) -> Listed {
    let mut out = Listed::default();
    // The computer's entries by key, with what they say of themselves.
    let mut computers = HashMap::new();
    // The places a name is in.
    let mut places: HashMap<String, BTreeSet<&str>> = HashMap::new();
    for (hive, place, whose) in [
        (Hive::Machine, "HKLM", "for everyone"),
        (Hive::Machine32, "HKLM (32-bit)", "for everyone, 32-bit"),
        (Hive::Account, "HKCU", "for this account"),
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
            let Some(mut p) = program(hive, place, &key, &Values(values), pc) else {
                continue;
            };
            let key = key.to_lowercase();
            let says = (
                p.name.clone(),
                p.version.clone(),
                p.publisher.clone(),
                p.icon.uninstaller.clone(),
            );
            if hive == Hive::Machine32 && computers.get(&key) == Some(&says) {
                continue;
            }
            if hive == Hive::Machine {
                computers.insert(key, says);
            }
            places
                .entry(p.name.to_lowercase())
                .or_default()
                .insert(whose);
            p.whose = Some(whose);
            out.programs.push(p);
        }
        match refused {
            0 => {}
            1 => out.unread.push(format!("1 entry of {place}")),
            n => out.unread.push(format!("{n} entries of {place}")),
        }
    }
    for p in &mut out.programs {
        if places[&p.name.to_lowercase()].len() < 2 {
            p.whose = None;
        }
    }
    out.programs
        .sort_by_cached_key(|p| (p.name.to_lowercase(), p.id.clone()));
    out
}

/// The files program `p`'s own icon may be read from, best first: the icon its entry names, the
/// one Windows' installer keeps for it, its install folder's main program, its uninstaller. Each is
/// judged before it is opened. Read on the reading's thread only.
pub fn icon(p: &Program, pc: &dyn Pc) -> Known {
    let mut files: Vec<(PathBuf, i32)> = Vec::new();
    let kept = p.icon.product.as_deref().and_then(|c| products_icon(c, pc));
    for named in p.icon.display_icon.iter().chain(&kept) {
        let named = variables(named, pc).and_then(|d| parse_icon_location(&d, &|_| None));
        if let Some((path, index)) = named
            && let Found::File(file) = local_file(&path, pc)
        {
            files.push((file, index));
        }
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
        pc = with(pc, m, "No name", &[("DisplayName", " ")]);
        pc = with(pc, m, "No uninstaller", &[("UninstallString", "")]);
        assert_eq!(
            names(&pc),
            [
                // Windows lists an update that has an entry of its own, and doesn't mark it.
                "Hotfix",
                "KB5001234",
                "Not a system part",
                "Patch",
                "Plain"
            ]
        );
    }

    /// As Windows' own list was measured on Windows 7, 10 and 11: an entry that says it is of Windows'
    /// installer (1, no other number) is listed when the installer knows the product, wherever it
    /// keeps it, with a command or without. Else it is what an uninstalled program left.
    #[test]
    fn a_product_windows_installer_doesnt_know_is_left_out() {
        const CODE: &str = "{12345678-9ABC-DEF0-1234-56789ABCDEF0}";
        const KEPT: &str = "87654321CBA90FED21436587A9CBED0F";
        const COMMAND: &str = r"MsiExec.exe /X{12345678-9ABC-DEF0-1234-56789ABCDEF0}";
        let computers = r"Software\Classes\Installer\Products";
        let accounts = r"Software\Microsoft\Installer\Products";
        let managed = r"Software\Microsoft\Windows\CurrentVersion\Installer\Managed";
        let managed = format!(r"{managed}\S-1-5-21-1\Installer\Products");
        let of = |hive, key: &str, installer: Option<u32>, command: &str| {
            let by = [("DisplayName", "Writer"), ("UninstallString", command)];
            let pc = with(FakePc::new(), hive, key, &by);
            let path = format!(r"{UNINSTALL}\{key}");
            match installer {
                Some(n) => pc.value(hive, &path, "WindowsInstaller", Data::Number(n)),
                None => pc,
            }
        };
        let listed = |pc: &FakePc| names(pc) == ["Writer"];
        for hive in [Hive::Machine, Hive::Machine32, Hive::Account] {
            for command in [COMMAND, "", r"C:\u.exe"] {
                for key in [CODE, "Writer"] {
                    let pc = of(hive, key, Some(1), command);
                    assert!(names(&pc).is_empty(), "unknown: {hive:?} {key} {command}");
                }
                let other = format!(r"{computers}\{}", KEPT.replace('8', "9"));
                let pc = of(hive, CODE, Some(1), command);
                let pc = pc.text(Hive::Machine, &other, "ProductName", "Other");
                assert!(
                    names(&pc).is_empty(),
                    "another is known: {hive:?} {command}"
                );
                for (at, place) in [
                    (Hive::Machine, computers),
                    (Hive::Account, accounts),
                    (Hive::Machine, &managed),
                ] {
                    let product = format!(r"{place}\{KEPT}");
                    let pc = of(hive, CODE, Some(1), command);
                    let pc = pc.text(at, &product, "ProductName", "Writer");
                    assert!(listed(&pc), "known in {place}: {hive:?} {command}");
                }
                // What can't be read doesn't say that the product is gone.
                let pc = of(hive, CODE, Some(1), command);
                let pc = pc.refuse(Hive::Account, &format!(r"{accounts}\{KEPT}"));
                assert!(listed(&pc), "can't be read: {hive:?} {command}");
            }
            for installer in [None, Some(0), Some(2)] {
                for (key, command) in [
                    (CODE, COMMAND),
                    (CODE, r"C:\u.exe"),
                    ("Writer", r"C:\u.exe"),
                ] {
                    let pc = of(hive, key, installer, command);
                    assert!(listed(&pc), "{installer:?}: {hive:?} {key} {command}");
                }
            }
        }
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
        let listed = programs(&pc).programs;
        let ids: std::collections::HashSet<_> = listed.into_iter().map(|p| p.id).collect();
        assert_eq!(ids.len(), 3, "each its own id");
        pc.only_32_bit = true;
        assert_eq!(names(&pc), ["mine", "Twice"]);
    }

    /// Two installations that look alike, each with a way to uninstall it: both are listed.
    #[test]
    fn two_installations_are_two_programs() {
        let by = |to| [("DisplayName", "Chat"), ("UninstallString", to)];
        // For the computer and again for the account, even by the same command.
        let mut pc = with(FakePc::new(), Hive::Machine, "chat", &by(r"C:\u.exe"));
        pc = with(pc, Hive::Account, "chat", &by(r"C:\u.exe"));
        assert_eq!(names(&pc), ["Chat", "Chat"]);
        // The computer's 64-bit and 32-bit one, each with its own uninstaller.
        pc = with(pc, Hive::Machine32, "chat", &by(r"C:\x86\u.exe"));
        assert_eq!(names(&pc), ["Chat"; 3]);
        let mut whose: Vec<_> = programs(&pc).programs.iter().map(|p| p.whose).collect();
        whose.sort();
        assert_eq!(
            whose,
            [
                Some("for everyone"),
                Some("for everyone, 32-bit"),
                Some("for this account"),
            ]
        );
        // Two keys of one place.
        pc = with(pc, Hive::Machine, "chat 2", &by(r"C:\u.exe"));
        assert_eq!(names(&pc), ["Chat"; 4]);
    }

    /// A key's name is whatever a program wrote.
    #[test]
    fn an_odd_key_name_doesnt_take_the_list_away() {
        let mut pc = with(FakePc::new(), Hive::Machine, "Plain", &[]);
        for key in ["KB12345\u{E9}", "kb\u{20AC}\u{20AC}", "\u{E9}KB"] {
            pc = with(pc, Hive::Account, key, &[]);
        }
        assert_eq!(names(&pc).len(), 4);
        assert!(programs(&pc).programs.iter().all(|p| p.whose.is_none()));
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

    /// Windows' installer keeps the icon of what it installed in a place of its own, under the
    /// product's code written its own way.
    #[test]
    fn a_product_of_windows_installer_has_the_icon_kept_for_it() {
        let code = "{12345678-9ABC-DEF0-1234-56789ABCDEF0}";
        let kept = "87654321CBA90FED21436587A9CBED0F";
        let icon = r"C:\Windows\Installer\{1}\app.ico";
        let path = format!(r"{UNINSTALL}\{code}");
        for (hive, key) in [
            (Hive::Machine, r"Software\Classes\Installer\Products"),
            (Hive::Account, r"Software\Microsoft\Installer\Products"),
        ] {
            let by = [("UninstallString", r"C:\Windows\System32\msiexec.exe /X{1}")];
            let made = || {
                let pc = with(FakePc::new(), hive, code, &by).file(icon);
                pc.text(hive, &format!(r"{key}\{kept}"), "ProductIcon", icon)
            };
            assert!(files(&made()).is_empty(), "not Windows' installer's");
            let product = || made().value(hive, &path, "WindowsInstaller", Data::Number(1));
            assert_eq!(files(&product()), [(icon.to_string(), 0)]);
            // The entry's own icon comes first.
            let pc = product()
                .text(hive, &path, "DisplayIcon", r"C:\w.exe,2")
                .file(r"C:\w.exe");
            assert_eq!(files(&pc), [(r"C:\w.exe".into(), 2), (icon.to_string(), 0)]);
        }
    }

    #[test]
    fn a_key_that_is_no_product_code_has_no_product() {
        for no in [
            "",
            "Writer",
            "{12345678-9ABC-DEF0-1234-56789ABCDEF}",
            "{12345678-9ABC-DEF0-1234-56789ABCDEFG}",
            "{123456789-ABC-DEF0-1234-56789ABCDEF0}",
            "{12345678-9ABC-DEF0-1234-56789ABCDE\u{E9}}",
        ] {
            assert_eq!(product(no), None, "{no}");
        }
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
