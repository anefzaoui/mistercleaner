//! The ordinary programs that belong on Debloat > Apps though they aren't Store apps (#30):
//! Microsoft Edge and its WebView2 runtime, OneDrive, classic Teams, Office's preinstalled apps.
//!
//! What was read comes in as plain values ([`Facts`]). This says how each program stands and
//! whether it can be removed on this Windows by its own supported way ([`removal`]). It removes
//! nothing: that is described, with its way back. Something that couldn't be read is never said
//! to be missing.

/// Windows 11's first build.
pub const WINDOWS_11: u32 = 22000;
/// Windows 10's first build.
const WINDOWS_10: u32 = 10240;
/// The first builds on which Windows itself lets people in the European Economic Area uninstall
/// Edge: Windows 10 22H2 and Windows 11 23H2.
const EDGE_10: u32 = 19045;
const EDGE_11: u32 = 22631;

/// The European Economic Area by Windows' own numbers for places (GeoID): the European Union with
/// Iceland, Liechtenstein and Norway. From Microsoft's "Table of Geographical Locations".
const EEA: [(u32, &str); 30] = [
    (14, "Austria"),
    (21, "Belgium"),
    (35, "Bulgaria"),
    (59, "Cyprus"),
    (61, "Denmark"),
    (68, "Ireland"),
    (70, "Estonia"),
    (75, "Czechia"),
    (77, "Finland"),
    (84, "France"),
    (94, "Germany"),
    (98, "Greece"),
    (108, "Croatia"),
    (109, "Hungary"),
    (110, "Iceland"),
    (118, "Italy"),
    (140, "Latvia"),
    (141, "Lithuania"),
    (143, "Slovakia"),
    (145, "Liechtenstein"),
    (147, "Luxembourg"),
    (163, "Malta"),
    (176, "Netherlands"),
    (177, "Norway"),
    (191, "Poland"),
    (193, "Portugal"),
    (200, "Romania"),
    (212, "Slovenia"),
    (217, "Spain"),
    (221, "Sweden"),
];

/// Whether a place is in the European Economic Area.
pub fn in_eea(geo: u32) -> bool {
    EEA.iter().any(|(id, _)| *id == geo)
}

/// A program the tab lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Which {
    Edge,
    WebView2,
    OneDrive,
    Teams,
    /// "Teams Machine-Wide Installer": puts classic Teams into each account.
    TeamsInstaller,
    Office,
}

impl Which {
    pub const ALL: [Which; 6] = [
        Which::Edge,
        Which::WebView2,
        Which::OneDrive,
        Which::Teams,
        Which::TeamsInstaller,
        Which::Office,
    ];

    /// The name a row has when no program gives one.
    pub fn label(self) -> &'static str {
        match self {
            Which::Edge => "Microsoft Edge",
            Which::WebView2 => "Microsoft Edge WebView2 Runtime",
            Which::OneDrive => "Microsoft OneDrive",
            Which::Teams => "Microsoft Teams (classic)",
            Which::TeamsInstaller => "Teams Machine-Wide Installer",
            Which::Office => "Microsoft Office (Click-to-Run)",
        }
    }
}

/// Whose a program is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    Account,
    Pc,
}

impl Scope {
    pub fn label(self) -> &'static str {
        match self {
            Scope::Account => "This account",
            Scope::Pc => "The whole PC",
        }
    }
}

/// An installed program.
#[derive(Clone, Debug, PartialEq)]
pub struct Program {
    pub which: Which,
    pub name: String,
    pub scope: Scope,
    pub version: Option<String>,
    /// In bytes; none: not known.
    pub size: Option<u64>,
    /// None: Windows didn't say.
    pub running: Option<bool>,
    /// Windows has an uninstall entry for it with a command.
    pub uninstaller: bool,
    /// Its entry says that it can't be removed (`NoRemove`).
    pub no_remove: bool,
    /// The file its icon is in.
    pub icon: Option<String>,
}

/// What OneDrive holds. Never an address or a name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OneDrive {
    pub signed_in: Option<bool>,
    pub cloud: Cloud,
    /// The account's own folders that lie in OneDrive's ("Desktop").
    pub folders: Vec<&'static str>,
}

/// What is known of the files that exist only in the cloud.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cloud {
    /// They couldn't be counted.
    #[default]
    Unread,
    /// They are being counted now.
    Counting,
    Counted(Online),
}

/// How many files exist only in the cloud.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Online {
    pub files: u64,
    /// The counting was stopped, or a folder couldn't be looked at: there may be more.
    pub more: bool,
}

/// What was read of the PC.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// Windows' build number; 0: not known.
    pub build: u32,
    /// The region chosen when the PC was set up, as Windows' number for the place.
    pub region: Option<u32>,
    pub programs: Vec<Program>,
    /// Those whose places couldn't all be read: one that wasn't found may be there.
    pub unread: Vec<Which>,
    /// The organisation's policy forbids uninstalling Edge; none: it couldn't be read.
    pub edge_held: Option<bool>,
    /// Edge opens web links for this account.
    pub edge_default: Option<bool>,
    /// Another browser is installed.
    pub other_browser: Option<bool>,
    pub onedrive: OneDrive,
}

/// How a program stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Running,
    /// Installed, and Windows didn't say whether it runs.
    MayRun,
    Installed,
    NotFound,
    NotKnown,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            State::Running => "Running",
            State::MayRun => "Installed, may be running",
            State::Installed => "Installed",
            State::NotFound => "Not found",
            State::NotKnown => "Not known",
        }
    }
}

/// A row of the tab: an installed program, or one that isn't there.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub which: Which,
    pub state: State,
    pub program: Option<Program>,
}

impl Row {
    pub fn name(&self) -> &str {
        match &self.program {
            Some(p) => &p.name,
            None => self.which.label(),
        }
    }

    /// The same for the same program in every reading.
    pub fn key(&self) -> String {
        let of = self.program.as_ref();
        let scope = of.map_or("", |p| p.scope.label());
        // Only Office's products are told apart by their names.
        let name = if self.which == Which::Office {
            of.map_or("", |p| p.name.as_str())
        } else {
            ""
        };
        format!("{:?}\n{scope}\n{name}", self.which)
    }
}

impl Facts {
    /// The rows in the tab's order: a program found twice (for the PC and the account) has two.
    pub fn rows(&self) -> Vec<Row> {
        let mut out = Vec::new();
        for which in Which::ALL {
            let before = out.len();
            for p in self.programs.iter().filter(|p| p.which == which) {
                out.push(Row {
                    which,
                    state: match p.running {
                        Some(true) => State::Running,
                        Some(false) => State::Installed,
                        None => State::MayRun,
                    },
                    program: Some(p.clone()),
                });
            }
            if out.len() == before {
                out.push(Row {
                    which,
                    state: if self.unread.contains(&which) {
                        State::NotKnown
                    } else {
                        State::NotFound
                    },
                    program: None,
                });
            }
        }
        out
    }
}

/// Whether a program can be removed here.
#[derive(Clone, Debug, PartialEq)]
pub enum Removal {
    /// There is nothing to remove, or it isn't known.
    Nothing(&'static str),
    /// It stays, and why.
    Stays(&'static str),
    /// Its own uninstaller removes it.
    Offered(Plan),
}

/// A removal as the page describes it before anything could start it.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The question before the uninstaller would start.
    pub question: String,
    /// What to know first: what depends on it, what is lost.
    pub warnings: Vec<String>,
    /// What stays on the PC.
    pub stays: &'static str,
    /// How it is installed again.
    pub back: &'static str,
    /// Removing it is for good.
    pub for_good: bool,
}

/// Whether `row` can be removed on this PC, by the program's own supported way.
pub fn removal(row: &Row, facts: &Facts) -> Removal {
    let Some(p) = &row.program else {
        return Removal::Nothing(match row.state {
            State::NotKnown => {
                "Whether it is installed couldn't be read. The reason is in Mister Cleaner's log."
            }
            _ => "It isn't installed, so there is nothing to remove.",
        });
    };
    if let Some(why) = stays(p, facts) {
        return Removal::Stays(why);
    }
    if p.no_remove {
        return Removal::Stays("Its own entry in Windows says that it can't be uninstalled.");
    }
    if !p.uninstaller {
        return Removal::Stays("Windows has no uninstaller listed for it.");
    }
    Removal::Offered(plan(p, facts))
}

/// Why a program stays, whatever its own entry says.
fn stays(p: &Program, facts: &Facts) -> Option<&'static str> {
    match p.which {
        Which::WebView2 => Some(
            "It stays: other programs draw their windows with it, and would stop working without it.",
        ),
        Which::Edge => edge_stays(facts),
        Which::OneDrive => match facts.build {
            0 => Some("Windows' version couldn't be read, so its removal isn't offered."),
            9200 | 9600 => {
                Some("OneDrive is a part of Windows 8.1 and can't be uninstalled there.")
            }
            _ => None,
        },
        Which::Teams | Which::TeamsInstaller | Which::Office => None,
    }
}

fn edge_stays(facts: &Facts) -> Option<&'static str> {
    let build = facts.build;
    if build == 0 {
        return Some("Windows' version couldn't be read, so its removal isn't offered.");
    }
    match facts.edge_held {
        Some(false) => {}
        Some(true) => {
            return Some("A policy of the organisation that manages this PC keeps Edge installed.");
        }
        None => {
            return Some(
                "Whether a policy keeps Edge installed couldn't be read, so its removal isn't \
                 offered.",
            );
        }
    }
    if build < WINDOWS_10 {
        // An ordinary program there.
        return None;
    }
    let first = if build < WINDOWS_11 { EDGE_10 } else { EDGE_11 };
    if build < first {
        return Some(
            "This version of Windows doesn't let Edge be uninstalled. Windows 10 22H2 and \
             Windows 11 23H2 or later do, in the European Economic Area.",
        );
    }
    match facts.region {
        Some(geo) if in_eea(geo) => None,
        Some(_) => Some(
            "Windows lets Edge be uninstalled only in the European Economic Area, by the region \
             chosen when the PC was set up. Mister Cleaner doesn't get around that: it would \
             break Edge's updates.",
        ),
        None => Some(
            "Windows lets Edge be uninstalled only in the European Economic Area, and the region \
             this PC was set up in couldn't be read.",
        ),
    }
}

fn plan(p: &Program, facts: &Facts) -> Plan {
    let mut warnings: Vec<String> = Vec::new();
    let mut warn = |s: &str| warnings.push(s.to_owned());
    match p.running {
        Some(true) => warn("It is running now: save your work in it first."),
        Some(false) => {}
        None => warn("Whether it is running isn't known: save your work in it first."),
    }
    // Windows 7 and 8.1, which both Edge and OneDrive have left behind.
    let old = (1..WINDOWS_10).contains(&facts.build);
    let (stays, back, for_good) = match p.which {
        Which::Edge | Which::WebView2 => {
            match facts.other_browser {
                Some(true) => {}
                Some(false) => warn(
                    "No other browser is installed: install one first, or you can't open web pages.",
                ),
                None => warn(
                    "Whether another browser is installed couldn't be read: make sure you have one.",
                ),
            }
            if facts.edge_default == Some(true) {
                warn("Edge opens your web links now: choose another default browser first.");
            }
            warn("Web apps installed with Edge and Windows' widgets stop working.");
            (
                "The WebView2 Runtime stays. Favourites and passwords stay unless you tick \
                 deleting them in Edge's uninstaller.",
                if old {
                    "Edge 109 was the last version for this Windows and gets no more updates: a \
                     later one can't be installed here."
                } else {
                    "Install it again from microsoft.com/edge."
                },
                old,
            )
        }
        Which::OneDrive => {
            onedrive(&facts.onedrive, old, &mut warn);
            (
                "Files that are on this PC stay in the OneDrive folder, and those that were \
                 uploaded stay on OneDrive.com.",
                if old {
                    "Installing it again doesn't bring syncing back: Microsoft ended it for \
                     personal accounts on this Windows on 1 March 2022."
                } else {
                    "Install it again from onedrive.com and sign in."
                },
                old,
            )
        }
        Which::Teams => {
            if facts
                .programs
                .iter()
                .any(|o| o.which == Which::TeamsInstaller)
            {
                warn(
                    "The Machine-Wide Installer puts it back at the next sign-in: remove that first.",
                );
            }
            (
                "Chats and files stay with your Teams account.",
                "It can't be installed again: Microsoft ended classic Teams. The new Teams \
                 replaces it.",
                true,
            )
        }
        Which::TeamsInstaller => {
            warn("Classic Teams then goes from every account of this PC at its next sign-in.");
            (
                "Chats and files stay with each Teams account.",
                "It can't be installed again: Microsoft ended classic Teams. The new Teams \
                 replaces it.",
                true,
            )
        }
        Which::Office => {
            warn(
                "Mister Cleaner can't tell whether you paid for it. Without it, you can't open \
                 documents in Word, Excel or PowerPoint on this PC.",
            );
            (
                "Your documents stay.",
                "Install it again from office.com with the account it belongs to. An Office that \
                 came with the PC needs its own account or product key.",
                false,
            )
        }
    };
    Plan {
        question: format!("Start the uninstaller of {}?", p.name),
        warnings,
        stays,
        back,
        for_good,
    }
}

fn onedrive(o: &OneDrive, old: bool, warn: &mut dyn FnMut(&str)) {
    match o.cloud {
        Cloud::Counted(Online {
            files: 0,
            more: false,
        }) => {}
        Cloud::Counted(Online {
            files: 0,
            more: true,
        }) => warn(
            "Not every folder could be looked at: files may exist only in the cloud, and those \
             won't be reachable from this PC.",
        ),
        Cloud::Counted(Online { files, more }) => warn(&format!(
            "{}{files} files exist only in the cloud: they won't be reachable from this PC. \
             Download the ones you need first.",
            if more { "At least " } else { "" }
        )),
        // Signed out, there is no folder to count in.
        _ if o.signed_in == Some(false) => {}
        Cloud::Counting => warn("Counting the files that exist only in the cloud..."),
        Cloud::Unread => warn(
            "Files that exist only in the cloud couldn't be counted: they won't be reachable from \
             this PC.",
        ),
    }
    if !o.folders.is_empty() {
        warn(&format!(
            "{} kept in the OneDrive folder: stop its folder backup first.",
            match o.folders.as_slice() {
                [one] => format!("Your {one} folder is"),
                many => format!("Your folders {} are", many.join(", ")),
            }
        ));
    }
    // Personal accounts don't sync on an old Windows any more.
    if o.signed_in == Some(true) && !old {
        warn("You are signed in: this PC stops syncing.");
    }
}

/// An Office product's name without its language: `Microsoft 365 - en-us` is `Microsoft 365`.
/// Each language has an entry of its own in Windows.
pub fn office_name(display: &str) -> &str {
    match display.rsplit_once(" - ") {
        Some((name, lang)) if is_language(lang) => name.trim_end(),
        _ => display,
    }
}

/// `en-us`, `sr-latn-rs`.
fn is_language(s: &str) -> bool {
    let mut parts = s.split('-');
    let first = parts.next().unwrap_or_default();
    let letters = |p: &str| p.bytes().all(|b| b.is_ascii_alphanumeric());
    (2..=3).contains(&first.len())
        && letters(first)
        && s.contains('-')
        && parts.all(|p| (2..=8).contains(&p.len()) && letters(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(which: Which) -> Program {
        Program {
            which,
            name: which.label().into(),
            scope: Scope::Pc,
            version: Some("1.2.3.4".into()),
            size: None,
            running: Some(false),
            uninstaller: true,
            no_remove: false,
            icon: None,
        }
    }

    fn facts(build: u32, region: Option<u32>, which: Which) -> Facts {
        Facts {
            build,
            region,
            programs: vec![program(which)],
            edge_held: Some(false),
            ..Facts::default()
        }
    }

    fn of(f: &Facts, which: Which) -> Removal {
        let rows = f.rows();
        removal(rows.iter().find(|r| r.which == which).unwrap(), f)
    }

    fn plan_of(f: &Facts, which: Which) -> Plan {
        match of(f, which) {
            Removal::Offered(p) => p,
            other => panic!("{which:?}: {other:?}"),
        }
    }

    const FRANCE: Option<u32> = Some(84);

    #[test]
    fn the_area_is_the_union_and_three_more() {
        assert_eq!(EEA.len(), 27 + 3);
        assert!(EEA.windows(2).all(|w| w[0].0 < w[1].0), "in order, once");
        // Iceland, Liechtenstein, Norway; not Switzerland, the United Kingdom, the United States.
        assert!([110, 145, 177, 84].into_iter().all(in_eea));
        assert!(![223, 242, 244, 0].into_iter().any(in_eea));
    }

    #[test]
    fn edge_goes_only_where_windows_lets_it() {
        for (build, region, offered) in [
            // An ordinary program on Windows 7 and 8.1, wherever.
            (7601, None, true),
            (9600, Some(244), true),
            (19044, FRANCE, false),
            (19045, FRANCE, true),
            (19045, Some(244), false),
            (22000, FRANCE, false),
            (22621, FRANCE, false),
            (22631, FRANCE, true),
            (26100, FRANCE, true),
            (26100, Some(242), false),
            // Not known is never a yes.
            (26100, None, false),
            (0, FRANCE, false),
        ] {
            let got = of(&facts(build, region, Which::Edge), Which::Edge);
            let is = matches!(got, Removal::Offered(_));
            assert_eq!(is, offered, "{build} {region:?}: {got:?}");
        }
    }

    #[test]
    fn a_policy_or_its_own_entry_keeps_edge() {
        let mut f = facts(26100, FRANCE, Which::Edge);
        for held in [Some(true), None] {
            f.edge_held = held;
            assert!(matches!(of(&f, Which::Edge), Removal::Stays(w) if w.contains("policy")));
        }
        f.edge_held = Some(false);
        f.programs[0].no_remove = true;
        assert!(matches!(of(&f, Which::Edge), Removal::Stays(_)));
        f.programs[0].no_remove = false;
        f.programs[0].uninstaller = false;
        assert!(matches!(of(&f, Which::Edge), Removal::Stays(_)));
    }

    #[test]
    fn edge_warns_of_the_last_browser_and_the_default_one() {
        let mut f = facts(26100, FRANCE, Which::Edge);
        let says = |f: &Facts, words: &str| {
            let plan = plan_of(f, Which::Edge);
            plan.warnings.iter().any(|w| w.contains(words))
        };
        assert!(!says(&f, "No other browser") && !says(&f, "opens your web links"));
        f.other_browser = Some(false);
        f.edge_default = Some(true);
        assert!(says(&f, "No other browser") && says(&f, "opens your web links"));
        assert!(plan_of(&f, Which::Edge).stays.contains("WebView2"));
    }

    #[test]
    fn webview2_always_stays() {
        for build in [7601, 9600, 19045, 26100] {
            let f = facts(build, FRANCE, Which::WebView2);
            assert!(matches!(of(&f, Which::WebView2), Removal::Stays(_)));
        }
    }

    #[test]
    fn onedrive_is_part_of_windows_8_1_only() {
        for (build, offered) in [(7601, true), (9600, false), (19045, true), (26100, true)] {
            let f = facts(build, None, Which::OneDrive);
            let is = matches!(of(&f, Which::OneDrive), Removal::Offered(_));
            assert_eq!(is, offered, "{build}");
        }
    }

    #[test]
    fn onedrive_says_what_is_only_in_the_cloud() {
        let mut f = facts(26100, None, Which::OneDrive);
        let all = |f: &Facts| plan_of(f, Which::OneDrive).warnings.join("\n");
        // Not counted is said, never taken for none.
        assert!(all(&f).contains("couldn't be counted"));
        f.onedrive = OneDrive {
            signed_in: Some(true),
            cloud: Cloud::Counted(Online {
                files: 120,
                more: true,
            }),
            folders: vec!["Desktop", "Documents"],
        };
        let said = all(&f);
        assert!(said.contains("At least 120 files"), "{said}");
        assert!(
            said.contains("Your folders Desktop, Documents are"),
            "{said}"
        );
        assert!(said.contains("signed in"), "{said}");
        f.onedrive = OneDrive {
            signed_in: Some(false),
            ..OneDrive::default()
        };
        assert_eq!(all(&f), "");
    }

    #[test]
    fn a_count_that_isnt_whole_or_isnt_done_says_so() {
        let mut f = facts(26100, None, Which::OneDrive);
        let mut all = |cloud: Cloud| {
            f.onedrive.cloud = cloud;
            plan_of(&f, Which::OneDrive).warnings.join("\n")
        };
        let counting = all(Cloud::Counting);
        assert!(counting.contains("Counting"), "{counting}");
        assert!(!counting.contains("couldn't"), "{counting}");
        let none_yet = all(Cloud::Counted(Online {
            files: 0,
            more: true,
        }));
        assert!(none_yet.contains("Not every folder"), "{none_yet}");
        assert!(!none_yet.contains('0'), "{none_yet}");
        assert_eq!(
            all(Cloud::Counted(Online {
                files: 0,
                more: false,
            })),
            ""
        );
    }

    /// Personal OneDrive stopped syncing on Windows 7 to 8.1 on 1 March 2022, and Edge 109 was the
    /// last one there (support.microsoft.com, Microsoft Lifecycle).
    #[test]
    fn an_old_windows_is_never_promised_the_programs_back() {
        let back = |build, which| plan_of(&facts(build, FRANCE, which), which);
        let onedrive = back(7601, Which::OneDrive);
        assert!(onedrive.back.contains("1 March 2022") && onedrive.for_good);
        assert!(!onedrive.back.contains("sign in"));
        // Files made since then are on this PC only: nobody is told that theirs are online.
        assert!(!onedrive.back.contains("OneDrive.com"));
        for build in [7601, 9600] {
            let edge = back(build, Which::Edge);
            assert!(edge.back.contains("109") && edge.for_good, "{build}");
        }
        for which in [Which::OneDrive, Which::Edge] {
            let now = back(26100, which);
            assert!(now.back.starts_with("Install it again") && !now.for_good);
        }
    }

    #[test]
    fn running_not_known_is_never_not_running() {
        let mut f = facts(26100, FRANCE, Which::Edge);
        f.programs[0].running = None;
        assert_eq!(f.rows()[0].state, State::MayRun);
        let said = plan_of(&f, Which::Edge).warnings.join("\n");
        assert!(said.contains("isn't known"), "{said}");
        // Nor is a browser list that couldn't be read a second browser.
        assert!(said.contains("another browser is installed couldn't be read"));
    }

    #[test]
    fn classic_teams_doesnt_come_back() {
        let mut f = facts(26100, None, Which::Teams);
        assert!(plan_of(&f, Which::Teams).for_good);
        assert!(plan_of(&f, Which::Teams).warnings.is_empty());
        f.programs.push(program(Which::TeamsInstaller));
        let said = plan_of(&f, Which::Teams).warnings.join("\n");
        assert!(said.contains("remove that first"), "{said}");
        assert!(plan_of(&f, Which::TeamsInstaller).for_good);
    }

    #[test]
    fn what_wasnt_read_is_never_not_found() {
        let f = Facts {
            unread: vec![Which::Teams],
            ..facts(26100, None, Which::Edge)
        };
        let rows = f.rows();
        let state = |w: Which| rows.iter().find(|r| r.which == w).unwrap().state;
        assert_eq!(state(Which::Edge), State::Installed);
        assert_eq!(state(Which::Teams), State::NotKnown);
        assert_eq!(state(Which::OneDrive), State::NotFound);
        assert!(matches!(of(&f, Which::Teams), Removal::Nothing(_)));
    }

    #[test]
    fn a_program_found_twice_has_two_rows_with_their_own_keys() {
        let mut f = facts(26100, None, Which::OneDrive);
        let mut mine = program(Which::OneDrive);
        mine.scope = Scope::Account;
        mine.running = Some(true);
        f.programs.push(mine);
        let rows = f.rows();
        let own: Vec<&Row> = rows.iter().filter(|r| r.which == Which::OneDrive).collect();
        assert_eq!(own.len(), 2);
        assert_ne!(own[0].key(), own[1].key());
        assert_eq!(own[1].state, State::Running);
    }

    #[test]
    fn an_office_product_loses_its_language_only() {
        for (display, name) in [
            ("Microsoft 365 - en-us", "Microsoft 365"),
            ("Microsoft 365 - sr-latn-rs", "Microsoft 365"),
            (
                "Microsoft Visio - Professional",
                "Microsoft Visio - Professional",
            ),
            ("Microsoft OneNote", "Microsoft OneNote"),
        ] {
            assert_eq!(office_name(display), name);
        }
    }
}
