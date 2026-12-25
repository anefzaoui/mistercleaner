//! The page while another page of this Mister Cleaner has the one place for changes: it waits, and
//! goes on by itself. The place is held on purpose, by a real session of Startup or by the test.

use std::path::Path;
use std::sync::Condvar;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};

use mcl_changes::fake::{FakeSystem, Op};
use mcl_changes::{PackageId, PackageKind};

use super::super::super::work::ByEngine;
use super::*;
use crate::own_changes::door::{self, Act};
use crate::own_changes::{self, Session};

const BUSY: &str = "Another page of Mister Cleaner is at work, or its question is open.";

/// A removal and a return say how long they wait.
const TEN: &str = "This waits for it up to ten seconds, and is given up after that.";

/// The list of apps; without Calculator once it is `gone`.
fn all_but(gone: &AtomicBool) -> Result<Found, NoList> {
    let mut all = packages();
    all.retain(|p| p.name != "Microsoft.WindowsCalculator" || !gone.load(SeqCst));
    Ok(all.into())
}

/// Long enough for any computer: what ends such a wait is the place, not the time.
const LONG: Duration = Duration::from_secs(24 * 60 * 60);

/// Stops every look at the journal while it is shut, however long that is.
#[derive(Clone, Default)]
struct Gate(Arc<(Mutex<bool>, Condvar)>);

impl Gate {
    fn shut(&self, shut: bool) {
        *self.0.0.lock().unwrap() = shut;
        self.0.1.notify_all();
    }

    fn pass(&self) {
        let shut = self.0.0.lock().unwrap();
        drop(self.0.1.wait_while(shut, |shut| *shut).unwrap());
    }
}

/// The page's hand, whose look at the journal waits at the gate.
struct Gated(Box<dyn Remover>, Gate);

impl Remover for Gated {
    fn look(&mut self) -> Result<Vec<Past>, Failure> {
        self.1.pass();
        self.0.look()
    }

    fn ask(&mut self, apps: &[App]) -> Result<Vec<Asked>, Failure> {
        self.0.ask(apps)
    }

    fn remove(&mut self, agreed: &[Asked]) -> Result<Vec<Fate>, Failure> {
        self.0.remove(agreed)
    }

    fn put_back(&mut self, at: At) -> Result<(), NotBack> {
        self.0.put_back(at)
    }
}

struct Env {
    tmp: tempfile::TempDir,
    fake: FakeSystem,
    /// How often the page looked whether the place is free.
    looks: Arc<AtomicU32>,
    gate: Gate,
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
        let gate = Gate::default();
        Env {
            tmp,
            fake,
            looks,
            gate,
        }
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
        let gate = self.gate.clone();
        let way = Way {
            closed: None,
            make: Arc::new(move || {
                let by = by(&dir, &fake.lock().unwrap());
                Ok(Box::new(Gated(by, gate.clone())))
            }),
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

    /// Calculator's removal was cut. What the page has to say of it: the made-up Windows has a clock of
    /// its own, so which of the two it is doesn't matter.
    fn cut(&self) -> [String; 2] {
        let mut by = self.by();
        let asked = by.ask(&[the("Calculator")]).expect("asked");
        self.fake.crash_before(Op::RemovePackage);
        let crash = std::panic::AssertUnwindSafe(|| by.remove(&asked));
        assert!(std::panic::catch_unwind(crash).is_err());
        let past = self.by().look().expect("the journal");
        assert!(past[0].cut);
        [past[0].time, u64::MAX].map(|now| words::unfinished(&past, now).expect("to tell"))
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
    let [words, old] = env.cut();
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
    p.press_on(words::REMOVE);
    p.until("waits", |p| p.says(BUSY));
    env.waits(&mut p);
    assert!(p.says("This goes on by itself after it.") && !p.says("Cancel"));
    drop(held);
    p.until("asked", |p| p.says("Cancel"));

    // The yes was given: it isn't asked for again.
    let held = env.hold();
    p.press("Remove 1 app");
    p.until("waits", |p| p.says(BUSY));
    let ten = p.says(TEN) && !p.says("by itself");
    assert!(ten, "it doesn't say how long: {:?}", p.said);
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
    p.press_on("Put back");
    p.until("waits", |p| p.says(BUSY));
    let ten = p.says(TEN) && !p.says("by itself");
    assert!(ten, "it doesn't say how long: {:?}", p.said);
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

    p.press_on(words::REMOVE);
    p.until("asked", |p| p.says("Cancel"));
    own_changes::let_go(env.tmp.path());
    GONE.store(true, SeqCst);
    p.press("Remove 1 app");
    p.until("removed", |p| p.says("Back to the apps"));
    env.settled(&mut p);
    p.click(p.at("Calculator"));
    p.frame(vec![]);
    let held = env.hold();
    p.press_on("Put back");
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
    p.press_on(words::REMOVE);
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

/// The journal's look that waited for another page doesn't begin behind a question: it would be in
/// the way of the yes, which then went without a word.
#[test]
fn a_yes_counts_though_the_journal_wasnt_read_yet() {
    static GONE: AtomicBool = AtomicBool::new(false);
    let env = Env::new();
    let held = env.hold();
    let mut p = env.page_of(LONG, || all_but(&GONE));
    env.waits(&mut p);
    p.tick("Calculator");
    p.press_on(words::REMOVE);
    p.until("waits", |p| p.says(BUSY));
    // A look that begins from here on stays under way until the gate opens.
    env.gate.shut(true);
    drop(held);
    p.until("asked", |p| p.says("Cancel"));
    for _ in 0..5 {
        p.frame(vec![]);
    }
    GONE.store(true, SeqCst);
    p.press("Remove 1 app");
    let goes_on = p.says("Removing 1 app...") || p.says("Back to the apps");
    assert!(goes_on, "the yes isn't taken: {:?}", p.said);
    env.gate.shut(false);
    p.until("removed", |p| p.says("Back to the apps"));
    assert!(!env.has("Calculator"));
}

/// Behind a question nothing is told: it would go unseen, and the yes would take it away. It is told
/// as soon as the question is gone.
#[test]
fn a_cut_removal_is_told_after_the_question() {
    let env = Env::new();
    let [words, old] = env.cut();
    let held = env.hold();
    let mut p = env.page(LONG);
    env.waits(&mut p);
    p.tick("Calculator");
    p.press_on(words::REMOVE);
    p.until("waits", |p| p.says(BUSY));
    drop(held);
    p.until("asked", |p| p.says("Cancel"));
    let looks = env.looks.load(SeqCst);
    for _ in 0..5 {
        p.frame(vec![]);
        let told = p.says(&words) || p.says(&old);
        assert!(!told, "told behind the question: {:?}", p.said);
    }
    assert_eq!(env.looks.load(SeqCst), looks, "nothing begins behind it");
    p.press("Cancel");
    p.until("told", |p| p.says(&words) || p.says(&old));
}

/// The same when the journal was read before, while the page still said something else.
#[test]
fn what_is_still_to_tell_waits_for_the_question_too() {
    let mut old = past((1, 1), &the("Calculator"), PastState::NotKnown);
    old.cut = true;
    let log = Shared::default();
    {
        let mut log = log.lock().unwrap();
        (log.past, log.busy) = (vec![old], true);
    }
    let mut p = page_with(way(None, &log), whole);
    p.click(p.at("Calculator"));
    p.keys(Key::A, Modifiers::COMMAND);
    p.key(Key::Space);
    log.lock().unwrap().busy = false;
    p.until("read", |p| {
        p.nodes.iter().any(|n| n.name == "Removed apps" && n.on)
    });
    let told = |p: &Page| p.says("ended while it removed apps") || p.says("hasn't said yet");
    p.press_on(words::REMOVE);
    p.until("asked", |p| p.says("Cancel"));
    for _ in 0..5 {
        p.frame(vec![]);
        assert!(!told(&p), "told behind the question: {:?}", p.said);
    }
    p.press("Cancel");
    p.until("told", told);
}

/// A yes that can't be carried out just then isn't lost: its question stays, and the next one counts.
#[test]
fn a_yes_that_isnt_taken_keeps_its_question() {
    static GONE: AtomicBool = AtomicBool::new(false);
    let env = Env::new();
    let mut p = env.page_of(LONG, || all_but(&GONE));
    env.settled(&mut p);
    p.ask(&["Calculator"]);
    env.gate.shut(true);
    let ctx = p.ctx.clone();
    p.st.removing.as_mut().unwrap().look_now(&ctx);
    p.press("Remove 1 app");
    assert!(p.says("Cancel"), "the yes is lost: {:?}", p.said);
    assert!(env.has("Calculator"));
    env.gate.shut(false);
    env.settled(&mut p);
    GONE.store(true, SeqCst);
    p.press("Remove 1 app");
    p.until("removed", |p| p.says("Back to the apps"));
    assert!(!env.has("Calculator"));
}
