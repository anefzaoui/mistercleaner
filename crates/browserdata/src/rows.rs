//! Which files each row of Custom Clean's page is about, in each browser's profiles.

use std::fs;
use std::path::{Path, PathBuf};

use mcl_cleaners::Env;

use crate::edits::Job;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Browser {
    Chrome,
    Edge,
    Firefox,
}

/// A row of the page that needs an edit inside a file.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    /// The page's own id (`mcl_cleaners::page`).
    pub id: &'static str,
    pub browser: Browser,
    pub job: Job,
    /// Inside a profile.
    pub files: &'static [&'static str],
}

const fn row(id: &'static str, browser: Browser, job: Job, files: &'static [&'static str]) -> Row {
    Row {
        id,
        browser,
        job,
        files,
    }
}

use Browser::{Chrome, Edge, Firefox};

pub const ROWS: &[Row] = &[
    row(
        "mcl/chrome/download-history",
        Chrome,
        Job::ChromiumDownloads,
        HISTORY,
    ),
    row(
        "mcl/edge/download-history",
        Edge,
        Job::ChromiumDownloads,
        HISTORY,
    ),
    row(
        "mcl/firefox/download-history",
        Firefox,
        Job::FirefoxDownloads,
        &["places.sqlite"],
    ),
    row(
        "mcl/chrome/last-download-location",
        Chrome,
        Job::ChromiumLastFolder,
        SETTINGS,
    ),
    row(
        "mcl/edge/last-download-location",
        Edge,
        Job::ChromiumLastFolder,
        SETTINGS,
    ),
    row(
        "mcl/chrome/saved-form-information",
        Chrome,
        Job::ChromiumForms,
        FORMS,
    ),
    row(
        "mcl/edge/saved-form-information",
        Edge,
        Job::ChromiumForms,
        FORMS,
    ),
    row(
        "mcl/chrome/compact-databases",
        Chrome,
        Job::Compact,
        CHROMIUM_DATABASES,
    ),
    row(
        "mcl/edge/compact-databases",
        Edge,
        Job::Compact,
        CHROMIUM_DATABASES,
    ),
    row(
        "mcl/firefox/compact-databases",
        Firefox,
        Job::Compact,
        FIREFOX_DATABASES,
    ),
];

const HISTORY: &[&str] = &["History"];
const FORMS: &[&str] = &["Web Data"];
const SETTINGS: &[&str] = &["Preferences"];

/// The ones that grow. `Network\` is where newer versions keep two of them.
const CHROMIUM_DATABASES: &[&str] = &[
    "History",
    "Favicons",
    "Web Data",
    "Top Sites",
    "Shortcuts",
    "Network Action Predictor",
    "Cookies",
    r"Network\Cookies",
    "Reporting and NEL",
    r"Network\Reporting and NEL",
];

const FIREFOX_DATABASES: &[&str] = &[
    "places.sqlite",
    "favicons.sqlite",
    "formhistory.sqlite",
    "cookies.sqlite",
    "content-prefs.sqlite",
    "permissions.sqlite",
    "webappsstore.sqlite",
];

/// Saved passwords, and the keys that open them: no row edits, copies or even opens one. Compacting
/// one would gain a few kilobytes.
pub const NEVER: &[&str] = &[
    "Login Data",
    "Login Data For Account",
    "key3.db",
    "key4.db",
    "logins.json",
    "logins-backup.json",
    "signons.sqlite",
    "cert8.db",
    "cert9.db",
];

impl Browser {
    /// The folder with its profiles: the variable it starts at, and the way from there.
    fn home(self) -> (&'static str, &'static str) {
        match self {
            Browser::Chrome => ("LocalAppData", r"Google\Chrome\User Data"),
            Browser::Edge => ("LocalAppData", r"Microsoft\Edge\User Data"),
            Browser::Firefox => ("AppData", r"Mozilla\Firefox\Profiles"),
        }
    }

    /// Whether a folder of that name there is a profile, as the vendored definitions have it.
    fn is_profile(self, name: &str) -> bool {
        match self {
            Browser::Chrome | Browser::Edge => name == "Default" || name.starts_with("Profile "),
            Browser::Firefox => true,
        }
    }
}

impl Row {
    pub fn of(id: &str) -> Option<&'static Row> {
        ROWS.iter().find(|r| r.id == id)
    }

    /// The row's files that are there, for the account `env` describes. No link is followed. Which of
    /// them may be edited is for `mcl_cleaners::sets::group` to say.
    pub fn find(&self, env: &Env) -> Vec<PathBuf> {
        let (variable, way) = self.browser.home();
        let mut found = Vec::new();
        for root in env.get(variable).unwrap_or_default() {
            let Some(home) = plain_folder(Path::new(root), way) else {
                continue;
            };
            let Ok(entries) = fs::read_dir(home) else {
                continue;
            };
            let mut profiles: Vec<PathBuf> = entries
                .flatten()
                .filter(|e| self.browser.is_profile(&e.file_name().to_string_lossy()))
                .map(|e| e.path())
                .collect();
            profiles.sort();
            for profile in profiles {
                found.extend(self.files.iter().filter_map(|f| plain_file(&profile, f)));
            }
        }
        found
    }
}

/// `way` below `root`, when each step of it is a folder and none a link.
fn plain_folder(root: &Path, way: &str) -> Option<PathBuf> {
    let mut at = root.to_path_buf();
    for name in way.split('\\').filter(|n| !n.is_empty()) {
        at.push(name);
        if !fs::symlink_metadata(&at).is_ok_and(|m| m.is_dir()) {
            return None;
        }
    }
    Some(at)
}

fn plain_file(profile: &Path, file: &str) -> Option<PathBuf> {
    let (folder, name) = file.rsplit_once('\\').unwrap_or(("", file));
    // The profile's own folder is looked at too.
    let above = profile.parent()?;
    let profile = plain_folder(above, profile.file_name()?.to_str()?)?;
    let path = plain_folder(&profile, folder)?.join(name);
    fs::symlink_metadata(&path)
        .is_ok_and(|m| m.is_file())
        .then_some(path)
}

#[cfg(test)]
mod tests {
    use mcl_cleaners::page::{PAGE_ITEMS, own_code};

    use super::*;

    #[test]
    fn each_row_is_one_of_the_page_and_still_does_nothing_there() {
        for row in ROWS {
            assert!(PAGE_ITEMS.iter().any(|p| p.id == row.id), "{}", row.id);
            assert_eq!(ROWS.iter().filter(|r| r.id == row.id).count(), 1);
            // Said to work only by the change that puts the copy in its place.
            assert_eq!(own_code(row.id), None, "{}", row.id);
        }
    }

    #[test]
    fn no_row_names_a_file_of_passwords_or_keys() {
        for file in ROWS.iter().flat_map(|r| r.files) {
            let name = file.rsplit('\\').next().unwrap();
            assert!(
                !NEVER.iter().any(|n| n.eq_ignore_ascii_case(name)),
                "{file}"
            );
        }
        for key in mcl_cleaners::kinds::KEYS {
            assert!(NEVER.contains(key), "{key}");
        }
    }
}
