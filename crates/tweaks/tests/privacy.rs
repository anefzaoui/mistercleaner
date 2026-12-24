//! What the privacy and AI tweaks (`data/privacy.toml`) promise beyond the format's own rules.

use mcl_changes::RegValue;
use mcl_tweaks::{Catalog, Kind, Licence, Proof, Set, Tweak, What};

fn tweaks() -> Vec<Tweak> {
    read_only_mine(Catalog::shipped().unwrap())
}

fn read_only_mine(catalog: Catalog) -> Vec<Tweak> {
    let mine = include_str!("../data/privacy.toml");
    let is_mine = |t: &Tweak| mine.contains(&format!("\nid = \"{}\"\n", t.id));
    catalog.tweaks.into_iter().filter(is_mine).collect()
}

/// Every registry value the tweaks set: the tweak's id, the value's name, and what on sets.
fn values(tweaks: &[Tweak]) -> Vec<(&str, &str, &Set)> {
    let mut out = Vec::new();
    for t in tweaks {
        for step in &t.steps {
            if let What::Value { place, on, .. } = &step.what {
                out.push((t.id.as_str(), place.name.as_str(), on));
            }
        }
    }
    out
}

/// Off (0) is honoured on Enterprise and Education only; elsewhere Windows takes it as required
/// (1), so a switch that says "off" would not be true.
#[test]
fn diagnostic_data_goes_down_to_required() {
    let tweaks = tweaks();
    let level: Vec<_> = values(&tweaks)
        .into_iter()
        .filter(|(_, name, _)| *name == "AllowTelemetry")
        .collect();
    assert_eq!(level.len(), 1);
    assert_eq!(*level[0].2, Set::Value(RegValue::dword(1)));
}

/// The policies about what apps may use have three states: 1 would force the apps' way open.
#[test]
fn what_apps_may_use_is_denied_and_never_forced_open() {
    let tweaks = tweaks();
    let apps: Vec<_> = values(&tweaks)
        .into_iter()
        .filter(|(_, name, _)| name.starts_with("LetApps"))
        .collect();
    assert!(apps.len() > 20);
    for (id, name, on) in apps {
        assert_eq!(*on, Set::Value(RegValue::dword(2)), "{id}: {name}");
    }
}

/// What can't be brought back by the switch is asked about first.
#[test]
fn what_deletes_for_good_asks_first() {
    let tweaks = tweaks();
    for (id, name, _) in values(&tweaks) {
        if [
            "AllowRecallEnablement",
            "DisableAIDataAnalysis",
            "ClearRecentDocsOnExit",
        ]
        .contains(&name)
        {
            let t = tweaks.iter().find(|t| t.id == id).unwrap();
            assert_eq!(t.kind, Kind::Confirm, "{id}: {name}");
            assert!(t.warning.is_some(), "{id}");
        }
    }
}

/// A value known only from other projects is shown to nobody until it was tried on that Windows.
#[test]
fn undocumented_values_wait_until_they_were_tried() {
    let mut undocumented = 0;
    for t in tweaks() {
        let projects = t
            .sources
            .iter()
            .filter(|s| matches!(s.licence, Licence::Adapted(_)))
            .count();
        if projects > 0 {
            undocumented += 1;
            assert!(projects > 1, "{}: one project alone is no source", t.id);
            for range in &t.windows {
                assert!(!matches!(range.proof, Proof::Page(_)), "{}", t.id);
            }
        }
    }
    assert!(undocumented > 0);
}

/// Left out on purpose: they break signing in, notifications or updates, or hide the questions
/// about privacy and leave Windows' own answers.
#[test]
fn what_breaks_other_things_stays_out() {
    let tweaks = tweaks();
    for (id, name, _) in values(&tweaks) {
        assert!(
            ![
                "NoConnectedUser",
                "DisableUserAuth",
                "NoCloudApplicationNotification",
                "LetAppsAccessPasskeys",
                "LetAppsAccessPasskeysEnumeration",
                "DisablePrivacyExperience",
            ]
            .contains(&name),
            "{id}: {name}"
        );
    }
}

/// Edge's policies that Microsoft's pages say work with a personal Microsoft account too ("Applies
/// to a profile that is signed in with a Microsoft account: Yes").
const EDGE_FOR_EVERYONE: &[&str] = &["GenAILocalFoundationalModelSettings"];

/// Most of Edge's policies pass over a profile that is signed in with a personal account, and most
/// people have one: such a tweak says so before anybody relies on it. In every area's file.
#[test]
fn edge_says_when_a_personal_account_is_left_out() {
    let mut found = 0;
    for t in Catalog::shipped().unwrap().tweaks {
        for step in &t.steps {
            let What::Value { place, .. } = &step.what else {
                continue;
            };
            let edge = place
                .key
                .path
                .eq_ignore_ascii_case(r"SOFTWARE\Policies\Microsoft\Edge");
            if !edge || EDGE_FOR_EVERYONE.contains(&place.name.as_str()) {
                continue;
            }
            found += 1;
            let said = format!("{} {}", t.does, t.warning.as_deref().unwrap_or_default());
            assert!(
                said.contains("personal Microsoft account"),
                "{}: {} doesn't work with a personal Microsoft account (or name it in \
                 EDGE_FOR_EVERYONE, if its page says it does)",
                t.id,
                place.name
            );
        }
    }
    assert!(found > 0);
}
