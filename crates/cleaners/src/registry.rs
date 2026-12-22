//! Registry keys and values as definitions name them, and what Analyze may ask of the registry.
//!
//! This crate reads no registry itself (it is safe Rust, and tests must not read the user's
//! data): the caller passes a [`RegistryView`]. Mister Cleaner's own one, for the account being
//! cleaned (its `HKEY_USERS\<SID>` when the administrator is another account), is a follow-up of
//! the Custom Clean page.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// A registry root key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Hive {
    CurrentUser,
    LocalMachine,
    Users,
    ClassesRoot,
    CurrentConfig,
}

impl Hive {
    pub fn short(self) -> &'static str {
        match self {
            Hive::CurrentUser => "HKCU",
            Hive::LocalMachine => "HKLM",
            Hive::Users => "HKU",
            Hive::ClassesRoot => "HKCR",
            Hive::CurrentConfig => "HKCC",
        }
    }
}

/// A key: its root and the path under it (`Software\Foo`), as the definition spells it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RegKey {
    pub hive: Hive,
    pub path: String,
}

impl RegKey {
    /// `HKCU\Software\Foo` or `HKEY_CURRENT_USER\Software\Foo`; `None` for anything else, a key
    /// with a wildcard included (no vendored definition has one).
    pub fn parse(text: &str) -> Option<RegKey> {
        let text = text.trim().trim_end_matches('\\');
        let (root, path) = text.split_once('\\').unwrap_or((text, ""));
        let hive = match root.to_ascii_uppercase().as_str() {
            "HKCU" | "HKEY_CURRENT_USER" => Hive::CurrentUser,
            "HKLM" | "HKEY_LOCAL_MACHINE" => Hive::LocalMachine,
            "HKU" | "HKEY_USERS" => Hive::Users,
            "HKCR" | "HKEY_CLASSES_ROOT" => Hive::ClassesRoot,
            "HKCC" | "HKEY_CURRENT_CONFIG" => Hive::CurrentConfig,
            _ => return None,
        };
        if path.contains(['*', '?']) || path.split('\\').any(|n| n.is_empty() || n == "..") {
            return None;
        }
        Some(RegKey {
            hive,
            path: path.to_string(),
        })
    }

    fn folded(&self) -> (Hive, String) {
        (self.hive, self.path.to_lowercase())
    }
}

impl fmt::Display for RegKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}\\{}", self.hive.short(), self.path)
    }
}

/// Keys never deleted whole, whatever a definition says: Windows' and every program's shared
/// roots. A definition may still delete values in them, or keys below them.
const SHARED_KEYS: &[&str] = &[
    "Software",
    "Software\\Classes",
    "Software\\Classes\\Local Settings",
    "Software\\Classes\\Local Settings\\Software",
    "Software\\Classes\\Local Settings\\Software\\Microsoft",
    "Software\\Classes\\Wow6432Node",
    "Software\\Microsoft",
    "Software\\Microsoft\\Office",
    "Software\\Microsoft\\Windows",
    "Software\\Microsoft\\Windows\\CurrentVersion",
    "Software\\Microsoft\\Windows\\CurrentVersion\\Explorer",
    "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
    "Software\\Microsoft\\Windows\\CurrentVersion\\RunOnce",
    "Software\\Microsoft\\Windows NT",
    "Software\\Microsoft\\Windows NT\\CurrentVersion",
    "Software\\Policies",
    "Software\\Wow6432Node",
    "Software\\Wow6432Node\\Microsoft",
    "System",
    "System\\CurrentControlSet",
    "System\\CurrentControlSet\\Control",
    "System\\CurrentControlSet\\Services",
    "Control Panel",
    "Environment",
];

/// Why deleting `key` whole is refused: fewer than two names under its root (`HKCU\Software\<vendor>`
/// is the shallowest allowed), or one of Windows' shared roots. `None` when it may go.
pub fn too_broad(key: &RegKey) -> Option<&'static str> {
    let mut path = key.path.as_str();
    // Under HKEY_USERS the first name is an account (`S-1-5-21-…`, `.DEFAULT`).
    if key.hive == Hive::Users {
        path = path.split_once('\\').map_or("", |(_, rest)| rest);
    }
    if path.split('\\').filter(|n| !n.is_empty()).count() < 2 {
        return Some("it is too close to the registry's root");
    }
    if key.hive == Hive::ClassesRoot && path.split('\\').count() < 3 {
        return Some("it is a file type or class shared by every program");
    }
    SHARED_KEYS
        .iter()
        .any(|k| k.eq_ignore_ascii_case(path))
        .then_some("it is a root Windows and other programs share")
}

/// What a value holds, as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueText {
    /// A string, variables not expanded; the strings of a list one per line.
    Text(String),
    /// Not a string, or there is no such value.
    NoText,
    /// It is there and couldn't be read.
    Unreadable,
}

/// What Analyze asks of the registry. Names compare without regard to case.
pub trait RegistryView {
    /// What a value holds (`name` empty: the key's default value): one that names a place in
    /// Mister Cleaner's own folders is left alone.
    fn value_text(&self, key: &RegKey, name: &str) -> ValueText;
    fn key_exists(&self, key: &RegKey) -> bool;
    fn value_exists(&self, key: &RegKey, name: &str) -> bool;
}

/// A registry with nothing in it: Analyze then lists files only.
pub struct NoRegistry;

impl RegistryView for NoRegistry {
    fn value_text(&self, _: &RegKey, _: &str) -> ValueText {
        ValueText::NoText
    }
    fn key_exists(&self, _: &RegKey) -> bool {
        false
    }
    fn value_exists(&self, _: &RegKey, _: &str) -> bool {
        false
    }
}

/// A registry held in memory, for tests and previews.
#[derive(Default)]
pub struct MemoryRegistry {
    keys: BTreeSet<(Hive, String)>,
    values: BTreeSet<(Hive, String, String)>,
    texts: BTreeMap<(Hive, String, String), String>,
}

impl MemoryRegistry {
    /// Adds a key and every key above it.
    pub fn add_key(&mut self, key: &RegKey) {
        let (hive, path) = key.folded();
        let mut at = String::new();
        for name in path.split('\\') {
            if !at.is_empty() {
                at.push('\\');
            }
            at.push_str(name);
            self.keys.insert((hive, at.clone()));
        }
    }

    /// Adds a value, and its key.
    pub fn add_value(&mut self, key: &RegKey, name: &str) {
        self.add_key(key);
        let (hive, path) = key.folded();
        self.values.insert((hive, path, name.to_lowercase()));
    }

    /// Adds a value that holds `text`, and its key.
    pub fn add_text(&mut self, key: &RegKey, name: &str, text: &str) {
        self.add_value(key, name);
        let (hive, path) = key.folded();
        self.texts
            .insert((hive, path, name.to_lowercase()), text.to_string());
    }
}

impl RegistryView for MemoryRegistry {
    fn value_text(&self, key: &RegKey, name: &str) -> ValueText {
        let (hive, path) = key.folded();
        self.texts
            .get(&(hive, path, name.to_lowercase()))
            .map_or(ValueText::NoText, |t| ValueText::Text(t.clone()))
    }
    fn key_exists(&self, key: &RegKey) -> bool {
        self.keys.contains(&key.folded())
    }
    fn value_exists(&self, key: &RegKey, name: &str) -> bool {
        let (hive, path) = key.folded();
        self.values.contains(&(hive, path, name.to_lowercase()))
    }
}
