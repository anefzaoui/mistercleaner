//! Every form, order and rejection of tests/version-cases.json, the table a release script that
//! needs the same forms is to be tested against too.
use mcl_version::{Version, newer};
use serde_json::Value;

fn cases() -> Value {
    serde_json::from_str(include_str!("version-cases.json")).unwrap()
}

/// Windows' four numbers as Windows takes them: four parts, each at most 65535.
fn windows_safe(win4: &str) -> bool {
    let parts: Vec<&str> = win4.split('.').collect();
    parts.len() == 4 && parts.iter().all(|p| p.parse::<u16>().is_ok())
}

#[test]
fn every_row_has_its_forms() {
    for row in cases()["rows"].as_array().unwrap() {
        let s = row["v"].as_str().unwrap();
        let v = Version::parse(s).unwrap();
        assert_eq!(v.display(), row["display"].as_str().unwrap(), "{s}");
        assert_eq!(v.base(), row["base"].as_str().unwrap(), "{s}");
        assert_eq!(v.pre.map(u64::from), row["pre"].as_u64(), "{s}");
        assert_eq!(v.is_pre(), !row["pre"].is_null(), "{s}");
        assert_eq!(v.tag(), row["tag"].as_str().unwrap(), "{s}");
        assert_eq!(v.win4_text(), row["win4"].as_str().unwrap(), "{s}");
        assert!(windows_safe(&v.win4_text()), "{s}: {}", v.win4_text());
        assert_eq!(mcl_version::is_pre(s), v.is_pre(), "{s}");
        assert_eq!(mcl_version::tag_version(&v.tag()), Some(s), "{s}");
    }
}

#[test]
fn the_orders_hold_in_every_form() {
    for chain in cases()["order"].as_array().unwrap() {
        let chain: Vec<Version> = chain
            .as_array()
            .unwrap()
            .iter()
            .map(|v| Version::parse(v.as_str().unwrap()).unwrap())
            .collect();
        for (i, a) in chain.iter().enumerate() {
            assert!(windows_safe(&a.win4_text()), "{a}");
            for (j, b) in chain.iter().enumerate() {
                let (da, db) = (a.display(), b.display());
                assert_eq!(newer(&da, &db), i > j, "newer({da}, {db})");
                assert_eq!(
                    a.win4() > b.win4(),
                    i > j,
                    "win4 {} {}",
                    a.win4_text(),
                    b.win4_text()
                );
            }
        }
    }
}

#[test]
fn others_are_refused() {
    for s in cases()["invalid"].as_array().unwrap() {
        let s = s.as_str().unwrap();
        assert!(Version::parse(s).is_err(), "{s:?} accepted");
    }
}

#[test]
fn newer_follows_semver() {
    for c in cases()["newer"].as_array().unwrap() {
        let (a, b, want) = (
            c[0].as_str().unwrap(),
            c[1].as_str().unwrap(),
            c[2].as_bool().unwrap(),
        );
        assert_eq!(newer(a, b), want, "newer({a}, {b})");
    }
}

#[test]
fn tags_that_are_not_versions_are_refused() {
    assert_eq!(mcl_version::tag_version("v0.1.2"), Some("0.1.2"));
    assert_eq!(mcl_version::tag_version("next"), None);
    assert_eq!(mcl_version::tag_version("v1.x"), None);
    assert_eq!(mcl_version::tag_version(""), None);
}
