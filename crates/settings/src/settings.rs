//! Mister Cleaner's settings (`settings.json` in the data folder). A setting the file doesn't have
//! takes its default; a key this version doesn't know is kept as it came ([`Settings::extra`]).

use serde::{Deserialize, Deserializer, Serialize};

use crate::{Document, Object};

/// The most ids [`Settings::custom_ticks`] may hold: several times what there is to tick. A longer
/// list isn't one Mister Cleaner wrote.
pub const MOST_TICKS: usize = 20_000;

/// **Never change a key's meaning or type in place: add a new key.** People go back to an older
/// version, and that version reads this file too: a key whose type changed no longer fits it (it
/// then uses what it can read and saves nothing), and one whose meaning changed is misread
/// without a word. So a setting that needs another type or meaning gets a new name, with its
/// default here; [`Document::migrate`] may fill it from the old key. An older version keeps the
/// new key as it came ([`Settings::extra`]). The test `the_keys_of_format_1_keep_their_types`
/// holds today's keys to it: extend it with each new key, never edit what it has.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The file's format ([`Document::VERSION`] for a file this version wrote; a newer Mister
    /// Cleaner's number is kept). Set by the store as the file is read.
    pub version: u32,
    /// The interface language: a translation's code (`de`, `pt-br`…); `None` follows Windows'
    /// display language, the default (Mister Download Manager's choice too).
    pub language: Option<String>,
    /// Look for a newer release when Mister Cleaner starts (Options → Updates). On by default,
    /// as in Mister Download Manager. Nothing reads it yet, and no page shows it: the check at
    /// start comes with the update window
    /// ([#17](https://github.com/anefzaoui/mistercleaner/issues/17)).
    pub check_updates_at_start: bool,
    /// The section the person last went to, by its command-line id (`health`, `custom`,
    /// `registry`, `tools`, `sysinfo`, `options`; a sub-page as `tools/startup`), to open there
    /// again. `None`, or one this version doesn't have: the first section, Health Check.
    pub last_section: Option<String>,
    /// The theme picked in Options > Settings: `system` (Windows' app mode), `light` or `dark`.
    /// `None`, or one this version doesn't have: Windows' app mode, the default.
    pub theme: Option<String>,
    /// Custom Clean's check boxes the person set otherwise than they start: each entry's id with a
    /// word, `off`, or what the entry was when it was ticked (`safe`, `loses`, `unread`). Only
    /// those, so that a default changed later reaches everybody who never touched its box. The app
    /// says which count (`crates/app/src/cleaning/ticks.rs`); an id or a value it doesn't know is
    /// kept as it came. More than [`MOST_TICKS`]: none is used.
    #[serde(deserialize_with = "ticks")]
    pub custom_ticks: Object,
    /// Settings this version doesn't know, as they were read: a newer Mister Cleaner's, written
    /// back as they came, so they are there again once it is updated.
    #[serde(flatten)]
    pub extra: Object,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            version: Settings::VERSION,
            language: None,
            check_updates_at_start: true,
            last_section: None,
            theme: None,
            custom_ticks: Object::new(),
            extra: Object::new(),
        }
    }
}

impl Document for Settings {
    const FILE: &'static str = "settings.json";
    /// 1: the first format. A change that needs more than a new key with its default (a new
    /// key filled from an old one) raises it and adds its step to [`Document::migrate`]. Never a
    /// key's type or meaning changed in place (see [`Settings`]).
    const VERSION: u32 = 1;
}

/// [`Settings::custom_ticks`] as a file has them, or none when there are more than could be ours.
fn ticks<'de, D: Deserializer<'de>>(file: D) -> Result<Object, D::Error> {
    let ticks = Object::deserialize(file)?;
    if ticks.len() > MOST_TICKS {
        tracing::warn!(
            "settings: \"custom_ticks\" has {} ids, more than there can be; none is used",
            ticks.len()
        );
        return Ok(Object::new());
    }
    Ok(ticks)
}
