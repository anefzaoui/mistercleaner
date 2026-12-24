//! Options > Exclude: what no clean touches.
//!
//! Every item leaves them alone (`mcl_cleaners::Person`), and the change engine refuses a change to
//! them ([`paths`], [`keys`]), so that an item with code of its own holds to them too. A kind of file
//! has no path to give the engine: there the plan's own check counts.

use mcl_cleaners::{Exclude, Hive, RegKey};
use serde_json::{Map, Value, json};

use crate::paths::{self, Wrong, is_root, split};
use crate::places::Look;
use crate::{Kept, Vars};

/// One entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exclusion {
    /// One file.
    File(String),
    /// A folder with everything in it.
    Folder(String),
    /// Files of these kinds, in the folder and below it, or on every drive.
    Kinds {
        folder: Option<String>,
        kinds: Vec<String>,
    },
    /// A registry key with everything below it, or one value of it.
    Key { key: RegKey, value: Option<String> },
}

impl Exclusion {
    pub fn file(path: &str) -> Result<Exclusion, Wrong> {
        let path = paths::path(path)?;
        match is_root(&path) {
            true => Err(Wrong::NotFull),
            false => Ok(Exclusion::File(path)),
        }
    }

    pub fn folder(path: &str) -> Result<Exclusion, Wrong> {
        paths::path(path).map(Exclusion::Folder)
    }

    /// `folder` may be empty: on every drive.
    pub fn kinds(folder: &str, kinds: &str) -> Result<Exclusion, Wrong> {
        let folder = match folder.trim() {
            "" => None,
            f => Some(paths::path(f)?),
        };
        let kinds = paths::kinds(kinds)?;
        Ok(Exclusion::Kinds { folder, kinds })
    }

    /// `value` may be empty: the whole key.
    pub fn key(key: &str, value: &str) -> Result<Exclusion, Wrong> {
        // As the Registry Editor's address bar gives it.
        let text = key.trim();
        let text = ["Computer\\", "My Computer\\"]
            .iter()
            .find_map(|p| {
                text.get(..p.len())
                    .is_some_and(|start| start.eq_ignore_ascii_case(p))
                    .then(|| &text[p.len()..])
            })
            .unwrap_or(text);
        if text.is_empty() {
            return Err(Wrong::Empty);
        }
        let key = RegKey::parse(text).ok_or(Wrong::NotAKey)?;
        if key.path.chars().any(char::is_control) {
            return Err(Wrong::NotAKey);
        }
        if matches!(key.hive, Hive::Users | Hive::CurrentConfig) {
            return Err(Wrong::OtherHive);
        }
        let value = (!value.trim().is_empty()).then(|| value.trim().to_owned());
        Ok(Exclusion::Key { key, value })
    }

    /// What it is, as the page names it.
    pub fn what(&self) -> &'static str {
        match self {
            Exclusion::File(_) => "File",
            Exclusion::Folder(_) => "Folder",
            Exclusion::Kinds { .. } => "Kinds of files",
            Exclusion::Key { value: None, .. } => "Registry key",
            Exclusion::Key { value: Some(_), .. } => "Registry value",
        }
    }

    /// What it names.
    pub fn names(&self) -> String {
        match self {
            Exclusion::File(p) | Exclusion::Folder(p) => p.clone(),
            Exclusion::Kinds {
                folder: Some(f), ..
            } => f.clone(),
            Exclusion::Kinds { folder: None, .. } => "Every drive".to_owned(),
            Exclusion::Key { key, value } => match value {
                Some(v) => format!("{key} | {v}"),
                None => key.to_string(),
            },
        }
    }

    /// Which files of it, as the page says it.
    pub fn which(&self) -> String {
        match self {
            Exclusion::Kinds { kinds, .. } => kinds.join("; "),
            Exclusion::Folder(_) => "Everything in it".to_owned(),
            _ => String::new(),
        }
    }
}

/// The text at `key`, when `object` has one.
pub(crate) fn text<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    object.get(key)?.as_str()
}

/// Whether `object` has exactly these keys: another one could mean less, or more, than is read.
pub(crate) fn only(object: &Map<String, Value>, keys: &[&str]) -> bool {
    object.keys().all(|k| keys.contains(&k.as_str()))
}

/// The kinds in `value`, a list of them; each has to be as [`paths::kind`] leaves it.
pub(crate) fn read_kinds(value: &Value) -> Option<Vec<String>> {
    let all = value.as_array()?;
    if all.len() > paths::MOST_KINDS {
        return None;
    }
    all.iter()
        .map(|k| paths::kind(k.as_str()?).ok())
        .collect::<Option<Vec<String>>>()
}

impl Kept for Exclusion {
    fn read(value: &Value) -> Option<Exclusion> {
        let o = value.as_object()?;
        match text(o, "type")? {
            "file" if only(o, &["type", "path"]) => Exclusion::file(text(o, "path")?).ok(),
            "folder" if only(o, &["type", "path"]) => Exclusion::folder(text(o, "path")?).ok(),
            "kinds" if only(o, &["type", "folder", "kinds"]) => {
                let folder = match o.get("folder") {
                    None => None,
                    Some(f) => Some(paths::path(f.as_str()?).ok()?),
                };
                let kinds = read_kinds(o.get("kinds")?).filter(|k| !k.is_empty())?;
                Some(Exclusion::Kinds { folder, kinds })
            }
            "key" if only(o, &["type", "key", "value"]) => {
                let value = match o.get("value") {
                    None => "",
                    Some(v) => v.as_str().filter(|v| !v.trim().is_empty())?,
                };
                Exclusion::key(text(o, "key")?, value).ok()
            }
            _ => None,
        }
    }

    fn write(&self) -> Value {
        match self {
            Exclusion::File(p) => json!({ "type": "file", "path": p }),
            Exclusion::Folder(p) => json!({ "type": "folder", "path": p }),
            Exclusion::Kinds {
                folder: Some(f),
                kinds,
            } => json!({ "type": "kinds", "folder": f, "kinds": kinds }),
            Exclusion::Kinds {
                folder: None,
                kinds,
            } => json!({ "type": "kinds", "kinds": kinds }),
            Exclusion::Key {
                key,
                value: Some(v),
            } => json!({ "type": "key", "key": key.to_string(), "value": v }),
            Exclusion::Key { key, value: None } => {
                json!({ "type": "key", "key": key.to_string() })
            }
        }
    }
}

/// The exclusions as Analyze takes them.
pub(crate) fn for_analyze<'a>(
    all: impl Iterator<Item = &'a Exclusion>,
    vars: &mut Vars,
    look: &dyn Look,
) -> Vec<Exclude> {
    let mut out = Vec::new();
    for e in all {
        match e {
            Exclusion::File(path) => {
                for path in spellings(path, look) {
                    itself(&path, vars, &mut out);
                }
            }
            Exclusion::Folder(path) => {
                for path in spellings(path, look) {
                    // The folder too: an empty one would be taken away.
                    itself(&path, vars, &mut out);
                    out.push(Exclude::Tree {
                        folder: vars.of(&path),
                        names: Vec::new(),
                    });
                }
            }
            Exclusion::Kinds {
                folder: Some(path),
                kinds,
            } => {
                for path in spellings(path, look) {
                    out.push(Exclude::Tree {
                        folder: vars.of(&path),
                        names: kinds.clone(),
                    });
                }
            }
            Exclusion::Kinds {
                folder: None,
                kinds,
            } => out.extend(('A'..='Z').map(|drive| Exclude::Tree {
                folder: format!("{drive}:\\"),
                names: kinds.clone(),
            })),
            Exclusion::Key { key, value } => {
                out.extend(same_keys(key).into_iter().map(|key| Exclude::Registry {
                    key,
                    value: value.clone(),
                }));
            }
        }
    }
    out
}

/// The file or folder at `path` alone.
fn itself(path: &str, vars: &mut Vars, out: &mut Vec<Exclude>) {
    if let Some((folder, name)) = split(path) {
        out.push(Exclude::Files {
            folder: vars.of(folder),
            names: vec![name.to_owned()],
        });
    }
}

/// `path` as it was given, and as it really is when that is another text: a short name
/// (`LONGNA~1`), or a link on the way.
fn spellings(path: &str, look: &dyn Look) -> Vec<String> {
    let mut all = vec![path.to_owned()];
    if let Some(real) = look.real(path).and_then(|r| paths::path(&r).ok())
        && !real.eq_ignore_ascii_case(path)
    {
        all.push(real);
    }
    all
}

const CLASSES: &str = "Software\\Classes";
const WOW: &str = "Wow6432Node";

/// Every name Windows has for `key`: `HKEY_CLASSES_ROOT` shows the classes of the account and of the
/// PC, and a 32-bit program's part of the registry has a second place.
fn same_keys(key: &RegKey) -> Vec<RegKey> {
    let at = |hive, path: &str| RegKey {
        hive,
        path: path.to_owned(),
    };
    let mut all = vec![key.clone()];
    let mut add = |k: RegKey| {
        let known = |a: &RegKey| a.hive == k.hive && a.path.eq_ignore_ascii_case(&k.path);
        if !all.iter().any(known) {
            all.push(k);
        }
    };
    // Each pass adds what the names so far bring; three reach every one.
    let mut from = vec![key.clone()];
    for _ in 0..3 {
        let mut next = Vec::new();
        for k in &from {
            match k.hive {
                Hive::ClassesRoot => {
                    for hive in [Hive::CurrentUser, Hive::LocalMachine] {
                        next.push(at(hive, joined(CLASSES, &k.path).as_str()));
                    }
                    next.extend(other_half(&k.path, "").map(|p| at(k.hive, &p)));
                }
                Hive::CurrentUser | Hive::LocalMachine => {
                    if let Some(rest) = below(&k.path, CLASSES) {
                        next.push(at(Hive::ClassesRoot, rest));
                        next.extend(other_half(rest, "").map(|p| at(k.hive, &joined(CLASSES, &p))));
                        next.push(at(k.hive, &joined("Software\\Wow6432Node\\Classes", rest)));
                    } else if below(CLASSES, &k.path).is_some() {
                        // It holds the classes.
                        next.push(at(Hive::ClassesRoot, ""));
                    }
                    next.extend(
                        below(&k.path, "Software")
                            .and_then(|rest| other_half(rest, "Software"))
                            .map(|p| at(k.hive, &p)),
                    );
                }
                Hive::Users | Hive::CurrentConfig => {}
            }
        }
        next.iter().cloned().for_each(&mut add);
        from = next;
    }
    all
}

fn joined(top: &str, rest: &str) -> String {
    match (top, rest) {
        ("", rest) => rest.to_owned(),
        (top, "") => top.to_owned(),
        _ => format!("{top}\\{rest}"),
    }
}

/// What of `path` is below `top`; empty when it is `top` itself.
fn below<'a>(path: &'a str, top: &str) -> Option<&'a str> {
    if top.is_empty() {
        return Some(path);
    }
    let start = path.get(..top.len())?;
    if !start.eq_ignore_ascii_case(top) {
        return None;
    }
    match &path[top.len()..] {
        "" => Some(""),
        rest => rest.strip_prefix('\\'),
    }
}

/// `top\rest` in the other of the two halves, the 64-bit and the 32-bit one. None for `top` itself,
/// which holds both.
fn other_half(rest: &str, top: &str) -> Option<String> {
    if rest.is_empty() {
        return None;
    }
    Some(match below(rest, WOW) {
        Some(rest) => joined(top, rest),
        None => joined(top, &joined(WOW, rest)),
    })
}

/// The files and folders for the change engine, which knows them by what they are on the disk.
pub fn paths<'a>(all: impl Iterator<Item = &'a Exclusion>) -> Vec<String> {
    all.filter_map(|e| match e {
        Exclusion::File(p) | Exclusion::Folder(p) => Some(p.clone()),
        _ => None,
    })
    .collect()
}

/// The keys for the change engine. One value of a key is its whole key there: the engine leaves more
/// alone, never less.
pub fn keys<'a>(all: impl Iterator<Item = &'a Exclusion>) -> Vec<RegKey> {
    all.filter_map(|e| match e {
        Exclusion::Key { key, .. } => Some(same_keys(key)),
        _ => None,
    })
    .flatten()
    .collect()
}
