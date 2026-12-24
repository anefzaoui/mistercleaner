//! Chrome, Edge, Brave, Opera, Vivaldi and the other browsers built on Chromium.
//!
//! A profile is a folder in `User Data` with a `Preferences` file; `Local State` beside them has
//! the names people gave their profiles. The extensions are in `extensions.settings`, by id, in
//! `Secure Preferences` (on Windows) or `Preferences`. The keys' meaning is Chromium's own:
//! extensions/browser/extension_prefs.cc, disable_reason.h, common/mojom/manifest.mojom.
//!
//! On Windows the browser signs that part of the file and checks it at each start
//! (chrome/browser/prefs/chrome_pref_service_factory.cc), so nothing outside may change it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::{
    By, Extension, Icon, MOST_EXTENSIONS, MOST_MANIFEST, MOST_PROFILES, MOST_SETTINGS, Pc, Profile,
    ProfileAt, Profiles, Unread, Why, below, json, text, words,
};

/// The browser's own profiles, which nobody uses.
const NOT_A_PERSONS: [&str; 2] = ["System Profile", "Guest Profile"];

/// The profiles below `data`.
pub fn profiles(pc: &dyn Pc, data: &Path) -> Profiles {
    let mut unread = Vec::new();
    let state: Option<Value> = match json(pc.read(&data.join("Local State"), MOST_SETTINGS)) {
        Ok(state) => state,
        Err(why) => {
            unread.push(Unread::new("", "Local State", why));
            None
        }
    };
    let named = |folder: &str| -> Option<String> {
        let all = state.as_ref()?.get("profile")?.get("info_cache")?;
        text(all.get(folder)?, "name")
    };
    // Opera's older layout: the data folder is itself the profile.
    let mut out = vec![ProfileAt {
        name: named("Default").unwrap_or_else(|| "Default".into()),
        folder: data.to_path_buf(),
    }];
    let names = pc.folders(data).unwrap_or_else(|| {
        unread.push(Unread::new("", "the browser's folder", Why::Closed));
        Default::default()
    });
    let a_profile = |f: &String| {
        let low = f.to_lowercase();
        // The names Chromium gives; a profile it knows by another name is in `Local State`.
        let own = low == "default" || low.starts_with("profile ") || named(f).is_some();
        own && !NOT_A_PERSONS.iter().any(|n| n.eq_ignore_ascii_case(f))
    };
    for (which, why) in [(&names.links, Why::Link), (&names.closed, Why::Closed)] {
        for f in which.iter().filter(|f| a_profile(f)).take(MOST_PROFILES) {
            let name = named(f).unwrap_or_else(|| f.clone());
            unread.push(Unread::new(&name, "its folder", why));
        }
    }
    let mut folders: Vec<String> = names.folders.into_iter().filter(a_profile).collect();
    // `Profile 2` before `Profile 10`.
    folders.sort_by_key(|f| (f.to_lowercase() != "default", f.len(), f.to_lowercase()));
    let cut = folders.len() > MOST_PROFILES;
    folders.truncate(MOST_PROFILES);
    out.extend(folders.into_iter().map(|f| ProfileAt {
        name: named(&f).unwrap_or_else(|| f.clone()),
        folder: data.join(&f),
    }));
    Profiles {
        all: out,
        unread,
        cut,
    }
}

/// The part of a settings file that is used; the rest is skipped as it is read.
#[derive(Deserialize)]
struct Settings {
    #[serde(default)]
    extensions: Option<Extensions>,
}

#[derive(Deserialize)]
struct Extensions {
    #[serde(default)]
    settings: Option<BTreeMap<String, Value>>,
}

/// One profile's extensions; none when `at` is no profile (it has no settings).
pub fn read(pc: &dyn Pc, at: &ProfileAt, language: &str) -> Option<Profile> {
    let mut out = Profile::default();
    let mut there = false;
    let mut all: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    // What is signed counts: it is taken in last.
    for file in ["Preferences", "Secure Preferences"] {
        match json::<Settings>(pc.read(&at.folder.join(file), MOST_SETTINGS)) {
            Ok(None) => {}
            Ok(Some(s)) => {
                there = true;
                let settings = s.extensions.and_then(|e| e.settings).unwrap_or_default();
                for (id, entry) in settings {
                    if let Value::Object(entry) = entry {
                        all.entry(id).or_default().extend(entry);
                    }
                }
            }
            Err(why) => {
                there = true;
                out.unread.push(Unread::new(&at.name, file, why));
            }
        }
    }
    if !there {
        return None;
    }
    for (id, entry) in all {
        if out.extensions.len() == MOST_EXTENSIONS {
            out.cut = true;
            break;
        }
        out.extensions
            .extend(extension(pc, at, language, id, &Value::Object(entry)));
    }
    Some(out)
}

/// manifest.mojom's `ManifestLocation`: how an extension came to be there.
fn by(entry: &Value) -> Option<By> {
    if entry
        .get("was_installed_by_default")
        .and_then(Value::as_bool)
        == Some(true)
        && !matches!(entry.get("location").and_then(Value::as_i64), Some(7 | 9))
    {
        return Some(By::Browser);
    }
    Some(match entry.get("location").and_then(Value::as_i64) {
        // Parts of the browser itself, which its own page doesn't show either.
        Some(5 | 10) => return None,
        Some(2 | 3 | 6) => By::Program,
        Some(7 | 9) => By::Policy,
        Some(4 | 8) => By::Developer,
        Some(1) => By::Person,
        _ => By::Unknown,
    })
}

/// Why an extension is off, by disable_reason.h's bits: what a person can do something about
/// first.
const REASONS: [(i64, &str); 9] = [
    (
        1 << 14 | 1 << 16 | 1 << 22 | 1 << 26,
        "a policy switched it off",
    ),
    (
        1 << 13,
        "a program added it, and the browser waits for your yes",
    ),
    (1 << 1, "it asks for new rights, and waits for your yes"),
    (
        1 << 11,
        "it was added from another PC, and waits for your yes",
    ),
    (1 << 15, "it waits for a parent's yes"),
    (1 << 10, "its files are damaged"),
    (1 << 23, "the browser no longer supports it"),
    (
        1 << 3 | 1 << 4 | 1 << 8 | 1 << 9 | 1 << 20 | 1 << 24,
        "the browser switched it off to protect you",
    ),
    (1 << 0, "switched off in the browser"),
];

/// Whether it is on, and why not. Older versions kept `state` (0: off) and one number for the
/// reasons, newer ones a list of reasons.
fn on(entry: &Value) -> (Option<bool>, Option<&'static str>) {
    let blocked = entry.get("blacklist").and_then(Value::as_bool) == Some(true)
        || entry.get("blacklist_state").and_then(Value::as_i64) == Some(1);
    if blocked {
        return (Some(false), Some("the browser blocks it as harmful"));
    }
    let reasons = match entry.get("disable_reasons") {
        None | Some(Value::Null) => Some(0),
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::Array(list)) => list
            .iter()
            .try_fold(0, |all, n| n.as_i64().map(|n| all | n)),
        Some(_) => None,
    };
    let Some(reasons) = reasons else {
        return (None, None);
    };
    if reasons == 0 && entry.get("state").and_then(Value::as_i64) != Some(0) {
        return (Some(true), None);
    }
    let why = REASONS.iter().find(|(bits, _)| reasons & bits != 0);
    (Some(false), why.map(|(_, why)| *why))
}

fn extension(
    pc: &dyn Pc,
    at: &ProfileAt,
    language: &str,
    id: String,
    entry: &Value,
) -> Option<Extension> {
    let by = by(entry)?;
    // Taken out by the person, kept so that no program puts it back.
    if entry.get("state").and_then(Value::as_i64) == Some(2) {
        return None;
    }
    let path = text(entry, "path");
    let kept = entry.get("manifest");
    if path.is_none() && kept.is_none() {
        // What is left of one that is gone: its last settings.
        return None;
    }
    let store = at.folder.join("Extensions");
    let mut icon = Icon::None;
    let folder: Option<PathBuf> = path.and_then(|p| {
        let whole = p.get(1..3).is_some_and(|s| s == ":\\") || p.starts_with(r"\\");
        if whole {
            return Some(PathBuf::from(p));
        }
        let folder = below(&store, &p)?;
        // The icon layer finds it by the folder named for the extension.
        if p.split(['\\', '/']).next() == Some(id.as_str()) {
            icon = Icon::Folder {
                profile: at.folder.clone(),
                id: id.clone(),
            };
        }
        Some(folder)
    });
    let on_disk: Option<Value> = folder.as_ref().and_then(|f| {
        json(pc.read(&f.join("manifest.json"), MOST_MANIFEST))
            .ok()
            .flatten()
    });
    let manifest = on_disk.as_ref().or(kept);
    if manifest.is_some_and(|m| m.get("theme").is_some()) {
        return None;
    }
    let default = manifest.and_then(|m| text(m, "default_locale"));
    // In the person's language; none while a message is still unfilled.
    let say = |s: String| match &folder {
        Some(f) => words::fill(pc, f, default.as_deref(), language, &s),
        None => Some(s).filter(|s| !words::unfilled(s)),
    };
    let name = manifest
        .and_then(|m| text(m, "name"))
        .and_then(say)
        .or_else(|| {
            kept.and_then(|k| text(k, "name"))
                .filter(|s| !words::unfilled(s))
        })
        .unwrap_or_else(|| id.clone());
    let publisher = manifest.and_then(publisher).and_then(say);
    let (on, off) = on(entry);
    Some(Extension {
        name,
        version: manifest.and_then(|m| text(m, "version_name").or_else(|| text(m, "version"))),
        publisher,
        on,
        off,
        by,
        profile: at.name.clone(),
        profile_folder: at.folder.clone(),
        file: folder,
        icon,
        id,
    })
}

/// Who made it, where its manifest says so: few do.
fn publisher(manifest: &Value) -> Option<String> {
    let of = |key: &str, inner: &str| manifest.get(key).and_then(|v| text(v, inner));
    text(manifest, "author")
        .or_else(|| of("developer", "name"))
        .or_else(|| of("author", "email"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakePc;

    const DATA: &str = r"%local%\Google\Chrome\User Data";
    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn at(profile: &str) -> ProfileAt {
        ProfileAt {
            name: "Work".into(),
            folder: Path::new(DATA).join(profile),
        }
    }

    /// A profile whose signed settings are `settings`.
    fn pc(settings: &str) -> FakePc {
        let file = format!(r#"{{"extensions":{{"settings":{settings}}},"protection":{{}}}}"#);
        FakePc::new()
            .file(
                &format!(r"{DATA}\Default\Preferences"),
                br#"{"browser":{}}"#,
            )
            .file(
                &format!(r"{DATA}\Default\Secure Preferences"),
                file.as_bytes(),
            )
    }

    fn listed(settings: &str) -> Vec<Extension> {
        read(&pc(settings), &at("Default"), "en-US")
            .unwrap()
            .extensions
    }

    #[test]
    fn profiles_have_the_names_people_gave_them() {
        let pc = FakePc::new()
            .file(
                &format!(r"{DATA}\Local State"),
                br#"{"profile":{"info_cache":{"Default":{"name":"Home"},"Profile 2":{"name":""},"Kid":{"name":"Sam"}}}}"#,
            )
            .file(&format!(r"{DATA}\Default\Preferences"), b"{}")
            .file(&format!(r"{DATA}\Profile 10\Preferences"), b"{}")
            .file(&format!(r"{DATA}\Profile 2\Preferences"), b"{}")
            .file(&format!(r"{DATA}\Kid\Preferences"), b"{}")
            .file(&format!(r"{DATA}\ShaderCache\x"), b"")
            .file(&format!(r"{DATA}\Guest Profile\Preferences"), b"{}");
        let found = profiles(&pc, Path::new(DATA));
        let names: Vec<&str> = found
            .all
            .iter()
            .filter(|p| read(&pc, p, "en").is_some())
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(names, ["Home", "Sam", "Profile 2", "Profile 10"]);
        assert!(!found.cut);
        assert_eq!(found.unread, []);
    }

    /// Each place that can't be looked at is named, and what can is still listed.
    #[test]
    fn a_profiles_place_that_tells_nothing_is_said() {
        let state = format!(r"{DATA}\Local State");
        let base = || FakePc::new().file(&format!(r"{DATA}\Default\Preferences"), b"{}");
        let said = |pc: FakePc| profiles(&pc, Path::new(DATA));
        for (pc, why) in [
            (base().closed(&state), Why::Closed),
            (base().huge(&state), Why::TooLarge),
            (base().file(&state, b"{"), Why::NotUnderstood),
        ] {
            let got = said(pc);
            assert_eq!(got.unread, [Unread::new("", "Local State", why)]);
            assert_eq!(got.all.len(), 2, "the folder itself and Default");
        }
        let got = said(base().shut(DATA));
        let folder = Unread::new("", "the browser's folder", Why::Closed);
        assert_eq!(got.unread, [folder]);
        let got = said(
            base()
                .link(&format!(r"{DATA}\Profile 1"), r"D:\Work")
                .link(&format!(r"{DATA}\Cache"), r"D:\Cache")
                .denied(&format!(r"{DATA}\Profile 2")),
        );
        let want = [
            Unread::new("Profile 1", "its folder", Why::Link),
            Unread::new("Profile 2", "its folder", Why::Closed),
        ];
        assert_eq!(got.unread, want);
    }

    #[test]
    fn an_extension_is_told_whole() {
        let folder = format!(r"{DATA}\Default\Extensions\{A}\1.2_0");
        let pc = pc(&format!(
            r#"{{"{A}":{{"location":1,"path":"{A}\\1.2_0","disable_reasons":[]}}}}"#
        ))
        .file(
            &format!(r"{folder}\manifest.json"),
            br#"{"name":"__MSG_n__","version":"1.2","author":"Example Ltd","default_locale":"en"}"#,
        )
        .file(
            &format!(r"{folder}\_locales\de\messages.json"),
            br#"{"n":{"message":"Notizen"}}"#,
        );
        let got = read(&pc, &at("Default"), "de-AT").unwrap();
        assert_eq!(got.unread, []);
        assert_eq!(
            got.extensions,
            [Extension {
                id: A.into(),
                name: "Notizen".into(),
                version: Some("1.2".into()),
                publisher: Some("Example Ltd".into()),
                on: Some(true),
                off: None,
                by: By::Person,
                profile: "Work".into(),
                profile_folder: Path::new(DATA).join("Default"),
                file: Some(folder.into()),
                icon: Icon::Folder {
                    profile: Path::new(DATA).join("Default"),
                    id: A.into()
                },
            }]
        );
    }

    /// Both ways the versions keep it: `state` with one number, and the list alone.
    #[test]
    fn on_or_off_and_why() {
        for (entry, on, why) in [
            (r#"{}"#, Some(true), None),
            (r#"{"state":1}"#, Some(true), None),
            (r#"{"state":0}"#, Some(false), None),
            (
                r#"{"state":0,"disable_reasons":1}"#,
                Some(false),
                Some("switched off in the browser"),
            ),
            (
                r#"{"disable_reasons":[1]}"#,
                Some(false),
                Some("switched off in the browser"),
            ),
            (
                r#"{"disable_reasons":[1,65536]}"#,
                Some(false),
                Some("a policy switched it off"),
            ),
            (
                r#"{"disable_reasons":[8192]}"#,
                Some(false),
                Some("a program added it, and the browser waits for your yes"),
            ),
            (r#"{"disable_reasons":[33554432]}"#, Some(false), None),
            (r#"{"disable_reasons":"new"}"#, None, None),
            (r#"{"disable_reasons":["new"]}"#, None, None),
            (
                r#"{"blacklist_state":1,"state":1}"#,
                Some(false),
                Some("the browser blocks it as harmful"),
            ),
        ] {
            let got = super::on(&serde_json::from_str(entry).unwrap());
            assert_eq!(got, (on, why), "{entry}");
        }
    }

    #[test]
    fn who_added_it_is_marked() {
        for (entry, want) in [
            (r#""location":1"#, Some(By::Person)),
            (r#""state":1"#, Some(By::Unknown)),
            (r#""location":99"#, Some(By::Unknown)),
            (r#""location":3"#, Some(By::Program)),
            (r#""location":7"#, Some(By::Policy)),
            (
                r#""location":7,"was_installed_by_default":true"#,
                Some(By::Policy),
            ),
            (r#""location":4"#, Some(By::Developer)),
            (
                r#""location":6,"was_installed_by_default":true"#,
                Some(By::Browser),
            ),
            (r#""location":5"#, None),
            (r#""location":10"#, None),
        ] {
            let got = listed(&format!(
                r#"{{"{A}":{{{entry},"manifest":{{"name":"N"}}}}}}"#
            ));
            assert_eq!(got.first().map(|e| e.by), want, "{entry}");
        }
    }

    #[test]
    fn what_isnt_an_extension_any_more_is_left_out() {
        let got = listed(&format!(
            r#"{{"{A}":{{"location":1,"manifest":{{"name":"T","theme":{{}}}}}},
                "{B}":{{"ack_external":true}},
                "gone":{{"state":2,"manifest":{{"name":"G"}}}},
                "odd":7}}"#
        ));
        assert_eq!(got, []);
    }

    /// Its files are gone or can't be read: what the settings kept of it is shown.
    #[test]
    fn without_its_files_the_settings_tell_the_name() {
        let got = listed(&format!(
            r#"{{"{A}":{{"path":"{A}\\1_0","manifest":{{"name":"Kept","version":"1"}}}},
                "{B}":{{"path":"{B}\\1_0","manifest":{{"name":"__MSG_x__"}}}}}}"#
        ));
        assert_eq!(got[0].name, "Kept");
        assert_eq!(got[1].name, B);
    }

    /// A path in the settings never leads out of the profile, except a whole one, which the PC
    /// judges.
    #[test]
    fn a_path_that_leads_away_is_not_followed() {
        for path in [r"..\\..\\secret", "", "a:b", r"x\\..\\..\\y", r"x\\ \\y"] {
            let got = listed(&format!(
                r#"{{"{A}":{{"path":"{path}","manifest":{{"name":"N"}}}}}}"#
            ));
            assert_eq!(got[0].file, None, "{path}");
            assert_eq!(got[0].icon, Icon::None, "{path}");
        }
        let whole = listed(&format!(
            r#"{{"{A}":{{"location":4,"path":"C:\\dev\\mine","manifest":{{"name":"N"}}}}}}"#
        ));
        assert_eq!(whole[0].file, Some(r"C:\dev\mine".into()));
    }

    #[test]
    fn a_file_that_tells_nothing_is_said_and_the_other_still_counts() {
        let one =
            format!(r#"{{"extensions":{{"settings":{{"{A}":{{"manifest":{{"name":"N"}}}}}}}}}}"#);
        let secure = format!(r"{DATA}\Default\Secure Preferences");
        let base = || FakePc::new().file(&format!(r"{DATA}\Default\Preferences"), one.as_bytes());
        for (pc, why) in [
            (
                base().file(&secure, br#"{"extensions":{"settings":{"#),
                Why::NotUnderstood,
            ),
            (
                base().file(&secure, br#"{"extensions":[1]}"#),
                Why::NotUnderstood,
            ),
            (base().file(&secure, b""), Why::NotUnderstood),
            (base().closed(&secure), Why::Closed),
            (base().huge(&secure), Why::TooLarge),
        ] {
            let got = read(&pc, &at("Default"), "en").unwrap();
            assert_eq!(got.unread[0].why, why);
            assert_eq!(got.unread[0].file, "Secure Preferences");
            assert_eq!(got.extensions.len(), 1);
        }
        assert_eq!(read(&base(), &at("Nowhere"), "en"), None);
    }
}
