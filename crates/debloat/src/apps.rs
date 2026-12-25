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
    /// By the Store, a developer or a company, or not at all.
    Other,
    /// Windows didn't say (it can't before Windows 10 1607): it may be a part of the system.
    #[default]
    Unread,
}

/// Where a package's files are, as far as Windows' own folder is concerned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Place {
    /// Inside Windows' own folder.
    Windows,
    Elsewhere,
    /// Its folder couldn't be read: it may be inside Windows' own.
    #[default]
    Unread,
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
    /// Something added to an app, installed beside it (an optional package).
    Addition,
}

/// Whether other packages of the account add to this one ([`Part::Addition`]) or run on it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Additions {
    None,
    Some,
    /// Windows didn't say.
    #[default]
    Unread,
}

/// Whether an app is a Linux system (WSL), with that system's whole disk in its own data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Linux {
    No,
    Yes,
    /// Windows' notes of them, or the app's own data, couldn't be read.
    #[default]
    Unread,
}

/// Where the program a package starts is. One that is elsewhere has a setup of its own, and stays when
/// the package goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Program {
    /// In the package, or it has none (a web app, a codec).
    Here,
    /// Not in the package, which is only the app's entry in Windows.
    Elsewhere,
    /// What the package starts, or whether that is there, couldn't be read.
    #[default]
    Unread,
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
    /// Whether it came from the Microsoft Store; none when Windows couldn't say.
    pub from_store: Option<bool>,
    pub part: Part,
    pub additions: Additions,
    pub linux: Linux,
    pub program: Program,
    pub place: Place,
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
    /// Its apps hold a whole system with the person's files, and why they stay.
    system: Option<Keep>,
    /// The publisher ids it counts from; none given: any.
    by: Vec<&'static str>,
}

impl Rule {
    fn fits(&self, name: &str, publisher_id: &str) -> bool {
        self.fits_name(name)
            && (self.by.is_empty() || self.by.iter().any(|b| b.eq_ignore_ascii_case(publisher_id)))
    }

    fn fits_name(&self, name: &str) -> bool {
        match (self.open_start, self.open_end) {
            (false, false) => name == self.text,
            (false, true) => name.starts_with(&self.text),
            (true, false) => name.ends_with(&self.text),
            (true, true) => name.contains(&self.text),
        }
    }
}

/// The table's rules; a line that can't be read is an error naming it (a test reads them all).
fn parse(table: &'static str) -> Result<Vec<Rule>, String> {
    table
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .map(|line| {
            let (group, rest) = line.split_once('\t').ok_or(line)?;
            let (name, by) = match rest.split_once('\t') {
                Some((name, by)) => (name, Some(by)),
                None => (rest, None),
            };
            let text = name.trim_matches('*').to_ascii_lowercase();
            // A publisher id is 13 letters and digits.
            let id = |b: &str| b.len() == 13 && b.chars().all(|c| c.is_ascii_alphanumeric());
            if text.is_empty() || text.contains('*') || by.is_some_and(|b| !id(b)) {
                return Err(line.to_owned());
            }
            let microsoft = ["microsoft", "msteams"].iter().any(|m| text.starts_with(m));
            let system = match group {
                "linux" => Some(Keep::Linux),
                "android" => Some(Keep::Android),
                _ => None,
            };
            let group = match system {
                Some(_) => Group::Other,
                None => Group::from_id(group).ok_or(line)?,
            };
            Ok(Rule {
                group,
                text,
                open_start: name.starts_with('*'),
                open_end: name.ends_with('*'),
                system,
                by: match by {
                    // Kept whoever made it: an id we don't know makes nothing removable.
                    _ if group == Group::Needed || system.is_some() => Vec::new(),
                    Some(by) => vec![by],
                    None if microsoft && !name.starts_with('*') => MICROSOFT.to_vec(),
                    None => Vec::new(),
                },
            })
        })
        .collect()
}

fn rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| parse(TABLE).expect("the bundled table is read by a test"))
}

/// The publisher id of Windows' own parts.
const WINDOWS_PARTS: &str = "cw5n1h2txyewy";

/// Microsoft's publisher ids: its Store apps', and Windows' own parts'.
const MICROSOFT: [&str; 2] = ["8wekyb3d8bbwe", WINDOWS_PARTS];

fn from_microsoft(p: &Package) -> bool {
    (MICROSOFT.iter()).any(|id| p.publisher_id.eq_ignore_ascii_case(id))
}

/// The table's line for `p`.
fn rule(p: &Package) -> Option<&'static Rule> {
    let name = p.name.to_ascii_lowercase();
    rules().iter().find(|r| r.fits(&name, &p.publisher_id))
}

/// Where what the person made in an app is, as far as is publicly known. None of it is measured by
/// us yet: where sources differ, or a version is known to have kept it in the app, it is
/// [`Kept::InTheApp`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    /// Only in the app, or possibly so: it is deleted with it.
    InTheApp,
    /// In an account the app doesn't work without: what isn't there yet is lost.
    Account,
    /// In files outside the app, usually here: they stay.
    Files(&'static str),
    /// The app shows things or does one job, and keeps its settings only.
    Nothing,
    /// It lets the PC open a kind of picture, video or sound: the files stay, and may no longer open.
    Opens,
}

/// What the person may have made in an app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Work {
    /// "your notes"; empty for [`Kept::Nothing`] and [`Kept::Opens`].
    pub what: &'static str,
    pub kept: Kept,
}

/// What is known of the apps of the table, by package name. An app that isn't here is one nobody has
/// looked up: [`App::made`] says nothing of it, and the page asks for each of those by itself.
#[rustfmt::skip]
const WORK: [(&str, &str, Kept); 37] = [
    ("Clipchamp.Clipchamp", "your video projects", Kept::InTheApp),
    ("Microsoft.Messaging", "your messages", Kept::InTheApp),
    // Its journals are files in Documents by some descriptions; not all agree.
    ("Microsoft.MicrosoftJournal", "your journals", Kept::InTheApp),
    ("Microsoft.MicrosoftSolitaireCollection", "your progress and statistics", Kept::InTheApp),
    ("Microsoft.MicrosoftStickyNotes", "your notes", Kept::InTheApp),
    ("Microsoft.MinecraftUWP", "your worlds", Kept::InTheApp),
    // Paint 3D: its projects are in its own data by most descriptions, in Documents by one.
    ("Microsoft.MSPaint", "your Paint 3D projects", Kept::InTheApp),
    ("Microsoft.People", "contacts you added on this PC", Kept::InTheApp),
    ("Microsoft.RemoteDesktop", "your saved connections", Kept::InTheApp),
    // Saved by itself only in newer versions.
    ("Microsoft.ScreenSketch", "screenshots you haven't saved in a file", Kept::InTheApp),
    ("Microsoft.SkypeApp", "your messages", Kept::InTheApp),
    ("Microsoft.Windows.Photos", "your albums and video projects", Kept::InTheApp),
    ("Microsoft.WindowsAlarms", "your alarms and timers", Kept::InTheApp),
    // Mail of an account that keeps none on its server (POP), and drafts.
    ("Microsoft.WindowsCommunicationsApps", "mail and appointments that are only on this PC", Kept::InTheApp),
    ("Microsoft.WindowsMaps", "your saved places", Kept::InTheApp),
    ("Microsoft.WindowsNotepad", "texts in its tabs that aren't saved in a file", Kept::InTheApp),
    // Its first versions kept the recordings in the app, later ones in Documents.
    ("Microsoft.WindowsSoundRecorder", "your recordings", Kept::InTheApp),
    ("Microsoft.WindowsTerminal", "your profiles and settings", Kept::InTheApp),
    ("Microsoft.ZuneMusic", "your playlists", Kept::InTheApp),
    ("Microsoft.Office.OneNote", "your notebooks", Kept::Account),
    ("Microsoft.PowerAutomateDesktop", "your flows", Kept::Account),
    ("Microsoft.Todos", "your lists and tasks", Kept::Account),
    ("Microsoft.Whiteboard", "your boards", Kept::Account),
    ("Microsoft.Paint", "your pictures", Kept::Files("Pictures")),
    ("Microsoft.WindowsCamera", "your photos and videos", Kept::Files("Pictures > Camera Roll")),
    ("Microsoft.XboxGamingOverlay", "your recordings and screenshots", Kept::Files("Videos > Captures")),
    ("Microsoft.BingNews", "", Kept::Nothing),
    ("Microsoft.BingWeather", "", Kept::Nothing),
    ("Microsoft.GetHelp", "", Kept::Nothing),
    ("Microsoft.Getstarted", "", Kept::Nothing),
    ("Microsoft.Microsoft3DViewer", "", Kept::Nothing),
    ("Microsoft.NetworkSpeedTest", "", Kept::Nothing),
    ("Microsoft.WindowsCalculator", "", Kept::Nothing),
    ("Microsoft.XboxGameOverlay", "", Kept::Nothing),
    ("Microsoft.XboxSpeechToTextOverlay", "", Kept::Nothing),
    ("MicrosoftCorporationII.QuickAssist", "", Kept::Nothing),
    ("MicrosoftWindows.Client.WebExperience", "", Kept::Nothing),
];

/// How it is known that an app isn't in the Microsoft Store any more.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeftStore {
    /// Microsoft says so.
    Told,
    /// It wasn't offered there when we looked: 25 December 2026, in the Store of the US.
    Seen,
}

/// Apps that came from the Microsoft Store and aren't there any more (read 2026-12-25). One that is
/// removed can't be installed again. The list goes stale by itself: of every other app the question only
/// says that the Store may have it.
const LEFT_THE_STORE: [(&str, LeftStore); 20] = [
    // https://learn.microsoft.com/windows/whats-new/deprecated-features and .../removed-features:
    // "removed from the Microsoft Store" in July 2024 (3D Builder), on 4 November 2024 (Paint 3D) and
    // on 1 July 2026 (3D Viewer); Print 3D is no longer available there. Maps "was removed in July 2025":
    // .../deprecated-features-resources.
    ("Microsoft.3DBuilder", LeftStore::Told),
    ("Microsoft.Microsoft3DViewer", LeftStore::Told),
    ("Microsoft.MSPaint", LeftStore::Told),
    ("Microsoft.Print3D", LeftStore::Told),
    ("Microsoft.WindowsMaps", LeftStore::Told),
    // https://learn.microsoft.com/previous-versions/remote-desktop-client/overview
    ("Microsoft.RemoteDesktop", LeftStore::Told),
    // Mail and Calendar, "by the end of 2024": the Outlook blog of techcommunity.microsoft.com,
    // "Keeping our Outlook Personal Email Users Safe". The Store's catalogue still offered it when we
    // looked: careful all the same.
    ("Microsoft.WindowsCommunicationsApps", LeftStore::Told),
    // The rest: not offered in the Store when we looked, 25 December 2026 (US). The source is
    // the Store's catalogue, which gives no way to get them. Their pages there (apps.microsoft.com) say
    // the same, but for five that couldn't be read that day, where the catalogue is the only source:
    // Skype, Whiteboard, Xbox Console Companion, Xbox Game Bar Plugin and HEVC.
    // Cortana.
    ("Microsoft.549981C3F5F10", LeftStore::Seen),
    // MSN Sports.
    ("Microsoft.BingSports", LeftStore::Seen),
    // Tips.
    ("Microsoft.Getstarted", LeftStore::Seen),
    // The one from the device's maker. The one that is sold has an "s" at its end.
    ("Microsoft.HEVCVideoExtension", LeftStore::Seen),
    ("Microsoft.NetworkSpeedTest", LeftStore::Seen),
    // OneNote for Windows 10.
    ("Microsoft.Office.OneNote", LeftStore::Seen),
    ("Microsoft.Office.Sway", LeftStore::Seen),
    // Mobile Plans.
    ("Microsoft.OneConnect", LeftStore::Seen),
    ("Microsoft.People", LeftStore::Seen),
    ("Microsoft.SkypeApp", LeftStore::Seen),
    ("Microsoft.Whiteboard", LeftStore::Seen),
    // Xbox Console Companion.
    ("Microsoft.XboxApp", LeftStore::Seen),
    // Xbox Game Bar Plugin.
    ("Microsoft.XboxGameOverlay", LeftStore::Seen),
];

/// Skype's publisher id: its own, not Microsoft's.
const SKYPE: &str = "kzf8qxf38zg5c";

/// Whether the app of this package name and publisher id left the Microsoft Store, and how that is
/// known. Somebody else's app that only has the name didn't.
pub fn left_store(name: &str, publisher_id: &str) -> Option<LeftStore> {
    let mut all = LEFT_THE_STORE.iter();
    let (listed, how) = all.find(|(n, _)| n.eq_ignore_ascii_case(name))?;
    let theirs = match *listed {
        "Microsoft.SkypeApp" => publisher_id.eq_ignore_ascii_case(SKYPE),
        _ => (MICROSOFT.iter()).any(|id| publisher_id.eq_ignore_ascii_case(id)),
    };
    theirs.then_some(*how)
}

/// Microsoft Edge's packages: only its entry in Windows, the browser itself is installed elsewhere.
const EDGE: [&str; 2] = ["Microsoft.MicrosoftEdge", "Microsoft.MicrosoftEdge.Stable"];

/// The group `p` is shown in; none for a library or a resource part, which the page only counts.
pub fn group(p: &Package) -> Option<Group> {
    if matches!(p.part, Part::Library | Part::Resource) {
        return None;
    }
    // An app's addition isn't an app to choose; what removing it does isn't known.
    if p.part == Part::Addition || p.signed == Signed::System || p.place == Place::Windows {
        return Some(Group::Needed);
    }
    if let Some(rule) = rule(p) {
        return Some(rule.group);
    }
    // A part of Windows nobody has looked up yet, such as a new one: it stays.
    if p.publisher_id.eq_ignore_ascii_case(WINDOWS_PARTS) {
        return Some(Group::Needed);
    }
    Some(if from_microsoft(p) {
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

/// Why an app is never offered for removal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// Windows or other apps rely on it.
    Needed,
    /// Who signed it, or where it is, couldn't be read: it may be a part of Windows.
    Unread,
    /// Other packages add to it or run on it, or whether any does couldn't be read: what becomes of
    /// them when it goes isn't known.
    Additions,
    /// It holds a Linux system: every file in it would be deleted.
    Linux,
    /// It is Windows Subsystem for Android: every Android app and its files would be deleted.
    Android,
    /// It may be one.
    MaybeLinux,
    /// It is Microsoft Edge, which isn't removed by removing its package.
    Edge,
    /// It is only its entry in Windows: "removed" would be said of a program that stays.
    Entry,
}

impl Keep {
    pub fn why(self) -> &'static str {
        match self {
            Keep::Needed => "Windows or other apps rely on it.",
            Keep::Unread => {
                "Windows didn't say enough about it: it may be a part of Windows, or only the entry of a \
                 program installed elsewhere, so it stays."
            }
            Keep::Linux => {
                "It holds a system of its own, such as Linux: removing it here would delete every \
                 file in that, so it stays."
            }
            Keep::Android => {
                "It is Windows Subsystem for Android: removing it here would delete your Android \
                 apps with everything in them, so it stays."
            }
            Keep::MaybeLinux => {
                "It may be a Linux system with your files in it: Windows' notes of them couldn't be \
                 read, so it stays."
            }
            Keep::Edge => {
                "This is only Edge's entry in Windows; the browser is installed elsewhere. \
                 Mister Cleaner can't remove Edge yet."
            }
            Keep::Entry => {
                "This is only its entry in Windows; the program is installed elsewhere, and would \
                 stay. Uninstall the program itself, and its entry goes with it."
            }
            Keep::Additions => {
                "Other packages may add to it or run on it, and what becomes of them isn't known."
            }
        }
    }
}

impl App {
    /// Whether it may be offered for removal.
    pub fn removable(&self) -> Result<(), Keep> {
        let p = &self.package;
        // Sorted again from what Windows said: a group set elsewhere proves nothing.
        if self.group == Group::Needed || group(p).is_none_or(|g| g == Group::Needed) {
            return Err(Keep::Needed);
        }
        if (EDGE.iter()).any(|e| p.name.eq_ignore_ascii_case(e)) {
            return Err(Keep::Edge);
        }
        if p.signed == Signed::Unread || p.place == Place::Unread {
            return Err(Keep::Unread);
        }
        if let Some(why) = rule(p).and_then(|r| r.system) {
            return Err(why);
        }
        if p.linux == Linux::Yes {
            return Err(Keep::Linux);
        }
        // No Linux system is Microsoft's own app.
        if p.linux == Linux::Unread && !from_microsoft(p) {
            return Err(Keep::MaybeLinux);
        }
        if p.additions != Additions::None {
            return Err(Keep::Additions);
        }
        match p.program {
            Program::Here => {}
            Program::Elsewhere => return Err(Keep::Entry),
            Program::Unread => return Err(Keep::Unread),
        }
        Ok(())
    }

    /// The name people see, else the package's.
    pub fn name(&self) -> &str {
        shown(&self.package.display_name).unwrap_or(&self.package.name)
    }

    /// Whether the Microsoft Store may have it again: it came from there, and isn't known to have left.
    pub fn in_store(&self) -> bool {
        self.package.from_store == Some(true) && self.left_store().is_none()
    }

    /// How it is known that the Microsoft Store doesn't have it any more; none when it isn't.
    pub fn left_store(&self) -> Option<LeftStore> {
        left_store(&self.package.name, &self.package.publisher_id)
    }

    /// What the person may have made in it; none when nobody has looked it up.
    pub fn made(&self) -> Option<Work> {
        let p = &self.package;
        let rule = rule(p)?;
        // By its maker too: the names of the table's own lines prove nothing alone.
        let named = |(name, ..): &&(&str, &str, Kept)| p.name.eq_ignore_ascii_case(name);
        if let Some(&(_, what, kept)) = WORK.iter().find(named).filter(|_| !rule.by.is_empty()) {
            return Some(Work { what, kept });
        }
        match rule.group {
            // The Xbox app and its helpers stand among the games, and are none.
            Group::Games if !from_microsoft(p) => Some(Work {
                what: "your progress in the game",
                kept: Kept::InTheApp,
            }),
            Group::Codecs => Some(Work {
                what: "",
                kept: Kept::Opens,
            }),
            _ => None,
        }
    }

    /// What the person made in it that is deleted with it, as the question before says it.
    pub fn work(&self) -> Option<&'static str> {
        let made = self.made().filter(|w| w.kept == Kept::InTheApp)?;
        Some(made.what)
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
            // Microsoft's names count only from Microsoft.
            publisher_id: match name.to_lowercase().starts_with("microsoft") {
                true => "8wekyb3d8bbwe".into(),
                false => "abc".into(),
            },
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
        for bad in [
            "nothing\tA.B",
            "games",
            "games\t*",
            "games\tA*B",
            "games\tA.B\tshort",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} is taken");
        }
    }

    #[test]
    fn no_exact_name_is_caught_by_an_earlier_line_of_another_group() {
        let rules = parse(TABLE).expect("read above");
        for r in rules.iter().filter(|r| !r.open_start && !r.open_end) {
            let first = rules.iter().find(|x| x.fits_name(&r.text)).expect("itself");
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
        // Microsoft's own, but not the Store.
        assert_eq!(group_of("Microsoft.WindowsStoreFront"), Group::Microsoft);
        assert_eq!(group_of("Fake.Microsoft.WindowsCalculator"), Group::Other);
    }

    /// Read whole, from the publisher whose id is `by`.
    fn whole(name: &str, by: &str) -> Package {
        Package {
            publisher_id: by.into(),
            signed: Signed::Other,
            place: Place::Elsewhere,
            additions: Additions::None,
            linux: Linux::No,
            program: Program::Here,
            ..package(name)
        }
    }

    const STORE: &str = "8wekyb3d8bbwe";
    const WINDOWS: &str = "cw5n1h2txyewy";

    /// Anybody can name a package `Microsoft.WindowsCalculator`; only Microsoft's has its
    /// publisher id.
    #[test]
    fn microsofts_names_count_only_from_microsoft() {
        for (name, want) in [
            ("Microsoft.WindowsCalculator", Group::Windows),
            ("Microsoft.BingWeather", Group::Microsoft),
            ("MSTeams", Group::Microsoft),
            ("Microsoft.XboxGamingOverlay", Group::Games),
            ("Microsoft.HEVCVideoExtension", Group::Codecs),
        ] {
            for id in [STORE, WINDOWS] {
                assert_eq!(group(&whole(name, id)), Some(want), "{name} by {id}");
            }
            assert_eq!(group(&whole(name, "abc")), Some(Group::Other), "{name}");
        }
        // Clipchamp has a publisher id of its own.
        let clip = |id: &str| group(&whole("Clipchamp.Clipchamp", id));
        assert_eq!(clip("yxz26nhyzhsrt"), Some(Group::Windows));
        assert_eq!(clip(STORE), Some(Group::Microsoft));
        assert_eq!(clip("abc"), Some(Group::Other));
        // So has Skype, though its name says Microsoft (seen on Windows 10).
        let skype = |id: &str| group(&whole("Microsoft.SkypeApp", id));
        assert_eq!(skype("kzf8qxf38zg5c"), Some(Group::Microsoft));
        assert_eq!(skype("abc"), Some(Group::Other));
        // The names of other makers' apps stand as they are.
        let candy = whole("king.com.CandyCrushSaga", "abc");
        assert_eq!(group(&candy), Some(Group::Games));
    }

    /// An id we don't know never makes something removable: a needed name is kept whoever made it.
    #[test]
    fn a_needed_name_stays_whatever_its_publisher() {
        for name in [
            "Microsoft.WindowsStore",
            "MicrosoftWindows.Client.CBS",
            "Microsoft.WindowsAppRuntime.Singleton",
            // The Linux systems don't start without it.
            "MicrosoftCorporationII.WindowsSubsystemForLinux",
            // Games, sign-ins and widgets of other apps stop working without these.
            "Microsoft.GamingServices",
            "Microsoft.XboxIdentityProvider",
            "Microsoft.Xbox.TCUI",
            "Microsoft.WidgetsPlatformRuntime",
        ] {
            for id in [STORE, WINDOWS, "kzf8qxf38zg5c", "abc", ""] {
                let p = whole(name, id);
                assert_eq!(group(&p), Some(Group::Needed), "{name} by {id:?}");
            }
        }
    }

    /// The systems on Microsoft's own list (github.com/microsoft/WSL, DistributionInfo.json), and
    /// any other that Windows notes as one.
    #[test]
    fn a_linux_system_stays_with_its_files() {
        let may = |p: Package| {
            let group = group(&p).expect("an app");
            App { package: p, group }.removable()
        };
        for (name, id) in [
            ("CanonicalGroupLimited.Ubuntu", "79rhkp1fndgsc"),
            ("CanonicalGroupLimited.Ubuntu22.04LTS", "79rhkp1fndgsc"),
            ("CanonicalGroupLimited.UbuntuonWindows", "79rhkp1fndgsc"),
            ("TheDebianProject.DebianGNULinux", "76v4gfsz19hv4"),
            ("KaliLinux.54290C8133FEE", "ey8k8hqnwqnmg"),
            ("3810OracleAmericaInc.OracleLinux9.5", "dm28ctvqnhe9g"),
            ("46932SUSE.SUSELinuxEnterprise15SP6", "022rs5jcyhyac"),
            ("46932SUSE.openSUSETumbleweed", "022rs5jcyhyac"),
        ] {
            // By its name alone: one never started has no notes yet.
            let p = whole(name, id);
            assert_eq!(group(&p), Some(Group::Other), "{name}");
            assert_eq!(may(p), Err(Keep::Linux), "{name}");
        }
        let with = |name: &str, id: &str, linux: Linux| {
            let mut p = whole(name, id);
            p.linux = linux;
            may(p)
        };
        let app = "Somebody.TheirApp";
        assert_eq!(with(app, "abc", Linux::Yes), Err(Keep::Linux));
        assert_eq!(with(app, "abc", Linux::Unread), Err(Keep::MaybeLinux));
        // None of the systems is Microsoft's: its apps don't wait for the notes.
        let weather = "Microsoft.BingWeather";
        assert_eq!(with(weather, STORE, Linux::Unread), Ok(()));
        assert_eq!(with(weather, STORE, Linux::Yes), Err(Keep::Linux));
    }

    #[test]
    fn an_app_microsoft_took_out_of_the_store_isnt_there() {
        let there = |name: &str, id: &str, from_store: bool| {
            let mut package = whole(name, id);
            package.from_store = Some(from_store);
            let group = group(&package).expect("an app");
            App { package, group }.in_store()
        };
        for (name, _) in LEFT_THE_STORE {
            let by = match name {
                "Microsoft.SkypeApp" => SKYPE,
                _ => STORE,
            };
            assert!(!there(name, by, true), "{name}");
            assert!(!there(&name.to_uppercase(), by, true), "{name}");
            // Somebody else's app that only has the name.
            assert!(there(name, "abc", true), "{name}");
            let named = rules().iter().any(|r| r.fits(&name.to_lowercase(), by));
            assert!(named, "{name} isn't in the table");
        }
        assert!(there("Microsoft.Paint", STORE, true));
        assert!(!there("Microsoft.Paint", STORE, false));
        // Not offered there any more when we looked, whatever Microsoft says of them.
        for name in [
            "Microsoft.549981C3F5F10",
            "Microsoft.BingSports",
            "Microsoft.Getstarted",
            "Microsoft.HEVCVideoExtension",
            "Microsoft.NetworkSpeedTest",
            "Microsoft.Office.OneNote",
            "Microsoft.Office.Sway",
            "Microsoft.OneConnect",
            "Microsoft.People",
            "Microsoft.Whiteboard",
            "Microsoft.XboxApp",
            "Microsoft.XboxGameOverlay",
        ] {
            assert!(!there(name, STORE, true), "{name}");
        }
        assert!(!there("Microsoft.SkypeApp", "kzf8qxf38zg5c", true));
        assert!(there("Microsoft.SkypeApp", "abc", true));
        // The HEVC extension that is sold there, one letter longer.
        assert!(there("Microsoft.HEVCVideoExtensions", STORE, true));
    }

    #[test]
    fn an_app_says_what_the_person_made_in_it() {
        let of = |name: &str, id: &str| {
            let package = whole(name, id);
            let group = group(&package).expect("an app");
            App { package, group }.work()
        };
        assert_eq!(
            of("Microsoft.MicrosoftStickyNotes", STORE),
            Some("your notes")
        );
        assert_eq!(
            of("microsoft.microsoftstickynotes", STORE),
            Some("your notes")
        );
        assert_eq!(of("Microsoft.MicrosoftStickyNotes", "abc"), None);
        assert_eq!(of("Microsoft.BingWeather", STORE), None);
    }

    #[test]
    fn what_is_lost_is_told_from_what_stays() {
        let of = |name: &str, id: &str| {
            let package = whole(name, id);
            let group = group(&package).expect("an app");
            App { package, group }
        };
        let kept = |name: &str, id: &str| of(name, id).made().map(|w| w.kept);
        // Every line of the table again: a kind changes here on purpose, or not at all.
        let (skype, clipchamp) = ("kzf8qxf38zg5c", "yxz26nhyzhsrt");
        let inside = [
            "Microsoft.Messaging",
            "Microsoft.MicrosoftJournal",
            "Microsoft.MicrosoftSolitaireCollection",
            "Microsoft.MicrosoftStickyNotes",
            "Microsoft.MinecraftUWP",
            "Microsoft.MSPaint",
            "Microsoft.People",
            "Microsoft.RemoteDesktop",
            "Microsoft.ScreenSketch",
            "Microsoft.Windows.Photos",
            "Microsoft.WindowsAlarms",
            "Microsoft.WindowsCommunicationsApps",
            "Microsoft.WindowsMaps",
            "Microsoft.WindowsNotepad",
            "Microsoft.WindowsSoundRecorder",
            "Microsoft.WindowsTerminal",
            "Microsoft.ZuneMusic",
        ];
        for name in inside {
            assert_eq!(kept(name, STORE), Some(Kept::InTheApp), "{name}");
        }
        assert_eq!(kept("Microsoft.SkypeApp", skype), Some(Kept::InTheApp));
        assert_eq!(kept("Clipchamp.Clipchamp", clipchamp), Some(Kept::InTheApp));
        let account = [
            "Microsoft.Office.OneNote",
            "Microsoft.PowerAutomateDesktop",
            "Microsoft.Todos",
            "Microsoft.Whiteboard",
        ];
        for name in account {
            assert_eq!(kept(name, STORE), Some(Kept::Account), "{name}");
        }
        for (name, place) in [
            ("Microsoft.Paint", "Pictures"),
            ("Microsoft.WindowsCamera", "Pictures > Camera Roll"),
            ("Microsoft.XboxGamingOverlay", "Videos > Captures"),
        ] {
            assert_eq!(kept(name, STORE), Some(Kept::Files(place)), "{name}");
        }
        let nothing = [
            "Microsoft.BingNews",
            "Microsoft.BingWeather",
            "Microsoft.GetHelp",
            "Microsoft.Getstarted",
            "Microsoft.Microsoft3DViewer",
            "Microsoft.NetworkSpeedTest",
            "Microsoft.WindowsCalculator",
            "Microsoft.XboxGameOverlay",
            "Microsoft.XboxSpeechToTextOverlay",
            "MicrosoftCorporationII.QuickAssist",
            "MicrosoftWindows.Client.WebExperience",
        ];
        for name in nothing {
            assert_eq!(kept(name, STORE), Some(Kept::Nothing), "{name}");
        }
        let checked = inside.len() + 2 + account.len() + 3 + nothing.len();
        assert_eq!(
            checked,
            WORK.len(),
            "a line of the table isn't checked here"
        );
        let codec = kept("Microsoft.HEIFImageExtension", STORE);
        assert_eq!(codec, Some(Kept::Opens));
        // Nobody has looked these up, or their maker isn't the one of the table.
        for (name, id) in [
            ("Microsoft.YourPhone", STORE),
            ("Microsoft.BingTranslator", STORE),
            ("SpotifyAB.SpotifyMusic", "abc"),
            ("Somebody.TheirApp", "abc"),
            ("Clipchamp.Clipchamp", "abc"),
        ] {
            assert_eq!(kept(name, id), None, "{name}");
        }
        // Files that stay, and what an account has, aren't said to be deleted.
        assert_eq!(of("Microsoft.Todos", STORE).work(), None);
        assert_eq!(of("Microsoft.Paint", STORE).work(), None);
        // A name nothing has would never be found.
        for (name, ..) in WORK {
            let ids = [STORE, clipchamp, skype];
            let known = ids.iter().any(|id| of(name, id).made().is_some());
            assert!(known, "{name}");
        }
    }

    /// A game's progress may be nowhere else. The Xbox app and the Game Bar stand among the games, and
    /// have none.
    #[test]
    fn only_a_game_has_progress_to_lose() {
        let of = |name: &str, id: &str| {
            let package = whole(name, id);
            let group = group(&package).expect("an app");
            assert_eq!(group, Group::Games, "{name}");
            App { package, group }
        };
        for name in ["king.com.CandyCrushSaga", "X.NYTCrossword"] {
            assert_eq!(of(name, "abc").work(), Some("your progress in the game"));
        }
        let solitaire = of("Microsoft.MicrosoftSolitaireCollection", STORE);
        assert_eq!(solitaire.work(), Some("your progress and statistics"));
        for name in [
            "Microsoft.GamingApp",
            "Microsoft.XboxApp",
            "Microsoft.XboxGamingOverlay",
        ] {
            let app = of(name, STORE);
            let what = app.made().map(|w| w.what).unwrap_or_default();
            assert!(!what.contains("progress"), "{name}: {what}");
            assert_eq!(app.work(), None, "{name}");
        }
    }

    /// Windows' own publisher id on a name nobody has looked up: a part of Windows, new or rare.
    #[test]
    fn an_unknown_part_of_windows_stays() {
        for name in [
            "WindowsWorkload.Made.Up.1",
            "MicrosoftWindows.Something.New",
        ] {
            let package = whole(name, WINDOWS);
            assert_eq!(group(&package), Some(Group::Needed), "{name}");
            // Also when a group was set elsewhere.
            let group = Group::Microsoft;
            let app = App { package, group };
            assert_eq!(app.removable(), Err(Keep::Needed), "{name}");
        }
        // One of the table with the same id isn't.
        let known = whole("MicrosoftWindows.CrossDevice", WINDOWS);
        assert_eq!(group(&known), Some(Group::Windows));
    }

    /// Its disk holds the person's Android apps and their files.
    #[test]
    fn the_android_system_stays_whoever_built_it() {
        for id in [STORE, "abc"] {
            let package = whole("MicrosoftCorporationII.WindowsSubsystemForAndroid", id);
            let group = group(&package).expect("an app");
            let app = App { package, group };
            assert_eq!(app.removable(), Err(Keep::Android), "{id}");
        }
        assert!(Keep::Android.why().contains("Android"));
    }

    /// Removing its package would leave the browser, and take its entry.
    #[test]
    fn edge_is_never_offered() {
        for name in EDGE {
            let package = whole(name, STORE);
            let group = group(&package).expect("an app");
            assert_eq!(group, Group::Windows);
            assert_eq!(App { package, group }.removable(), Err(Keep::Edge));
        }
    }

    /// The program would stay, and be said to be removed; one that can't be told may be such a one.
    #[test]
    fn a_package_that_is_only_an_entry_is_never_offered() {
        for (program, want) in [
            (Program::Here, Ok(())),
            (Program::Elsewhere, Err(Keep::Entry)),
            (Program::Unread, Err(Keep::Unread)),
        ] {
            for (name, id) in [
                ("Somebody.TheirApp", "abc"),
                ("Microsoft.BingWeather", STORE),
            ] {
                let mut package = whole(name, id);
                package.program = program;
                let group = group(&package).expect("an app");
                assert_eq!(App { package, group }.removable(), want, "{name}");
            }
        }
        assert!(Keep::Entry.why().contains("installed elsewhere"));
    }

    /// What Windows does with an app's additions when it goes isn't known.
    #[test]
    fn an_app_with_additions_and_an_addition_stay() {
        let may = |p: Package| {
            let group = group(&p).expect("shown");
            App { package: p, group }.removable()
        };
        for additions in [Additions::Some, Additions::Unread] {
            let mut p = whole("Somebody.TheirApp", "abc");
            p.additions = additions;
            assert_eq!(may(p), Err(Keep::Additions), "{additions:?}");
        }
        let mut p = whole("Somebody.TheirApp.More", "abc");
        p.part = Part::Addition;
        assert_eq!(may(p), Err(Keep::Needed));
    }

    /// The conditions of the review of #212: what can't be read isn't offered, whatever its name.
    #[test]
    fn only_an_app_read_whole_and_not_needed_may_be_removed() {
        let may = |p: Package| {
            let group = group(&p).expect("an app");
            App { package: p, group }.removable()
        };
        let calculator = || whole("Microsoft.WindowsCalculator", STORE);
        assert_eq!(may(calculator()), Ok(()));
        assert_eq!(may(whole("Somebody.TheirApp", "abc")), Ok(()));
        let mut p = calculator();
        p.signed = Signed::Unread;
        assert_eq!(may(p), Err(Keep::Unread));
        let mut p = calculator();
        p.place = Place::Unread;
        assert_eq!(may(p), Err(Keep::Unread));
        for (signed, place) in [
            (Signed::System, Place::Elsewhere),
            (Signed::Other, Place::Windows),
            (Signed::System, Place::Unread),
        ] {
            let mut p = calculator();
            (p.signed, p.place) = (signed, place);
            assert_eq!(may(p), Err(Keep::Needed), "{signed:?} {place:?}");
        }
        assert_eq!(
            may(whole("Microsoft.WindowsStore", STORE)),
            Err(Keep::Needed)
        );
        // What a reader that says nothing leaves behind.
        assert_eq!(may(package("Some.App")), Err(Keep::Unread));
        // A group set wrongly doesn't make a library or a language part an app.
        for part in [Part::Library, Part::Resource] {
            let mut p = calculator();
            p.part = part;
            let app = App {
                package: p,
                group: Group::Windows,
            };
            assert_eq!(app.removable(), Err(Keep::Needed), "{part:?}");
        }
    }

    #[test]
    fn microsofts_other_apps_are_told_by_the_publisher() {
        let mut p = package("Microsoft.SomethingNew");
        p.publisher_id = "abc".into();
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
            p.place = Place::Windows;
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
