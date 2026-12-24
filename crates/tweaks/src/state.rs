//! What there is to ask Windows, and each tweak's state from the answers.

use std::collections::HashMap;

use mcl_changes::{RegKey, RegValue, StartType};

use crate::model::*;

/// The Windows the answers come from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Windows {
    /// 0: it couldn't be read.
    pub build: u32,
    /// None: it couldn't be read.
    pub edition: Option<Edition>,
    /// Joined to a domain, or managed by an organisation (MDM): a policy there is its. None: it
    /// couldn't be read.
    pub managed: Option<bool>,
}

/// One thing to read. Nothing else is read for a tweak.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Value(Place),
    Service(String),
    Task(String),
    /// How much is in a key: before a switch takes the whole key away.
    Contents(RegKey),
}

impl Ask {
    /// The same for two spellings of one thing.
    fn id(&self) -> String {
        match self {
            Ask::Value(p) => format!("v|{}|{}", p.key.id(), p.name.to_lowercase()),
            Ask::Service(s) => format!("s|{}", s.to_lowercase()),
            Ask::Task(t) => format!("t|{}", t.to_lowercase()),
            Ask::Contents(k) => format!("k|{}", k.id()),
        }
    }
}

/// What Windows answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fact {
    Value(RegValue),
    /// The key is there, the value isn't.
    NoValue,
    NoKey,
    Start(StartType),
    Enabled(bool),
    /// The key's values and the keys right under it, counted.
    Holds {
        values: usize,
        keys: usize,
    },
    /// No such service or task on this PC.
    Missing,
    /// It couldn't be read, and why, for the person.
    Unread(String),
}

/// The answers.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub windows: Windows,
    /// The account whose settings were read (its SID): what an administrator's process is told to
    /// change, as `HKCU` there may be another account's.
    pub person: Option<String>,
    map: HashMap<String, Fact>,
}

impl Facts {
    pub fn new(windows: Windows, person: Option<String>) -> Facts {
        Facts {
            windows,
            person,
            map: HashMap::new(),
        }
    }

    pub fn put(&mut self, ask: &Ask, fact: Fact) {
        self.map.insert(ask.id(), fact);
    }

    /// The answer; one that was never asked for couldn't be read.
    pub fn get(&self, ask: &Ask) -> Fact {
        self.map
            .get(&ask.id())
            .cloned()
            .unwrap_or_else(|| Fact::Unread("it wasn't read".to_owned()))
    }
}

impl What {
    pub fn ask(&self) -> Ask {
        match self {
            What::Value { place, .. } => Ask::Value(place.clone()),
            What::Service { name, .. } => Ask::Service(name.clone()),
            What::Task { path, .. } => Ask::Task(path.clone()),
        }
    }

    /// What it changes, as a page names it.
    pub fn place(&self) -> String {
        match self {
            What::Value { place, .. } => place.to_string(),
            What::Service { name, .. } => format!("Service {name}"),
            What::Task { path, .. } => format!("Scheduled task {path}"),
        }
    }
}

/// A tweak's state on this PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    On,
    /// As Windows has it by default.
    Off,
    /// Some of what it sets is set, some isn't.
    Partly,
    /// Something is neither as this tweak sets it nor as Windows has it by default.
    Changed,
    /// A policy decides it: the switch would do nothing, or undo what an organisation wants.
    Organisation,
    /// Not for this Windows, and why.
    NotForThis(String),
    /// It couldn't be read, and why.
    Unread(String),
}

/// Everything to read for these tweaks on this Windows, each thing once.
pub fn asks<'a>(tweaks: impl IntoIterator<Item = &'a Tweak>, windows: &Windows) -> Vec<Ask> {
    let mut out: Vec<Ask> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut add = |ask: Ask| {
        if seen.insert(ask.id()) {
            out.push(ask);
        }
    };
    for t in tweaks {
        if unfit(t, windows).is_some() {
            continue;
        }
        t.decided_by.iter().for_each(|p| add(Ask::Value(p.clone())));
        t.steps
            .iter()
            .filter(|s| s.is_for(windows.build))
            .for_each(|s| {
                add(s.what.ask());
                if let What::Value {
                    place,
                    off: Set::NoKey,
                    ..
                } = &s.what
                {
                    add(Ask::Contents(place.key.clone()));
                }
            });
    }
    out
}

/// Why a tweak can't be told to be for this Windows.
pub(crate) enum Unfit {
    No(String),
    /// Which Windows this is couldn't be read: that is no "not for this PC".
    Unread(&'static str),
}

/// Why a tweak isn't for this Windows; none when it is.
fn unfit(t: &Tweak, windows: &Windows) -> Option<Unfit> {
    let build = windows.build;
    if build == 0 {
        return Some(Unfit::Unread("which Windows this is couldn't be told"));
    }
    let here = |r: &Range| build >= r.from && r.to.is_none_or(|to| build <= to);
    let known = |r: &&Range| !matches!(r.proof, Proof::ToCheck(_));
    let edition = |r: &Range| {
        r.editions.is_empty() || windows.edition.is_some_and(|e| r.editions.contains(&e))
    };
    if t.windows
        .iter()
        .filter(known)
        .any(|r| here(r) && edition(r))
    {
        // A step for other builds only leaves nothing to do here.
        return (!t.steps.iter().any(|s| s.is_for(build)))
            .then(|| Unfit::No("There is nothing to change on this Windows.".to_owned()));
    }
    // Right build, wrong edition: every range that is left names its editions.
    if windows.edition.is_none() && t.windows.iter().filter(known).any(|r| here(r)) {
        return Some(Unfit::Unread(
            "which edition of Windows this is couldn't be told",
        ));
    }
    let mut names: Vec<&str> = Vec::new();
    for r in t.windows.iter().filter(known).filter(|r| here(r)) {
        for e in &r.editions {
            if !names.contains(&e.label()) {
                names.push(e.label());
            }
        }
    }
    if !names.is_empty() {
        let names = names.join(", ");
        return Some(Unfit::No(format!("Only for these editions: {names}.")));
    }
    if t.windows.iter().any(|r| here(r) && !known(&r)) {
        let why = "Not known yet whether it works on this Windows.";
        return Some(Unfit::No(why.to_owned()));
    }
    let later = t.windows.iter().filter(known).map(|r| r.from).min();
    let last = t.windows.iter().filter(known).filter_map(|r| r.to).max();
    Some(Unfit::No(match (later, last) {
        (Some(from), _) if build < from => format!("From {} on.", windows_name(from)),
        (_, Some(to)) if build > to => format!("Up to {}.", windows_name(to)),
        _ => "Not for this version of Windows.".to_owned(),
    }))
}

/// What people call the Windows of a build: "Windows 11 22H2". A build between two is named with
/// its number.
pub fn windows_name(build: u32) -> String {
    let name = match build {
        7601 => "Windows 7 SP1",
        9600 => "Windows 8.1",
        10240 => "Windows 10",
        10586 => "Windows 10 1511",
        14393 => "Windows 10 1607",
        15063 => "Windows 10 1703",
        16299 => "Windows 10 1709",
        17134 => "Windows 10 1803",
        17763 => "Windows 10 1809",
        18362 => "Windows 10 1903",
        18363 => "Windows 10 1909",
        19041 => "Windows 10 2004",
        19042 => "Windows 10 20H2",
        19043 => "Windows 10 21H1",
        19044 => "Windows 10 21H2",
        19045 => "Windows 10 22H2",
        22000 => "Windows 11",
        22621 => "Windows 11 22H2",
        22631 => "Windows 11 23H2",
        26100 => "Windows 11 24H2",
        26200 => "Windows 11 25H2",
        26300 => "Windows 11 26H2",
        22001.. => return format!("Windows 11 build {build}"),
        10241.. => return format!("Windows 10 build {build}"),
        _ => return format!("Windows build {build}"),
    };
    name.to_owned()
}

/// How one step stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stand {
    On,
    Off,
    Other,
    /// Its service or task isn't on this PC: nothing to do.
    Nothing,
    Unread,
}

pub(crate) fn stand(what: &What, fact: &Fact) -> Stand {
    fn of<T: PartialEq>(now: &T, on: &T, off: &T, also_on: &[T], also_off: &[T]) -> Stand {
        if now == on || also_on.contains(now) {
            Stand::On
        } else if now == off || also_off.contains(now) {
            Stand::Off
        } else {
            Stand::Other
        }
    }
    match (what, fact) {
        (_, Fact::Unread(_)) => Stand::Unread,
        (
            What::Value {
                on,
                off,
                also_on,
                also_off,
                ..
            },
            fact,
        ) => {
            let now = match fact {
                Fact::Value(v) => Set::Value(v.clone()),
                Fact::NoValue => Set::NoValue,
                // A key that isn't there has no value either.
                Fact::NoKey if *off == Set::NoKey => Set::NoKey,
                Fact::NoKey => Set::NoValue,
                _ => return Stand::Unread,
            };
            of(&now, on, off, also_on, also_off)
        }
        (What::Service { .. } | What::Task { .. }, Fact::Missing) => Stand::Nothing,
        (
            What::Service {
                on,
                off,
                also_on,
                also_off,
                ..
            },
            Fact::Start(now),
        ) => of(now, on, off, also_on, also_off),
        (What::Task { on, .. }, Fact::Enabled(now)) => {
            if now == on {
                Stand::On
            } else {
                Stand::Off
            }
        }
        _ => Stand::Unread,
    }
}

/// A tweak's state from the answers.
pub fn state(t: &Tweak, facts: &Facts) -> State {
    match unfit(t, &facts.windows) {
        Some(Unfit::No(why)) => return State::NotForThis(why),
        Some(Unfit::Unread(why)) => return State::Unread(why.to_owned()),
        None => {}
    }
    for p in &t.decided_by {
        match facts.get(&Ask::Value(p.clone())) {
            Fact::Value(_) => return State::Organisation,
            Fact::Unread(why) => return State::Unread(why),
            _ => {}
        }
    }
    let mut stands = Vec::new();
    for step in t.steps.iter().filter(|s| s.is_for(facts.windows.build)) {
        let fact = facts.get(&step.what.ask());
        if let Fact::Unread(why) = fact {
            return State::Unread(why);
        }
        if let (What::Value { policy: true, .. }, Fact::Value(_)) = (&step.what, &fact) {
            match facts.windows.managed {
                Some(true) => return State::Organisation,
                Some(false) => {}
                None => {
                    let why = "whether an organisation set it couldn't be told";
                    return State::Unread(why.to_owned());
                }
            }
        }
        match stand(&step.what, &fact) {
            Stand::Unread => return State::Unread("Windows gave an answer of another kind".into()),
            Stand::Nothing => {}
            s => stands.push(s),
        }
    }
    if stands.is_empty() {
        return State::NotForThis("What it changes isn't on this PC.".to_owned());
    }
    let all = |s: Stand| stands.iter().all(|x| *x == s);
    if all(Stand::On) {
        State::On
    } else if all(Stand::Off) {
        State::Off
    } else if stands.contains(&Stand::Other) {
        State::Changed
    } else {
        State::Partly
    }
}

/// One line of "what exactly changes".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detail {
    /// The value, service or task.
    pub place: String,
    pub policy: bool,
    pub now: String,
    pub on: String,
    pub off: String,
}

/// Each thing the tweak sets on this Windows: as it is now, with the tweak on, and with it off. All
/// it sets on any Windows, when which one this is couldn't be read.
pub fn details(t: &Tweak, facts: &Facts) -> Vec<Detail> {
    let enabled = |on: bool| if on { "enabled" } else { "disabled" }.to_owned();
    t.steps
        .iter()
        .filter(|s| facts.windows.build == 0 || s.is_for(facts.windows.build))
        .map(|s| {
            let (policy, on, off) = match &s.what {
                What::Value {
                    policy, on, off, ..
                } => (*policy, on.to_string(), off.to_string()),
                What::Service { on, off, .. } => (false, on.to_string(), off.to_string()),
                What::Task { on, .. } => (false, enabled(*on), enabled(!*on)),
            };
            let now = match facts.get(&s.what.ask()) {
                Fact::Value(v) => v.to_string(),
                Fact::NoValue | Fact::NoKey => "not there".to_owned(),
                Fact::Start(s) => s.to_string(),
                Fact::Enabled(on) => enabled(on),
                Fact::Missing => "not on this PC".to_owned(),
                Fact::Holds { .. } => "not a value".to_owned(),
                Fact::Unread(why) => format!("couldn't be read ({why})"),
            };
            Detail {
                place: s.what.place(),
                policy,
                now,
                on,
                off,
            }
        })
        .collect()
}

/// The same key in the hive of the account whose settings were read: `HKCU` in another process may
/// be somebody else's.
pub(crate) fn of_person(key: &RegKey, sid: &str) -> RegKey {
    RegKey::new(mcl_changes::RegRoot::Users, &format!("{sid}\\{}", key.path)).in_view(key.view)
}
