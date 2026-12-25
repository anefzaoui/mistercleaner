//! Made-up apps for Debloat > Apps's published screenshots (`MCL_APPS_DEMO`, debug and `dev`
//! builds): the apps of the PC a shot is taken on are nobody else's business.
//!
//! `MCL_APPS_DEMO` is `apps`, or a state of the page: `win7` (no Store), `none` (no app),
//! `account` (another account's apps, two of them unread),
//! `error`, `reading`. `MCL_APPS_STATE` is a step of removing them, all made up, nothing is
//! removed: `closed`, `raised` and `nothere` (why it is off), `ticked`, `question`, `removing`,
//! `removed`, `busy` (the removal couldn't start), `waits` (another page of this Mister Cleaner is at work), `notback` (one couldn't be put back),
//! `again` (one that was put back is gone again, its row selected), `cut` (an earlier removal was cut), `left` (the question about apps that left the Store). Without it
//! every step can be gone through by hand. `MCL_APPS_SEARCH` fills the search box. `MCL_APPS_ICONS` is a folder with
//! an icon for each made-up app (`Paper Boat.ico`).

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use mcl_changes::{Back, PackageInfo};
use mcl_debloat::apps::{
    Additions, App, Found, Linux, NoList, Package, Part, Place, Program, Signed, Size,
};

use super::read::{ReadList, Source};
use super::removing::{Removing, Way};
use super::work::{
    Asked, At, Closed, Failure, Fate, NotBack, Past, PastState, Remover, Stay, Today, family,
};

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
        _ => || {
            let mut all = packages();
            made(|m| all.retain(|p| !m.gone.contains(&format!("{}_{}", p.name, p.publisher_id))));
            Ok(all.into())
        },
    };
    Some(Source {
        list,
        // One has no size, as an app whose folder can't be read.
        size: |p, _| match APPS.iter().chain(&LEFT).find(|a| a.0 == p.name) {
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

/// The folder of the made-up app whose package's name, or full name, is `package`: in
/// `MCL_APPS_ICONS` too, read as an installed app's is (`MadeUp.PaperBoat\AppxManifest.xml` and
/// the pictures it names).
pub fn folder(package: &str) -> Option<std::path::PathBuf> {
    let dir = var("MCL_APPS_ICONS")?;
    var("MCL_APPS_DEMO")?;
    let name = package.split('_').next().filter(|n| !n.is_empty())?;
    let folder = std::path::Path::new(&dir).join(name);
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

/// Two more for the picture `left`: apps the Microsoft Store no longer has.
#[rustfmt::skip]
const LEFT: [(&str, &str, &str, &str, u64); 2] = [
    ("Microsoft.MSPaint", "Paint 3D", "Microsoft Corporation", "2024-03-12", 118 * MIB),
    ("Microsoft.Office.OneNote", "OneNote for Windows 10", "Microsoft Corporation", "2025-06-04", 171 * MIB),
];

/// 2026-01-01: the days count from there, for the order only.
const YEAR: i64 = 1_767_225_600;

/// The made-up removals.
struct Made {
    past: Vec<Past>,
    /// The families of the apps that are gone.
    gone: Vec<String>,
}

static MADE: Mutex<Option<Made>> = Mutex::new(None);

/// `f` with the made-up removals, two old ones at first.
fn made<T>(f: impl FnOnce(&mut Made) -> T) -> T {
    let old = |n: u32, name: &str, back, state| {
        let package = format!("MadeUp.{}", name.replace(' ', ""));
        Past {
            at: (u64::from(n), 1),
            // The days after 2026-12-01.
            time: (1_796_122_800 + u64::from(n) * 97_000) * 1000,
            full_name: format!("{package}_1.0.0.0_x64__madeup"),
            info: PackageInfo {
                name: name.into(),
                publisher: "Harbour Works".into(),
                version: format!("2.{n}.0.0"),
                family: Some(format!("{package}_madeup")),
                back,
                needed: false,
                work: None,
            },
            state,
            today: match state {
                PastState::Returned if step() == "again" => Today::Gone(Some(back)),
                PastState::Removed => Today::Gone(Some(back)),
                _ => Today::There,
            },
            cut: false,
            refused: false,
        }
    };
    let cut = || Past {
        time: now(),
        cut: true,
        ..old(3, "Moon Clock", Back::Store, PastState::NotKnown)
    };
    let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
    f(made.get_or_insert_with(|| Made {
        past: (step() == "cut")
            .then(cut)
            .into_iter()
            .chain([
                old(2, "Rain Radio", Back::Store, PastState::Removed),
                old(1, "Garden Planner", Back::Here, PastState::Returned),
            ])
            .collect(),
        gone: Vec::new(),
    }))
}

fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |t| t.as_millis() as u64)
}

/// How a made-up app comes back.
fn back(app: &App) -> Back {
    match app.name() {
        "Night Lamp" => Back::Nowhere,
        "Weather" => Back::Here,
        _ if app.left_store().is_some() => Back::Nowhere,
        _ => Back::Store,
    }
}

/// Removes made-up apps from the made-up list, and nothing else.
struct MadeUp;

impl Remover for MadeUp {
    fn look(&mut self) -> Result<Vec<Past>, Failure> {
        Ok(made(|m| m.past.clone()))
    }

    fn ask(&mut self, apps: &[App]) -> Result<Vec<Asked>, Failure> {
        let goes = |a: &App| match a.name() {
            "Power Automate" => Err(Stay::Updated),
            _ => Ok(back(a)),
        };
        Ok(apps.iter().map(|a| Asked::made_up(a, goes(a))).collect())
    }

    fn remove(&mut self, agreed: &[Asked]) -> Result<Vec<Fate>, Failure> {
        match step().as_str() {
            "removing" => std::thread::sleep(Duration::from_secs(3600)),
            "busy" => return Err(Failure::InUse),
            "waits" => return Err(Failure::Busy),
            _ => std::thread::sleep(Duration::from_millis(300)),
        }
        let time = now();
        let one = |m: &mut Made, app: &App, at: At| {
            let state = match app.name() {
                "Paint" => return Fate::Stays(Stay::InUse),
                "To Do" => PastState::NotKnown,
                _ => PastState::Removed,
            };
            m.past.insert(
                0,
                Past {
                    at,
                    time,
                    full_name: app.package.full_name.clone(),
                    info: PackageInfo {
                        name: app.name().into(),
                        publisher: app.publisher().unwrap_or_default().into(),
                        version: app.version(),
                        family: Some(family(app)),
                        back: back(app),
                        needed: false,
                        work: None,
                    },
                    state,
                    today: match state {
                        PastState::Removed => Today::Gone(Some(back(app))),
                        _ => Today::There,
                    },
                    cut: false,
                    refused: false,
                },
            );
            if state == PastState::NotKnown {
                return Fate::NotKnown(at);
            }
            m.gone.push(family(app));
            Fate::Removed(at)
        };
        Ok(made(|m| {
            let batch = m.past.first().map_or(1, |p| p.at.0 + 1);
            let numbered = agreed.iter().zip(1u32..);
            let fates = numbered.map(|(a, seq)| one(m, &a.app, (batch, seq)));
            fates.collect()
        }))
    }

    fn put_back(&mut self, at: At) -> Result<(), NotBack> {
        made(|m| {
            let past = m.past.iter_mut().find(|p| p.at == at);
            let past = past.filter(|p| p.info.back == Back::Here);
            let past = past.ok_or(NotBack::Failed)?;
            (past.state, past.today) = (PastState::Returned, Today::There);
            let there = past.info.family.clone().unwrap_or_default();
            m.gone.retain(|f| *f != there);
            Ok(())
        })
    }
}

/// The step asked for.
fn step() -> String {
    var("MCL_APPS_STATE").unwrap_or_default()
}

/// Removing made-up apps, when they are asked for: never this PC's.
pub fn way() -> Option<Way> {
    var("MCL_APPS_DEMO")?;
    Some(Way {
        closed: match step().as_str() {
            "closed" => Some(Closed::NotYet),
            "raised" => Some(Closed::Raised),
            "nothere" => Some(Closed::NotHere),
            _ => None,
        },
        make: Arc::new(|| Ok(Box::new(MadeUp))),
        // `waits`: another page is at work, for good.
        free: Box::new(|| step() != "waits"),
        open: |_| {},
    })
}

/// Goes to the step asked for, as the person would by hand.
pub fn play(on: &mut Removing, ctx: &egui::Context, apps: &[App]) {
    let step = step();
    if !step.is_empty() && var("MCL_APPS_DEMO").is_some() {
        on.play(ctx, &step, apps);
    }
}

fn packages() -> Vec<Package> {
    let part = |n: usize, part| Package {
        name: format!("MadeUp.Part{n}"),
        full_name: format!("MadeUp.Part{n}_1"),
        part,
        ..Package::default()
    };
    let left = LEFT.iter().filter(|_| step() == "left");
    let apps = APPS.iter().chain(left).zip(1u16..).map(|(a, n)| {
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
            from_store: Some(!shown.starts_with("Night")),
            place: Place::Elsewhere,
            // One that something else adds to, to show an app that stays.
            additions: match shown {
                "Spotify" => Additions::Some,
                _ => Additions::None,
            },
            linux: Linux::No,
            program: match name {
                EDGE => Program::Elsewhere,
                _ => Program::Here,
            },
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
