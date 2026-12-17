//! What Custom Clean's two lists show: groups and the check boxes under them, built from the
//! page's own items (`mcl_cleaners::page`) and, on the Applications tab, from the definitions
//! whose application was found on this PC.

use std::collections::{BTreeMap, HashSet};

use mcl_cleaners::page::{PageItem, Tab};
use mcl_cleaners::{Item, Source, WinVer};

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
    },
    Item {
        /// The group it shows under, for the results ("Firefox - Cookies").
        group: String,
        label: String,
        default_on: bool,
        /// The definition items that do its job, by id; empty when it needs Mister Cleaner's
        /// own code, which isn't written yet.
        defs: Vec<String>,
    },
}

/// The applications' headings in the order the tab shows them, after the browsers.
const HEADINGS: &[&str] = &["Applications", "Internet", "Multimedia", "Utilities", "Windows"];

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

/// The page's own items of one tab (and, when given, of one group only), under their groups.
pub fn page_rows(page: &[PageItem], tab: Tab, only_group: Option<&str>) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut last: Option<&str> = None;
    for p in page
        .iter()
        .filter(|p| p.tab == tab && only_group.is_none_or(|g| g == p.group))
    {
        if last != Some(p.group) {
            rows.push(Row::Group {
                name: p.group.to_string(),
                kind: kind_of(p.group),
            });
            last = Some(p.group);
        }
        rows.push(Row::Item {
            group: p.group.to_string(),
            label: p.label.to_string(),
            default_on: p.default_on,
            defs: p.definitions.iter().map(|d| d.to_string()).collect(),
        });
    }
    rows
}

/// The Windows tab: the page's own items, the same on every PC.
pub fn windows_rows() -> Vec<Row> {
    page_rows(mcl_cleaners::page::PAGE_ITEMS, Tab::Windows, None)
}

/// The Applications tab, for the definitions `defs` of which `found[i]` says whether `defs[i]`'s
/// application is on this PC, on Windows `windows`:
/// - first the page's own browser groups (`groups`: group, detecting heading), each shown when
///   one of its heading's entries is found;
/// - then every other Winapp2 entry that is found and applies to this Windows, one check box
///   each, under its heading: other browsers first, then Applications, Internet, Multimedia,
///   Utilities and Windows, then the other headings (Games, a publisher's) in name order.
///
/// Only Winapp2's entries carry a detection; the other definitions are reached through the
/// page's own items.
pub fn app_rows(
    page: &[PageItem],
    groups: &[(&str, &str)],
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

    let covered: HashSet<&str> = groups.iter().map(|(_, h)| *h).collect();
    let mut by_heading: BTreeMap<&str, Vec<&Item>> = BTreeMap::new();
    for (i, d) in defs.iter().enumerate() {
        if d.source == Source::Winapp2
            && is_found(i)
            && d.windows.contains(windows)
            && !covered.contains(d.application.as_str())
        {
            by_heading.entry(d.application.as_str()).or_default().push(d);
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
        });
        for d in items {
            rows.push(Row::Item {
                group: h.to_string(),
                label: d.name.clone(),
                // An entry that warns starts unticked whatever it says.
                default_on: d.default_on && d.warning.is_none(),
                defs: vec![d.id.clone()],
            });
        }
    }
    rows
}

/// Each row's starting tick: the item's default, never a group's.
pub fn defaults(rows: &[Row]) -> Vec<bool> {
    rows.iter()
        .map(|r| matches!(r, Row::Item { default_on: true, .. }))
        .collect()
}
