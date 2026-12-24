//! Which browsers there are, and where each keeps its data: from the definitions Custom Clean
//! uses (Winapp2's `DetectFile` lines under a browser's heading), so there is one list of browsers
//! and not two.

use std::path::{Path, PathBuf};

use mcl_cleaners::{Detect, Env, definitions};

use crate::{Browser, Dir, Family, Found, Pc, Unread, Why};

/// A place a browser may keep its data in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The definitions' heading: "Brave Web Browser".
    pub heading: String,
    pub family: Family,
    /// The folder above the browser's own, as the definitions write it: `%LocalAppData%\Google`.
    pub parent: String,
    /// The browser's own folder there: `Chrome`.
    pub folder: String,
    /// Its other editions stand beside it, their names longer: `Chrome Beta`.
    pub editions: bool,
}

/// The browser's name from its heading: "Brave Web Browser" is Brave.
pub fn name_of(heading: &str) -> &str {
    let name = ["Mozilla Firefox Web Browser"].contains(&heading);
    if name {
        return "Firefox";
    }
    [
        " Web Browser",
        " Web browser",
        " Internet Suite",
        " Browser",
    ]
    .iter()
    .find_map(|end| heading.strip_suffix(end))
    .filter(|n| !n.trim().is_empty())
    .unwrap_or(heading)
}

/// One `DetectFile` path of a browser's heading, when it names the browser's data folder.
fn place(heading: &str, path: &str) -> Option<Place> {
    let (above, last) = path.rsplit_once('\\')?;
    let (family, whole, editions) = match last {
        "User Data" => (Family::Chromium, above, false),
        "Profiles" => (Family::Firefox, above, false),
        // `Chrome*`, `Opera*`: the browser's own folder, and its other editions'.
        _ => (Family::Chromium, path.strip_suffix('*')?, true),
    };
    let (parent, folder) = whole.rsplit_once('\\')?;
    // One variable at the start, and no wildcard but the one at the end.
    let plain = parent.starts_with('%') && !whole.contains(['*', '?']) && !folder.is_empty();
    plain.then(|| Place {
        heading: heading.trim_start_matches('.').to_string(),
        family,
        parent: parent.to_string(),
        folder: folder.to_string(),
        editions,
    })
}

/// Every place the definitions know. The longer folder names come first, so that "Opera GX" isn't
/// taken for an edition of "Opera".
pub fn places() -> Vec<Place> {
    let defs = definitions();
    let mut out: Vec<Place> = Vec::new();
    for item in defs.items.iter().chain(&defs.not_offered) {
        let heading = &item.application;
        let low = heading.to_lowercase();
        if !low.contains("browser") && !low.contains("internet suite") {
            continue;
        }
        for d in &item.detect {
            if let Detect::Path(path) = d
                && let Some(p) = place(heading, path)
                && !out.contains(&p)
            {
                out.push(p);
            }
        }
    }
    out.sort_by(|a, b| {
        let len = |p: &Place| std::cmp::Reverse(p.folder.len());
        (len(a), &a.heading).cmp(&(len(b), &b.heading))
    });
    out
}

/// `%Variable%\rest` with the account's value.
fn expand(path: &str, env: &Env) -> Option<PathBuf> {
    let (name, rest) = path.strip_prefix('%')?.split_once('%')?;
    let base = env.get(name)?.first()?;
    Some(match rest.trim_start_matches('\\') {
        "" => PathBuf::from(base),
        rest => Path::new(base).join(rest),
    })
}

/// What an edition's folder is called beyond the browser's own name.
fn edition(rest: &str) -> String {
    match rest.trim_matches([' ', '-']) {
        "" | "Stable" => String::new(),
        "SxS" => " Canary".into(),
        "Next" => " Beta".into(),
        other => format!(" {other}"),
    }
}

/// The tabs' order: the most used first, then by name.
fn rank(name: &str) -> (usize, String) {
    const FIRST: [&str; 6] = [
        "Firefox",
        "Google Chrome",
        "Microsoft Edge",
        "Brave",
        "Opera",
        "Vivaldi",
    ];
    let at = FIRST.iter().position(|f| name.starts_with(f));
    (at.unwrap_or(FIRST.len()), name.to_lowercase())
}

/// The browsers that keep data on this PC, in their tabs' order, nothing read of them yet; and each
/// place that couldn't be looked at, as the definitions write it.
pub fn find(pc: &dyn Pc, env: &Env) -> Found {
    let mut out = Found::default();
    let closed = |out: &mut Found, place: &str| {
        if !out.unread.iter().any(|u| u.file == place) {
            out.unread.push(Unread::new("", place, Why::Closed));
        }
    };
    for p in places() {
        // The variable's own folder first: one line for it, and not one for each browser below it.
        let base = p.parent.split('\\').next().unwrap_or_default();
        match expand(base, env).map(|d| pc.folder(&d)) {
            Some(Dir::At(_)) => {}
            Some(Dir::Closed) => {
                closed(&mut out, base);
                continue;
            }
            Some(Dir::Nothing) | None => continue,
        }
        let parent = match expand(&p.parent, env).map(|d| pc.folder(&d)) {
            Some(Dir::At(d)) => d,
            Some(Dir::Closed) => {
                closed(&mut out, &p.parent);
                continue;
            }
            Some(Dir::Nothing) | None => continue,
        };
        let Some(names) = pc.folders(&parent) else {
            closed(&mut out, &p.parent);
            continue;
        };
        for folder in [names.folders, names.links, names.closed].concat() {
            let rest = folder.get(..p.folder.len()).and_then(|start| {
                start
                    .eq_ignore_ascii_case(&p.folder)
                    .then(|| &folder[p.folder.len()..])
            });
            let Some(rest) = rest.filter(|r| p.editions || r.is_empty()) else {
                continue;
            };
            // The browser's folder, or its data's, may be on another drive, with a link to it here.
            let written = format!(r"{}\{folder}", p.parent);
            let at = match pc.folder(&parent.join(&folder)) {
                Dir::At(d) => d,
                Dir::Nothing => continue,
                Dir::Closed => {
                    closed(&mut out, &written);
                    continue;
                }
            };
            let has = |name: &str| pc.folder(&at.join(name));
            let inside = match p.family {
                Family::Chromium => "User Data",
                _ => "Profiles",
            };
            let data = match has(inside) {
                Dir::At(d) if p.family == Family::Chromium => d,
                Dir::At(_) => at.clone(),
                Dir::Closed => {
                    closed(&mut out, &format!(r"{written}\{inside}"));
                    continue;
                }
                // Opera keeps its profile in the folder itself, a newer one in `Default` there.
                Dir::Nothing
                    if p.editions
                        && ["Default", "Extensions"]
                            .iter()
                            .any(|n| has(n) != Dir::Nothing) =>
                {
                    at.clone()
                }
                Dir::Nothing => continue,
            };
            if out.browsers.iter().any(|b| b.folder == data) {
                continue;
            }
            out.browsers.push(Browser {
                name: format!("{}{}", name_of(&p.heading), edition(rest)),
                heading: p.heading.clone(),
                family: p.family,
                folder: data,
                packaged: p.parent.to_lowercase().contains(r"\packages\"),
                profiles: 0,
                extensions: Vec::new(),
                unread: Vec::new(),
                cut: false,
            });
        }
    }
    tell_apart(&mut out.browsers);
    out.browsers.sort_by_key(|b| rank(&b.name));
    out
}

/// Two of one name are two installations: the Store app says so, others get a number.
fn tell_apart(all: &mut [Browser]) {
    let names: Vec<String> = all.iter().map(|b| b.name.clone()).collect();
    for (i, b) in all.iter_mut().enumerate() {
        if b.packaged
            && names
                .iter()
                .enumerate()
                .any(|(j, n)| j != i && *n == b.name)
        {
            b.name += " (Store app)";
        }
    }
    let mut seen: Vec<String> = Vec::new();
    for b in all {
        let (name, mut n) = (b.name.clone(), 2);
        while seen.contains(&b.name) {
            b.name = format!("{name} ({n})");
            n += 1;
        }
        seen.push(b.name.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakePc, env};

    /// The browsers people have are all in the definitions, each with the folder it uses.
    #[test]
    fn the_definitions_name_the_browsers() {
        let all = places();
        for (heading, family, folder) in [
            (
                "Google Chrome Web Browser",
                Family::Chromium,
                r"%LocalAppData%\Google\Chrome",
            ),
            (
                "Microsoft Edge Web Browser",
                Family::Chromium,
                r"%LocalAppData%\Microsoft\Edge",
            ),
            (
                "Brave Web Browser",
                Family::Chromium,
                r"%LocalAppData%\BraveSoftware\Brave-Browser",
            ),
            (
                "Vivaldi Web Browser",
                Family::Chromium,
                r"%LocalAppData%\Vivaldi",
            ),
            (
                "Opera Web Browser",
                Family::Chromium,
                r"%AppData%\Opera Software\Opera",
            ),
            (
                "Opera GX Web Browser",
                Family::Chromium,
                r"%AppData%\Opera Software\Opera GX",
            ),
            (
                "Mozilla Firefox Web Browser",
                Family::Firefox,
                r"%AppData%\Mozilla\Firefox",
            ),
            (
                "LibreWolf Web Browser",
                Family::Firefox,
                r"%AppData%\librewolf",
            ),
            (
                "Waterfox Web Browser",
                Family::Firefox,
                r"%AppData%\Waterfox",
            ),
        ] {
            let there = all.iter().any(|p| {
                p.heading == heading
                    && p.family == family
                    && format!(r"{}\{}", p.parent, p.folder) == folder
            });
            assert!(there, "{heading} at {folder}: {all:#?}");
        }
        assert!(all.len() > 40, "{}", all.len());
        // Mail programs and the parts other programs embed are no browsers.
        assert!(
            !all.iter()
                .any(|p| p.heading.contains("Thunderbird") || p.folder == "CEF")
        );
    }

    #[test]
    fn editions_and_neighbours_are_told_apart() {
        let pc = FakePc::new()
            .file(r"%local%\Google\Chrome\User Data\Local State", b"{}")
            .file(r"%local%\Google\Chrome SxS\User Data\Local State", b"{}")
            .file(r"%local%\Google\Chrome Beta\User Data\Local State", b"{}")
            .file(r"%local%\Google\Update\x", b"")
            .file(r"%local%\Microsoft\Edge\User Data\Local State", b"{}")
            .file(r"%local%\Microsoft\EdgeUpdate\x", b"")
            .file(
                r"%roaming%\Opera Software\Opera Stable\Default\Preferences",
                b"{}",
            )
            .file(
                r"%roaming%\Opera Software\Opera GX Stable\Extensions\x",
                b"{}",
            )
            .file(r"%roaming%\Mozilla\Firefox\Profiles\a\x", b"");
        let found = find(&pc, &env());
        assert_eq!(found.unread, []);
        let names: Vec<&str> = found.browsers.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Firefox",
                "Google Chrome",
                "Google Chrome Beta",
                "Google Chrome Canary",
                "Microsoft Edge",
                "Opera",
                "Opera GX",
            ]
        );
    }

    fn named(found: &Found) -> Vec<&str> {
        found.browsers.iter().map(|b| b.name.as_str()).collect()
    }

    /// The ordinary one and the Store app: two tabs, told apart by name and by folder.
    #[test]
    fn two_browsers_of_one_name_are_told_apart() {
        let store = places()
            .into_iter()
            .find(|p| p.heading.contains("LibreWolf") && p.parent.contains(r"\Packages\"))
            .expect("the definitions know the Store's");
        let store = store.parent.replace("%LocalAppData%", "%local%") + r"\" + &store.folder;
        let pc = FakePc::new()
            .file(r"%roaming%\librewolf\Profiles\a\x", b"")
            .file(&format!(r"{store}\Profiles\b\x"), b"");
        let found = find(&pc, &env());
        assert_eq!(named(&found), ["LibreWolf", "LibreWolf (Store app)"]);
        assert_ne!(found.browsers[0].folder, found.browsers[1].folder);
        assert!(!found.browsers[0].packaged && found.browsers[1].packaged);
        // The only one needs no addition.
        let pc = FakePc::new().file(&format!(r"{store}\Profiles\b\x"), b"");
        assert_eq!(named(&find(&pc, &env())), ["LibreWolf"]);
    }

    /// A place that can't be looked at is named, once: never "no browser was found".
    #[test]
    fn a_place_that_tells_nothing_is_said() {
        let vivaldi = || FakePc::new().file(r"%local%\Vivaldi\User Data\Local State", b"{}");
        for (pc, want) in [
            (vivaldi().elsewhere("%local%"), "%LocalAppData%"),
            (vivaldi().shut("%local%"), "%LocalAppData%"),
            (
                vivaldi().elsewhere(r"%local%\Vivaldi"),
                r"%LocalAppData%\Vivaldi",
            ),
            (
                vivaldi().elsewhere(r"%local%\Vivaldi\User Data"),
                r"%LocalAppData%\Vivaldi\User Data",
            ),
        ] {
            let found = find(&pc, &env());
            assert_eq!(found.browsers, []);
            assert_eq!(found.unread, [Unread::new("", want, Why::Closed)]);
        }
    }

    /// A browser's whole folder on another drive, a link in its place.
    #[test]
    fn a_linked_browser_folder_is_found_where_it_is() {
        let pc = FakePc::new()
            .file(r"D:\Vivaldi\User Data\Local State", b"{}")
            .link(r"%local%\Vivaldi", r"D:\Vivaldi")
            .link(r"%local%\Google", r"Z:\Google")
            .elsewhere(r"Z:\Google");
        let found = find(&pc, &env());
        assert_eq!(named(&found), ["Vivaldi"]);
        assert_eq!(
            found.browsers[0].folder,
            Path::new(r"D:\Vivaldi").join("User Data")
        );
        let away = Unread::new("", r"%LocalAppData%\Google", Why::Closed);
        assert_eq!(found.unread, [away]);
    }
}
