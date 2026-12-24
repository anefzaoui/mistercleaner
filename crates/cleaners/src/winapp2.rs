//! Winapp2.ini: one `[Entry Name *]` section per item.
//!
//! The keys, as the Winapp2 project's README documents them:
//! `FileKeyN=folder|mask;mask|RECURSE` (or `REMOVESELF`, or no flag), `RegKeyN=key|value`,
//! `ExcludeKeyN=FILE|folder\|mask`, `PATH|folder\|mask` or `REG|key|value`, `Detect`/`DetectN`
//! (a registry key), `DetectFile`/`DetectFileN` (a path), `DetectOS=min|max`, `SpecialDetect`,
//! `LangSecRef` (the heading by number) or `Section` (a heading by name), `Warning`, `Default`.

use crate::kinds::ItemKind;
use crate::model::{
    Detect, Exclude, FileRule, FolderPolicy, Item, RegexFilter, Rule, WinVer, WindowsRange,
};
use crate::pattern::Dialect;
use crate::registry::RegKey;
use crate::sources::Source;

/// What the file gave, and the keys it could not read (each `entry: line`).
#[derive(Debug, Default)]
pub struct Parsed {
    pub items: Vec<Item>,
    pub problems: Vec<String>,
}

/// The headings Winapp2's `LangSecRef` numbers stand for.
fn heading(lang_sec_ref: &str) -> &'static str {
    match lang_sec_ref.trim() {
        "3021" => "Applications",
        "3022" => "Internet",
        "3023" => "Multimedia",
        "3024" => "Utilities",
        "3025" => "Windows",
        "3026" => "Firefox",
        "3027" => "Opera",
        "3028" => "Safari",
        "3029" => "Google Chrome",
        "3030" => "Thunderbird",
        "3031" => "Windows Store",
        _ => "Applications",
    }
}

struct Entry {
    name: String,
    keys: Vec<(String, String)>,
}

pub fn parse(file: &'static str, text: &str) -> Parsed {
    let mut entries: Vec<Entry> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            entries.push(Entry {
                name: name.trim_end_matches(" *").trim().to_string(),
                keys: Vec::new(),
            });
        } else if let (Some(entry), Some((k, v))) = (entries.last_mut(), line.split_once('=')) {
            entry
                .keys
                .push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let mut out = Parsed::default();
    for entry in entries {
        if let Some(item) = to_item(file, &entry, &mut out.problems) {
            out.items.push(item);
        }
    }
    out
}

/// The key's name without its number: `FileKey12` is `FileKey`.
fn base(key: &str) -> &str {
    key.trim_end_matches(|c: char| c.is_ascii_digit())
}

fn masks(text: &str) -> Vec<String> {
    let masks: Vec<String> = text
        .split(';')
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .map(|m| {
            if m == "*.*" {
                "*".to_string()
            } else {
                m.to_string()
            }
        })
        .collect();
    // Every name, whatever else is listed beside it.
    if masks.iter().any(|m| m == "*") {
        return Vec::new();
    }
    masks
}

fn to_item(file: &'static str, e: &Entry, problems: &mut Vec<String>) -> Option<Item> {
    let mut item = Item {
        id: format!("{}/{}", Source::Winapp2.id(), e.name),
        source: Source::Winapp2,
        file,
        application: String::new(),
        name: e.name.clone(),
        description: None,
        kind: ItemKind::Safe,
        unread: true,
        warning: None,
        min_age: None,
        only_dead_shortcuts: false,
        close_first: Vec::new(),
        default_on: false,
        windows: WindowsRange::default(),
        detect: Vec::new(),
        rules: Vec::new(),
        lines: Vec::new(),
        excludes: Vec::new(),
    };
    let mut lang = None;
    let mut section = None;
    let mut bad = |k: &str, v: &str| problems.push(format!("{}: {k}={v}", e.name));
    for (k, v) in &e.keys {
        match base(k).to_ascii_lowercase().as_str() {
            "filekey" => {
                let mut parts = v.split('|');
                let folder = parts.next().unwrap_or_default().trim().to_string();
                let names = masks(parts.next().unwrap_or("*"));
                let flag = parts.next().map(|f| f.trim().to_ascii_uppercase());
                let (recurse, folders) = match flag.as_deref() {
                    None | Some("") => (false, FolderPolicy::Keep),
                    Some("RECURSE") => (true, FolderPolicy::Keep),
                    Some("REMOVESELF") => (true, FolderPolicy::SubfoldersAndSelf),
                    Some(_) => {
                        bad(k, v);
                        continue;
                    }
                };
                if folder.is_empty() {
                    bad(k, v);
                    continue;
                }
                item.rules.push(Rule::Files(FileRule {
                    folder,
                    names,
                    recurse,
                    folders,
                    only: None,
                    filter: RegexFilter::default(),
                    truncate: false,
                    dialect: Dialect::Winapp2,
                }));
                item.lines.push(format!("{k}={v}"));
            }
            "regkey" => {
                let (key, value) = match v.split_once('|') {
                    Some((key, value)) => (key, Some(value.trim().to_string())),
                    None => (v.as_str(), None),
                };
                match RegKey::parse(key) {
                    Some(key) => {
                        item.rules.push(Rule::Registry { key, value });
                        item.lines.push(format!("{k}={v}"));
                    }
                    None => bad(k, v),
                }
            }
            "excludekey" => match exclude(v) {
                Some(x) => item.excludes.push(x),
                None => bad(k, v),
            },
            "detect" => match RegKey::parse(v) {
                Some(key) => item.detect.push(Detect::RegistryKey(key)),
                None => bad(k, v),
            },
            "detectfile" => item.detect.push(Detect::Path(v.clone())),
            "specialdetect" => item.detect.push(Detect::Special(v.clone())),
            "detectos" => {
                let (min, max) = v.split_once('|').unwrap_or((v.as_str(), ""));
                item.windows = WindowsRange {
                    min: win_ver(min),
                    max: win_ver(max),
                };
            }
            "langsecref" => lang = Some(heading(v)),
            // One entry has a dot in front of its browser's name: it would be a group of its own.
            "section" => section = Some(v.trim_start_matches('.').to_string()),
            "warning" => item.warning = Some(v.clone()),
            "default" => item.default_on = v.eq_ignore_ascii_case("true"),
            // Read by other cleaners only.
            _ => {}
        }
    }
    item.kind = ItemKind::from_warning(&item.warning);
    item.application = section.unwrap_or_else(|| lang.unwrap_or("Applications").to_string());
    (!item.rules.is_empty()).then_some(item)
}

fn win_ver(text: &str) -> Option<WinVer> {
    let (major, minor) = text.trim().split_once('.')?;
    Some(WinVer(major.parse().ok()?, minor.parse().ok()?))
}

fn exclude(v: &str) -> Option<Exclude> {
    let (kind, rest) = v.split_once('|')?;
    match kind.trim().to_ascii_uppercase().as_str() {
        "FILE" | "PATH" => {
            let (folder, names) = match rest.rsplit_once('|') {
                Some((folder, names)) => (folder, masks(names)),
                None => (rest, Vec::new()),
            };
            let folder = folder.trim().trim_end_matches('\\').to_string();
            if kind.trim().eq_ignore_ascii_case("FILE") {
                Some(Exclude::Files { folder, names })
            } else {
                Some(Exclude::Tree { folder, names })
            }
        }
        "REG" => {
            let (key, value) = match rest.split_once('|') {
                Some((key, value)) => (key, Some(value.trim().to_string())),
                None => (rest, None),
            };
            Some(Exclude::Registry {
                key: RegKey::parse(key)?,
                value,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "; comment\r\n\
[Demo Caches *]\r\n\
LangSecRef=3022\r\n\
DetectFile=%LocalAppData%\\Demo\r\n\
Detect=HKCU\\Software\\Demo\r\n\
DetectOS=6.2|\r\n\
FileKey1=%LocalAppData%\\Demo\\Cache|*.*|REMOVESELF\r\n\
FileKey2=%LocalAppData%\\Demo|*.log;*.tmp|RECURSE\r\n\
FileKey3=%AppData%\\Demo|state.bin\r\n\
RegKey1=HKCU\\Software\\Demo\\Recent\r\n\
RegKey2=HKCU\\Software\\Demo|LastFolder\r\n\
ExcludeKey1=FILE|%LocalAppData%\\Demo\\|keep.log\r\n\
ExcludeKey2=PATH|%LocalAppData%\\Demo\\Cache\\Keep\\\r\n\
\r\n\
[Grouped *]\r\n\
Section=Games\r\n\
Warning=Careful.\r\n\
FileKey1=%UserProfile%\\Game|*.dmp\r\n\
\r\n\
[Nothing to clean *]\r\n\
LangSecRef=3021\r\n";

    #[test]
    fn reads_entries() {
        let p = parse("winapp2/Winapp2.ini", SAMPLE);
        assert!(p.problems.is_empty(), "{:?}", p.problems);
        assert_eq!(p.items.len(), 2);
        let demo = &p.items[0];
        assert_eq!(demo.id, "winapp2/Demo Caches");
        assert_eq!(demo.application, "Internet");
        assert_eq!(demo.detect.len(), 2);
        assert!(!demo.windows.contains(WinVer(6, 1)));
        assert!(demo.windows.contains(WinVer(10, 0)));
        assert_eq!(demo.rules.len(), 5);
        assert_eq!(demo.lines.len(), 5);
        assert_eq!(demo.lines[2], r"FileKey3=%AppData%\Demo|state.bin");
        assert_eq!(demo.lines[4], r"RegKey2=HKCU\Software\Demo|LastFolder");
        let Rule::Files(r) = &demo.rules[0] else {
            panic!("a file rule")
        };
        assert!(r.names.is_empty() && r.recurse && r.folders == FolderPolicy::SubfoldersAndSelf);
        let Rule::Files(r) = &demo.rules[1] else {
            panic!("a file rule")
        };
        assert_eq!(r.names, ["*.log", "*.tmp"]);
        assert!(r.recurse && r.folders == FolderPolicy::Keep);
        assert_eq!(demo.excludes.len(), 2);
        assert_eq!(
            demo.excludes[1],
            Exclude::Tree {
                folder: r"%LocalAppData%\Demo\Cache\Keep".into(),
                names: Vec::new()
            }
        );
        let grouped = &p.items[1];
        assert_eq!(grouped.application, "Games");
        assert_eq!(grouped.warning.as_deref(), Some("Careful."));
    }
}
