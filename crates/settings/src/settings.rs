//! Mister Cleaner's settings (`settings.json` in the data folder). A setting the file doesn't have
//! takes its default; a key this version doesn't know is kept as it came ([`Settings::extra`]).

use serde::{Deserialize, Serialize};

use crate::{Document, Object};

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
    /// as in Mister Download Manager.
    pub check_updates_at_start: bool,
    /// The section shown when the window was last closed, by its command-line id (`health`,
    /// `custom`, `registry`, `tools`, `sysinfo`, `options`; a sub-page as `tools/startup`), to
    /// open there again. `None`: the first section, Health Check (where the app opens today).
    pub last_section: Option<String>,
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
            extra: Object::new(),
        }
    }
}

impl Document for Settings {
    const FILE: &'static str = "settings.json";
    /// 1: the first format. A change that needs more than a new key with its default (a key
    /// renamed, a value's meaning changed) raises it and adds its step to [`Document::migrate`].
    const VERSION: u32 = 1;
}
