//! Debloat > Apps (#30): the Store apps (AppX, MSIX) installed for this account, sorted into the
//! groups of docs/debloat.md. The app's win32/apps.rs reads what Windows says of each package;
//! everything here works on those plain values, so tests use made-up ones.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

/// How a package is signed, as far as sorting needs it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Signed {
    /// By Windows itself: a part of the system.
    System,
    /// By the Store, a developer or a company, or Windows doesn't say (before Windows 10 1607).
    #[default]
    Other,
}

/// What a package is, beside an app of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Part {
    #[default]
    App,
    /// A library other packages use (a framework).
    Library,
    /// A language's or a display scale's part of an app (a resource package).
    Resource,
}

/// One package as Windows describes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Package {
    /// `Microsoft.WindowsCalculator`: the same in every language and version.
    pub name: String,
    /// The name with its version, architecture and publisher: this very package.
    pub full_name: String,
    /// The hash of the publisher's certificate name that ends its family name (`8wekyb3d8bbwe`).
    pub publisher_id: String,
    /// The name people see, when Windows has it.
    pub display_name: Option<String>,
    pub publisher: Option<String>,
    pub version: [u16; 4],
    /// When it was installed or last updated: seconds since 1970, and the local day shown.
    pub installed: Option<(i64, String)>,
    pub signed: Signed,
    pub part: Part,
    /// Its folder is inside Windows' own.
    pub in_windows: bool,
    /// Where it is installed: for its size, never shown.
    pub folder: Option<PathBuf>,
}

/// What Windows gave: its packages, and how many more it has that couldn't be read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub packages: Vec<Package>,
    pub unread: usize,
    /// Whose they are and who is signed in to this desktop, when they aren't the same.
    pub account: Option<(String, String)>,
}

impl From<Vec<Package>> for Found {
    fn from(packages: Vec<Package>) -> Found {
        Found {
            packages,
            ..Found::default()
        }
    }
}

/// Why there is no list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoList {
    /// This Windows has no Store apps (Windows 7).
    NoStore,
    /// Windows refused or failed: its words and code, for the log.
    Failed(String),
}

/// The page's groups, in the order shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    Windows,
    Microsoft,
    Games,
    Promoted,
    Maker,
    Codecs,
    Other,
    Needed,
}

impl Group {
    pub const ALL: [Group; 8] = [
        Group::Windows,
        Group::Microsoft,
        Group::Games,
        Group::Promoted,
        Group::Maker,
        Group::Codecs,
        Group::Other,
        Group::Needed,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Group::Windows => "Windows' own apps",
            Group::Microsoft => "Other Microsoft apps",
            Group::Games => "Games",
            Group::Promoted => "Promoted apps",
            Group::Maker => "The PC maker's apps",
            Group::Codecs => "Codecs for pictures and video",
            Group::Other => "Other apps",
            Group::Needed => "Needed by Windows, never removed here",
        }
    }

    fn from_id(id: &str) -> Option<Group> {
        Some(match id {
            "windows" => Group::Windows,
            "microsoft" => Group::Microsoft,
            "games" => Group::Games,
            "promoted" => Group::Promoted,
            "maker" => Group::Maker,
            "codecs" => Group::Codecs,
            "needed" => Group::Needed,
            _ => return None,
        })
    }
}

/// The groups' names, one per line (its head says how it is written).
const TABLE: &str = include_str!("../data/store-apps.tsv");

/// A line of the table: a package name in lower case, open at its start or end or both.
struct Rule {
    group: Group,
    text: String,
    open_start: bool,
    open_end: bool,
}

impl Rule {
    fn fits(&self, name: &str) -> bool {
        match (self.open_start, self.open_end) {
            (false, false) => name == self.text,
            (false, true) => name.starts_with(&self.text),
            (true, false) => name.ends_with(&self.text),
            (true, true) => name.contains(&self.text),
        }
    }
}

/// The table's rules; a line that can't be read is an error naming it (a test reads them all).
fn parse(table: &str) -> Result<Vec<Rule>, String> {
    table
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|line| {
            let (group, name) = line.split_once('\t').ok_or(line)?;
            let text = name.trim_matches('*').to_ascii_lowercase();
            if text.is_empty() || text.contains('*') {
                return Err(line.to_owned());
            }
            Ok(Rule {
                group: Group::from_id(group).ok_or(line)?,
                text,
                open_start: name.starts_with('*'),
                open_end: name.ends_with('*'),
            })
        })
        .collect()
}

fn rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| parse(TABLE).expect("the bundled table is read by a test"))
}

/// Microsoft's publisher ids: its Store apps', and Windows' own parts'.
const MICROSOFT: [&str; 2] = ["8wekyb3d8bbwe", "cw5n1h2txyewy"];

/// The group `p` is shown in; none for a library or a resource part, which the page only counts.
pub fn group(p: &Package) -> Option<Group> {
    if p.part != Part::App {
        return None;
    }
    if p.signed == Signed::System || p.in_windows {
        return Some(Group::Needed);
    }
    let name = p.name.to_ascii_lowercase();
    if let Some(rule) = rules().iter().find(|r| r.fits(&name)) {
        return Some(rule.group);
    }
    let microsoft = MICROSOFT
        .iter()
        .any(|id| p.publisher_id.eq_ignore_ascii_case(id));
    Some(if microsoft {
        Group::Microsoft
    } else {
        Group::Other
    })
}

/// An app's size on the disk, which is measured after the list is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    #[default]
    Measuring,
    Bytes(u64),
    /// Only the app's entry in Windows is in its folder, of so many bytes: the program itself is
    /// installed elsewhere (Microsoft Edge's).
    Entry(u64),
    /// Its folder couldn't be read, or measuring took too long.
    Unknown,
}

impl Size {
    pub fn bytes(self) -> Option<u64> {
        match self {
            Size::Bytes(n) => Some(n),
            _ => None,
        }
    }
}

/// An app as the page lists it.
#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub package: Package,
    pub group: Group,
}

impl App {
    /// The name people see, else the package's.
    pub fn name(&self) -> &str {
        shown(&self.package.display_name).unwrap_or(&self.package.name)
    }

    /// Who made it, when Windows says.
    pub fn publisher(&self) -> Option<&str> {
        shown(&self.package.publisher)
    }

    /// "11.2411.1.0".
    pub fn version(&self) -> String {
        self.package.version.map(|n| n.to_string()).join(".")
    }

    /// Whether the search text `words` finds it: each word is in its name, publisher or package
    /// name, in any letter case.
    pub fn found(&self, words: &str) -> bool {
        let all = format!(
            "{}\n{}\n{}",
            self.name(),
            self.publisher().unwrap_or_default(),
            self.package.name
        )
        .to_lowercase();
        words
            .to_lowercase()
            .split_whitespace()
            .all(|w| all.contains(w))
    }
}

/// A name fit to show: not empty, and not the reference to a text (`ms-resource:...`) Windows
/// hands back when it can't find the text.
fn shown(name: &Option<String>) -> Option<&str> {
    name.as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty() && !n.starts_with("ms-resource:") && !n.starts_with("@{"))
}

/// The apps of this account, and what isn't listed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Apps {
    pub apps: Vec<App>,
    /// Libraries and language parts: counted, not listed.
    pub parts: usize,
    /// Packages Windows has but couldn't be read: said, or the list would seem whole.
    pub unread: usize,
    /// Whose they are and who is signed in to this desktop, when they aren't the same.
    pub account: Option<(String, String)>,
}

impl Apps {
    /// The packages sorted into their groups; in a group by name, whatever its letter case.
    pub fn new(found: impl Into<Found>) -> Apps {
        let found = found.into();
        let mut out = Apps {
            unread: found.unread,
            account: found.account,
            ..Apps::default()
        };
        for package in found.packages {
            match group(&package) {
                Some(group) => out.apps.push(App { package, group }),
                None => out.parts += 1,
            }
        }
        out.apps.sort_by_cached_key(|a| {
            (
                a.group,
                a.name().to_lowercase(),
                a.package.full_name.clone(),
            )
        });
        out
    }
}

/// How many apps, and their sizes together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Total {
    pub apps: usize,
    pub bytes: u64,
    /// Apps whose size is still being measured, and those it isn't (wholly) known of.
    pub measuring: usize,
    pub unknown: usize,
}

impl Total {
    pub fn add(&mut self, size: Size) {
        self.apps += 1;
        match size {
            Size::Bytes(n) => self.bytes = self.bytes.saturating_add(n),
            Size::Measuring => self.measuring += 1,
            Size::Entry(n) => {
                self.bytes = self.bytes.saturating_add(n);
                self.unknown += 1;
            }
            Size::Unknown => self.unknown += 1,
        }
    }
}

/// Each group's total over `apps` (their place in the list, with their sizes).
pub fn totals<'a>(apps: impl Iterator<Item = (&'a App, Size)>) -> HashMap<Group, Total> {
    let mut out: HashMap<Group, Total> = HashMap::new();
    for (app, size) in apps {
        out.entry(app.group).or_default().add(size);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(name: &str) -> Package {
        Package {
            name: name.into(),
            full_name: format!("{name}_1.0.0.0_x64__abc"),
            publisher_id: "abc".into(),
            ..Package::default()
        }
    }

    fn group_of(name: &str) -> Group {
        group(&package(name)).expect("an app")
    }

    #[test]
    fn the_table_is_read_whole_and_names_nothing_twice() {
        let rules = parse(TABLE).unwrap_or_else(|line| panic!("can't read {line:?}"));
        let lines = TABLE.lines().filter(|l| !l.starts_with('#')).count();
        assert_eq!(rules.len(), lines);
        let mut seen = std::collections::HashSet::new();
        for r in &rules {
            assert!(
                seen.insert((&r.text, r.open_start, r.open_end)),
                "{} twice",
                r.text
            );
        }
        for g in Group::ALL.into_iter().filter(|g| *g != Group::Other) {
            assert!(rules.iter().any(|r| r.group == g), "no name in {g:?}");
        }
        for bad in ["nothing\tA.B", "games", "games\t*", "games\tA*B"] {
            assert!(parse(bad).is_err(), "{bad:?} is taken");
        }
    }

    #[test]
    fn no_exact_name_is_caught_by_an_earlier_line_of_another_group() {
        let rules = parse(TABLE).expect("read above");
        for r in rules.iter().filter(|r| !r.open_start && !r.open_end) {
            let first = rules.iter().find(|x| x.fits(&r.text)).expect("itself");
            assert_eq!(first.group, r.group, "{}", r.text);
        }
    }

    #[test]
    fn each_group_gets_its_apps() {
        for (name, want) in [
            ("Microsoft.WindowsCalculator", Group::Windows),
            ("microsoft.windowscommunicationsapps", Group::Windows),
            ("Microsoft.BingWeather", Group::Microsoft),
            ("7EE7776C.LinkedInforWindows", Group::Microsoft),
            ("Microsoft.XboxGamingOverlay", Group::Games),
            ("king.com.CandyCrushFriends", Group::Games),
            ("SpotifyAB.SpotifyMusic", Group::Promoted),
            ("AD2F1837.HPEasyClean", Group::Maker),
            ("Microsoft.HEVCVideoExtension", Group::Codecs),
            ("Microsoft.HEVCVideoExtensions", Group::Codecs),
            ("Somebody.TheirApp", Group::Other),
            ("Microsoft.WindowsStore", Group::Needed),
            ("Microsoft.SecHealthUI", Group::Needed),
        ] {
            assert_eq!(group_of(name), want, "{name}");
        }
    }

    #[test]
    fn a_name_that_only_looks_alike_is_not_the_app() {
        assert_eq!(group_of("Microsoft.WindowsStoreFront"), Group::Other);
        assert_eq!(group_of("Fake.Microsoft.WindowsCalculator"), Group::Other);
    }

    #[test]
    fn microsofts_other_apps_are_told_by_the_publisher() {
        let mut p = package("Microsoft.SomethingNew");
        assert_eq!(
            group(&p),
            Some(Group::Other),
            "its name alone proves nothing"
        );
        p.publisher_id = "8wekyb3d8bbwe".into();
        assert_eq!(group(&p), Some(Group::Microsoft));
    }

    #[test]
    fn parts_of_windows_are_needed_whatever_their_name() {
        for name in ["Microsoft.WindowsCalculator", "king.com.CandyCrushSaga"] {
            let mut p = package(name);
            p.signed = Signed::System;
            assert_eq!(group(&p), Some(Group::Needed), "signed: {name}");
            let mut p = package(name);
            p.in_windows = true;
            assert_eq!(group(&p), Some(Group::Needed), "in Windows' folder: {name}");
        }
    }

    /// The names on Microsoft's page about finding the Windows App SDK's runtime: apps built with
    /// it don't start without them, and they aren't marked as libraries.
    #[test]
    fn the_runtime_of_other_apps_is_needed_in_both_its_spellings() {
        for name in [
            "MicrosoftCorporationII.WindowsAppRuntime.Main.1.0",
            "Microsoft.WindowsAppRuntime.Singleton",
            "Microsoft.WinAppRuntime.DDLM.0.318.928.0-x6",
            "MicrosoftCorporationII.WinAppRuntime.Main.1.5",
        ] {
            let mut p = package(name);
            p.publisher_id = "8wekyb3d8bbwe".into();
            assert_eq!(group(&p), Some(Group::Needed), "{name}");
        }
    }

    #[test]
    fn libraries_and_language_parts_are_counted_not_listed() {
        let mut library = package("Microsoft.VCLibs.140.00");
        library.part = Part::Library;
        let mut language = package("Microsoft.WindowsCalculator");
        language.part = Part::Resource;
        // Also when Windows signed it.
        language.signed = Signed::System;
        let all = Apps::new(vec![library, package("A.B"), language]);
        assert_eq!((all.apps.len(), all.parts), (1, 2));
    }

    #[test]
    fn apps_come_by_group_then_by_name_in_any_case() {
        let named = |name: &str, shown: &str| Package {
            display_name: Some(shown.into()),
            ..package(name)
        };
        let all = Apps::new(vec![
            named("X.1", "zebra"),
            named("X.2", "Apple"),
            named("X.3", "banana"),
            named("Microsoft.WindowsStore", "A store"),
            named("Microsoft.Paint", "Paint"),
        ]);
        let names: Vec<&str> = all.apps.iter().map(App::name).collect();
        assert_eq!(names, ["Paint", "Apple", "banana", "zebra", "A store"]);
    }

    #[test]
    fn a_name_windows_couldnt_find_gives_way_to_the_packages() {
        for bad in [
            "",
            "  ",
            "ms-resource:AppName",
            "@{Some.App?ms-resource://x/y}",
        ] {
            let app = App {
                package: Package {
                    display_name: Some(bad.into()),
                    publisher: Some(bad.into()),
                    ..package("Some.App")
                },
                group: Group::Other,
            };
            assert_eq!((app.name(), app.publisher()), ("Some.App", None), "{bad:?}");
        }
    }

    #[test]
    fn a_search_finds_every_word_in_any_case_and_order() {
        let app = App {
            package: Package {
                display_name: Some("Photo Éditeur".into()),
                publisher: Some("Lumen Works".into()),
                ..package("Lumen.PhotoEdit")
            },
            group: Group::Other,
        };
        for words in [
            "",
            " ",
            "photo",
            "ÉDITEUR lumen",
            "works photo",
            "lumen.photoedit",
        ] {
            assert!(app.found(words), "{words:?}");
        }
        for words in ["video", "photo video"] {
            assert!(!app.found(words), "{words:?}");
        }
    }

    #[test]
    fn totals_add_what_is_known_and_count_the_rest() {
        let all = Apps::new(vec![
            package("A.A"),
            package("A.B"),
            package("A.C"),
            package("Microsoft.Paint"),
        ]);
        let sizes = [
            Size::Bytes(10),
            Size::Bytes(u64::MAX),
            Size::Measuring,
            Size::Unknown,
        ];
        let t = totals(all.apps.iter().zip(sizes));
        assert_eq!(
            t[&Group::Windows],
            Total {
                apps: 1,
                bytes: 10,
                ..Total::default()
            }
        );
        assert_eq!(
            t[&Group::Other],
            Total {
                apps: 3,
                bytes: u64::MAX,
                measuring: 1,
                unknown: 1
            }
        );
    }
}
