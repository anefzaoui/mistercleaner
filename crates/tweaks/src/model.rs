//! What a tweak is: plain data, as the files in `data/` say it and [`crate::read`] checked it.

use std::fmt;

use mcl_changes::{RegKey, RegValue, StartType};

/// One tweak: one switch on one page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tweak {
    /// Lower-case words with dashes. It never changes once it is released.
    pub id: String,
    /// What the switch says: the tweak is on when this is so ("Turn off the advertising ID").
    pub name: String,
    /// One plain sentence: what it does.
    pub does: String,
    /// What one loses, in a sentence.
    pub loses: String,
    /// Shown before the switch can be used.
    pub warning: Option<String>,
    /// The page of the Debloat section it is on, by its id ([`crate::PAGES`]).
    pub page: String,
    /// Its group on that page.
    pub group: String,
    /// More words the search finds it by.
    pub words: Vec<String>,
    pub kind: Kind,
    pub level: Level,
    /// When it takes effect.
    pub after: After,
    /// Whether changing it needs an administrator's rights.
    pub admin: bool,
    /// The Windows it is for. One of them must fit.
    pub windows: Vec<Range>,
    pub sources: Vec<Source>,
    /// Windows' own page for the same thing (`ms-settings:privacy`).
    pub settings: Option<String>,
    /// Policy values that decide instead of this tweak while they are there: only read, and never
    /// one of its own.
    pub decided_by: Vec<Place>,
    pub steps: Vec<Step>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    /// Its own switch.
    #[default]
    Switch,
    /// A switch that asks a question of its own first: its warning.
    Confirm,
    /// A protection of Windows: "on" is the protection being on. Mister Cleaner turns it back on
    /// and never off (docs/debloat.md).
    Protection,
}

/// How much care a tweak takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Nothing stops working.
    Safe,
    /// Something some people use stops working or looks different: its `loses` says what.
    Careful,
    /// Only for someone who knows what the setting does.
    Expert,
}

/// What has to happen before a change shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum After {
    #[default]
    Nothing,
    /// Windows Explorer started again (or a sign-out).
    Explorer,
    SignOut,
    Restart,
}

/// A range of Windows builds a tweak is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Range {
    /// The first build (7601 is Windows 7 SP1, 9600 is 8.1, 10240 the first 10, 22000 the first 11).
    pub from: u32,
    /// The last build; none: every later one.
    pub to: Option<u32>,
    /// Empty: every edition.
    pub editions: Vec<Edition>,
    pub proof: Proof,
}

/// How it is known that a tweak works on a range.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Proof {
    /// Microsoft's page that says so.
    Page(String),
    /// Tried on a test machine: which Windows.
    Tried(String),
    /// Not known yet, and what is missing: the range counts for nobody, so the tweak isn't shown.
    ToCheck(String),
}

/// Windows' editions, as far as a setting tells them apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edition {
    /// Home, Home N, Single Language, China; Windows 7 Starter, Home Basic and Home Premium;
    /// Windows 8.1 without a further name.
    Home,
    /// Pro, Pro N, Pro for Workstations, Pro Education; Windows 7 Professional.
    Pro,
    /// Enterprise, also LTSC and IoT; Windows 7 Ultimate.
    Enterprise,
    Education,
    /// A server, or an edition not known here: only what is for every edition fits it.
    Other,
}

impl Edition {
    /// From Windows' `EditionID` (`HKLM\SOFTWARE\Microsoft\Windows NT\CurrentVersion`).
    pub fn from_id(id: &str) -> Edition {
        let id = id.to_ascii_lowercase();
        let starts = |p: &str| id.starts_with(p);
        if starts("core") || starts("home") || starts("starter") {
            Edition::Home
        } else if starts("professional") {
            Edition::Pro
        } else if starts("enterprise") || starts("iotenterprise") || starts("ultimate") {
            Edition::Enterprise
        } else if starts("education") {
            Edition::Education
        } else {
            Edition::Other
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Edition::Home => "Home",
            Edition::Pro => "Pro",
            Edition::Enterprise => "Enterprise",
            Edition::Education => "Education",
            Edition::Other => "another edition",
        }
    }
}

/// Where a tweak was learned, and what was taken.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    pub url: String,
    pub licence: Licence,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Licence {
    /// Only facts were read there (a value's name and what it does); nothing was copied.
    Facts,
    /// Data or words were adapted under this licence (its SPDX name): ATTRIBUTION.md names it.
    Adapted(String),
}

/// A registry value by its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub key: RegKey,
    pub name: String,
}

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.name.as_str() {
            "" => write!(f, "{}, its default value", self.key),
            name => write!(f, "{}, {name}", self.key),
        }
    }
}

/// One thing a tweak sets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    /// The builds this step is for, within the tweak's own; none: no limit.
    pub from: Option<u32>,
    pub to: Option<u32>,
    pub what: What,
}

impl Step {
    pub fn is_for(&self, build: u32) -> bool {
        self.from.is_none_or(|n| build >= n) && self.to.is_none_or(|n| build <= n)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    Value {
        place: Place,
        /// Under a policy key, where an organisation sets it too.
        policy: bool,
        on: Set,
        /// As Windows has it by default.
        off: Set,
        /// What else means on, or off.
        also_on: Vec<Set>,
        also_off: Vec<Set>,
    },
    Service {
        name: String,
        on: StartType,
        off: StartType,
        also_on: Vec<StartType>,
        also_off: Vec<StartType>,
    },
    Task {
        path: String,
        /// Whether the task is enabled while the tweak is on; the other way round when it is off.
        on: bool,
    },
}

/// What a registry value is set to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Set {
    Value(RegValue),
    /// The value isn't there.
    NoValue,
    /// Its whole key isn't there (only for a class of the person's own that the tweak added).
    NoKey,
}

impl fmt::Display for Set {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Set::Value(v) => v.fmt(f),
            Set::NoValue => f.write_str("not there"),
            Set::NoKey => f.write_str("its key not there"),
        }
    }
}
