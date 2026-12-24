//! Made-up tweaks for the pages' published screenshots and their tests (`MCL_TWEAKS_DEMO`, debug and
//! `dev` builds): what is set on the PC a shot is taken on is nobody else's business.
//!
//! `MCL_TWEAKS_DEMO` is `made-up` (invented tweaks on the Privacy page, one for each state),
//! `reading` or `failed` (the same, in that state), or `shipped`: the tweaks Mister Cleaner comes
//! with, as on a new Windows 11 Pro, nothing read from the PC. `MCL_TWEAKS_SEARCH` fills the search
//! box, `MCL_TWEAKS_FILTER` is `on` or `all`. The chosen tweak: `MCL_LIST=tweaks` and
//! `MCL_LIST_SELECT=<row>`.

use std::time::Duration;

use mcl_tweaks::{Ask, Catalog, Edition, Fact, Facts, Set, Tweak, What, Windows, read};

use super::{Filter, Read};

fn var(name: &str) -> Option<String> {
    if !(cfg!(debug_assertions) || cfg!(feature = "dev")) {
        return None;
    }
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

pub fn source() -> Option<(Catalog, Read)> {
    let read: Read = match var("MCL_TWEAKS_DEMO")?.as_str() {
        "shipped" => return Some((Catalog::shipped().unwrap_or_default(), as_new as Read)),
        "reading" => |_| {
            std::thread::sleep(Duration::from_secs(3600));
            Facts::default()
        },
        "failed" => |_| panic!("made up"),
        // Any other word too: a mistyped one never reads this PC.
        _ => facts,
    };
    Some((made_up(), read))
}

pub fn search() -> String {
    var("MCL_TWEAKS_SEARCH").unwrap_or_default()
}

pub fn filter() -> Filter {
    match var("MCL_TWEAKS_FILTER").as_deref() {
        Some("on") => Filter::On,
        Some("all") => Filter::All,
        _ => Filter::ThisPc,
    }
}

/// Invented tweaks, checked by the reader as the real ones are.
pub fn made_up() -> Catalog {
    read(&[("made-up", include_str!("made-up.toml"))]).unwrap_or_default()
}

fn windows() -> Windows {
    Windows {
        build: 26100,
        edition: Some(Edition::Pro),
        managed: Some(false),
    }
}

/// Everything as Windows has it by default.
fn as_new(tweaks: &[Tweak]) -> Facts {
    let mut facts = Facts::new(windows(), Some("S-1-5-21-1-2-3-1001".into()));
    for t in tweaks {
        for p in &t.decided_by {
            facts.put(&Ask::Value(p.clone()), Fact::NoKey);
        }
        for step in t.steps.iter().filter(|s| s.is_for(26100)) {
            facts.put(&step.what.ask(), fact(&step.what, false));
        }
    }
    facts
}

/// What a step's target holds while its tweak is on, or off.
fn fact(what: &What, on: bool) -> Fact {
    match what {
        What::Value {
            on: yes, off: no, ..
        } => match if on { yes } else { no } {
            Set::Value(v) => Fact::Value(v.clone()),
            Set::NoValue => Fact::NoValue,
            Set::NoKey => Fact::NoKey,
        },
        What::Service {
            on: yes, off: no, ..
        } => Fact::Start(if on { *yes } else { *no }),
        What::Task { on: yes, .. } => Fact::Enabled(*yes == on),
    }
}

/// The made-up tweaks' states, by what their ids end with.
pub fn facts(tweaks: &[Tweak]) -> Facts {
    let mut facts = as_new(tweaks);
    for t in tweaks {
        for (i, step) in t.steps.iter().enumerate() {
            let ask = step.what.ask();
            match t.id.rsplit('-').next() {
                Some("on") => facts.put(&ask, fact(&step.what, true)),
                Some("partly") if i == 0 => facts.put(&ask, fact(&step.what, true)),
                Some("changed") if i == 0 => {
                    let odd = mcl_changes::RegValue::dword(7);
                    facts.put(&ask, Fact::Value(odd));
                }
                Some("unread") => facts.put(&ask, Fact::Unread("access is denied".into())),
                _ => {}
            }
        }
        if t.id.ends_with("-policy") {
            for p in &t.decided_by {
                let one = mcl_changes::RegValue::dword(1);
                facts.put(&Ask::Value(p.clone()), Fact::Value(one));
            }
        }
    }
    facts
}
