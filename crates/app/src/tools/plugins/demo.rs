//! Made-up browsers for tests and pictures (`MCL_TOOLS_DEMO`, debug and `dev` builds): what
//! somebody's browsers hold is nobody else's business. `1`, or another state of the page: `none`,
//! `empty`, `reading`, `late`, `failed`, `unread`, `closed`, `twice`, `many`, `explorer`.
//!
//! A copy that looks at a test profile (`MCL_TEST_PROFILE`) reads the browsers in it, as it would
//! read a person's.

use std::path::PathBuf;

use mcl_plugins::{Browser, By, Extension, Family, Icon, Unread, Why};

use super::{Tab, program};
use crate::appicons::Kind;

/// The made-up state asked for, if any. The app's own tests never read this PC's browsers.
pub fn asked_for() -> Option<String> {
    if !cfg!(any(debug_assertions, feature = "dev")) {
        return None;
    }
    std::env::var("MCL_TOOLS_DEMO")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| cfg!(test).then(|| "1".into()))
}

fn browser(name: &str, family: Family, profiles: usize) -> Browser {
    Browser {
        name: name.into(),
        heading: name.into(),
        family,
        folder: PathBuf::from(format!(r"C:\Users\someone\{name}")),
        packaged: name.ends_with("(Store app)"),
        profiles,
        extensions: Vec::new(),
        unread: Vec::new(),
        cut: false,
    }
}

type Made = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    By,
    bool,
    Kind,
);

fn tab(mut b: Browser, rows: &[Made]) -> Tab {
    for (i, (name, version, publisher, profile, by, on, _)) in rows.iter().enumerate() {
        let folder = PathBuf::from(format!(r"C:\Users\someone\{}\{profile}", b.name));
        b.extensions.push(Extension {
            id: format!("made-up-{i}"),
            name: name.to_string(),
            version: Some(version.to_string()).filter(|s| !s.is_empty()),
            publisher: Some(publisher.to_string()).filter(|s| !s.is_empty()),
            on: Some(*on),
            off: (!on).then_some("switched off in the browser"),
            by: *by,
            profile: profile.to_string(),
            file: Some(folder.join(format!("made-up-{i}"))),
            profile_folder: folder,
            icon: Icon::None,
        });
    }
    let mut icon = program(&b, None);
    // Nothing of this PC's: our own drawing.
    icon.app_path = None;
    let mut tab = Tab::new(&b, icon, Some(PathBuf::from(r"C:\Made up\browser.exe")));
    for (row, made) in tab.rows.iter_mut().zip(rows) {
        row.icon.kind = made.6;
    }
    tab
}

/// No browser: what the page's list stands on when there is none.
pub fn nothing() -> Tab {
    Tab::new(
        &browser("", Family::Chromium, 0),
        crate::appicons::Known::default(),
        None,
    )
}

/// The made-up browsers of state `which`.
pub fn tabs(which: &str) -> Vec<Tab> {
    use By::{Person, Policy, Program};
    use Kind::{App, Archiver, MediaPlayer, Office, SystemTool};
    if matches!(which, "none" | "reading" | "failed" | "closed") {
        return Vec::new();
    }
    let firefox: [Made; 4] = [
        (
            "Tab Garden",
            "3.1.0",
            "Example Project",
            "default-release",
            Person,
            true,
            App,
        ),
        (
            "Page Notes",
            "0.9.4",
            "Sample Notes Inc.",
            "default-release",
            Person,
            true,
            Office,
        ),
        (
            "Video Speed",
            "2.0",
            "Someone",
            "default-release",
            Person,
            false,
            MediaPlayer,
        ),
        (
            "Company Sign-in",
            "11.2",
            "Example Company",
            "work",
            Policy,
            true,
            SystemTool,
        ),
    ];
    let chrome: [Made; 6] = [
        (
            "Archive Helper",
            "5.2.1",
            "",
            "Home",
            Program,
            false,
            Archiver,
        ),
        (
            "Code Colours",
            "1.14",
            "Sample Tools",
            "Home",
            By::Developer,
            true,
            Kind::Developer,
        ),
        ("Price Watcher", "7.0.3", "", "Home", Person, true, App),
        (
            "Page Notes",
            "0.9.4",
            "Sample Notes Inc.",
            "Work",
            Person,
            true,
            Office,
        ),
        (
            "Company Sign-in",
            "11.2",
            "Example Company",
            "Work",
            Policy,
            true,
            SystemTool,
        ),
        (
            "Offline Documents",
            "1.80",
            "",
            "Work",
            By::Browser,
            true,
            Office,
        ),
    ];
    let mut out = vec![
        tab(browser("Firefox", Family::Firefox, 2), &firefox),
        tab(browser("Google Chrome", Family::Chromium, 2), &chrome),
        tab(
            browser("Microsoft Edge", Family::Chromium, 1),
            &chrome[2..3],
        ),
    ];
    match which {
        "empty" => out[0].rows.clear(),
        "unread" => {
            let mut b = browser("Firefox", Family::Firefox, 2);
            b.unread = vec![Unread {
                profile: "work".into(),
                file: "extensions.json".into(),
                why: Why::NotUnderstood,
            }];
            out[0] = tab(b, &firefox[..3]);
        }
        "twice" => {
            let name = "Firefox (Store app)";
            out.insert(1, tab(browser(name, Family::Firefox, 1), &firefox[..1]));
            out[1].program = None;
        }
        "many" => {
            for name in ["Brave", "Opera", "Vivaldi", "LibreWolf", "Waterfox"] {
                out.push(tab(browser(name, Family::Chromium, 1), &chrome[..2]));
            }
        }
        "explorer" => {
            let rows: [Made; 2] = [
                (
                    "Example Toolbar",
                    "",
                    "Example Company",
                    "",
                    Program,
                    true,
                    SystemTool,
                ),
                (
                    "Send to Notes",
                    "",
                    "Sample Notes Inc.",
                    "",
                    Program,
                    false,
                    Office,
                ),
            ];
            out.insert(
                0,
                tab(
                    browser("Internet Explorer", Family::InternetExplorer, 1),
                    &rows,
                ),
            );
        }
        _ => {}
    }
    out
}

/// The places that couldn't be looked at in state `which`.
pub fn unread(which: &str) -> Vec<String> {
    let closed = which == "closed";
    let said: Option<String> = closed.then(|| "%LocalAppData% couldn't be read".into());
    said.into_iter().collect()
}
