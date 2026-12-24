//! Mister Cleaner's settings (`settings.json` in the data folder). A setting the file doesn't have
//! takes its default; a key this version doesn't know is kept as it came ([`Settings::extra`]).

use serde::{Deserialize, Serialize};
use serde_json::Value;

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
    /// Custom Clean's check boxes the person set otherwise than they start: an object, each entry's
    /// id with `off`, or `on:` and what the entry was when it was ticked. Only those, so that a
    /// default changed later reaches everybody who never touched its box. The app says which count
    /// (`crates/app/src/cleaning/ticks.rs`). Any value, kept as it came, so that a wrong one costs
    /// no other setting: read it with [`Settings::ticks`].
    pub custom_ticks: Value,
    /// Options > Exclude: what no clean touches. A list, as the next two: the app says what an entry
    /// is (`mcl-lists`), and any value is kept as it came. One the app can't read counts as the more
    /// careful thing: nothing is analyzed with an exclusion it doesn't understand.
    pub exclude: Value,
    /// Options > Include: the person's own files and folders to clean.
    pub include: Value,
    /// Options > Cookies: the sites whose cookies stay.
    pub kept_cookies: Value,
    /// The three lists above may miss something: a start found the settings unreadable, or took an
    /// earlier copy of them, and the person hasn't looked at the lists since. Nothing is analyzed.
    pub lists_unsure: bool,
    /// Options > Scheduling: when Windows would start a clean; `null` for never. Nothing starts by
    /// it yet.
    pub schedule: Value,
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
            custom_ticks: Value::Object(Object::new()),
            exclude: Value::Array(Vec::new()),
            include: Value::Array(Vec::new()),
            kept_cookies: Value::Array(Vec::new()),
            lists_unsure: false,
            schedule: Value::Null,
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

/// Why [`Settings::custom_ticks`] can't be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoTicks {
    /// It isn't a list of ids at all.
    NotAList,
    /// It has this many ids, more than [`MOST_TICKS`].
    TooMany(usize),
}

impl Settings {
    /// Custom Clean's ticks as the file has them, or why none is used.
    pub fn ticks(&self) -> Result<&Object, NoTicks> {
        match &self.custom_ticks {
            Value::Object(ticks) if ticks.len() <= MOST_TICKS => Ok(ticks),
            Value::Object(ticks) => Err(NoTicks::TooMany(ticks.len())),
            _ => Err(NoTicks::NotAList),
        }
    }
}
