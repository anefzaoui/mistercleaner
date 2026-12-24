//! Made-up results for tests and pictures (`MCL_HEALTH_DEMO`, debug and `dev` builds): what is on
//! the PC a picture is taken on is nobody else's business.
//!
//! - `checking`, `cancelled`: those states;
//! - `summary`: the four cards; `privacy`, `space`, `speed`, `security`: the page behind each;
//! - `clean`: everything was looked at and nothing is to do;
//! - `unticked`: every safe item is unticked on Custom Clean; `unticked-privacy`: the page behind;
//! - `gaps`: some of it couldn't be looked at; `gaps-space`, `gaps-security`: the pages behind;
//! - `failed`: nothing could be.
//!
//! `MCL_HEALTH=1` clicks Start instead, on a test profile only (`MCL_TEST_PROFILE`). A copy on a
//! test profile, and a test, never ask this PC about its protections: they get [`protections`].

use mcl_health::cards::{Files, Startup, Topic};
use mcl_health::protection::{Kind, Protection, Standing};

use super::check::{Found, Item, Progress};
use crate::appicons::{self, Known, Stock};
use crate::cleaning::task::Finding;

/// Windows 11's, for the made-up PC.
pub const BUILD: u32 = 26100;

/// Whether this copy must not ask the PC it runs on.
pub fn only_made_up() -> bool {
    cfg!(test) || !crate::cleaning::account::current_is_own()
}

/// A development switch's value, in debug and `dev` builds.
pub fn switch(name: &str) -> Option<String> {
    if !cfg!(any(debug_assertions, feature = "dev")) {
        return None;
    }
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

fn protection(kind: Kind, standing: Standing, says: &str) -> Protection {
    Protection {
        standing,
        says: says.into(),
        ..Protection::unanswered(kind)
    }
}

/// The made-up PC's: its firewall is off for one kind of network.
pub fn protections() -> Vec<Protection> {
    use Standing::*;
    vec![
        protection(Kind::Antivirus, On, "Example Shield: on, up to date"),
        protection(
            Kind::Firewall,
            Attention,
            "Windows' firewall: off for the public network",
        ),
        protection(
            Kind::Updates,
            On,
            "On. Windows last looked for some 5 hours ago",
        ),
        protection(
            Kind::Uac,
            On,
            "On: notify when apps make changes (the default)",
        ),
    ]
}

/// A check half way.
pub fn progress() -> Progress {
    Progress {
        fraction: 0.46,
        steps: [
            (
                "Browser files and leftovers",
                "Example Browser - Internet Cache".into(),
            ),
            ("Programs that start with Windows", "Done".into()),
            ("Windows' protections", "2 of 4 answered".into()),
        ],
    }
}

/// The made-up results `which` asks for, and the card whose page is open.
pub fn found(which: &str) -> Option<(Found, Option<Topic>)> {
    let open = match which {
        "privacy" | "unticked-privacy" => Some(Topic::Privacy),
        "space" | "gaps-space" => Some(Topic::Space),
        "speed" => Some(Topic::Speed),
        "security" | "gaps-security" => Some(Topic::Security),
        "summary" | "clean" | "unticked" | "gaps" | "failed" => None,
        _ => return None,
    };
    let mut items = items();
    let mut protections = protections();
    let mut startup = Ok(Startup {
        on: 10,
        off: 2,
        account: Some("someone".into()),
        ..Startup::default()
    });
    let mut unticked = [0, 1];
    match which {
        "clean" => {
            for i in &mut items {
                i.finding = Finding {
                    label: i.finding.label.clone(),
                    ..Finding::default()
                };
            }
            protections[1] = protection(
                Kind::Firewall,
                Standing::On,
                "Windows' firewall: on for every kind of network",
            );
            startup = Ok(Startup::default());
            unticked = [0, 0];
        }
        "gaps" | "gaps-space" | "gaps-security" => {
            items[4].finding.skipped = 14;
            items[7].finding.cut_short = true;
            protections[0] = Protection::unanswered(Kind::Antivirus);
            startup = Ok(Startup {
                on: 3,
                unread: vec!["HKLM:Run".into()],
                ..Startup::default()
            });
        }
        "unticked" | "unticked-privacy" => {
            items.clear();
            unticked = [3, 5];
        }
        "failed" => {
            items.clear();
            protections = Kind::ALL.map(Protection::unanswered).to_vec();
            startup = Err("Windows didn't answer in time.".into());
        }
        _ => {}
    }
    let sum = |topic, unticked| {
        let mut f = Files {
            unticked,
            ..Files::default()
        };
        for i in items.iter().filter(|i| i.topic == topic) {
            f.items += 1;
            f.files += i.finding.files;
            f.bytes += i.finding.bytes;
            f.registry += i.finding.registry;
            f.skipped += i.finding.skipped;
            f.cut_short |= i.finding.cut_short;
        }
        f
    };
    let files = if which == "failed" {
        Err("Something went wrong inside Mister Cleaner; the log has the details.".into())
    } else {
        Ok([
            sum(Topic::Privacy, unticked[0]),
            sum(Topic::Space, unticked[1]),
        ])
    };
    let found = Found {
        items,
        files,
        startup,
        protections,
        build: BUILD,
    };
    Some((found, open))
}

/// Programs that don't exist, and Windows' own.
fn items() -> Vec<Item> {
    use Topic::{Privacy, Space};
    const MB: u64 = 1024 * 1024;
    let browser = Known {
        kind: appicons::Kind::Browser,
        ..Known::default()
    };
    let program = |file: &str| Known {
        exe: Some(format!(r"%SystemRoot%\{file}")),
        ..Known::default()
    };
    let stock = |s| Known {
        stock: Some(s),
        ..Known::default()
    };
    let rows = [
        (
            Privacy,
            "Example Browser",
            "Internet Cache",
            browser.clone(),
            5120,
            812 * MB,
            0,
        ),
        (
            Privacy,
            "Example Browser",
            "Code Cache",
            browser.clone(),
            640,
            96 * MB,
            0,
        ),
        (
            Privacy,
            "Other Browser",
            "Internet Cache",
            browser,
            88,
            7 * MB,
            0,
        ),
        (
            Space,
            "System",
            "Temporary Files",
            stock(Stock::Document),
            1931,
            1460 * MB,
            0,
        ),
        (
            Space,
            "Windows Explorer",
            "Thumbnail Cache",
            program("explorer.exe"),
            14,
            230 * MB,
            0,
        ),
        (
            Space,
            "System",
            "Font Cache",
            program(r"System32\fontview.exe"),
            3,
            18 * MB,
            0,
        ),
        (
            Space,
            "Applications",
            "Example Editor Logs",
            program("notepad.exe"),
            212,
            41 * MB,
            6,
        ),
        (
            Space,
            "Utilities",
            "Archive Tool Leftovers",
            Known {
                kind: appicons::Kind::Archiver,
                ..Known::default()
            },
            9,
            1200,
            0,
        ),
    ];
    rows.into_iter()
        .map(
            |(topic, program, label, icon, files, bytes, registry)| Item {
                topic,
                program: program.into(),
                icon: Known {
                    name: label.into(),
                    ..icon
                },
                finding: Finding {
                    label: label.into(),
                    files,
                    bytes,
                    registry,
                    ..Finding::default()
                },
            },
        )
        .collect()
}
