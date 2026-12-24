//! Made-up programs for the tab's published screenshots (`MCL_PROGRAMS_DEMO`, debug and `dev`
//! builds): what the PC a shot is taken on has is nobody else's business.
//!
//! `MCL_PROGRAMS_DEMO` opens the tab, and is `eea` (Windows 11 in France), or another PC: `us`
//! (Edge stays), `win81` (OneDrive stays), `win7`, `none` (nothing found), `unread` (nothing could
//! be read), `norun` (what runs isn't known), `measuring`, `reading`. `MCL_PROGRAMS_ROW` is the selected row's place from the top,
//! from 0.

use std::sync::Arc;
use std::time::Duration;

use mcl_debloat::programs::{Cloud, Facts, OneDrive, Online, Program, Scope, Which};

use super::look::Read;
use super::read::Source;
use crate::pages::debloat::demo::var;

/// The made-up source, when one is asked for.
pub fn source() -> Option<Source> {
    let word = var("MCL_PROGRAMS_DEMO")?;
    let read: fn() -> Read = match word.as_str() {
        "us" => || pc(26100, 244),
        "win81" => || pc(9600, 244),
        "win7" => || pc(7601, 244),
        "none" => || {
            of(Facts {
                build: 26100,
                ..Facts::default()
            })
        },
        "unread" => || {
            of(Facts {
                unread: Which::ALL.to_vec(),
                ..Facts::default()
            })
        },
        "measuring" => || {
            let read = pc(26100, 84);
            let mut facts = read.facts.as_ref().clone();
            facts.onedrive.cloud = Cloud::Counting;
            facts.programs.iter_mut().for_each(|p| p.size = None);
            of(facts)
        },
        // Windows didn't say what runs.
        "norun" => || {
            let mut facts = pc(26100, 84).facts.as_ref().clone();
            facts.programs.iter_mut().for_each(|p| p.running = None);
            of(facts)
        },
        "reading" => || {
            std::thread::sleep(Duration::from_secs(3600));
            Read::default()
        },
        // Any other word too: a mistyped one never shows this PC's programs.
        _ => || pc(26100, 84),
    };
    let measure: fn(&Read) -> Facts = match word.as_str() {
        // What is still counted says so.
        "measuring" => |read| {
            std::thread::sleep(Duration::from_secs(3600));
            read.facts.as_ref().clone()
        },
        _ => |read| read.facts.as_ref().clone(),
    };
    Some(Source { read, measure })
}

/// Whether the tab opens first, for a shot of it.
pub fn open() -> bool {
    var("MCL_PROGRAMS_DEMO").is_some()
}

/// The place of the row a shot has selected.
pub fn row() -> Option<usize> {
    var("MCL_PROGRAMS_ROW")?.parse().ok()
}

fn of(facts: Facts) -> Read {
    Read {
        facts: Arc::new(facts),
        ..Read::default()
    }
}

/// An invented PC with this Windows, set up in this place.
fn pc(build: u32, region: u32) -> Read {
    const MIB: u64 = 1 << 20;
    #[rustfmt::skip]
    let all = [
        (Which::Edge, "Microsoft Edge", Scope::Pc, "143.0.3650.80", 742, true),
        (Which::WebView2, "Microsoft Edge WebView2 Runtime", Scope::Pc, "143.0.3650.80", 698, true),
        (Which::OneDrive, "Microsoft OneDrive", Scope::Account, "25.222.1112.2", 431, true),
        (Which::Teams, "Microsoft Teams classic", Scope::Account, "1.8.00.1362", 612, false),
        (Which::TeamsInstaller, "Teams Machine-Wide Installer", Scope::Pc, "1.8.0.1362", 122, false),
        (Which::Office, "Microsoft 365", Scope::Pc, "16.0.19426.20170", 3174, false),
        (Which::Office, "Microsoft OneNote", Scope::Pc, "16.0.19426.20170", 3174, false),
    ];
    let program =
        |(which, name, scope, version, mib, running): (_, &str, _, &str, u64, _)| Program {
            which,
            name: name.into(),
            scope,
            version: Some(version.into()),
            size: Some(mib * MIB),
            running: Some(running),
            uninstaller: true,
            no_remove: false,
            icon: None,
        };
    of(Facts {
        build,
        region: Some(region),
        programs: all.into_iter().map(program).collect(),
        unread: Vec::new(),
        edge_held: Some(false),
        edge_default: Some(true),
        other_browser: Some(false),
        onedrive: OneDrive {
            signed_in: Some(true),
            cloud: Cloud::Counted(Online {
                files: 1284,
                more: false,
            }),
            folders: vec!["Desktop", "Documents"],
        },
    })
}
