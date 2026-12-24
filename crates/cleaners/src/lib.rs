//! Custom Clean's items, read from open cleaner definitions, and Analyze.
//!
//! - [`definitions`] reads the vendored definition files (BleachBit's CleanerML, its community
//!   cleaners, and Winapp2.ini; see [`sources`]) into one item model ([`Item`]): the
//!   application, the item, what files, folders and registry values it covers, which Windows
//!   versions, whether it starts ticked, and where it came from.
//! - [`kinds`] says what each item is to the person: safe, a loss, or nothing to offer.
//! - [`analyze()`] lists what selected items would clean (files and sizes, folders, registry values)
//!   without changing anything, within an environment map ([`Env`]) the caller fills for the
//!   account being cleaned.
//! - [`mark`] says in a few characters what a person agreed to when they ticked an item, to tell
//!   later whether it is still the same.
//! - [`page`] maps the Custom Clean page's own items onto the definitions.
//!
//! - [`own`] keeps every item off Mister Cleaner's own folders: Analyze doesn't run without them.
//! - [`windows`] has our own definitions, for the Windows tab's items no vendored file does.
//! - [`steps`] reads the Windows tab's items that need more than files and registry keys, and says
//!   what would clean them; nothing does yet.
//! - [`sets`] says which listed files are one database, and go together or stay.
//!
//! Cleaning itself is not here: [`Analysis::plan`] checks the list again and gives the [`Target`]s
//! the change engine backs up and applies.

pub mod analyze;
pub mod cleanerml;
pub mod env;
pub mod kinds;
pub mod mark;
pub mod model;
pub mod own;
pub mod page;
pub mod pattern;
pub mod registry;
pub mod sets;
mod shortcut;
pub mod sources;
pub mod steps;
pub mod winapp2;
pub mod windows;

use std::collections::BTreeMap;
use std::sync::OnceLock;

pub use analyze::{
    Analysis, Excludes, ItemReport, Limits, Options, Plan, Progress, Skipped, Stopped, Target,
    analyze, detect_all, detected_paths, real_path,
};
pub use env::Env;
pub use kinds::ItemKind;
pub use model::{Detect, Exclude, FileRule, FolderPolicy, Item, Rule, WinVer, WindowsRange};
pub use own::{Copies, HardLinks, Links, NotProtected, OwnFolders};
pub use registry::{Hive, MemoryRegistry, NoRegistry, RegKey, RegistryView, ValueText};
pub use sources::Source;

/// The items of the vendored definitions and our own, sorted ([`kinds`]).
#[derive(Debug, Default)]
pub struct Definitions {
    /// The offered ones: all that the page, Analyze and a look-up by id know of.
    pub items: Vec<Item>,
    /// The ones never offered ([`ItemKind::NotOffered`]), for tests and counts only.
    pub not_offered: Vec<Item>,
    /// What could not be read, one line each (`file: reason`). Empty for the vendored files.
    pub problems: Vec<String>,
}

impl Definitions {
    /// Reads every vendored file.
    pub fn load() -> Definitions {
        let mut out = Definitions::default();
        for f in sources::FILES {
            match f.source {
                Source::BleachBit | Source::CleanerMl => {
                    match cleanerml::parse(f.source, f.path, f.text) {
                        Ok(p) => out.items.extend(p.items),
                        Err(e) => out.problems.push(e),
                    }
                }
                // Built below, not read from a file.
                Source::Own => {}
                Source::Winapp2 => {
                    let p = winapp2::parse(f.path, f.text);
                    out.items.extend(p.items);
                    out.problems
                        .extend(p.problems.into_iter().map(|e| format!("{}: {e}", f.path)));
                }
            }
        }
        out.items.extend(windows::items());
        (out.items, out.not_offered) = kinds::sort(out.items);
        out
    }

    /// An offered item by its id.
    pub fn get(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    /// How many offered items each source gave.
    pub fn counts(&self) -> BTreeMap<Source, usize> {
        let mut c = BTreeMap::new();
        for i in &self.items {
            *c.entry(i.source).or_insert(0) += 1;
        }
        c
    }
}

/// The vendored definitions, read once.
pub fn definitions() -> &'static Definitions {
    static DEFS: OnceLock<Definitions> = OnceLock::new();
    DEFS.get_or_init(Definitions::load)
}

/// Whether an item's application is there: one of its [`Detect`]s is found (an item with none
/// always is). Looks at the folders and registry the same careful way Analyze does. For many
/// items, [`analyze::detect_all`] checks them all within one time and size budget.
pub fn detected(item: &Item, env: &Env, registry: &dyn RegistryView) -> bool {
    analyze::detect_all(&[item], env, registry, &Limits::default())[0].unwrap_or(false)
}
