//! Made-up lists for tests and published pictures (`MCL_OPTIONS_DEMO=1`, debug and `dev` builds): the
//! sites and folders of the PC a picture is taken on are nobody else's business. With it no browser's
//! file is read and nothing is saved. `MCL_OPTIONS_DEMO=empty`, `reading`, `late`, `unread` and
//! `unsure` show the pages' other states.

use mcl_lists::cookies::{Found, FoundSite, NotRead};
use mcl_lists::places::{At, Programs};
use mcl_lists::schedule::{Often, Plan, When};
use mcl_lists::{Entry, Exclusion, Folders, Inclusion, List, Lists, Look, Places, Site};
use serde_json::json;

use super::lists::Saved;

/// The made-up state asked for.
pub fn asked_for() -> Option<String> {
    if !cfg!(any(debug_assertions, feature = "dev")) {
        return None;
    }
    std::env::var("MCL_OPTIONS_DEMO")
        .ok()
        .filter(|v| !v.is_empty())
}

fn list<T, E: std::fmt::Debug>(all: Vec<Result<T, E>>) -> List<T> {
    List(all.into_iter().flatten().map(Entry::Known).collect())
}

pub fn saved(which: &str) -> Saved {
    if which == "empty" {
        return Saved::default();
    }
    let mut exclude = list(vec![
        Exclusion::folder(r"D:\Work\Reports"),
        Exclusion::file(r"C:\Users\someone\Downloads\ticket.pdf"),
        Exclusion::kinds("", "*.pst; *.ost"),
        Exclusion::kinds(r"D:\Photos", "*.raw"),
        Exclusion::key(r"HKCU\Software\Example Editor\Recent", ""),
        Exclusion::key(r"HKCU\Software\Example Player", "LastFile"),
    ]);
    if which == "unread" {
        exclude
            .0
            .push(Entry::Unknown(json!({ "type": "drive", "letter": "E" })));
    }
    Saved {
        lists: Lists {
            exclude,
            include: list(vec![
                Inclusion::folder(r"D:\Render cache", "", true, false),
                Inclusion::folder(r"C:\Users\someone\builds", "*.log; *.tmp", true, false),
                Inclusion::file(r"C:\Users\someone\old notes.txt"),
                Inclusion::folder(r"C:\Program Files\Example Editor", "", true, false),
            ]),
            cookies: list(vec![
                Site::new("bank.example"),
                Site::new("mail.example.org"),
                Site::new("shop.example"),
            ]),
            unsure: which == "unsure",
        },
        plan: Plan {
            often: Often::Weekly(4),
            hour: 18,
            minute: 30,
            ..Plan::default()
        },
        plan_unread: which == "unread",
    }
}

/// No disk is asked for made-up places: each is where its name says.
struct NoDisk;

impl Look for NoDisk {
    fn at(&self, _: &str) -> At {
        At::Nothing
    }
    fn real(&self, path: &str) -> Option<String> {
        Some(path.to_owned())
    }
    fn programs(&self, _: &str, _: bool) -> Programs {
        Programs::Unread
    }
    fn drive(&self, _: &str) -> Option<u32> {
        None
    }
}

/// Places of an account that doesn't exist.
pub fn places() -> Places {
    let env = mcl_cleaners::Env::new()
        .with("WinDir", r"C:\Windows")
        .with("ProgramFiles", r"C:\Program Files")
        .with("ProgramData", r"C:\ProgramData")
        .with("UserProfile", r"C:\Users\someone");
    Places::new(&env, Some(&Folders::default()), [], &NoDisk)
}

pub fn found() -> Found {
    let edge = "Microsoft Edge";
    let site = |name: &str, cookies, browsers: &[&str]| {
        Site::new(name).ok().map(|site| FoundSite {
            site,
            cookies,
            browsers: browsers.iter().map(|b| (*b).to_owned()).collect(),
        })
    };
    Found {
        sites: [
            site("ads.example.net", 14, &[edge, "Firefox"]),
            site("bank.example", 6, &["Firefox"]),
            site("forum.example.org", 3, &["Firefox"]),
            site("mail.example.org", 9, &[edge]),
            site("maps.example.com", 4, &[edge]),
            site("news.example.com", 21, &[edge, "Firefox"]),
            site("tracker.example.net", 32, &[edge, "Firefox"]),
            site("video.example.com", 11, &["Firefox"]),
        ]
        .into_iter()
        .flatten()
        .collect(),
        not_read: vec![("Brave".to_owned(), NotRead::InUse)],
    }
}

/// The time in a made-up picture.
pub const NOW: When = When {
    year: 2026,
    month: 12,
    day: 24,
    hour: 9,
    minute: 30,
};
