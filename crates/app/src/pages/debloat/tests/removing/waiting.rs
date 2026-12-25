//! The page while another page of this Mister Cleaner has the one place for changes: it waits, and
//! goes on by itself. The place is held on purpose, by a real session of Startup or by the test.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};

use mcl_changes::fake::{FakeSystem, Op};
use mcl_changes::{PackageId, PackageKind};

use super::super::super::work::ByEngine;
use super::*;
use crate::own_changes::door::{self, Act};
use crate::own_changes::{self, Session};

const BUSY: &str = "Another page of Mister Cleaner is at work, or its question is open.";

/// The list of apps; without Calculator once it is `gone`.
fn all_but(gone: &AtomicBool) -> Result<Found, NoList> {
    let mut all = packages();
    all.retain(|p| p.name != "Microsoft.WindowsCalculator" || !gone.load(SeqCst));
    Ok(all.into())
}

/// Long enough for any computer: what ends such a wait is the place, not the time.
const LONG: Duration = Duration::from_secs(24 * 60 * 60);

struct Env {
    tmp: tempfile::TempDir,
    fake: FakeSystem,
    /// How often the page looked whether the place is free.
    looks: Arc<AtomicU32>,
}

fn id(app: &App) -> PackageId {
    PackageId {
        kind: PackageKind::Store,
        id: app.package.full_name.clone(),
    }
}

fn the(name: &str) -> App {
    let apps = Apps::new(packages()).apps;
    let found = apps.into_iter().find(|a| a.name() == name);
    found.expect("an app of the list")
}

/// The change engine on the made-up Windows, with the place all over `dir` share.
fn by(dir: &Path, fake: &FakeSystem) -> Box<dyn Remover> {
    let (on, place) = (fake.clone(), dir.to_owned());
    let system = fake.clone();
    Box::new(ByEngine {
        system: move || system.clone(),
        engine: move |kept| door::try_here(Act::RemoveApps, &place, on.clone(), kept),
        dir: dir.join("changes"),
    })
}

impl Env {
    /// With Calculator installed, whose files Windows keeps.
    fn new() -> Env {
        let tmp = tempfile::tempdir().expect("temporary folder");
        let fake = FakeSystem::new();
        fake.put_dir(tmp.path());
        let app = the("Calculator");
        let info = PackageInfo {
            back: Back::Here,
            ..past((0, 0), &app, PastState::Returned).info
        };
        fake.put_package(&id(&app), info);
        let looks = Arc::default();
        Env { tmp, fake, looks }
    }

    fn by(&self) -> Box<dyn Remover> {
        by(self.tmp.path(), &self.fake)
    }

    /// Startup's session, open until it is dropped: as while its question is open.
    fn hold(&self) -> Session {
        let held = own_changes::made_up(self.tmp.path(), self.fake.clone());
        held.expect("the place is free")
    }

    fn page(&self, patience: Duration) -> Page {
        self.page_of(patience, whole)
    }

    fn page_of(&self, patience: Duration, list: read::ReadList) -> Page {
        let (dir, fake) = (self.tmp.path().to_owned(), Mutex::new(self.fake.clone()));
        let (there, looks) = (dir.clone(), self.looks.clone());
        let way = Way {
            closed: None,
            make: Arc::new(move || Ok(by(&dir, &fake.lock().unwrap()))),
            free: Box::new(move || {
                looks.fetch_add(1, SeqCst);
                door::free_there(&there)
            }),
            open: |_| {},
        };
        let mut p = page_with(way, list);
        p.st.removing.as_mut().unwrap().patience = patience;
        p
    }

    /// The page looks three more times whether the place is free, and says nothing wrong meanwhile.
    fn waits(&self, p: &mut Page) {
        let from = self.looks.load(SeqCst);
        p.until("looked again", |p| {
            assert!(!p.says("record of changes"), "{:?}", p.said);
            assert!(!p.says("can't be shown"), "{:?}", p.said);
            self.looks.load(SeqCst) >= from + 3
        });
    }

    fn has(&self, name: &str) -> bool {
        self.fake.has_package(&id(&the(name)))
    }

    /// The page once it looked at the journal and nobody has the place.
    fn settled(&self, p: &mut Page) {
        p.until("still", |p| p.st.removing.as_ref().unwrap().at_rest());
    }
}

/// The fault of #362: Startup's session was open as the page opened, and nobody pressed anything.
#[test]
fn a_cut_removal_is_told_once_startups_session_is_gone() {
    let env = Env::new();
    let mut by = env.by();
    let asked = by.ask(&[the("Calculator")]).expect("asked");
    env.fake.crash_before(Op::RemovePackage);
    let crash = std::panic::AssertUnwindSafe(|| by.remove(&asked));
    assert!(std::panic::catch_unwind(crash).is_err());
    let past = env.by().look().expect("the journal");
    assert!(past[0].cut);
    let words = words::unfinished(&past, past[0].time).expect("something to tell");
    // The made-up Windows has a clock of its own: which of the two sentences it is doesn't matter.
    let old = words::unfinished(&past, u64::MAX).expect("something to tell");

    let held = env.hold();
    let mut p = env.page(LONG);
    env.waits(&mut p);
    assert!(!p.says(&words) && !p.says(&old), "{:?}", p.said);
    assert!(p.says(words::HINT), "nobody asked: the page is as always");
    drop(held);
    p.until("told", |p| p.says(&words) || p.says(&old));
}

#[test]
fn an_order_waits_for_another_page_and_goes_on_by_itself() {
    static GONE: AtomicBool = AtomicBool::new(false);
    let env = Env::new();
    let mut p = env.page_of(LONG, || all_but(&GONE));
    env.settled(&mut p);
    p.tick("Calculator");

    let held = env.hold();
    p.press(words::REMOVE);
    p.until("waits", |p| p.says(BUSY));
    env.waits(&mut p);
    assert!(p.says("This goes on by itself after it.") && !p.says("Cancel"));
    drop(held);
    p.until("asked", |p| p.says("Cancel"));

    // The yes was given: it isn't asked for again.
    let held = env.hold();
    p.press("Remove 1 app");
    p.until("waits", |p| p.says(BUSY));
    env.waits(&mut p);
    assert!(env.has("Calculator"));
    assert_eq!(p.ticked(), ["Calculator"]);
    GONE.store(true, SeqCst);
    drop(held);
    p.until("removed", |p| p.says("Back to the apps"));
    assert!(!env.has("Calculator"));

    env.settled(&mut p);
    p.click(p.at("Calculator"));
    p.frame(vec![]);
    let held = env.hold();
    p.press("Put back");
    p.until("waits", |p| p.says(BUSY));
    env.waits(&mut p);
    assert!(!env.has("Calculator"));
    drop(held);
    p.until("back", |_| env.has("Calculator"));
}

/// Nothing is removed or put back long after the person said so: it is given up and said, and the
/// ticks stay.
#[test]
fn a_removal_or_a_return_that_waited_too_long_is_given_up() {
    static GONE: AtomicBool = AtomicBool::new(false);
    let env = Env::new();
    let mut p = env.page_of(Duration::ZERO, || all_but(&GONE));
    env.settled(&mut p);
    p.ask(&["Calculator"]);
    let held = env.hold();
    p.press("Remove 1 app");
    p.until("given up", |p| {
        p.says(&words::removal_failed(&Failure::Busy))
    });
    assert_eq!(p.ticked(), ["Calculator"]);
    drop(held);
    env.settled(&mut p);
    assert!(env.has("Calculator"), "not removed after it was given up");

    p.press(words::REMOVE);
    p.until("asked", |p| p.says("Cancel"));
    own_changes::let_go(env.tmp.path());
    GONE.store(true, SeqCst);
    p.press("Remove 1 app");
    p.until("removed", |p| p.says("Back to the apps"));
    env.settled(&mut p);
    p.click(p.at("Calculator"));
    p.frame(vec![]);
    let held = env.hold();
    p.press("Put back");
    let words = format!(
        "Calculator wasn't put back. {}",
        words::failure(&Failure::Busy)
    );
    p.until("given up", |p| p.says(&words));
    drop(held);
    env.settled(&mut p);
    assert!(!env.has("Calculator"), "not put back after it was given up");
}

/// Looking at the ticked apps changes nothing, so it waits as long as it takes.
#[test]
fn looking_at_the_ticked_apps_is_never_given_up() {
    let env = Env::new();
    let mut p = env.page(Duration::ZERO);
    env.settled(&mut p);
    p.tick("Calculator");
    let held = env.hold();
    p.press(words::REMOVE);
    p.until("waits", |p| p.says(BUSY));
    env.waits(&mut p);
    drop(held);
    p.until("asked", |p| p.says("Cancel"));
}

/// Another page comes in between a removal and the look at the journal after it: the result is shown,
/// and the rest follows by itself.
#[test]
fn a_result_is_shown_though_the_journal_cant_be_read_yet() {
    static GONE: AtomicBool = AtomicBool::new(false);
    let (mut p, log) = page(None, || all_but(&GONE));
    p.ask(&["Calculator"]);
    GONE.store(true, SeqCst);
    log.lock().unwrap().busy = true;
    p.press("Remove 1 app");
    p.until("removed", |p| p.says("Just now: 1 removed."));
    assert!(p.says(words::LOOK_WAITS), "{:?}", p.said);
    let mut other = past((3, 1), &the("Notes"), PastState::Gone);
    other.time += 1;
    {
        let mut log = log.lock().unwrap();
        log.past.push(other);
        log.busy = false;
    }
    // The list of apps has it, so that is what is said of it.
    p.until("the rest", |p| p.shows("Installed again"));
    assert!(!p.says(words::LOOK_WAITS));
}

/// What the page says just then isn't replaced: a cut removal is told after it.
#[test]
fn a_cut_removal_is_told_after_what_the_page_says_just_now() {
    let mut old = past((1, 1), &the("Calculator"), PastState::NotKnown);
    old.cut = true;
    let told = words::unfinished(std::slice::from_ref(&old), u64::MAX).expect("something to tell");
    let log = Shared::default();
    {
        let mut log = log.lock().unwrap();
        (log.past, log.busy) = (vec![old], true);
    }
    let mut p = page_with(way(None, &log), whole);
    p.click(p.at("Calculator"));
    p.keys(Key::A, Modifiers::COMMAND);
    p.key(Key::Space);
    let left = "2 apps weren't ticked";
    assert!(p.says(left));
    log.lock().unwrap().busy = false;
    p.until("read", |p| {
        p.nodes.iter().any(|n| n.name == "Removed apps" && n.on)
    });
    assert!(p.says(left) && !p.says(&told), "{:?}", p.said);
    p.tick("Paint");
    p.until("told", |p| {
        p.says(&told) || p.says("ended while it removed apps")
    });
}
