//! The Custom Clean page's own items (the lists in the app's `pages/custom.rs`), each mapped
//! onto the definition items that do its job.
//!
//! An item with no definition (`&[]`) needs Mister Cleaner's own code: the Recycle Bin's API, the
//! clipboard, the DNS cache, edits inside a browser's database, and the others. Those are built
//! with the change engine, never guessed from a definition that does something else.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::Item;
use crate::kinds::{self, ItemKind, Sorted};

/// A tab of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Windows,
    Applications,
}

/// One checkbox of the page.
#[derive(Clone, Copy, Debug)]
pub struct PageItem {
    /// What a saved tick knows it by: its own (two items can share a definition), and **never
    /// changed**, whatever its heading or label says later.
    pub id: &'static str,
    pub tab: Tab,
    /// The heading it shows under.
    pub group: &'static str,
    pub label: &'static str,
    /// Ticked by default: only what is safe ([`sorted`]).
    pub default_on: bool,
    /// The definition items that do its job, by id; empty when Mister Cleaner's own code must.
    pub definitions: &'static [&'static str],
}

const fn item(
    id: &'static str,
    tab: Tab,
    group: &'static str,
    label: &'static str,
    default_on: bool,
    definitions: &'static [&'static str],
) -> PageItem {
    PageItem {
        id,
        tab,
        group,
        label,
        default_on,
        definitions,
    }
}

use Tab::{Applications as A, Windows as W};

const EDGE: &str = "Microsoft Edge";
const IE: &str = "Internet Explorer";
const EXPLORER: &str = "Windows Explorer";
const CHROME: &str = "Google Chrome";

/// The page's items, in the page's order.
#[rustfmt::skip]
pub const PAGE_ITEMS: &[PageItem] = &[
    // Windows tab.
    item("mcl/edge/internet-cache", W, EDGE, "Internet Cache", true, &["bleachbit/microsoft_edge/cache"]),
    item("mcl/edge/cookies", W, EDGE, "Cookies", false, &["bleachbit/microsoft_edge/cookies"]),
    item("mcl/edge/internet-history", W, EDGE, "Internet History", false, &["bleachbit/microsoft_edge/history"]),
    item("mcl/edge/download-history", W, EDGE, "Download History", false, &[]),
    item("mcl/edge/last-download-location", W, EDGE, "Last Download Location", false, &[]),
    item("mcl/edge/session", W, EDGE, "Session", false, &["bleachbit/microsoft_edge/session"]),
    item("mcl/edge/saved-form-information", W, EDGE, "Saved Form Information", false, &["bleachbit/microsoft_edge/form_history"]),
    item("mcl/edge/saved-passwords", W, EDGE, "Saved Passwords", false, &["bleachbit/microsoft_edge/passwords"]),
    item("mcl/edge/compact-databases", W, EDGE, "Compact Databases", false, &["bleachbit/microsoft_edge/vacuum"]),
    item("mcl/ie/temporary-internet-files", W, IE, "Temporary Internet Files", false, &["bleachbit/internet_explorer/cache"]),
    item("mcl/ie/history", W, IE, "History", false, &["bleachbit/internet_explorer/history"]),
    item("mcl/ie/cookies", W, IE, "Cookies", false, &["bleachbit/internet_explorer/cookies"]),
    // BleachBit's History item clears the typed addresses too.
    item("mcl/ie/recently-typed-urls", W, IE, "Recently Typed URLs", false, &["bleachbit/internet_explorer/history"]),
    item("mcl/ie/index-dat-files", W, IE, "Index.dat files", false, &[]),
    item("mcl/ie/last-download-location", W, IE, "Last Download Location", false, &[]),
    item("mcl/ie/autocomplete-form-history", W, IE, "Autocomplete Form History", false, &["bleachbit/internet_explorer/forms"]),
    item("mcl/ie/saved-passwords", W, IE, "Saved Passwords", false, &[]),
    item("mcl/explorer/recent-documents", W, EXPLORER, "Recent Documents", false, &["bleachbit/windows_explorer/recent_documents", "winapp2/Windows Recent Documents"]),
    item("mcl/explorer/run-in-start-menu", W, EXPLORER, "Run (in Start Menu)", false, &["bleachbit/windows_explorer/run"]),
    item("mcl/explorer/other-explorer-mrus", W, EXPLORER, "Other Explorer MRUs", false, &["bleachbit/windows_explorer/mru"]),
    item("mcl/explorer/thumbnail-cache", W, EXPLORER, "Thumbnail Cache", true, &["bleachbit/windows_explorer/thumbnails"]),
    item("mcl/explorer/taskbar-jump-lists", W, EXPLORER, "Taskbar Jump Lists", false, &["winapp2/Windows Taskbar"]),
    item("mcl/explorer/network-passwords", W, EXPLORER, "Network Passwords", false, &[]),
    item("mcl/system/empty-recycle-bin", W, "System", "Empty Recycle Bin", false, &[]),
    item("mcl/system/temporary-files", W, "System", "Temporary Files", true, &["winapp2/Windows Temporary Files"]),
    item("mcl/system/clipboard", W, "System", "Clipboard", false, &[]),
    item("mcl/system/memory-dumps", W, "System", "Memory Dumps", false, &[]),
    item("mcl/system/chkdsk-file-fragments", W, "System", "Chkdsk File Fragments", false, &[]),
    item("mcl/system/windows-log-files", W, "System", "Windows Log Files", false, &["winapp2/Windows Logs"]),
    item("mcl/system/windows-error-reporting", W, "System", "Windows Error Reporting", false, &["winapp2/Windows Error Reporting"]),
    item("mcl/system/dns-cache", W, "System", "DNS Cache", true, &[]),
    item("mcl/system/font-cache", W, "System", "Font Cache", false, &["winapp2/Windows Font Cache"]),
    item("mcl/system/start-menu-shortcuts", W, "System", "Start Menu Shortcuts", false, &[]),
    item("mcl/system/desktop-shortcuts", W, "System", "Desktop Shortcuts", false, &[]),
    item("mcl/advanced/windows-event-logs", W, "Advanced", "Windows Event Logs", false, &["winapp2/Windows Event Logs"]),
    item("mcl/advanced/old-prefetch-data", W, "Advanced", "Old Prefetch data", false, &[]),
    item("mcl/advanced/menu-order-cache", W, "Advanced", "Menu Order Cache", false, &[]),
    item("mcl/advanced/tray-notifications-cache", W, "Advanced", "Tray Notifications Cache", false, &[]),
    item("mcl/advanced/window-size-location-cache", W, "Advanced", "Window Size/Location Cache", false, &[]),
    item("mcl/advanced/environment-path", W, "Advanced", "Environment Path", false, &[]),
    item("mcl/advanced/user-assist-history", W, "Advanced", "User Assist History", false, &[]),
    item("mcl/advanced/iis-log-files", W, "Advanced", "IIS Log Files", false, &[]),
    item("mcl/advanced/old-windows-installation", W, "Advanced", "Old Windows Installation", false, &[]),
    item("mcl/advanced/custom-files-and-folders", W, "Advanced", "Custom Files and Folders", false, &[]),
    item("mcl/advanced/wipe-free-space", W, "Advanced", "Wipe Free Space", false, &[]),
    // Applications tab.
    item("mcl/firefox/internet-cache", A, "Firefox", "Internet Cache", true, &["bleachbit/firefox/cache"]),
    item("mcl/firefox/internet-history", A, "Firefox", "Internet History", false, &["bleachbit/firefox/url_history"]),
    item("mcl/firefox/cookies", A, "Firefox", "Cookies", false, &["bleachbit/firefox/cookies"]),
    item("mcl/firefox/download-history", A, "Firefox", "Download History", false, &[]),
    item("mcl/firefox/session", A, "Firefox", "Session", false, &["bleachbit/firefox/session"]),
    item("mcl/firefox/saved-form-information", A, "Firefox", "Saved Form Information", false, &["bleachbit/firefox/forms"]),
    item("mcl/firefox/saved-passwords", A, "Firefox", "Saved Passwords", false, &["bleachbit/firefox/passwords"]),
    item("mcl/firefox/compact-databases", A, "Firefox", "Compact Databases", false, &["bleachbit/firefox/vacuum"]),
    item("mcl/chrome/internet-cache", A, CHROME, "Internet Cache", true, &["bleachbit/google_chrome/cache"]),
    item("mcl/chrome/internet-history", A, CHROME, "Internet History", false, &["bleachbit/google_chrome/history"]),
    item("mcl/chrome/cookies", A, CHROME, "Cookies", false, &["bleachbit/google_chrome/cookies"]),
    item("mcl/chrome/download-history", A, CHROME, "Download History", false, &[]),
    item("mcl/chrome/last-download-location", A, CHROME, "Last Download Location", false, &[]),
    item("mcl/chrome/session", A, CHROME, "Session", false, &["bleachbit/google_chrome/session"]),
    item("mcl/chrome/saved-form-information", A, CHROME, "Saved Form Information", false, &["bleachbit/google_chrome/form_history"]),
    item("mcl/chrome/saved-passwords", A, CHROME, "Saved Passwords", false, &["bleachbit/google_chrome/passwords"]),
    item("mcl/chrome/compact-databases", A, CHROME, "Compact Databases", false, &["bleachbit/google_chrome/vacuum"]),
    // After the browsers, the tab lists each application found on the PC under its heading
    // (Applications, Internet, Multimedia, Utilities, Windows and the others): the Winapp2 entries
    // whose detection finds them (see `APP_GROUPS` and the app's catalog).
];

/// The id an item without a definition is sorted under ([`crate::kinds`]).
pub fn own_id(p: &PageItem) -> String {
    format!("page/{}/{}", p.group, p.label)
}

/// What an item of the page is: the most careful of its definitions' kinds, or its own when it
/// has none. What nobody has sorted isn't offered.
pub fn sorted(p: &PageItem) -> Sorted {
    let of = |id: &str| {
        kinds::lookup(id).unwrap_or(Sorted {
            kind: ItemKind::NotOffered,
            why: kinds::UNSORTED,
            min_age: None,
        })
    };
    p.definitions
        .iter()
        .map(|id| of(id))
        // The first of the most careful kind.
        .reduce(|a, b| if b.kind > a.kind { b } else { a })
        .unwrap_or_else(|| of(&own_id(p)))
}

/// The page's items whose job Mister Cleaner's own code does, by id, each with a word for what that
/// code deletes. None does yet. **An item is added here in the same change that makes it do
/// something, and its word changes whenever it deletes more**: a saved tick counts only for what
/// it was given to ([`crate::mark`]), so one set while the item did nothing counts then only when
/// the item is a safe one.
pub const OWN_CODE: &[(&str, &str)] = &[];

/// The word of [`OWN_CODE`] for the item `id`; none while no code of ours does its job.
pub fn own_code(id: &str) -> Option<&'static str> {
    OWN_CODE.iter().find(|(own, _)| *own == id).map(|(_, w)| *w)
}

/// How much of an item's job Mister Cleaner can do today.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Built {
    /// Nothing of it: it can't be ticked, and the page says that it isn't built yet.
    Not,
    /// Some of it. The parts that nothing does yet, each once: the page names them.
    Partly(Vec<&'static str>),
    Whole,
}

/// How much of an item is built: what the rules of `definitions` can do today, and what code of ours
/// does (`own_code`, its word in [`OWN_CODE`]). **The one place that says so.** It goes by the rules
/// ([`crate::Rule::not_built`]), so an item is built by itself once a definition of files or registry
/// entries does its job, and one whose whole definition is an edit inside a database isn't.
pub fn built<'a>(definitions: impl IntoIterator<Item = &'a Item>, own_code: Option<&str>) -> Built {
    let mut some = own_code.is_some();
    let mut missing = Vec::new();
    for rule in definitions.into_iter().flat_map(|d| &d.rules) {
        match rule.not_built() {
            None => some = true,
            Some(part) if !missing.contains(&part) => missing.push(part),
            Some(_) => {}
        }
    }
    match (some, missing.is_empty()) {
        (false, _) => Built::Not,
        (true, true) => Built::Whole,
        (true, false) => Built::Partly(missing),
    }
}

/// [`built`] for definitions named by their ids. The vendored ones are read when this is first asked.
pub fn built_by<T: AsRef<str>>(ids: &[T], own_code: Option<&str>) -> Built {
    static BY_ID: OnceLock<HashMap<&'static str, &'static Item>> = OnceLock::new();
    let by_id = BY_ID.get_or_init(|| {
        let all = crate::definitions();
        let items = all.items.iter().chain(&all.not_offered);
        items.map(|d| (d.id.as_str(), d)).collect()
    });
    let named = ids.iter().filter_map(|id| by_id.get(id.as_ref()).copied());
    built(named, own_code)
}

/// A Winapp2 entry that does the same job as one of the page's items, without being one of its
/// definitions.
#[derive(Clone, Copy, Debug)]
pub struct Repeat {
    /// The entry's id.
    pub entry: &'static str,
    /// The page item's id.
    pub item: &'static str,
    /// Why they are the same job.
    pub why: &'static str,
}

/// The entries the Applications tab leaves out because an item of the page does their job, each
/// only once that item does something ([`repeated`]): until then it is the only one that works.
/// **Only an entry whose every rule the item covers belongs here**, loses included: one that
/// deletes more (`Windows Shell` beside Thumbnail Cache) stays listed. An entry that is one of an
/// item's definitions is left out by that alone.
pub const REPEATS: &[Repeat] = &[Repeat {
    entry: "winapp2/Windows Recycle Bin",
    item: "mcl/system/empty-recycle-bin",
    why: "it deletes the files in the system drive's Recycle Bin; the item empties every drive's",
}];

/// The entries of [`REPEATS`] to leave out beside the items `page`: those whose item does something
/// ([`built`]; `own_code`: [`own_code`] in the app).
pub fn repeated(
    page: &[PageItem],
    own_code: fn(&str) -> Option<&'static str>,
) -> impl Iterator<Item = &'static str> {
    REPEATS
        .iter()
        .filter(move |r| {
            page.iter()
                .any(|p| p.id == r.item && built_by(p.definitions, own_code(p.id)) != Built::Not)
        })
        .map(|r| r.entry)
}

/// The Applications tab's own groups, each with the definitions' heading whose entries tell
/// whether its application is installed. The group shows only when one of those entries is
/// detected; the heading's entries themselves aren't listed again (the group covers them).
pub const APP_GROUPS: &[(&str, &str)] = &[
    ("Firefox", "Mozilla Firefox Web Browser"),
    (CHROME, "Google Chrome Web Browser"),
];

/// The definitions' headings the Windows tab's own groups cover: their entries aren't listed on
/// the Applications tab (Edge is part of Windows, and has its group there).
pub const WINDOWS_TAB_HEADINGS: &[&str] = &["Microsoft Edge Web Browser"];
