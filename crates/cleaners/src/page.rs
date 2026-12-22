//! The Custom Clean page's own items (the lists in the app's `pages/custom.rs`), each mapped
//! onto the definition items that do its job.
//!
//! An item with no definition (`&[]`) needs Mister Cleaner's own code: the Recycle Bin's API, the
//! clipboard, the DNS cache, edits inside a browser's database, and the others. Those are built
//! with the change engine, never guessed from a definition that does something else.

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
    tab: Tab,
    group: &'static str,
    label: &'static str,
    default_on: bool,
    definitions: &'static [&'static str],
) -> PageItem {
    PageItem {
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
    item(W, EDGE, "Internet Cache", true, &["bleachbit/microsoft_edge/cache"]),
    item(W, EDGE, "Cookies", false, &["bleachbit/microsoft_edge/cookies"]),
    item(W, EDGE, "Internet History", false, &["bleachbit/microsoft_edge/history"]),
    item(W, EDGE, "Download History", false, &[]),
    item(W, EDGE, "Last Download Location", false, &[]),
    item(W, EDGE, "Session", false, &["bleachbit/microsoft_edge/session"]),
    item(W, EDGE, "Saved Form Information", false, &["bleachbit/microsoft_edge/form_history"]),
    item(W, EDGE, "Saved Passwords", false, &["bleachbit/microsoft_edge/passwords"]),
    item(W, EDGE, "Compact Databases", false, &["bleachbit/microsoft_edge/vacuum"]),
    item(W, IE, "Temporary Internet Files", false, &["bleachbit/internet_explorer/cache"]),
    item(W, IE, "History", false, &["bleachbit/internet_explorer/history"]),
    item(W, IE, "Cookies", false, &["bleachbit/internet_explorer/cookies"]),
    // BleachBit's History item clears the typed addresses too.
    item(W, IE, "Recently Typed URLs", false, &["bleachbit/internet_explorer/history"]),
    item(W, IE, "Index.dat files", false, &[]),
    item(W, IE, "Last Download Location", false, &[]),
    item(W, IE, "Autocomplete Form History", false, &["bleachbit/internet_explorer/forms"]),
    item(W, IE, "Saved Passwords", false, &[]),
    item(W, EXPLORER, "Recent Documents", false, &["bleachbit/windows_explorer/recent_documents", "winapp2/Windows Recent Documents"]),
    item(W, EXPLORER, "Run (in Start Menu)", false, &["bleachbit/windows_explorer/run"]),
    item(W, EXPLORER, "Other Explorer MRUs", false, &["bleachbit/windows_explorer/mru"]),
    item(W, EXPLORER, "Thumbnail Cache", true, &["bleachbit/windows_explorer/thumbnails"]),
    item(W, EXPLORER, "Taskbar Jump Lists", false, &["winapp2/Windows Taskbar"]),
    item(W, EXPLORER, "Network Passwords", false, &[]),
    item(W, "System", "Empty Recycle Bin", false, &[]),
    item(W, "System", "Temporary Files", true, &["winapp2/Windows Temporary Files"]),
    item(W, "System", "Clipboard", false, &[]),
    item(W, "System", "Memory Dumps", false, &[]),
    item(W, "System", "Chkdsk File Fragments", false, &[]),
    item(W, "System", "Windows Log Files", false, &["winapp2/Windows Logs"]),
    item(W, "System", "Windows Error Reporting", false, &["winapp2/Windows Error Reporting"]),
    item(W, "System", "DNS Cache", true, &[]),
    item(W, "System", "Font Cache", false, &["winapp2/Windows Font Cache"]),
    item(W, "System", "Start Menu Shortcuts", false, &[]),
    item(W, "System", "Desktop Shortcuts", false, &[]),
    item(W, "Advanced", "Windows Event Logs", false, &["winapp2/Windows Event Logs"]),
    item(W, "Advanced", "Old Prefetch data", false, &[]),
    item(W, "Advanced", "Menu Order Cache", false, &[]),
    item(W, "Advanced", "Tray Notifications Cache", false, &[]),
    item(W, "Advanced", "Window Size/Location Cache", false, &[]),
    item(W, "Advanced", "Environment Path", false, &[]),
    item(W, "Advanced", "User Assist History", false, &[]),
    item(W, "Advanced", "IIS Log Files", false, &[]),
    item(W, "Advanced", "Old Windows Installation", false, &[]),
    item(W, "Advanced", "Custom Files and Folders", false, &[]),
    item(W, "Advanced", "Wipe Free Space", false, &[]),
    // Applications tab.
    item(A, "Firefox", "Internet Cache", true, &["bleachbit/firefox/cache"]),
    item(A, "Firefox", "Internet History", false, &["bleachbit/firefox/url_history"]),
    item(A, "Firefox", "Cookies", false, &["bleachbit/firefox/cookies"]),
    item(A, "Firefox", "Download History", false, &[]),
    item(A, "Firefox", "Session", false, &["bleachbit/firefox/session"]),
    item(A, "Firefox", "Saved Form Information", false, &["bleachbit/firefox/forms"]),
    item(A, "Firefox", "Saved Passwords", false, &["bleachbit/firefox/passwords"]),
    item(A, "Firefox", "Compact Databases", false, &["bleachbit/firefox/vacuum"]),
    item(A, CHROME, "Internet Cache", true, &["bleachbit/google_chrome/cache"]),
    item(A, CHROME, "Internet History", false, &["bleachbit/google_chrome/history"]),
    item(A, CHROME, "Cookies", false, &["bleachbit/google_chrome/cookies"]),
    item(A, CHROME, "Download History", false, &[]),
    item(A, CHROME, "Last Download Location", false, &[]),
    item(A, CHROME, "Session", false, &["bleachbit/google_chrome/session"]),
    item(A, CHROME, "Saved Form Information", false, &["bleachbit/google_chrome/form_history"]),
    item(A, CHROME, "Saved Passwords", false, &["bleachbit/google_chrome/passwords"]),
    item(A, CHROME, "Compact Databases", false, &["bleachbit/google_chrome/vacuum"]),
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
