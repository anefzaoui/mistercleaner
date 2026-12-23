//! What may be taken over from a settings file anybody could have written: the one in a data folder
//! that was set aside because programs without administrator rights could change it (#177).

use serde_json::Value;

use crate::Object;

/// The most a settings file taken over may hold, in bytes: several times what one has with every box
/// of Custom Clean set otherwise than it starts (a test of the app holds that).
pub const MOST: u64 = 1024 * 1024;

/// The keys taken over. **A new setting is not added here unless its worst value does no harm**:
/// never one that decides what is cleaned, kept, scheduled, downloaded or sent.
const TAKEN: [&str; 3] = ["theme", "language", "last_section"];

/// Whether to look for updates at start: told when it was off, never taken over.
const UPDATES: &str = "check_updates_at_start";

/// Custom Clean's ticks: never taken over, as they decide what is cleaned. Told only when there are
/// some; every file has the key.
const TICKS: &str = "custom_ticks";

/// What [`old`] found in such a file: words for the app to check against the ones it knows, and what
/// the person is told isn't taken over.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Old {
    pub theme: Option<String>,
    pub language: Option<String>,
    pub last_section: Option<String>,
    /// The check for updates at start was turned off. Not taken over (a program could have, to
    /// keep a correction away), but a choice of the person's that must not change unsaid.
    pub updates_off: bool,
    /// It has other settings, or one of the three in a form this version can't read.
    pub others: bool,
}

/// Read `bytes`, a settings file nobody vouches for. No other key is looked at, and none is
/// migrated: a key never changes its meaning ([`crate::Settings`]). `None` when it isn't a
/// settings file, or is too large for one.
pub fn old(bytes: &[u8]) -> Option<Old> {
    if bytes.len() as u64 > MOST {
        return None;
    }
    let json = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let object: Object = serde_json::from_slice(json).ok()?;
    let mut others = object
        .iter()
        .filter(|(k, v)| *k != TICKS || v.as_object().is_none_or(|t| !t.is_empty()))
        .any(|(k, _)| k != "version" && k != UPDATES && !TAKEN.contains(&k.as_str()));
    let mut take = |key: &str| match object.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if is_word(s) => Some(s.clone()),
        Some(_) => {
            others = true;
            None
        }
    };
    let [theme, language, last_section] = TAKEN.map(&mut take);
    Some(Old {
        theme,
        language,
        last_section,
        updates_off: object.get(UPDATES) == Some(&Value::Bool(false)),
        others,
    })
}

/// Whether `s` can be a value of the three: each is a short word of ours (`dark`, `pt-br`,
/// `tools/startup`).
fn is_word(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_/".contains(&b))
}
