//! What Custom Clean's two lists show: groups and the check boxes under them, built from the
//! page's own items (`mcl_cleaners::page`) and, on the Applications tab, from the definitions
//! whose application was found on this PC.

use std::collections::{BTreeMap, HashSet};

use mcl_cleaners::mark::{Agreed, State};
use mcl_cleaners::page::{self, PageItem, Tab};
use mcl_cleaners::reach::Reach;
use mcl_cleaners::{Item, ItemKind, Source, WinVer};

use crate::abilities::SETS_PROVEN;
use crate::appicons::Known;

/// What kind of group a heading is, for its icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Browser,
    Explorer,
    System,
    Advanced,
    Applications,
    Internet,
    Multimedia,
    Utilities,
    Windows,
}

/// One row of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    Group {
        name: String,
        kind: Kind,
        /// What is known of the program it names (a browser, Windows Explorer), for its own
        /// icon; none for a group of a kind (System, Utilities), drawn with our group icon.
        icon: Option<Known>,
    },
    Item {
        /// What a saved tick knows it by ([`super::ticks`]): the page's own item's id, or its
        /// definition's. No two rows have the same.
        id: String,
        /// The group it shows under, for the results ("Firefox - Cookies").
        group: String,
        label: String,
        /// Starts ticked: never when something is lost.
        default_on: bool,
        /// What the person loses, in a sentence, when it isn't safe: the page's tip says it, and
        /// Run Cleaner has to ask first.
        loses: Option<String>,
        /// What is good to know about a safe one, in a sentence, for the same tip.
        note: Option<String>,
        /// Nobody has read what it deletes: Run Cleaner has to refuse it (#19).
        unread: bool,
        /// The definition items that do its job, by id; empty when it needs Mister Cleaner's
        /// own code, which isn't written yet.
        defs: Vec<String>,
        /// How much of its job a clean does today ([`page::built`]).
        reach: Reach,
        /// What is known of the program or Windows item it names, for its own icon; none for
        /// a part of its group's program (Firefox's Cookies), under that program's icon.
        icon: Option<Known>,
    },
}

impl Row {
    /// Whether a clean does this item's job, or the main part of it; never for a heading. One that
    /// isn't built can't be ticked: the page says why, and a tick saved for it waits.
    pub fn built(&self) -> bool {
        matches!(self, Row::Item { reach, .. } if reach.can_be_ticked())
    }

    /// Why it can't be ticked, or what of it stays; none when all of its job is done.
    pub fn reach_said(&self) -> Option<&'static str> {
        match self {
            Row::Item { reach, .. } => reach.sentence(),
            Row::Group { .. } => None,
        }
    }
}

/// The applications' headings in the order the tab shows them, after the browsers.
const HEADINGS: &[&str] = &[
    "Applications",
    "Internet",
    "Multimedia",
    "Utilities",
    "Windows",
];

/// A heading's kind: the page's own groups, Winapp2's headings, and its named sections (a web
/// browser's, a game's).
pub fn kind_of(heading: &str) -> Kind {
    match heading {
        "Windows Explorer" => Kind::Explorer,
        "System" => Kind::System,
        "Advanced" => Kind::Advanced,
        "Applications" => Kind::Applications,
        "Internet" | "Thunderbird" => Kind::Internet,
        "Multimedia" => Kind::Multimedia,
        "Utilities" => Kind::Utilities,
        "Windows" | "Windows Store" => Kind::Windows,
        "Microsoft Edge" | "Internet Explorer" | "Firefox" | "Google Chrome" | "Opera"
        | "Safari" => Kind::Browser,
        h if h.to_ascii_lowercase().contains("browser") => Kind::Browser,
        _ => Kind::Applications,
    }
}

/// The page's own items of one tab (and, when given, of one group only), under their groups,
/// ticked and marked as they are sorted (`mcl_cleaners::kinds`); one not offered has no row.
pub fn page_rows(page: &[PageItem], tab: Tab, only_group: Option<&str>) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut last: Option<&str> = None;
    for p in page
        .iter()
        .filter(|p| p.tab == tab && only_group.is_none_or(|g| g == p.group))
    {
        let sorted = page::sorted(p);
        if sorted.kind == ItemKind::NotOffered {
            continue;
        }
        if last != Some(p.group) {
            rows.push(Row::Group {
                name: p.group.to_string(),
                kind: kind_of(p.group),
                icon: None,
            });
            last = Some(p.group);
        }
        rows.push(Row::Item {
            id: p.id.to_string(),
            group: p.group.to_string(),
            label: p.label.to_string(),
            default_on: p.default_on && sorted.kind == ItemKind::Safe,
            loses: (sorted.kind == ItemKind::Loses).then(|| sorted.why.to_string()),
            note: (sorted.kind == ItemKind::Safe && !sorted.why.is_empty())
                .then(|| sorted.why.to_string()),
            // One nobody has sorted isn't offered, so it never gets here.
            unread: false,
            defs: p.definitions.iter().map(|d| d.to_string()).collect(),
            reach: page::built_by(p.definitions, page::own_code(p.id), SETS_PROVEN),
            icon: None,
        });
    }
    rows
}

/// The Windows tab: the page's own items, the same on every PC, with the icons of Windows' own
/// programs and items ([`super::icons::windows`]). `own`: for the account this copy runs as
/// ([`super::account::Account::own`]), not a test profile.
pub fn windows_rows(own: bool) -> Vec<Row> {
    let mut rows = page_rows(mcl_cleaners::page::PAGE_ITEMS, Tab::Windows, None);
    super::icons::windows(&mut rows, own);
    rows
}

/// The Applications tab, for the definitions `defs` of which `found[i]` says whether `defs[i]`'s
/// application is on this PC, on Windows `windows`:
/// - first the page's own browser groups (`groups`: group, detecting heading), each shown when
///   one of its heading's entries is found (the headings in `windows_tab` have their group on the
///   Windows tab: their entries aren't listed either);
/// - then every other Winapp2 entry that is found and applies to this Windows, one check box
///   each, under its heading: other browsers first, then Applications, Internet, Multimedia,
///   Utilities and Windows, then the other headings (Games, a publisher's) in name order.
///
/// Only Winapp2's entries carry a detection; the other definitions are reached through the
/// page's own items, and an entry a page item already names, or whose job it does
/// ([`page::REPEATS`]), isn't listed again.
pub fn app_rows(
    page: &[PageItem],
    groups: &[(&str, &str)],
    windows_tab: &[&str],
    defs: &[Item],
    found: &[bool],
    windows: WinVer,
) -> Vec<Row> {
    let is_found = |i: usize| found.get(i).copied().unwrap_or(false);
    let mut rows = Vec::new();
    for (group, heading) in groups {
        let present = defs
            .iter()
            .enumerate()
            .any(|(i, d)| d.application == *heading && is_found(i));
        if present {
            rows.extend(page_rows(page, Tab::Applications, Some(group)));
        }
    }

    let covered: HashSet<&str> = groups
        .iter()
        .map(|(_, h)| *h)
        .chain(windows_tab.iter().copied())
        .collect();
    // An entry one of the page's own items already does (Windows' temporary files) isn't
    // listed a second time.
    let on_page: HashSet<&str> = page
        .iter()
        .flat_map(|p| p.definitions.iter().copied())
        .chain(page::repeated(page, page::own_code))
        .collect();
    let mut by_heading: BTreeMap<&str, Vec<&Item>> = BTreeMap::new();
    for (i, d) in defs.iter().enumerate() {
        if d.source == Source::Winapp2
            && d.kind != ItemKind::NotOffered
            && is_found(i)
            && d.windows.contains(windows)
            && !covered.contains(d.application.as_str())
            && !on_page.contains(d.id.as_str())
        {
            by_heading
                .entry(d.application.as_str())
                .or_default()
                .push(d);
        }
    }
    let rank = |h: &str| -> (u8, usize) {
        if let Some(n) = HEADINGS.iter().position(|x| *x == h) {
            (1, n)
        } else if kind_of(h) == Kind::Browser {
            (0, 0)
        } else {
            (2, 0)
        }
    };
    let mut headings: Vec<&str> = by_heading.keys().copied().collect();
    // BTreeMap's order is by name; a stable sort by rank keeps it within each rank.
    headings.sort_by_key(|h| rank(h));
    for h in headings {
        let mut items = by_heading.remove(h).unwrap_or_default();
        items.sort_by_key(|d| d.name.to_lowercase());
        rows.push(Row::Group {
            name: h.to_string(),
            kind: kind_of(h),
            icon: None,
        });
        for d in items {
            rows.push(Row::Item {
                id: d.id.clone(),
                group: h.to_string(),
                label: d.name.clone(),
                default_on: d.starts_ticked(),
                loses: d.loses().map(str::to_string),
                note: d.note().map(str::to_string),
                unread: d.unread,
                defs: vec![d.id.clone()],
                reach: page::built([d], None, SETS_PROVEN),
                icon: None,
            });
        }
    }
    rows
}

/// The mark a tick of `row` is saved with (`mcl_cleaners::mark`): what the page says goes with it,
/// and what `defs` have it delete.
pub fn mark(row: &Row, defs: &[Item]) -> String {
    mark_with(row, defs, page::own_code)
}

fn mark_with(row: &Row, defs: &[Item], own_code: fn(&str) -> Option<&'static str>) -> String {
    let Row::Item {
        id,
        loses,
        note,
        unread,
        defs: jobs,
        ..
    } = row
    else {
        return String::new();
    };
    mcl_cleaners::mark::mark(&Agreed {
        state: match (unread, loses) {
            (true, _) => State::Unread,
            (false, Some(_)) => State::Loses,
            (false, None) => State::Safe,
        },
        sentence: loses.as_deref().or(note.as_deref()),
        own_code: own_code(id),
        definitions: jobs
            .iter()
            .map(|job| defs.iter().find(|d| d.id == *job).ok_or(job.as_str()))
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcl_cleaners::page::PageItem;

    /// Fixture definitions: Winapp2 entries under several headings.
    fn fixture() -> Vec<Item> {
        let ini = "\
[Firefox Thing *]\nSection=Mozilla Firefox Web Browser\nDetectFile=%AppData%\\Mozilla\nFileKey1=%AppData%\\Mozilla|*.tmp\n\
[Zeta Player *]\nLangSecRef=3023\nDetectFile=%ProgramFiles%\\Zeta\nFileKey1=%AppData%\\Zeta|*.log\n\
[alpha Player *]\nLangSecRef=3023\nDetectFile=%ProgramFiles%\\Alpha\nFileKey1=%AppData%\\Alpha|*.log\n\
[Seven Zip *]\nLangSecRef=3024\nDefault=True\nDetectFile=%ProgramFiles%\\7z\nFileKey1=%AppData%\\7z|*.log\n\
[Risky Tool *]\nLangSecRef=3024\nDefault=True\nWarning=It removes settings.\nDetectFile=%ProgramFiles%\\Risky\nFileKey1=%AppData%\\Risky|*.ini\n\
[Old Game *]\nSection=Games\nDetectFile=%ProgramFiles%\\Old\nFileKey1=%AppData%\\Old|*.log\n\
[Some Web Browser Cache *]\nSection=Some Web Browser\nDetectFile=%LocalAppData%\\Some\nFileKey1=%LocalAppData%\\Some|*.tmp\n\
[Win8 Only *]\nLangSecRef=3025\nDetectOS=6.2|6.3\nDetectFile=%WinDir%\nFileKey1=%WinDir%\\X|*.log\n\
[Not Installed *]\nLangSecRef=3021\nDetectFile=%ProgramFiles%\\Nope\nFileKey1=%AppData%\\Nope|*.log\n\
[Not Listed Twice *]\nLangSecRef=3025\nDetectFile=%WinDir%\nFileKey1=%WinDir%\\Temp|*\n\
[Edge Thing *]\nSection=Edge Heading\nDetectFile=%LocalAppData%\\Edge\nFileKey1=%LocalAppData%\\Edge|*.tmp\n";
        let p = mcl_cleaners::winapp2::parse("fixture.ini", ini);
        assert!(p.problems.is_empty(), "{:?}", p.problems);
        p.items
    }

    const PAGE: &[PageItem] = &[
        PageItem {
            id: "mcl/firefox/cookies",
            tab: Tab::Applications,
            group: "Firefox",
            label: "Cookies",
            default_on: true,
            definitions: &["bleachbit/firefox/cookies"],
        },
        PageItem {
            id: "mcl/chrome/cookies",
            tab: Tab::Applications,
            group: "Google Chrome",
            label: "Cookies",
            default_on: true,
            definitions: &["bleachbit/google_chrome/cookies"],
        },
        // A Windows tab item naming a Winapp2 entry: the entry isn't listed again.
        PageItem {
            id: "mcl/system/own",
            tab: Tab::Windows,
            group: "System",
            label: "Windows' own",
            default_on: true,
            definitions: &["winapp2/Not Listed Twice"],
        },
    ];
    const GROUPS: &[(&str, &str)] = &[
        ("Firefox", "Mozilla Firefox Web Browser"),
        ("Google Chrome", "Google Chrome Web Browser"),
    ];

    fn names(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|r| match r {
                Row::Group { name, .. } => format!("[{name}]"),
                Row::Item {
                    label, default_on, ..
                } => format!("{label}{}", if *default_on { " +" } else { "" }),
            })
            .collect()
    }

    #[test]
    fn the_applications_tab_groups_what_was_found() {
        let defs = fixture();
        // Everything found but "Not Installed".
        let found: Vec<bool> = defs.iter().map(|d| d.name != "Not Installed").collect();
        let rows = app_rows(
            PAGE,
            GROUPS,
            &["Edge Heading"],
            &defs,
            &found,
            WinVer(10, 0),
        );
        assert_eq!(
            names(&rows),
            [
                // The page's own Firefox group, found through its heading's entry, whose own
                // entry isn't listed again; Chrome isn't found.
                "[Firefox]",
                // Cookies sign the person out of websites: unticked, whatever the page asks.
                "Cookies",
                // Other browsers, then the five headings in order, then the rest by name.
                "[Some Web Browser]",
                "Some Web Browser Cache",
                "[Multimedia]",
                "alpha Player",
                "Zeta Player",
                "[Utilities]",
                // Its warning keeps it unticked, whatever its default.
                "Risky Tool",
                "Seven Zip +",
                "[Games]",
                "Old Game",
            ]
        );
        // "Win8 Only" applies to Windows 8 and 8.1 only.
        let rows = app_rows(PAGE, GROUPS, &["Edge Heading"], &defs, &found, WinVer(6, 2));
        assert!(names(&rows).contains(&"Win8 Only".to_string()));
        assert_eq!(
            rows.iter()
                .find_map(|r| match r {
                    Row::Group { name, kind, .. } if name == "Some Web Browser" => Some(*kind),
                    _ => None,
                })
                .unwrap(),
            Kind::Browser
        );
    }

    /// "Windows Recycle Bin" repeats the Windows tab's "Empty Recycle Bin" (#86): it is left out as
    /// soon as that item does something, and not before.
    #[test]
    fn an_entry_that_repeats_a_working_item_is_not_listed() {
        const ENTRY: &str = "winapp2/Windows Recycle Bin";
        const ITEM: &str = "mcl/system/empty-recycle-bin";
        let defs = &mcl_cleaners::definitions().items;
        let listed = |page: &[PageItem]| {
            app_rows(page, &[], &[], defs, &vec![true; defs.len()], WinVer(10, 0))
                .iter()
                .any(|r| matches!(r, Row::Item { id, .. } if id == ENTRY))
        };
        let mut page = page::PAGE_ITEMS.to_vec();
        let bin = page.iter().position(|p| p.id == ITEM).unwrap();
        page[bin].definitions = &[];
        assert!(listed(&page), "the only one that works");
        // An edit inside a database, which nothing does yet, is no job done.
        page[bin].definitions = &["bleachbit/firefox/vacuum"];
        assert!(listed(&page), "still the only one that works");
        page[bin].definitions = &["bleachbit/firefox/cache"];
        assert!(!listed(&page));
        // Our own code counts as well.
        page[bin].definitions = &[];
        let ours = |id: &str| (id == ITEM).then_some("empties it");
        assert_eq!(page::repeated(&page, |_| None).count(), 0);
        assert_eq!(page::repeated(&page, ours).collect::<Vec<_>>(), [ENTRY]);

        // The list names items and entries there are, and none whose item says less is lost.
        for r in page::REPEATS {
            let item = page::PAGE_ITEMS.iter().find(|p| p.id == r.item).unwrap();
            let entry = defs.iter().find(|d| d.id == r.entry).unwrap();
            assert!(page::sorted(item).kind >= entry.kind, "{}", r.entry);
            assert!(!r.why.is_empty(), "{}", r.entry);
        }
    }

    /// A path or key as text to compare: lower case, one spelling for a folder with several.
    fn plain(path: &str) -> String {
        let mut p = path.trim_end_matches('\\').to_lowercase();
        for (from, to) in [
            ("%temp%", r"%localappdata%\temp"),
            ("%tmp%", r"%localappdata%\temp"),
            (r"%userprofile%\appdata\local\", r"%localappdata%\"),
            (r"%userprofile%\appdata\roaming\", r"%appdata%\"),
            ("%commonappdata%", "%programdata%"),
            ("%systemroot%", "%windir%"),
            ("%windowssystem%", r"%windir%\system32"),
        ] {
            p = p.replace(from, to);
        }
        p
    }

    /// Whether `by` takes all that `rule` takes, by their folders, names and keys alone. An age
    /// limit, an exclusion or a filter isn't looked at: what is found is for a person to compare.
    fn covers(by: &mcl_cleaners::Rule, rule: &mcl_cleaners::Rule) -> bool {
        use mcl_cleaners::Rule;
        use mcl_cleaners::pattern::Glob;
        match (by, rule) {
            (Rule::Files(by), Rule::Files(rule)) => {
                // A mask is matched as if it were a name: `*` takes `*.log`, `*.log` doesn't take `*`.
                let takes = |mask: &str, name: &str| Glob::parse(mask, by.dialect).matches(name);
                let (over, under) = (plain(&by.folder), plain(&rule.folder));
                let over: Vec<&str> = over.split('\\').collect();
                let under: Vec<&str> = under.split('\\').collect();
                let deeper = under.len() > over.len() || rule.recurse;
                let every = |names: &[String]| names.is_empty() || names.iter().any(|n| n == "*");
                under.len() >= over.len()
                    && (by.recurse || !deeper)
                    && over.iter().zip(&under).all(|(o, u)| takes(o, u))
                    && (every(&by.names)
                        || !rule.names.is_empty()
                            && rule
                                .names
                                .iter()
                                .all(|n| by.names.iter().any(|mask| takes(mask, n))))
            }
            (
                Rule::Registry { key: by, value: v },
                Rule::Registry {
                    key: rule,
                    value: w,
                },
            ) => {
                let (over, under) = (plain(&by.path), plain(&rule.path));
                let below = under
                    .strip_prefix(&over)
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'));
                by.hive == rule.hive
                    && match v {
                        None => below,
                        Some(_) => over == under && v == w,
                    }
            }
            _ => by == rule,
        }
    }

    /// No entry the Applications tab lists does only what an item of the page does already (#86).
    /// One found here, after an update of the definitions, is compared by hand and goes into
    /// `page::REPEATS`, or its item gets it as a definition.
    #[test]
    fn no_listed_entry_repeats_an_item_of_the_page() {
        let defs = &mcl_cleaners::definitions().items;
        let get = |id: &str| defs.iter().find(|d| d.id == id);
        let jobs: Vec<(&str, Vec<&mcl_cleaners::Rule>)> = page::PAGE_ITEMS
            .iter()
            .map(|p| {
                let of = p.definitions.iter().filter_map(|id| get(id));
                (p.id, of.flat_map(|d| &d.rules).collect())
            })
            .collect();
        let repeats = |entry: &Item| -> Vec<&str> {
            let all = |by: &[&mcl_cleaners::Rule]| {
                entry
                    .rules
                    .iter()
                    .all(|rule| by.iter().any(|by| covers(by, rule)))
            };
            jobs.iter()
                .filter(|(_, by)| !entry.rules.is_empty() && all(by))
                .map(|(id, _)| *id)
                .collect()
        };

        let mut met = 0;
        for row in every_row(false) {
            if let Row::Item { id, .. } = &row
                && let Some(entry) = get(id)
            {
                let found = repeats(entry);
                assert!(found.is_empty(), "{id} does what {found:?} does");
                met += 1;
            }
        }
        assert!(met > 1000, "{met}");

        // The search finds one: made-up entries that do a part of an item's job, or more than it.
        let made = |keys: &str| {
            let ini = format!("[Made up *]\nLangSecRef=3025\n{keys}\n");
            let p = mcl_cleaners::winapp2::parse("made-up.ini", &ini);
            assert!(p.problems.is_empty(), "{:?}", p.problems);
            repeats(&p.items[0]).len()
        };
        let cbs = r"FileKey1=%WinDir%\Logs\CBS|*.log";
        assert_eq!(made(cbs), 1);
        assert_eq!(made(r"FileKey1=%LocalAppData%\Temp\made|*.tmp|RECURSE"), 1);
        assert_eq!(made(r"FileKey1=%WinDir%\Logs\CBS|*"), 0);
        assert_eq!(made(&format!("{cbs}\nFileKey2=%WinDir%\\Made|*.log")), 0);
        let run = r"RegKey1=HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\RunMRU";
        assert_eq!(made(run), 1);
        assert_eq!(made(&format!("{run}Else")), 0);
    }

    #[test]
    fn nothing_found_lists_nothing() {
        let defs = fixture();
        let found = vec![false; defs.len()];
        assert!(
            app_rows(
                PAGE,
                GROUPS,
                &["Edge Heading"],
                &defs,
                &found,
                WinVer(10, 0)
            )
            .is_empty()
        );
        // A short `found` (detection cut short) counts the rest as not found.
        assert!(app_rows(PAGE, GROUPS, &["Edge Heading"], &defs, &[], WinVer(10, 0)).is_empty());
    }

    #[test]
    fn each_winapp2_row_names_its_one_definition() {
        let defs = fixture();
        let found = vec![true; defs.len()];
        for r in app_rows(
            PAGE,
            GROUPS,
            &["Edge Heading"],
            &defs,
            &found,
            WinVer(10, 0),
        ) {
            if let Row::Item {
                group, defs: ids, ..
            } = r
                && group != "Firefox"
            {
                assert_eq!(ids.len(), 1);
                assert!(ids[0].starts_with("winapp2/"), "{ids:?}");
            }
        }
    }

    /// With every application of the real definitions found, no row leads to an item that isn't
    /// offered, none that loses something starts ticked, each of those says what goes, and each
    /// that nobody has read says so (#149).
    #[test]
    fn no_row_offers_what_is_not_offered_or_ticks_a_loss() {
        use mcl_cleaners::page::{APP_GROUPS, PAGE_ITEMS, WINDOWS_TAB_HEADINGS};
        let all = mcl_cleaners::definitions();
        // Handed in as if they were offered: the page still leaves them out.
        let defs: Vec<Item> = all.items.iter().chain(&all.not_offered).cloned().collect();
        assert!(all.not_offered.len() > 10);
        let kinds: std::collections::HashMap<&str, ItemKind> =
            defs.iter().map(|d| (d.id.as_str(), d.kind)).collect();
        let unread_ids: HashSet<&str> = defs
            .iter()
            .filter(|d| d.unread)
            .map(|d| d.id.as_str())
            .collect();
        let mut unread_rows = 0;
        let found = vec![true; defs.len()];
        let mut rows = windows_rows(false);
        rows.extend(app_rows(
            PAGE_ITEMS,
            APP_GROUPS,
            WINDOWS_TAB_HEADINGS,
            &defs,
            &found,
            WinVer(10, 0),
        ));
        assert!(rows.len() > 1000, "{}", rows.len());
        for r in &rows {
            let Row::Item {
                group,
                label,
                default_on,
                loses,
                unread,
                defs,
                ..
            } = r
            else {
                continue;
            };
            let of = |k| defs.iter().any(|d| kinds[d.as_str()] == k);
            assert!(!of(ItemKind::NotOffered), "{group} - {label}");
            assert!(!default_on || loses.is_none(), "{group} - {label}");
            assert!(!of(ItemKind::Loses) || loses.is_some(), "{group} - {label}");
            // Run Cleaner (#19) goes by this.
            let any = defs.iter().any(|d| unread_ids.contains(d.as_str()));
            assert_eq!(*unread, any, "{group} - {label}");
            unread_rows += usize::from(any);
        }
        assert!(unread_rows > 1000, "{unread_rows}");
    }

    /// Every row there can be, of the vendored definitions, with `default_on` for all when told.
    fn every_row(all_on: bool) -> Vec<Row> {
        use mcl_cleaners::page::{APP_GROUPS, PAGE_ITEMS, WINDOWS_TAB_HEADINGS};
        let on = |mut p: PageItem| {
            p.default_on |= all_on;
            p
        };
        let page: Vec<PageItem> = PAGE_ITEMS.iter().copied().map(on).collect();
        let all = mcl_cleaners::definitions();
        let mut defs: Vec<Item> = all.items.iter().chain(&all.not_offered).cloned().collect();
        for d in &mut defs {
            d.default_on |= all_on;
        }
        let found = vec![true; defs.len()];
        let mut rows = page_rows(&page, Tab::Windows, None);
        rows.extend(app_rows(
            &page,
            APP_GROUPS,
            // Edge's own entries too, though the Applications tab doesn't list them.
            if all_on { &[] } else { WINDOWS_TAB_HEADINGS },
            &defs,
            &found,
            WinVer(10, 0),
        ));
        rows
    }

    /// A saved tick finds its row by its id (#19): no two rows have the same.
    #[test]
    fn every_row_has_an_id_of_its_own() {
        let mut ids = HashSet::new();
        for row in every_row(false) {
            if let Row::Item { id, label, .. } = row {
                assert!(ids.insert(id.clone()), "{label}: {id} twice");
            }
        }
        assert!(ids.len() > 1000, "{}", ids.len());
    }

    /// Every box set otherwise than it starts, the most there can be to save (#19): the settings
    /// still read, and with room to spare, also where a file of the person's is read with a limit.
    #[test]
    fn the_fullest_list_of_ticks_fits_in_the_settings() {
        let rows = every_row(false);
        let mut ticks = crate::cleaning::ticks::Ticks::default();
        let mark = |_: &Row| "0123456789abcdef".to_owned();
        let starts = ticks.starts(&rows, &mark);
        for (row, on) in rows.iter().zip(starts) {
            ticks.set(row, !on, &mark);
        }
        let settings = mcl_settings::Settings {
            custom_ticks: ticks.unsaved().unwrap().into(),
            ..Default::default()
        };
        let n = settings.ticks().unwrap().len();
        assert!(n > 1000 && n * 4 < mcl_settings::MOST_TICKS, "{n}");
        let bytes = serde_json::to_vec_pretty(&settings).unwrap().len() as u64;
        assert!(bytes * 2 < mcl_settings::carry::MOST, "{bytes} bytes");
    }

    /// An item of the page that does nothing yet: once our own code, or a definition, does its job,
    /// its mark is another, so a tick it got is told from one given to what it does.
    #[test]
    fn a_tick_on_what_does_nothing_yet_is_not_for_what_it_does_later() {
        let rows = page_rows(page::PAGE_ITEMS, Tab::Windows, None);
        let defs = &mcl_cleaners::definitions().items;
        let nothing = rows
            .iter()
            .filter(|r| matches!(r, Row::Item { .. }) && !r.built());
        let mut met = 0;
        for row in nothing {
            let today = mark(row, defs);
            let ours = mark_with(row, defs, |_| Some("deletes them"));
            let more = mark_with(row, defs, |_| Some("deletes them and their folder"));
            let mut defined = row.clone();
            if let Row::Item { defs, .. } = &mut defined {
                defs.push("bleachbit/microsoft_edge/cache".into());
            }
            let all = [today, ours, more, mark(&defined, defs)];
            assert_eq!(all.iter().collect::<HashSet<_>>().len(), 4, "{row:?}");
            met += 1;
        }
        assert!(met > 10, "{met}");
        // The list of what our own code does names items of the page, and none that a definition does.
        for (id, word) in page::OWN_CODE {
            let item = page::PAGE_ITEMS.iter().find(|p| p.id == *id);
            assert!(item.is_some_and(|p| p.definitions.is_empty()), "{id}");
            assert!(!word.is_empty(), "{id}");
        }
    }

    /// Each definition the page names is there, so that its rules are in the mark.
    #[test]
    fn the_pages_definitions_are_found_for_the_mark() {
        let defs = &mcl_cleaners::definitions().items;
        for row in every_row(false) {
            if let Row::Item { id, defs: jobs, .. } = row {
                for job in jobs {
                    let found = defs.iter().any(|d| d.id == job);
                    assert!(found || id.starts_with("winapp2/"), "{id}: {job}");
                }
            }
        }
    }

    /// The owner's decision (#19): browsing history, cookies and the Recycle Bin start unticked,
    /// in every browser and from every source, and stay so if a definition or the page asked for
    /// them to be ticked.
    #[test]
    fn history_cookies_and_the_recycle_bin_never_start_ticked() {
        let named = |what: &[&str], s: &str| {
            let s = s.to_ascii_lowercase();
            what.iter().any(|w| s.contains(w))
        };
        const COOKIES: &[&str] = &["cookie"];
        const HISTORY: &[&str] = &["history", "typed url"];
        const BIN: &[&str] = &["recycle"];
        for all_on in [false, true] {
            let rows = every_row(all_on);
            let starts =
                crate::cleaning::ticks::Ticks::default().starts(&rows, &|_| unreachable!());
            let mut browsers: BTreeMap<&str, [bool; 2]> = BTreeMap::new();
            let mut bins = Vec::new();
            for (row, on) in rows.iter().zip(starts) {
                let Row::Item {
                    id, group, label, ..
                } = row
                else {
                    continue;
                };
                let is = [COOKIES, HISTORY].map(|w| named(w, label));
                let bin = named(BIN, label);
                if is[0] || is[1] || bin {
                    assert!(!on, "{group} - {label} starts ticked");
                }
                if bin {
                    bins.push(id.as_str());
                }
                if kind_of(group) == Kind::Browser {
                    // Winapp2 writes one entry's section with a dot in front (`.360 Secure Browser
                    // Web Browser`): the same browser, whose cookies are under the right name.
                    let browser = group.strip_prefix('.').unwrap_or(group);
                    let seen = browsers.entry(browser).or_default();
                    seen[0] |= is[0];
                    seen[1] |= is[1];
                }
            }
            // The names above were met: in every browser, and in both sources for the bin.
            let without: Vec<_> = browsers.iter().filter(|(_, s)| **s != [true; 2]).collect();
            assert!(browsers.len() >= 60, "{browsers:?}");
            assert!(without.is_empty(), "{without:?}");
            assert_eq!(
                bins,
                [
                    "mcl/system/empty-recycle-bin",
                    "winapp2/Windows Recycle Bin"
                ]
            );
        }
        // The definitions reached only through the page's items, whatever they are called there.
        let all = mcl_cleaners::definitions();
        let mut met = 0;
        for d in all.items.iter().chain(&all.not_offered) {
            if named(COOKIES, &d.id) || named(HISTORY, &d.id) || named(BIN, &d.id) {
                let mut d = d.clone();
                assert!(!d.starts_ticked(), "{}", d.id);
                d.default_on = true;
                assert!(!d.starts_ticked(), "{}", d.id);
                met += usize::from(d.source != Source::Winapp2);
            }
        }
        assert!(met >= 40, "{met}");
    }

    /// The Windows tab shows the reference screen's rows, in its order; it ticks fewer of them:
    /// only what comes back by itself (#149, docs/spec/custom-clean.md).
    #[test]
    fn the_windows_tab_keeps_its_rows() {
        let rows = windows_rows(false);
        let n = names(&rows);
        assert_eq!(rows.len(), 50);
        assert_eq!(
            n[..11],
            [
                "[Microsoft Edge]",
                "Internet Cache +",
                "Cookies",
                "Internet History",
                "Download History",
                "Last Download Location",
                "Session",
                "Saved Form Information",
                "Saved Passwords",
                "Compact Databases",
                "[Internet Explorer]",
            ]
        );
        let groups: Vec<(&str, Kind)> = rows
            .iter()
            .filter_map(|r| match r {
                Row::Group { name, kind, .. } => Some((name.as_str(), *kind)),
                _ => None,
            })
            .collect();
        assert_eq!(
            groups,
            [
                ("Microsoft Edge", Kind::Browser),
                ("Internet Explorer", Kind::Browser),
                ("Windows Explorer", Kind::Explorer),
                ("System", Kind::System),
                ("Advanced", Kind::Advanced),
            ]
        );
        assert_eq!(n.last().unwrap(), "Wipe Free Space");
        let ticked: Vec<&String> = n.iter().filter(|l| l.ends_with(" +")).collect();
        assert_eq!(
            ticked,
            [
                "Internet Cache +",
                "Thumbnail Cache +",
                "Temporary Files +",
                "DNS Cache +",
            ]
        );
        let starts = crate::cleaning::ticks::Ticks::default().starts(&rows, &|_| unreachable!());
        // DNS Cache isn't built yet: it starts ticked once it is.
        assert_eq!(starts.iter().filter(|on| **on).count(), 3);
    }

    /// An item can be ticked when a definition that can be carried out, or code of ours, does its main
    /// job, whichever tab it is on. This version leaves databases whole, so an item whose job is in
    /// one is off, whatever its definition says; it is on by itself once that is proven.
    #[test]
    fn an_item_is_built_when_something_does_its_job() {
        let defs = &mcl_cleaners::definitions().items;
        let def = |id: &str| defs.iter().find(|d| d.id == id).unwrap();
        let (files, edits) = (
            def("bleachbit/firefox/cache"),
            def("bleachbit/firefox/vacuum"),
        );
        let logins = def("bleachbit/google_chrome/passwords");
        assert_eq!(page::built([], None, false), Reach::NotBuilt);
        assert_eq!(page::built([], Some("deletes them"), false), Reach::Whole);
        assert_eq!(page::built([edits], None, false), Reach::NothingLeft);
        assert_eq!(page::built([edits], Some("edits it"), false), Reach::Whole);
        assert_eq!(page::built([logins], None, false), Reach::NothingLeft);
        // Once databases may go, what is still off has no code.
        assert_eq!(page::built([logins], None, true), Reach::Whole);
        assert_eq!(page::built([edits], None, true), Reach::NotBuilt);
        // Whatever a later version names an item's definition: its rules say it, and no list does.
        let mut later = files.clone();
        later.id = "own/windows/later".into();
        assert!(page::built([&later], None, false).can_be_ticked());

        let mut not = Vec::new();
        for tab in [Tab::Windows, Tab::Applications] {
            for row in page_rows(page::PAGE_ITEMS, tab, None) {
                let Row::Item { id, defs: jobs, .. } = &row else {
                    assert!(!row.built(), "a heading");
                    continue;
                };
                if jobs.is_empty() {
                    assert_eq!(row.built(), page::own_code(id).is_some(), "{id}");
                } else if !row.built() {
                    assert!(row.reach_said().unwrap().contains("database"), "{id}");
                    not.push(id.clone());
                }
            }
        }
        assert_eq!(
            not,
            [
                "mcl/edge/cookies",
                "mcl/edge/internet-history",
                "mcl/edge/saved-form-information",
                "mcl/edge/saved-passwords",
                "mcl/edge/compact-databases",
                "mcl/firefox/internet-history",
                "mcl/firefox/cookies",
                "mcl/firefox/saved-form-information",
                "mcl/firefox/compact-databases",
                "mcl/chrome/internet-history",
                "mcl/chrome/cookies",
                "mcl/chrome/saved-form-information",
                "mcl/chrome/saved-passwords",
                "mcl/chrome/compact-databases",
            ],
            "their job is in a database"
        );
    }

    /// The entries of the Applications tab go by the same rule: one that names only databases is off.
    #[test]
    fn an_application_of_which_only_databases_would_go_is_off() {
        let rows = every_row(false);
        let apps = rows.iter().filter(|r| match r {
            Row::Item { id, .. } => !id.starts_with("mcl/"),
            Row::Group { .. } => false,
        });
        let (on, off): (Vec<&Row>, Vec<&Row>) = apps.partition(|r| r.built());
        assert!(off.len() > 100, "{}", off.len());
        assert!(on.len() > off.len(), "{} on, {} off", on.len(), off.len());
        assert!(off.iter().all(|r| r.reach_said().is_some()));
        assert!(on.iter().any(|r| r.reach_said().is_some()), "a part stays");
    }

    /// Prints `<id>|<mark>` for the entries of `MCL_TEST_ITEMS`, comma between: a test machine's settings
    /// tick them with it, as a person would have.
    #[test]
    #[ignore = "prints marks for a test machine"]
    fn marks_for_a_test_machine() {
        let rows = every_row(false);
        for id in std::env::var("MCL_TEST_ITEMS").unwrap().split(',') {
            let row = rows
                .iter()
                .find(|r| matches!(r, Row::Item { id: i, .. } if i == id));
            let row = row.unwrap_or_else(|| panic!("no row {id}"));
            assert!(row.built(), "{id}");
            println!("{id}|{}", mark(row, &mcl_cleaners::definitions().items));
        }
    }
}
