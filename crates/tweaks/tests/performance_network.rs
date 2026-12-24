//! The performance and network entries: what each sets, and that none of the well-known tweaks that
//! do nothing or harm (docs/tweaks-that-do-nothing.md) is ever offered.

use mcl_changes::RegValue;
use mcl_tweaks::{Catalog, Edition, Proof, Set, Tweak, What};

fn shipped() -> Vec<Tweak> {
    Catalog::shipped().unwrap().tweaks
}

fn find(id: &str) -> Tweak {
    let found = shipped().into_iter().find(|t| t.id == id);
    found.unwrap_or_else(|| panic!("no tweak {id}"))
}

/// The value names a tweak sets, with what they are when it is on.
fn on(t: &Tweak) -> Vec<(String, Set)> {
    let value = |w: &What| match w {
        What::Value { place, on, .. } => Some((place.name.clone(), on.clone())),
        _ => None,
    };
    t.steps.iter().filter_map(|s| value(&s.what)).collect()
}

/// Values the page says aren't offered. Each is named there, so nobody has to guess why.
const REFUSED: &[&str] = &[
    "AutoEndTasks",
    "DisableBackoff",
    "DisablePagingExecutive",
    "HungAppTimeout",
    "LargeSystemCache",
    "NetworkThrottlingIndex",
    "NonBestEffortLimit",
    "SvcHostSplitThresholdInKB",
    "SystemResponsiveness",
    "TcpAckFrequency",
    "WaitToKillAppTimeout",
    "WaitToKillServiceTimeout",
    "Win32PrioritySeparation",
];

#[test]
fn what_does_nothing_or_harms_is_not_offered() {
    let page = include_str!("../../../docs/tweaks-that-do-nothing.md");
    for name in REFUSED {
        assert!(page.contains(&format!("`{name}`")), "{name}: not explained");
    }
    for t in shipped() {
        for (name, _) in on(&t) {
            let refused = REFUSED.iter().any(|r| r.eq_ignore_ascii_case(&name));
            assert!(!refused, "{} sets {name}", t.id);
        }
        for s in &t.steps {
            if let What::Service { name, .. } = &s.what {
                assert!(!name.eq_ignore_ascii_case("SysMain"), "{}", t.id);
            }
        }
    }
}

/// Microsoft advises against turning IPv6 off, so the value only ever prefers IPv4.
#[test]
fn ipv6_is_never_turned_off() {
    let set = on(&find("network-prefer-ipv4"));
    let prefer = Set::Value(RegValue::dword(0x20));
    assert_eq!(set, [("DisabledComponents".to_owned(), prefer)]);
}

/// Switched off, the two policies bring back Windows' default: they are on, and every kind of
/// network is forbidden.
#[test]
fn network_mapping_is_forbidden_on_every_network() {
    let set = on(&find("network-mapping-off"));
    for driver in ["LLTDIO", "Rspndr"] {
        for (name, number) in [
            (format!("Enable{driver}"), 1),
            (format!("Allow{driver}OnDomain"), 0),
            (format!("Allow{driver}OnPublicNet"), 0),
            (format!("Prohibit{driver}OnPrivateNet"), 1),
        ] {
            let want = (name, Set::Value(RegValue::dword(number)));
            assert!(set.contains(&want), "{want:?}");
        }
    }
}

/// Microsoft's pages for these policies name no Home, so none is said to work there untried.
#[test]
fn a_policy_is_not_claimed_for_home() {
    let policy = |w: &What| matches!(w, What::Value { policy: true, .. });
    for t in shipped() {
        let ours = t.id.starts_with("performance-") || t.id.starts_with("network-");
        if !ours || !t.steps.iter().any(|s| policy(&s.what)) {
            continue;
        }
        for w in &t.windows {
            let home = w.editions.is_empty() || w.editions.contains(&Edition::Home);
            let page = matches!(w.proof, Proof::Page(_));
            assert!(!(home && page), "{} from {}", t.id, w.from);
        }
    }
}
