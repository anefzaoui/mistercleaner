//! Debloat > Windows components (#30): Windows' optional features and, from Windows 10 on, its
//! capabilities (features on demand), sorted into the page's groups with their states. The app
//! reads what Windows says without administrator rights; everything here works on those plain
//! values, so tests use made-up ones.
//!
//! What couldn't be read is [`State::NotKnown`], never "off".

use std::collections::HashSet;
use std::sync::OnceLock;

/// The page's groups, in the order shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    Optional,
    Old,
    Print,
    Server,
    Virtual,
    /// Features this app knows nothing about beyond what Windows says.
    Other,
    Needed,
    /// Capabilities another version of Windows has.
    NotHere,
}

impl Group {
    pub const ALL: [Group; 8] = [
        Group::Optional,
        Group::Old,
        Group::Print,
        Group::Server,
        Group::Virtual,
        Group::Other,
        Group::Needed,
        Group::NotHere,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Group::Optional => "Optional features",
            Group::Old => "Old components",
            Group::Print => "Printing and scanning",
            Group::Server => "Server administration tools",
            Group::Virtual => "Virtual machines and Linux",
            Group::Other => "Other features",
            Group::Needed => "Needed by Windows, never removed here",
            Group::NotHere => "Not for this Windows",
        }
    }

    /// A group as the data files name it: the last three aren't chosen there.
    fn from_id(id: &str) -> Option<Group> {
        Some(match id {
            "optional" => Group::Optional,
            "old" => Group::Old,
            "print" => Group::Print,
            "server" => Group::Server,
            "virtual" => Group::Virtual,
            _ => return None,
        })
    }
}

/// Where a component stands, in Windows' own meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum State {
    On,
    OnAfterRestart,
    Partly,
    OffAfterRestart,
    Off,
    /// A feature whose files aren't on this PC any more.
    Removed,
    /// A capability this PC doesn't have.
    NotAdded,
    /// Windows didn't say, or said something with no known meaning.
    NotKnown,
    /// It doesn't exist for this Windows.
    NotHere,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            State::On => "On",
            State::OnAfterRestart => "On after a restart",
            State::Partly => "Partly on",
            State::OffAfterRestart => "Off after a restart",
            State::Off => "Off",
            State::Removed => "Removed from this PC",
            State::NotAdded => "Not added",
            State::NotKnown => "Not known",
            State::NotHere => "Not for this Windows",
        }
    }

    /// `Win32_OptionalFeature.InstallState`: 1 enabled, 2 disabled, 3 absent, 4 unknown.
    pub fn of_feature(install_state: Option<i64>) -> State {
        match install_state {
            Some(1) => State::On,
            Some(2) => State::Off,
            Some(3) => State::Removed,
            _ => State::NotKnown,
        }
    }

    /// What the `CurrentState` of each version of a capability's package says together; none: no
    /// such package. A version whose state is missing or has no known meaning leaves the whole
    /// not known, unless another version is on.
    ///
    /// The values are those of Microsoft's "CBS Servicing States Chart". 0x50 has two meanings
    /// there (superseded, uninstall requested), so alone it says nothing.
    pub fn of_packages(states: &[Option<u32>]) -> State {
        let of = |s: &Option<u32>| match s {
            Some(0x70 | PERMANENT) => State::On,
            Some(0x60) => State::OnAfterRestart,
            Some(0x65) => State::Partly,
            Some(0x05) => State::OffAfterRestart,
            Some(0x40) => State::Off,
            Some(0) => State::NotAdded,
            _ => State::NotKnown,
        };
        // Not known comes before off: the version that couldn't be read may be the one that is on.
        const FIRST: [State; 6] = [
            State::On,
            State::OnAfterRestart,
            State::Partly,
            State::OffAfterRestart,
            State::NotKnown,
            State::Off,
        ];
        let all: Vec<State> = states.iter().map(of).collect();
        FIRST
            .into_iter()
            .find(|s| all.contains(s))
            .unwrap_or(State::NotAdded)
    }
}

/// `CurrentState` of a package Windows never lets go of.
const PERMANENT: u32 = 0x80;

/// A feature as Windows gives it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Feature {
    pub name: String,
    pub caption: Option<String>,
    pub state: Option<i64>,
}

/// A package of Windows' servicing: its full name (`OpenSSH-Client-Package~31bf...`), its state.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Package {
    pub name: String,
    pub state: Option<u32>,
}

/// Why a list couldn't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Denied,
    TimedOut,
    /// This Windows hasn't got the place to ask.
    Missing,
    /// The list came without anything in it, which no Windows has.
    Empty,
    /// Windows' version couldn't be read, so nobody knows whether it has capabilities.
    NoVersion,
    Failed,
}

/// What Windows gave: each list on its own, so one that fails leaves the other.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Windows' build number (22631); 0 when it couldn't be read.
    pub build: u32,
    /// Windows' edition as it names itself (`Professional`; the Home ones begin with `Core`);
    /// none when it couldn't be read.
    pub edition: Option<String>,
    /// Whether Windows waits for a restart to finish what was turned on or off.
    pub restart: bool,
    pub features: Result<Vec<Feature>, Why>,
    /// The packages [`wanted`] says yes to. Not asked before Windows 10.
    pub packages: Result<Vec<Package>, Why>,
}

/// Capabilities came with Windows 10.
pub const FIRST_WITH_CAPABILITIES: u32 = 10240;

const CAPABILITIES: &str = include_str!("../data/capabilities.tsv");
const FEATURES: &str = include_str!("../data/features.tsv");

/// A capability as `data/capabilities.tsv` has it.
#[derive(Clone, Debug)]
struct Capability {
    id: &'static str,
    group: Group,
    name: &'static str,
    /// The first build that has it, and the first after it that doesn't.
    first: u32,
    end: Option<u32>,
    package: Option<&'static str>,
    flag: Flag,
    icon: Option<&'static str>,
    /// The names shown of the capabilities it doesn't work without.
    needs: Vec<&'static str>,
    what: &'static str,
}

/// What Microsoft's list says beside a capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flag {
    None,
    /// Critical to Windows.
    Critical,
    /// Can't be uninstalled once it is there, and isn't for the Home editions.
    Stays,
    /// Listed only when it is there.
    Found,
}

/// A line of `data/features.tsv`: the names it fits, and what is said of them.
#[derive(Clone, Debug)]
struct KnownFeature {
    /// In lower case.
    name: String,
    open_end: bool,
    group: Group,
    icon: Option<&'static str>,
    what: Option<&'static str>,
}

/// A table's lines, each cut into exactly `N` parts.
fn lines<const N: usize>(
    table: &'static str,
) -> impl Iterator<Item = Result<[&'static str; N], String>> {
    table
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|line| {
            let parts: Vec<_> = line.split('\t').collect();
            let parts: [&str; N] = parts.try_into().map_err(|_| line.to_owned())?;
            if parts.iter().any(|p| p.trim().is_empty()) {
                return Err(line.to_owned());
            }
            Ok(parts)
        })
}

/// A part that may be `-`, for none.
fn given(part: &'static str) -> Option<&'static str> {
    (part != "-").then_some(part)
}

fn parse_capabilities(table: &'static str) -> Result<Vec<Capability>, String> {
    lines(table)
        .map(|parts| {
            let [
                id,
                group,
                name,
                first,
                end,
                package,
                flag,
                icon,
                needs,
                what,
            ] = parts?;
            let build = |b: &str| b.parse::<u32>().map_err(|_| format!("{id}: build {b}"));
            Ok(Capability {
                id,
                group: Group::from_id(group).ok_or_else(|| format!("{id}: group {group}"))?,
                name,
                first: build(first)?,
                end: given(end).map(build).transpose()?,
                package: given(package),
                flag: match flag {
                    "-" => Flag::None,
                    "critical" => Flag::Critical,
                    "stays" => Flag::Stays,
                    "found" => Flag::Found,
                    _ => return Err(format!("{id}: flag {flag}")),
                },
                icon: given(icon),
                needs: given(needs).map_or(Vec::new(), |n| n.split(',').collect()),
                what,
            })
        })
        .collect()
}

fn parse_features(table: &'static str) -> Result<Vec<KnownFeature>, String> {
    lines(table)
        .map(|parts| {
            let [name, group, icon, what] = parts?;
            let (stem, open_end) = match name.strip_suffix('*') {
                Some(stem) => (stem, true),
                None => (name, false),
            };
            if stem.is_empty() || stem.contains('*') {
                return Err(format!("name {name}"));
            }
            Ok(KnownFeature {
                name: stem.to_ascii_lowercase(),
                open_end,
                group: Group::from_id(group).ok_or_else(|| format!("{name}: group {group}"))?,
                icon: given(icon),
                what: given(what),
            })
        })
        .collect()
}

fn capabilities() -> &'static [Capability] {
    static READ: OnceLock<Vec<Capability>> = OnceLock::new();
    READ.get_or_init(|| parse_capabilities(CAPABILITIES).expect("a test reads the file"))
}

fn known_features() -> &'static [KnownFeature] {
    static READ: OnceLock<Vec<KnownFeature>> = OnceLock::new();
    READ.get_or_init(|| parse_features(FEATURES).expect("a test reads the file"))
}

/// The version of Windows that came with `build`, as people know it.
fn version(build: u32) -> String {
    let name = match build {
        10240 => "Windows 10",
        14393 => "Windows 10 version 1607",
        15063 => "Windows 10 version 1703",
        16299 => "Windows 10 version 1709",
        17134 => "Windows 10 version 1803",
        17763 => "Windows 10 version 1809",
        18362 => "Windows 10 version 1903",
        19041 => "Windows 10 version 2004",
        // Builds tried out before the first Windows 11.
        21337 | 21354 | 22000 => "Windows 11",
        22572 | 22621 => "Windows 11 version 22H2",
        26100 => "Windows 11 version 24H2",
        _ => return format!("build {build}"),
    };
    name.to_owned()
}

/// Whether a package with this full name belongs to a capability listed here, one Windows made
/// after this list included.
pub fn wanted(package: &str) -> bool {
    let name = short(package);
    listed(name) || on_demand(name)
}

/// Whether a package's short name is that of a feature on demand, as Microsoft names them. Not the
/// language parts and network drivers, which the page says it leaves out.
fn on_demand(name: &str) -> bool {
    let low = name.to_ascii_lowercase();
    let left_out = ["-languagefeatures-", "-wifi-client-", "-ethernet-client-"];
    low.ends_with("-fod-package") && !left_out.iter().any(|part| low.contains(part))
}

/// Whether the package's short name is one of the capabilities this app knows.
fn listed(name: &str) -> bool {
    capabilities()
        .iter()
        .filter_map(|c| c.package)
        .any(|p| p.eq_ignore_ascii_case(name))
}

/// A package's name without its key, processor, language and version.
fn short(package: &str) -> &str {
    package.split('~').next().unwrap_or_default()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Feature,
    Capability,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Feature => "Feature",
            Kind::Capability => "Capability",
        }
    }
}

/// A component as the page lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// Windows' own name for it: the same in every language.
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub group: Group,
    pub state: State,
    /// What it is, in our words.
    pub what: Option<&'static str>,
    /// More to say: why it is needed, not here or not known.
    pub why: Option<String>,
    /// The program whose icon it has, with `%windir%` and the like in it.
    pub icon: Option<&'static str>,
    /// What it doesn't work without, by the names shown ("Server Manager").
    pub needs: Option<String>,
}

impl Item {
    /// Whether the search text `words` finds it: each word is in its name, Windows' name for it
    /// or what it is, in any letter case.
    pub fn found(&self, words: &str) -> bool {
        let what = self.what.unwrap_or_default();
        let all = format!("{}\n{}\n{what}", self.name, self.id).to_lowercase();
        words
            .to_lowercase()
            .split_whitespace()
            .all(|w| all.contains(w))
    }

    fn of_feature(f: Feature) -> Item {
        let id = f.name.trim().to_owned();
        let low = id.to_ascii_lowercase();
        let known = known_features().iter().find(|k| match k.open_end {
            true => low.starts_with(&k.name),
            false => low == k.name,
        });
        let state = State::of_feature(f.state);
        let caption = f.caption.as_deref().map(str::trim);
        Item {
            name: caption.filter(|c| !c.is_empty()).unwrap_or(&id).to_owned(),
            kind: Kind::Feature,
            group: known.map_or(Group::Other, |k| k.group),
            state,
            what: known.and_then(|k| k.what),
            why: (state == State::NotKnown)
                .then(|| "Windows lists it without saying whether it is on.".to_owned()),
            icon: known.and_then(|k| k.icon),
            needs: None,
            id,
        }
    }

    /// The row of an on-demand package this app has no words for, from all its versions' states;
    /// none when none of them is on this PC.
    fn of_unlisted(name: &str, all: &[Package]) -> Option<Item> {
        let own = all
            .iter()
            .filter(|p| short(&p.name).eq_ignore_ascii_case(name));
        let states: Vec<_> = own.map(|p| p.state).collect();
        let state = State::of_packages(&states);
        (state != State::NotAdded).then(|| Item {
            id: name.to_owned(),
            name: name.to_owned(),
            kind: Kind::Capability,
            group: Group::Other,
            state,
            what: None,
            why: Some("Mister Cleaner doesn't know it: this is its package's name.".to_owned()),
            icon: None,
            needs: None,
        })
    }

    /// The row of a capability; none for one that is listed only when it is there and isn't.
    fn of_capability(
        c: &Capability,
        build: u32,
        home: bool,
        packages: Result<&[Package], Why>,
    ) -> Option<Item> {
        let mut states = Vec::new();
        if let (Some(name), Ok(all)) = (c.package, packages) {
            let own = all
                .iter()
                .filter(|p| short(&p.name).eq_ignore_ascii_case(name));
            states.extend(own.map(|p| p.state));
        }
        // Whether the packages answer for this one: only then is one that isn't there absent.
        let told = c.package.is_some() && packages.is_ok();
        let mut state = match told {
            true => State::of_packages(&states),
            false => State::NotKnown,
        };
        let mut group = c.group;
        let mut why = match (c.package, packages) {
            (None, _) => Some(
                "Microsoft's list doesn't name its package, so there is nothing to look for \
                 without administrator rights."
                    .to_owned(),
            ),
            (_, Err(_)) => Some("Its state couldn't be read.".to_owned()),
            _ if state == State::NotKnown => {
                Some("Windows gives a state for it that says neither on nor off.".to_owned())
            }
            (Some(name), Ok(_)) if states.is_empty() => {
                Some(format!("Windows' list of packages has no {name}."))
            }
            _ => None,
        };
        let absent = told && (states.is_empty() || state == State::NotAdded);
        // What came with a later Windows can't be here, whether or not the packages were read.
        // What went may have stayed on a PC that was upgraded: only the packages tell.
        let early = build < c.first && (absent || !told);
        if c.flag == Flag::Found && (absent || early) {
            return None;
        }
        let gone = c.end.filter(|end| build >= *end);
        if c.flag == Flag::Stays && home && !early {
            state = State::NotHere;
            group = Group::NotHere;
            why = Some("Microsoft has it for the editions above Home only.".to_owned());
        } else if early || (absent && gone.is_some()) {
            state = State::NotHere;
            group = Group::NotHere;
            why = Some(match gone {
                Some(end) => format!("Windows no longer has it from {} on.", version(end)),
                None => format!(
                    "Windows has it as a part of its own from {} on.",
                    version(c.first)
                ),
            });
        } else {
            let needed = match c.flag {
                Flag::Critical => Some("Microsoft calls it critical to Windows."),
                Flag::Stays => Some("It protects PCs, and can't be uninstalled once it is there."),
                _ if states.contains(&Some(PERMANENT)) => {
                    Some("Windows marks it as permanent: it can't be removed.")
                }
                _ => None,
            };
            if let (false, Some(end), Some(said)) = (told, gone, &mut why) {
                said.push_str(&format!(
                    " Microsoft's list has it for Windows before {}.",
                    version(end)
                ));
            }
            if let Some(needed) = needed {
                group = Group::Needed;
                why = Some(match why {
                    Some(why) => format!("{needed} {why}"),
                    None => needed.to_owned(),
                });
            }
        }
        Some(Item {
            id: c.id.to_owned(),
            name: c.name.to_owned(),
            kind: Kind::Capability,
            group,
            state,
            what: Some(c.what),
            why,
            icon: c.icon,
            needs: (!c.needs.is_empty()).then(|| {
                let shown = |id: &&str| capabilities().iter().find(|o| o.id == *id);
                let names = c.needs.iter().filter_map(shown).map(|o| o.name);
                names.collect::<Vec<_>>().join(" and ")
            }),
        })
    }
}

/// The components, sorted by group and name.
#[derive(Clone, Debug, PartialEq)]
pub struct Components {
    pub items: Vec<Item>,
    pub build: u32,
    /// Why there are no features, or why the capabilities' states aren't known.
    pub no_features: Option<Why>,
    pub no_packages: Option<Why>,
    /// Windows waits for a restart: what was turned on or off may still show as before.
    pub restart: bool,
}

impl Components {
    pub fn new(found: Found) -> Components {
        let build = found.build;
        let mut out = Components {
            items: Vec::new(),
            build,
            no_features: found.features.as_ref().err().copied(),
            no_packages: None,
            restart: found.restart,
        };
        let mut seen = HashSet::new();
        for f in found.features.unwrap_or_default() {
            let name = f.name.trim();
            if !name.is_empty() && seen.insert(name.to_owned()) {
                out.items.push(Item::of_feature(f));
            }
        }
        if out.items.is_empty() && out.no_features.is_none() {
            out.no_features = Some(Why::Empty);
        }
        if build == 0 {
            out.no_packages = Some(Why::NoVersion);
        } else if build >= FIRST_WITH_CAPABILITIES {
            out.no_packages = found.packages.as_ref().err().copied();
            let packages = found.packages.as_deref().map_err(|why| *why);
            let edition = found.edition.unwrap_or_default().to_ascii_lowercase();
            let home = edition.starts_with("core");
            let own = capabilities().iter();
            out.items
                .extend(own.filter_map(|c| Item::of_capability(c, build, home, packages)));
            let all = packages.unwrap_or_default();
            for name in all.iter().map(|p| short(&p.name)) {
                if on_demand(name) && !listed(name) && seen.insert(name.to_ascii_lowercase()) {
                    out.items.extend(Item::of_unlisted(name, all));
                }
            }
        }
        out.items
            .sort_by_cached_key(|i| (i.group, i.name.to_lowercase(), i.id.clone()));
        out
    }
}

#[cfg(test)]
mod tests;
