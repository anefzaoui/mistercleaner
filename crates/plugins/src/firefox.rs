//! Firefox and its relatives (LibreWolf, Waterfox, Zen, Floorp and others).
//!
//! `profiles.ini` names the profiles; each has its extensions in `extensions.json`. The fields'
//! meaning is Firefox's own: toolkit/mozapps/extensions/internal/XPIDatabase.sys.mjs and
//! XPIProvider.sys.mjs. Mozilla promises nothing about a change to that file from outside.

use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use crate::{
    By, Dir, Extension, File, Icon, MOST_EXTENSIONS, MOST_MANIFEST, MOST_PROFILES, MOST_SETTINGS,
    Pc, Profile, ProfileAt, Profiles, Unread, Why, below, json, text,
};

/// The profiles that `profiles.ini` in `data` names, then the other folders in `Profiles`.
pub fn profiles(pc: &dyn Pc, data: &Path) -> Profiles {
    let low = |p: &Path| p.to_string_lossy().to_lowercase();
    let mut out: Vec<ProfileAt> = Vec::new();
    let mut unread = Vec::new();
    // The whole folder may be on another drive, a link to it here: it is judged once, as the
    // browser's own folder is.
    let mut names = Default::default();
    let mut all = None;
    match pc.folder(&data.join("Profiles")) {
        Dir::At(real) => {
            match pc.folders(&real) {
                Some(n) => names = n,
                None => unread.push(Unread::new("", ALL, Why::Closed)),
            }
            all = Some(real);
        }
        Dir::Nothing => {}
        Dir::Closed => unread.push(Unread::new("", ALL, Why::Closed)),
    }
    for (name, path, relative) in list(pc, data, &mut unread) {
        let folder = if relative {
            let inside = path
                .split_once(['/', '\\'])
                .filter(|(first, _)| first.eq_ignore_ascii_case("Profiles"));
            let folder = match (inside, &all) {
                (Some((_, rest)), Some(all)) => below(all, rest),
                _ => below(data, &path),
            };
            folder.map_or(Dir::Closed, Dir::At)
        } else {
            pc.folder(Path::new(&path))
        };
        match folder {
            Dir::At(folder) => {
                if !out.iter().any(|p| low(&p.folder) == low(&folder)) {
                    out.push(ProfileAt { name, folder });
                }
            }
            // Left from a profile that is gone.
            Dir::Nothing => {}
            Dir::Closed => unread.push(Unread::new(&name, "its folder", Why::Closed)),
        }
    }
    // `x1y2z3.default-release`: what follows the first dot is the name.
    let named = |f: &str| f.split_once('.').map_or(f, |(_, n)| n).to_string();
    let whole = |f: &str| all.as_ref().map(|a| a.join(f)).unwrap_or_default();
    let listed = |out: &[ProfileAt], f: &str| out.iter().any(|p| low(&p.folder) == low(&whole(f)));
    for f in &names.folders {
        if !listed(&out, f) {
            out.push(ProfileAt {
                name: named(f),
                folder: whole(f),
            });
        }
    }
    // One that `profiles.ini` names too says so when its files are read.
    for (which, why) in [(&names.links, Why::Link), (&names.closed, Why::Closed)] {
        for f in which
            .iter()
            .filter(|f| !listed(&out, f))
            .take(MOST_PROFILES)
        {
            unread.push(Unread::new(&named(f), "its folder", why));
        }
    }
    let cut = out.len() > MOST_PROFILES;
    out.truncate(MOST_PROFILES);
    Profiles {
        all: out,
        unread,
        cut,
    }
}

const ALL: &str = "the Profiles folder";

/// What `profiles.ini` in `data` names ([`ini`]).
fn list(pc: &dyn Pc, data: &Path, unread: &mut Vec<Unread>) -> Vec<(String, String, bool)> {
    let why = match pc.read(&data.join("profiles.ini"), MOST_MANIFEST) {
        File::Nothing => return Vec::new(),
        File::Whole(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            if text.lines().any(|l| l.trim_start().starts_with('[')) {
                return ini(&text);
            }
            Why::NotUnderstood
        }
        File::TooLarge => Why::TooLarge,
        File::Closed => Why::Closed,
    };
    unread.push(Unread::new("", "profiles.ini", why));
    Vec::new()
}

/// The profiles of a `profiles.ini`: each one's name, its path, and whether that starts from the
/// file's own folder.
fn ini(s: &str) -> Vec<(String, String, bool)> {
    let mut out: Vec<(String, String, bool)> = Vec::new();
    let mut inside = false;
    for line in s.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line.to_lowercase().starts_with("[profile");
            if inside {
                out.push((String::new(), String::new(), true));
            }
        } else if inside
            && let Some((key, value)) = line.split_once('=')
            && let Some(p) = out.last_mut()
        {
            match key.trim().to_lowercase().as_str() {
                "name" => p.0 = value.trim().to_string(),
                "path" => p.1 = value.trim().to_string(),
                "isrelative" => p.2 = value.trim() != "0",
                _ => {}
            }
        }
    }
    out.retain(|p| !p.1.is_empty());
    for p in &mut out {
        if p.0.is_empty() {
            p.0 = "Profile".into();
        }
    }
    out
}

#[derive(Deserialize)]
struct Database {
    /// Not there: not a file of Firefox's kind.
    addons: Vec<Value>,
}

/// One profile's extensions; none when `at` was never used (it has no list).
pub fn read(pc: &dyn Pc, at: &ProfileAt, language: &str) -> Option<Profile> {
    let mut out = Profile::default();
    let addons = match json::<Database>(pc.read(&at.folder.join(FILE), MOST_SETTINGS)) {
        Ok(None) => return None,
        Ok(Some(d)) => d.addons,
        Err(why) => {
            out.unread.push(Unread::new(&at.name, FILE, why));
            return Some(out);
        }
    };
    for a in &addons {
        if out.extensions.len() == MOST_EXTENSIONS {
            out.cut = true;
            break;
        }
        out.extensions.extend(extension(at, language, a));
    }
    Some(out)
}

const FILE: &str = "extensions.json";

fn yes(a: &Value, key: &str) -> bool {
    a.get(key).and_then(Value::as_bool) == Some(true)
}

fn extension(at: &ProfileAt, language: &str, a: &Value) -> Option<Extension> {
    // Themes, languages and dictionaries are no extensions.
    if text(a, "type").as_deref() != Some("extension") || yes(a, "hidden") {
        return None;
    }
    let id = text(a, "id")?;
    let location = text(a, "location").unwrap_or_default();
    // Firefox's own parts.
    const OWN: [&str; 4] = [
        "app-builtin",
        "app-system-addons",
        "app-system-defaults",
        "app-system-profile",
    ];
    if OWN.iter().any(|l| location.starts_with(l)) {
        return None;
    }
    let source = a
        .get("installTelemetryInfo")
        .and_then(|t| text(t, "source"));
    let by = match (source.as_deref(), location.as_str()) {
        (Some("enterprise-policy"), _) => By::Policy,
        (Some("distribution"), _) => By::Browser,
        (Some("temporary-addon"), _) | (_, "app-temporary") => By::Developer,
        (_, "app-global" | "app-system-user" | "app-system-share" | "app-system-local") => {
            By::Program
        }
        (_, l) if l.starts_with("winreg-") => By::Program,
        _ if yes(a, "foreignInstall") => By::Program,
        (_, "app-profile") => By::Person,
        _ => By::Unknown,
    };
    let (on, off) = on(a);
    let said = |key: &str| {
        spoken(a, language)
            .and_then(|l| text(l, key))
            .or_else(|| a.get("defaultLocale").and_then(|l| text(l, key)))
    };
    let file = text(a, "path").map(PathBuf::from);
    let packed = file.clone().filter(|f| {
        let ends = f.extension().map(|e| e.to_string_lossy().to_lowercase());
        ends.as_deref() == Some("xpi")
    });
    let mut icons: Vec<(u32, String)> = a
        .get("icons")
        .and_then(Value::as_object)
        .map(|o| {
            o.iter()
                .filter_map(|(size, p)| Some((size.parse().ok()?, p.as_str()?.to_string())))
                .take(32)
                .collect()
        })
        .unwrap_or_default();
    icons.sort();
    Some(Extension {
        name: said("name").unwrap_or_else(|| id.clone()),
        version: text(a, "version"),
        publisher: said("creator"),
        on,
        off,
        by,
        profile: at.name.clone(),
        profile_folder: at.folder.clone(),
        icon: match packed {
            Some(file) if !icons.is_empty() => Icon::Packed { file, icons },
            _ => Icon::None,
        },
        file,
        id,
    })
}

/// Whether it is on, and why not.
fn on(a: &Value) -> (Option<bool>, Option<&'static str>) {
    let on = match a.get("active").and_then(Value::as_bool) {
        Some(on) => on,
        None => return (None, None),
    };
    if on {
        return (Some(true), None);
    }
    // nsIBlocklistService: 1 is a soft block, 2 a hard one.
    let blocked = matches!(a.get("blocklistState").and_then(Value::as_i64), Some(1 | 2));
    let why = if yes(a, "pendingUninstall") {
        Some("it is being removed")
    } else if blocked {
        Some("the browser blocks it as harmful")
    } else if yes(a, "appDisabled") || yes(a, "softDisabled") || yes(a, "embedderDisabled") {
        Some("the browser switched it off: not signed, or not made for this version")
    } else if yes(a, "userDisabled") {
        Some("switched off in the browser")
    } else {
        None
    };
    (Some(false), why)
}

/// Its texts in `language` (`pt-BR`), else in that language without the region.
fn spoken<'a>(a: &'a Value, language: &str) -> Option<&'a Value> {
    let all = a.get("locales")?.as_array()?;
    let main = language.split(['-', '_']).next()?;
    let find = |want: &str| {
        all.iter().find(|l| {
            let named = l.get("locales").and_then(Value::as_array);
            named.is_some_and(|n| {
                n.iter()
                    .filter_map(Value::as_str)
                    .any(|n| n.replace('_', "-").eq_ignore_ascii_case(want))
            })
        })
    };
    find(language).or_else(|| find(main))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakePc;

    const DATA: &str = r"%roaming%\Mozilla\Firefox";

    fn at() -> ProfileAt {
        ProfileAt {
            name: "Home".into(),
            folder: Path::new(DATA).join(r"Profiles\a.default"),
        }
    }

    fn pc(json: &str) -> FakePc {
        FakePc::new().file(
            &format!(r"{DATA}\Profiles\a.default\extensions.json"),
            json.as_bytes(),
        )
    }

    fn listed(addon: &str) -> Vec<Extension> {
        let json = format!(r#"{{"schemaVersion":37,"addons":[{addon}]}}"#);
        read(&pc(&json), &at(), "de-DE").unwrap().extensions
    }

    #[test]
    fn profiles_from_the_list_then_the_other_folders() {
        let ini = b"[Install1]\r\nDefault=Profiles/a.default\r\n\r\n[Profile0]\r\nName=Home\r\nIsRelative=1\r\nPath=Profiles/a.default\r\n[Profile1]\r\nName=Far\r\nIsRelative=0\r\nPath=D:\\Fox\r\n[Profile2]\r\nName=Out\r\nIsRelative=1\r\nPath=../../x\r\n[General]\r\nPath=no\r\n";
        let pc = FakePc::new()
            .file(&format!(r"{DATA}\profiles.ini"), ini)
            .file(r"D:\Fox\x", b"")
            .file(&format!(r"{DATA}\Profiles\A.default\x"), b"")
            .file(&format!(r"{DATA}\Profiles\q1.work.me\x"), b"");
        let found = profiles(&pc, Path::new(DATA));
        let got: Vec<(&str, PathBuf)> = found
            .all
            .iter()
            .map(|p| (p.name.as_str(), p.folder.clone()))
            .collect();
        assert_eq!(
            got,
            [
                ("Home", Path::new(DATA).join(r"Profiles\a.default")),
                ("Far", r"D:\Fox".into()),
                ("work.me", Path::new(DATA).join(r"Profiles\q1.work.me")),
            ]
        );
        assert!(!found.cut);
        // Its path leads out of the browser's folder.
        assert_eq!(
            found.unread,
            [Unread::new("Out", "its folder", Why::Closed)]
        );
    }

    /// Each place that can't be looked at is named, and what can is still listed.
    #[test]
    fn a_profiles_place_that_tells_nothing_is_said() {
        let list = format!(r"{DATA}\profiles.ini");
        let all = format!(r"{DATA}\Profiles");
        let base = || FakePc::new().file(&format!(r"{all}\a.main\x"), b"");
        let said = |pc: FakePc| profiles(&pc, Path::new(DATA));
        for (pc, why) in [
            (base().closed(&list), Why::Closed),
            (base().huge(&list), Why::TooLarge),
            (base().file(&list, b"\0\0\0"), Why::NotUnderstood),
        ] {
            let got = said(pc);
            assert_eq!(got.unread, [Unread::new("", "profiles.ini", why)]);
            assert_eq!(got.all.len(), 1);
        }
        let shut = [Unread::new("", "the Profiles folder", Why::Closed)];
        assert_eq!(said(base().shut(&all)).unread, shut);
        assert_eq!(said(base().elsewhere(&all)).unread, shut);
        let far = b"[Profile0]\nName=Far\nIsRelative=0\nPath=Z:\\Fox\n";
        let got = said(base().file(&list, far).elsewhere(r"Z:\Fox"));
        assert_eq!(got.unread, [Unread::new("Far", "its folder", Why::Closed)]);
        let got = said(base().link(&format!(r"{all}\b.work"), r"D:\x"));
        assert_eq!(got.unread, [Unread::new("work", "its folder", Why::Link)]);
    }

    /// The whole `Profiles` folder moved to another drive, a link in its place: read where it is.
    #[test]
    fn a_linked_profiles_folder_is_read() {
        let one = br#"{"addons":[{"id":"f","type":"extension","active":true}]}"#;
        let pc = FakePc::new()
            .file(
                &format!(r"{DATA}\profiles.ini"),
                b"[Profile0]\nName=Home\nIsRelative=1\nPath=Profiles/a.main\n",
            )
            .file(r"D:\Fox\a.main\extensions.json", one)
            .link(&format!(r"{DATA}\Profiles"), r"D:\Fox");
        let found = profiles(&pc, Path::new(DATA));
        assert_eq!((found.all.len(), found.unread.len()), (1, 0));
        assert_eq!(found.all[0].name, "Home");
        let got = read(&pc, &found.all[0], "en").unwrap();
        assert_eq!((got.extensions.len(), got.unread.len()), (1, 0));
    }

    #[test]
    fn an_extension_is_told_whole_in_the_persons_language() {
        let got = listed(
            r#"{"id":"notes@example.org","type":"extension","version":"2.0","active":true,
                "location":"app-profile","path":"C:\\p\\notes@example.org.xpi",
                "defaultLocale":{"name":"Notes","creator":"Example"},
                "locales":[{"locales":["fr"],"name":"Carnet"},{"locales":["de"],"name":"Notizen"}],
                "icons":{"48":"i/48.png","16":"i/16.png"}}"#,
        );
        assert_eq!(
            got,
            [Extension {
                id: "notes@example.org".into(),
                name: "Notizen".into(),
                version: Some("2.0".into()),
                publisher: Some("Example".into()),
                on: Some(true),
                off: None,
                by: By::Person,
                profile: "Home".into(),
                profile_folder: at().folder,
                file: Some(r"C:\p\notes@example.org.xpi".into()),
                icon: Icon::Packed {
                    file: r"C:\p\notes@example.org.xpi".into(),
                    icons: vec![(16, "i/16.png".into()), (48, "i/48.png".into())],
                },
            }]
        );
    }

    #[test]
    fn who_added_it_and_whats_left_out() {
        for (rest, want) in [
            (r#""location":"app-profile""#, Some(By::Person)),
            (
                r#""location":"app-profile","foreignInstall":true"#,
                Some(By::Program),
            ),
            (r#""active":true"#, Some(By::Unknown)),
            (r#""location":"winreg-app-global""#, Some(By::Program)),
            (r#""location":"app-global""#, Some(By::Program)),
            (
                r#""location":"app-profile","installTelemetryInfo":{"source":"enterprise-policy"}"#,
                Some(By::Policy),
            ),
            (r#""location":"app-builtin-addons""#, None),
            (r#""location":"app-system-defaults""#, None),
            (r#""location":"app-profile","hidden":true"#, None),
        ] {
            let got = listed(&format!(r#"{{"id":"a","type":"extension",{rest}}}"#));
            assert_eq!(got.first().map(|e| e.by), want, "{rest}");
        }
        assert_eq!(
            listed(r#"{"id":"a","type":"theme"}, 7, {"type":"extension"}"#),
            []
        );
    }

    #[test]
    fn on_or_off_and_why() {
        for (rest, on, why) in [
            (r#""active":true"#, Some(true), None),
            (r#""active":false"#, Some(false), None),
            (r#""active":"new""#, None, None),
            (
                r#""active":false,"userDisabled":true"#,
                Some(false),
                Some("switched off in the browser"),
            ),
            (
                r#""active":false,"userDisabled":true,"blocklistState":2"#,
                Some(false),
                Some("the browser blocks it as harmful"),
            ),
        ] {
            let got = listed(&format!(r#"{{"id":"a","type":"extension",{rest}}}"#));
            assert_eq!((got[0].on, got[0].off), (on, why), "{rest}");
        }
    }

    #[test]
    fn a_file_that_tells_nothing_is_said() {
        let path = format!(r"{DATA}\Profiles\a.default\extensions.json");
        for (pc, why) in [
            (pc("{"), Why::NotUnderstood),
            (pc(r#"{"schemaVersion":99}"#), Why::NotUnderstood),
            (pc("{}").closed(&path), Why::Closed),
            (pc("{}").huge(&path), Why::TooLarge),
        ] {
            assert_eq!(read(&pc, &at(), "en").unwrap().unread[0].why, why);
        }
        assert_eq!(read(&FakePc::new(), &at(), "en"), None);
    }
}
