//! What may be used of a settings file anybody could have written: the person's own, for a copy
//! started as administrator, whose options programs without those rights must not decide (#177).

use serde_json::Value;

use crate::Object;

/// The most such a settings file may hold, in bytes: several times what one has with every box of
/// Custom Clean set otherwise than it starts (a test of the app holds that).
pub const MOST: u64 = 1024 * 1024;

/// The keys used. **A new setting is not added here unless its worst value does no harm**:
/// never one that decides what is cleaned, kept, scheduled, downloaded or sent, nor whether updates
/// are looked for. Of that only the person's "off" counts ([`Old::updates_off`]).
const TAKEN: [&str; 3] = ["theme", "language", "last_section"];

/// What [`old`] found in such a file: words for the app to check against the ones it knows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Old {
    pub theme: Option<String>,
    pub language: Option<String>,
    pub last_section: Option<String>,
    /// The person switched looking for updates off. That counts in every copy: going online against
    /// their word is the worse harm, since the most a program does with it is keep a copy started as
    /// administrator from looking by itself; "Check for updates" still asks. "On" is never taken
    /// from here.
    pub updates_off: bool,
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
    let take = |key: &str| match object.get(key) {
        Some(Value::String(s)) if is_word(s) => Some(s.clone()),
        _ => None,
    };
    let [theme, language, last_section] = TAKEN.map(take);
    Some(Old {
        theme,
        language,
        last_section,
        updates_off: object.get("check_updates_at_start") == Some(&Value::Bool(false)),
    })
}

/// Whether `s` can be a value of the three: each is a short word of ours (`dark`, `pt-br`,
/// `tools/startup`).
fn is_word(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_/".contains(&b))
}
