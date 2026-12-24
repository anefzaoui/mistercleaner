//! What holds for the tweaks of the area "look" beyond what the reader checks in every file.

use mcl_tweaks::{Catalog, Edition, FILES, Proof, Tweak, What, read};

fn look() -> Vec<Tweak> {
    let file = FILES.iter().find(|(area, _)| *area == "look").unwrap();
    let Catalog { tweaks } = read(&[*file]).unwrap_or_else(|p| {
        let lines: Vec<String> = p.iter().map(ToString::to_string).collect();
        panic!("{}", lines.join("\n"))
    });
    tweaks
}

/// Windows guards these itself (a driver refuses the write, or a hash says who made it), or they
/// switch hidden features: a tweak for them would fail or do harm.
#[test]
fn nothing_windows_guards_is_set() {
    let refused = [
        "taskbarda",
        "shellfeedstaskbarviewmode",
        "userchoice",
        "featuremanagement",
        "userpreferencesmask",
    ];
    for t in look() {
        for step in &t.steps {
            let place = step.what.place().to_lowercase();
            for r in refused {
                assert!(!place.contains(r), "{}: {place}", t.id);
            }
        }
    }
}

/// Microsoft's pages name Pro, Enterprise and Education for a policy, never Home: such a page is
/// no proof for Home.
#[test]
fn a_policy_is_not_said_to_work_on_home() {
    for t in look() {
        for w in &t.windows {
            let policy = t.steps.iter().any(|s| {
                let ours = s.from.unwrap_or(0) <= w.to.unwrap_or(u32::MAX)
                    && w.from <= s.to.unwrap_or(u32::MAX);
                ours && matches!(s.what, What::Value { policy: true, .. })
            });
            if policy && matches!(w.proof, Proof::Page(_)) {
                assert!(
                    !w.editions.is_empty() && !w.editions.contains(&Edition::Home),
                    "{}: from {}",
                    t.id,
                    w.from
                );
            }
        }
    }
}

/// A value no page of Microsoft's has is known from two projects at least.
#[test]
fn an_undocumented_value_has_two_projects() {
    for t in look() {
        let undocumented = t.windows.iter().any(
            |w| matches!(&w.proof, Proof::ToCheck(why) if why.starts_with("undocumented, only")),
        );
        let projects = t
            .sources
            .iter()
            .filter(|s| s.url.starts_with("https://github.com/"))
            .count();
        assert!(!undocumented || projects >= 2, "{}: {projects}", t.id);
    }
}
