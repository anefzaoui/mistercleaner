//! Whose a place is, the person's or Windows' own, and which places wait for a restart.

use std::path::{Path, PathBuf};

use mcl_cleaners::{Env, Hive, RegKey, RegistryView, Target, ValueText, fold_path, real_path};

use super::within;

/// The variables of the person's own folders, and of those that all accounts and Windows share.
const PERSONS: &[&str] = &[
    "UserProfile",
    "AppData",
    "LocalAppData",
    "LocalLowAppData",
    "LocalAppDataLow",
    "Temp",
    "Tmp",
    "Documents",
    "Music",
    "Pictures",
    "Video",
    "IELocalAppData",
];
const SHARED: &[&str] = &[
    "ProgramData",
    "CommonAppData",
    "AllUsersProfile",
    "Public",
    "WinDir",
    "SystemRoot",
    "WindowsSystem",
    "SystemDrive",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "CommonProgramFiles",
];

/// Whose something is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Person,
    /// Windows' own, or shared by all accounts: it needs administrator rights and a clean of its own.
    Windows,
    /// Neither can be told.
    Nobody,
}

/// The person's own folders on this computer. The engine that runs a person's plan is opened with
/// the same ones.
pub fn persons(env: &Env) -> Vec<PathBuf> {
    folders(env, PERSONS)
}

fn folders(env: &Env, names: &[&str]) -> Vec<PathBuf> {
    let mut all: Vec<PathBuf> = Vec::new();
    for value in names.iter().filter_map(|name| env.get(name)).flatten() {
        // `C:` alone would be the folder a program happens to be in on that drive.
        let path = match value.ends_with(':') {
            true => PathBuf::from(format!(r"{value}\")),
            false => PathBuf::from(value),
        };
        for path in [real_path(&path), Some(path)].into_iter().flatten() {
            if !all.contains(&path) {
                all.push(path);
            }
        }
    }
    all
}

/// Tells the sides apart by place, as the engine does: the nearest folder that is known counts, as
/// the person's folders are on Windows' drive.
pub(super) struct Sides {
    persons: Vec<String>,
    shared: Vec<String>,
}

impl Sides {
    pub(super) fn of(env: &Env) -> Sides {
        let folded = |names| folders(env, names).iter().map(|p| fold_path(p)).collect();
        Sides {
            persons: folded(PERSONS),
            shared: folded(SHARED),
        }
    }

    pub(super) fn side(&self, target: &Target) -> Side {
        match target {
            Target::File { path, .. } | Target::Folder { path } => {
                let path = fold_path(path);
                let nearest = |places: &[String]| {
                    let around = places.iter().filter(|place| within(&path, place));
                    around.map(|place| place.trim_end_matches('\\').len()).max()
                };
                match (nearest(&self.persons), nearest(&self.shared)) {
                    (None, None) => Side::Nobody,
                    // In doubt it isn't the person's.
                    (persons, shared) if persons > shared => Side::Person,
                    _ => Side::Windows,
                }
            }
            Target::RegistryValue { key, .. } | Target::RegistryKey { key } => side_of_key(key),
        }
    }
}

fn side_of_key(key: &RegKey) -> Side {
    let default = || {
        let first = key.path.split('\\').next().unwrap_or_default();
        first.eq_ignore_ascii_case(".DEFAULT")
    };
    match key.hive {
        Hive::CurrentUser => Side::Person,
        Hive::LocalMachine => Side::Windows,
        Hive::Users if default() => Side::Windows,
        // Another account's; and two that show a mix of the person's and Windows' own.
        Hive::Users | Hive::ClassesRoot | Hive::CurrentConfig => Side::Nobody,
    }
}

/// The temporary folders, the person's and Windows', folded.
pub(super) fn temps(env: &Env) -> Vec<String> {
    let mut temps = folders(env, &["Temp", "Tmp"]);
    temps.extend(folders(env, &["WinDir"]).iter().map(|w| w.join("Temp")));
    temps.iter().map(|temp| fold_path(temp)).collect()
}

const SESSION_MANAGER: &str = r"HKLM\SYSTEM\CurrentControlSet\Control\Session Manager";
/// What Windows moves, replaces and deletes at its next start (`MoveFileEx` with
/// `MOVEFILE_DELAY_UNTIL_REBOOT`).
const AT_RESTART: [&str; 2] = [
    "PendingFileRenameOperations",
    "PendingFileRenameOperations2",
];

/// The places, folded, that wait for a restart, each with everything in it. Of one in the temporary
/// folder it is the whole folder there: an installer put it there with all it needs. When the lists
/// can't be read, the temporary folder itself.
pub(super) fn at_restart(registry: &dyn RegistryView, env: &Env) -> Vec<String> {
    let temps = temps(env);
    let Some(named) = named(registry) else {
        return temps;
    };
    let mut places = Vec::new();
    for path in named.iter().flat_map(|path| spellings(path)) {
        let path = fold_path(&path);
        let whole = temps.iter().find_map(|temp| {
            let temp = temp.trim_end_matches('\\');
            let inside = path.strip_prefix(temp)?.strip_prefix('\\')?;
            Some(format!(r"{temp}\{}", inside.split('\\').next()?))
        });
        places.push(whole.unwrap_or(path));
    }
    places.sort_unstable();
    places.dedup();
    places
}

/// What both lists name; `None`: one of them can't be read or understood.
fn named(registry: &dyn RegistryView) -> Option<Vec<PathBuf>> {
    let key = RegKey::parse(SESSION_MANAGER)?;
    let mut named = Vec::new();
    for value in AT_RESTART {
        match registry.value_text(&key, value) {
            ValueText::Text(text) => {
                // From, to, from, to...: nothing for "to" means that it is deleted.
                for line in text.split('\n').filter(|line| !line.is_empty()) {
                    named.extend(windows_path(line)?);
                }
            }
            ValueText::NoText if !registry.value_exists(&key, value) => {}
            ValueText::NoText | ValueText::Unreadable => return None,
        }
    }
    Some(named)
}

/// The path in `\??\C:\...`, with a `!` or `*1` before it or not. `Some(None)`: on another computer.
/// `None`: it isn't understood.
fn windows_path(line: &str) -> Option<Option<PathBuf>> {
    let (mark, path) = line.split_once(r"\??\")?;
    if !mark.chars().all(|c| matches!(c, '!' | '*' | '0'..='9')) {
        return None;
    }
    if path
        .get(..4)
        .is_some_and(|p| p.eq_ignore_ascii_case(r"UNC\"))
    {
        return Some(None);
    }
    match path.as_bytes() {
        [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic() => Some(Some(PathBuf::from(path))),
        _ => None,
    }
}

/// The path as written and as it really is: installers write a folder by its short name (`LONGNA~1`). What isn't
/// there any more, or not yet, is placed by the nearest folder that is.
fn spellings(path: &Path) -> Vec<PathBuf> {
    let mut all = vec![path.to_owned()];
    all.extend(real_path(path));
    let mut above = path.ancestors().skip(1);
    let real = above.find_map(|at| Some(real_path(at)?.join(path.strip_prefix(at).ok()?)));
    all.extend(real);
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_windows_writes_for_a_restart_is_understood() {
        let c = |path: &str| Some(Some(PathBuf::from(path)));
        assert_eq!(windows_path(r"\??\C:\a b\1.dll"), c(r"C:\a b\1.dll"));
        assert_eq!(windows_path(r"!\??\d:\1.dll"), c(r"d:\1.dll"));
        assert_eq!(windows_path(r"*1\??\C:\1.dll"), c(r"C:\1.dll"));
        assert_eq!(windows_path(r"\??\UNC\server\share\1.dll"), Some(None));
        for other in [
            r"C:\1.dll",
            r"\??\Volume{0a}\1.dll",
            r"\??\C:",
            r"x\??\C:\1.dll",
            r"\Device\HarddiskVolume3\1.dll",
        ] {
            assert_eq!(windows_path(other), None, "{other}");
        }
    }

    #[test]
    fn each_part_of_the_registry_has_its_side() {
        for (key, side) in [
            (r"HKCU\Software\X", Side::Person),
            (r"HKLM\Software\X", Side::Windows),
            (r"HKU\.default\Software\X", Side::Windows),
            (r"HKU\S-1-5-21-1\Software\X", Side::Nobody),
            (r"HKCR\.x", Side::Nobody),
            (r"HKCC\Software\X", Side::Nobody),
        ] {
            assert_eq!(side_of_key(&RegKey::parse(key).unwrap()), side, "{key}");
        }
    }
}
