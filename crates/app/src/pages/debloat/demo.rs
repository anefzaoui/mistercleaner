//! Made-up apps for Debloat > Apps's published screenshots (`MCL_APPS_DEMO`, debug and `dev`
//! builds): the apps of the PC a shot is taken on are nobody else's business.
//!
//! `MCL_APPS_DEMO` is `apps`, or a state of the page: `win7` (no Store), `none` (no app),
//! `account` (another account's apps, two of them unread),
//! `error`, `reading`. `MCL_APPS_SEARCH` fills the search box. `MCL_APPS_ICONS` is a folder with
//! an icon for each made-up app (`Paper Boat.ico`), or an app's folder by its package's name, read
//! as an installed app's is (`MadeUp.PaperBoat\AppxManifest.xml` and the pictures it names).

use std::path::PathBuf;
use std::time::Duration;

use mcl_debloat::apps::{Found, NoList, Package, Part, Place, Signed, Size};

use super::read::{ReadList, Source};

fn var(name: &str) -> Option<String> {
    if !(cfg!(debug_assertions) || cfg!(feature = "dev")) {
        return None;
    }
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

/// The made-up source, when one is asked for.
pub fn source() -> Option<Source> {
    let list: ReadList = match var("MCL_APPS_DEMO")?.as_str() {
        "win7" => || Err(NoList::NoStore),
        "none" => || Ok(Found::default()),
        "account" => || {
            Ok(Found {
                account: Some(("Office Admin".into(), "Sam".into())),
                unread: 2,
                ..packages().into()
            })
        },
        "error" => || Err(NoList::Failed("made up".into())),
        "reading" => || {
            std::thread::sleep(Duration::from_secs(3600));
            Ok(Found::default())
        },
        // Any other word too: a mistyped one never shows this PC's apps.
        _ => || Ok(packages().into()),
    };
    Some(Source {
        list,
        // One has no size, as an app whose folder can't be read.
        size: |p, _| match APPS.iter().find(|a| a.0 == p.name) {
            Some(&(EDGE, .., n)) => Size::Entry(n),
            Some(&(.., n)) if n > 0 => Size::Bytes(n),
            _ => Size::Unknown,
        },
    })
}

/// What the search box holds when the page is first shown.
pub fn search() -> String {
    var("MCL_APPS_SEARCH").unwrap_or_default()
}

/// The icon file of the made-up app `name`; none when it has a folder of its own.
pub fn icon(name: &str) -> Option<String> {
    let dir = var("MCL_APPS_ICONS")?;
    var("MCL_APPS_DEMO")?;
    let package = APPS.iter().find(|a| a.1 == name).map_or("", |a| a.0);
    if folder(package).is_some() {
        return None;
    }
    Some(format!("{dir}\\{name}.ico"))
}

/// The folder of the made-up app whose package's name, or full name, is `package`.
pub fn folder(package: &str) -> Option<PathBuf> {
    let dir = var("MCL_APPS_ICONS")?;
    var("MCL_APPS_DEMO")?;
    let name = package.split('_').next().filter(|n| !n.is_empty())?;
    let folder = PathBuf::from(dir).join(name);
    folder.join("AppxManifest.xml").is_file().then_some(folder)
}

/// Only its entry is a package, as on a real PC.
const EDGE: &str = "Microsoft.MicrosoftEdge.Stable";

const KIB: u64 = 1 << 10;
const MIB: u64 = 1 << 20;

/// Package name, name shown, publisher, the day installed, size. The package names of the first
/// ones are real, and Microsoft's publisher id, so that each lands in its group; everything else is
/// invented.
#[rustfmt::skip]
const APPS: [(&str, &str, &str, &str, u64); 18] = [
    (EDGE, "Microsoft Edge", "Microsoft Corporation", "2026-12-01", 57 * KIB),
    ("Microsoft.WindowsCalculator", "Calculator", "Microsoft Corporation", "2026-10-02", 11 * MIB + 310 * KIB),
    ("Microsoft.WindowsAlarms", "Clock", "Microsoft Corporation", "2026-09-18", 24 * MIB + 90 * KIB),
    ("Microsoft.Paint", "Paint", "Microsoft Corporation", "2026-11-05", 148 * MIB),
    ("Microsoft.BingWeather", "Weather", "Microsoft Corporation", "2026-08-21", 47 * MIB + 700 * KIB),
    ("Microsoft.Todos", "To Do", "Microsoft Corporation", "2026-10-27", 96 * MIB + 200 * KIB),
    ("Microsoft.PowerAutomateDesktop", "Power Automate", "Microsoft Corporation", "2026-06-11", 402 * MIB),
    ("Microsoft.MicrosoftSolitaireCollection", "Solitaire & Casual Games", "Xbox Game Studios", "2026-07-30", 213 * MIB),
    ("king.com.CandyCrushSaga", "Candy Crush Saga", "king.com", "2026-05-14", 391 * MIB),
    ("SpotifyAB.SpotifyMusic", "Spotify", "Spotify AB", "2026-05-14", 287 * MIB),
    ("DellInc.DellSupportAssistforPCs", "SupportAssist", "Dell Inc", "2026-05-12", 132 * MIB),
    ("Microsoft.HEIFImageExtension", "HEIF Image Extensions", "Microsoft Corporation", "2026-04-03", 8 * MIB + 512 * KIB),
    ("Microsoft.WebpImageExtension", "Webp Image Extensions", "Microsoft Corporation", "2026-04-03", MIB + 150 * KIB),
    ("MadeUp.PaperBoat", "Paper Boat", "Harbour Works", "2026-11-21", 58 * MIB),
    ("MadeUp.TeaTimer", "Tea Timer", "Kettle & Co", "2025-12-08", 3 * MIB + 420 * KIB),
    ("MadeUp.NightLamp", "Night Lamp", "Lumen Lane", "2026-02-17", 0),
    ("MadeUp.WindowsShell", "Start", "Microsoft Windows", "", 19 * MIB),
    ("MadeUp.WindowsLock", "Windows Default Lock Screen", "Microsoft Windows", "", 2 * MIB + 40 * KIB),
];

/// 2026-01-01: the days count from there, for the order only.
const YEAR: i64 = 1_767_225_600;

fn packages() -> Vec<Package> {
    let part = |n: usize, part| Package {
        name: format!("MadeUp.Part{n}"),
        full_name: format!("MadeUp.Part{n}_1"),
        part,
        ..Package::default()
    };
    let apps = APPS.iter().zip(1u16..).map(|(a, n)| {
        let (name, shown, publisher, day, _) = *a;
        let system = publisher == "Microsoft Windows";
        // Days in order: "2026-10-02" as a number, spread far enough apart to sort by.
        let order: i64 = day.replace('-', "").parse().unwrap_or(0);
        Package {
            name: name.into(),
            full_name: format!("{name}_1.0.0.0_x64__madeup"),
            // Microsoft's names count only from Microsoft.
            publisher_id: match name.starts_with("Microsoft.") {
                true => "8wekyb3d8bbwe".into(),
                false => "madeup".into(),
            },
            display_name: Some(shown.into()),
            publisher: Some(publisher.into()),
            version: [1 + n % 11, 2400 + 37 * n, n % 4, 0],
            installed: (!day.is_empty()).then(|| (YEAR + order, day.into())),
            signed: if system {
                Signed::System
            } else {
                Signed::Other
            },
            place: Place::Elsewhere,
            ..Package::default()
        }
    });
    let libraries = (0..21).map(|n| part(n, Part::Library));
    let languages = (21..33).map(|n| part(n, Part::Resource));
    apps.chain(libraries).chain(languages).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcl_debloat::apps::{Apps, Group};

    #[test]
    fn the_made_up_apps_show_every_group() {
        let apps = Apps::new(packages());
        assert_eq!((apps.apps.len(), apps.parts), (APPS.len(), 33));
        for g in Group::ALL {
            assert!(apps.apps.iter().any(|a| a.group == g), "{g:?}");
        }
    }
}
