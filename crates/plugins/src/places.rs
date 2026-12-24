//! Which browsers there are, and where each keeps its data: from the definitions Custom Clean
//! uses (Winapp2's `DetectFile` lines under a browser's heading), so there is one list of browsers
//! and not two.

use std::path::{Path, PathBuf};

use mcl_cleaners::{Detect, Env, definitions};

use crate::{Browser, Family, Pc};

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

/// The browsers that keep data on this PC, in their tabs' order, nothing read of them yet.
pub fn find(pc: &dyn Pc, env: &Env) -> Vec<Browser> {
    let mut out: Vec<Browser> = Vec::new();
    for p in places() {
        let Some(parent) = expand(&p.parent, env).and_then(|d| pc.folder(&d)) else {
            continue;
        };
        for folder in pc.folders(&parent).unwrap_or_default() {
            let rest = folder.get(..p.folder.len()).and_then(|start| {
                start
                    .eq_ignore_ascii_case(&p.folder)
                    .then(|| &folder[p.folder.len()..])
            });
            let Some(rest) = rest.filter(|r| p.editions || r.is_empty()) else {
                continue;
            };
            let at = parent.join(&folder);
            // Its data may be on another drive, with a link to it here.
            let has = |name: &str| pc.folder(&at.join(name));
            let data = match p.family {
                Family::Chromium => has("User Data").or_else(|| {
                    // Opera keeps its profile in the folder itself, a newer one in `Default` there.
                    let own = has("Default").is_some() || has("Extensions").is_some();
                    (p.editions && own).then(|| at.clone())
                }),
                _ => has("Profiles").map(|_| at),
            };
            let Some(data) = data else {
                continue;
            };
            if out.iter().any(|b| b.folder == data) {
                continue;
            }
            out.push(Browser {
                name: format!("{}{}", name_of(&p.heading), edition(rest)),
                heading: p.heading.clone(),
                family: p.family,
                folder: data,
                profiles: 0,
                extensions: Vec::new(),
                unread: Vec::new(),
                cut: false,
            });
        }
    }
    out.sort_by_key(|b| rank(&b.name));
    out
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
        let names: Vec<&str> = found.iter().map(|b| b.name.as_str()).collect();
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

    #[test]
    fn a_folder_that_isnt_on_this_pc_is_not_looked_into() {
        let pc = FakePc::new()
            .file(r"%local%\Vivaldi\User Data\Local State", b"{}")
            .elsewhere(r"%local%");
        assert_eq!(find(&pc, &env()), []);
    }
}
