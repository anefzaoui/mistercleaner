//! The Windows tweaks of the Debloat section (#31 to #37, laid out on #143, docs/debloat.md).
//!
//! Each tweak is an entry of a data file, `data/<area>.toml`; `data/README.md` says how one is
//! written. This crate reads and checks them ([`read()`]), says what there is to ask Windows
//! ([`Catalog::asks`]), works out each one's state from the answers ([`state()`]) and what a switch
//! would change ([`plan()`]), as changes of the change engine, which makes and undoes them
//! ([`act`]). It has no Windows call of its own.

pub mod act;
pub mod guarded;
mod model;
mod plan;
mod read;
mod state;

pub use model::*;
pub use plan::{NoPlan, Part, Plan, Want, plan};
pub use read::{Problem, read};
pub use state::{Ask, Detail, Fact, Facts, State, Windows, asks, details, state, windows_name};

/// A page of the Debloat section that holds tweaks, with its groups in the order they are shown.
#[derive(Clone, Copy, Debug)]
pub struct Page {
    /// As in the app's navigation.
    pub id: &'static str,
    pub groups: &'static [&'static str],
}

const fn p(id: &'static str, groups: &'static [&'static str]) -> Page {
    Page { id, groups }
}

/// The pages and groups agreed on #143 (docs/debloat.md). Apps isn't one: it holds no tweak.
pub const PAGES: &[Page] = &[
    p(
        "components",
        &[
            "Optional features",
            "Features on demand",
            "Old components",
            "Printing and scanning",
            "Server tools",
            "Virtual machines and Linux",
        ],
    ),
    p(
        "privacy",
        &[
            "Diagnostic data",
            "Ads and tips",
            "Activity history",
            "Search and Bing",
            "Location",
            "Speech and typing",
            "What apps may use",
            "Account and sync",
        ],
    ),
    p(
        "ai",
        &[
            "Copilot",
            "Recall and Click to Do",
            "AI parts of Windows",
            "AI inside apps",
        ],
    ),
    p(
        "programs",
        &[
            "Microsoft Edge",
            "Other browsers",
            "Office",
            "Developer tools",
            "Graphics drivers",
        ],
    ),
    p(
        "updates",
        &[
            "Pause",
            "Restarts and notices",
            "Which updates and when",
            "Drivers",
            "Sharing downloads",
            "Windows Insider",
            "Automatic installation",
        ],
    ),
    p(
        "performance",
        &[
            "Power and start-up",
            "Visual effects",
            "Games and graphics",
            "Background work",
            "Storage",
        ],
    ),
    p("services", &["Services", "Scheduled tasks"]),
    p(
        "network",
        &["DNS", "Block lists", "Sharing and discovery", "IP settings"],
    ),
    p(
        "security",
        &[
            "Windows",
            "Network",
            "Remote access",
            "Drives and devices",
            "Protections",
        ],
    ),
    p(
        "taskbar",
        &["Taskbar", "Clock and tray", "Start menu", "Notifications"],
    ),
    p(
        "explorer",
        &[
            "Files and folders",
            "Navigation pane",
            "Right-click menu",
            "Default apps and file types",
        ],
    ),
    p(
        "desktop",
        &[
            "Icons and wallpaper",
            "Window snapping",
            "Mouse",
            "Keyboard and touch",
            "Lock and sign-in screen",
            "Sounds",
            "Messages",
        ],
    ),
];

/// The data files, by area. An area is who looks after a file; the page is each entry's own.
pub const FILES: &[(&str, &str)] = &[
    ("privacy", include_str!("../data/privacy.toml")),
    ("services", include_str!("../data/services.toml")),
    ("performance", include_str!("../data/performance.toml")),
    ("network", include_str!("../data/network.toml")),
    ("updates", include_str!("../data/updates.toml")),
    ("security", include_str!("../data/security.toml")),
    ("look", include_str!("../data/look.toml")),
];

/// Every tweak there is.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    /// As the files have them.
    pub tweaks: Vec<Tweak>,
}

impl Catalog {
    /// The tweaks that come with Mister Cleaner. A test reads them on every build.
    pub fn shipped() -> Result<Catalog, Vec<Problem>> {
        read(FILES)
    }

    /// The tweaks of a page that are known to work on some Windows, by group, as the files have
    /// them within one.
    pub fn page(&self, id: &str) -> Vec<&Tweak> {
        let Some(page) = PAGES.iter().find(|p| p.id == id) else {
            return Vec::new();
        };
        let mut out: Vec<&Tweak> = self
            .tweaks
            .iter()
            .filter(|t| t.page == id && t.is_proven())
            .collect();
        out.sort_by_key(|t| page.groups.iter().position(|g| *g == t.group));
        out
    }
}

impl Tweak {
    /// Whether some Windows is known to take it. One that is still to check everywhere isn't shown.
    pub fn is_proven(&self) -> bool {
        self.windows
            .iter()
            .any(|w| !matches!(w.proof, Proof::ToCheck(_)))
    }

    /// Whether the search's words are in what the page says of it, all of them.
    pub fn found(&self, search: &str) -> bool {
        let mut hay = format!(
            "{} {} {} {} {}",
            self.name,
            self.does,
            self.loses,
            self.group,
            self.words.join(" ")
        );
        for step in &self.steps {
            hay.push(' ');
            hay.push_str(&step.what.place());
        }
        let hay = hay.to_lowercase();
        search
            .to_lowercase()
            .split_whitespace()
            .all(|w| hay.contains(w))
    }
}

#[cfg(test)]
mod tests;
