//! The page's orders carried out by the real engine on a made-up Windows.

use std::path::Path;

use mcl_changes::SysError;
use mcl_changes::fake::{FakeSystem, Op};
use mcl_debloat::apps::{Additions, Linux, Package, Place, Program, Signed, group};

use super::*;

const MS: &str = "8wekyb3d8bbwe";

/// What the door gives.
type Opened = Result<Own<FakeSystem>, door::Failure>;

struct Env {
    tmp: tempfile::TempDir,
    fake: FakeSystem,
}

fn app_of(name: &str, version: u16) -> App {
    let package = Package {
        name: name.into(),
        full_name: format!("{name}_{version}.0.0.0_x64__{MS}"),
        publisher_id: MS.into(),
        display_name: Some(name.into()),
        version: [version, 0, 0, 0],
        signed: Signed::Other,
        from_store: Some(true),
        additions: Additions::None,
        linux: Linux::No,
        program: Program::Here,
        place: Place::Elsewhere,
        ..Package::default()
    };
    let group = group(&package).expect("an app");
    App { package, group }
}

fn info(app: &App, back: Back) -> PackageInfo {
    PackageInfo {
        name: app.name().into(),
        publisher: "Vendor".into(),
        version: app.version(),
        family: Some(family(app)),
        back,
        needed: false,
        work: None,
    }
}

impl Env {
    fn new() -> Env {
        let tmp = tempfile::tempdir().expect("temporary folder");
        let fake = FakeSystem::new();
        fake.put_dir(tmp.path());
        Env { tmp, fake }
    }

    fn dir(&self) -> PathBuf {
        self.tmp.path().join("changes")
    }

    fn by(&self) -> ByEngine<impl Fn() -> FakeSystem, impl Fn(Option<door::Place>) -> Opened> {
        let (fake, on) = (self.fake.clone(), self.fake.clone());
        let place = self.tmp.path().to_owned();
        ByEngine {
            system: move || fake.clone(),
            engine: move |kept| door::try_here(Act::RemoveApps, &place, on.clone(), kept),
            dir: self.dir(),
        }
    }

    fn install(&self, name: &str, back: Back) -> App {
        let app = app_of(name, 1);
        self.fake.put_package(&package(&app), info(&app, back));
        app
    }

    fn has(&self, app: &App) -> bool {
        self.fake.has_package(&package(app))
    }
}

fn states(by: &mut impl Remover) -> Vec<PastState> {
    let past = by.look().expect("the journal");
    past.iter().map(|p| p.state).collect()
}

/// Windows never answered, and the app is still there: it ends as "not removed", in the list too.
#[test]
fn an_app_windows_never_answered_for_is_said_to_be_there_in_the_end() {
    use std::time::Duration;
    let env = Env::new();
    let app = env.install("App.One", Back::Here);
    let mut by = env.by();
    let asked = by.ask(std::slice::from_ref(&app)).expect("asked");
    let late = mcl_changes::SysError::new(ErrorKind::NoAnswer, "no answer yet");
    env.fake.fail(Op::RemovePackage, 0, late);
    let fates = by.remove(&asked).expect("a removal");
    assert!(matches!(fates[..], [Fate::NotKnown(_)]), "{fates:?}");
    assert_eq!(states(&mut by), [PastState::NotKnown]);
    env.fake.at_work(Some(false));
    env.fake.advance(Duration::from_secs(11 * 60));
    assert_eq!(states(&mut by), [PastState::Stayed]);
    assert!(env.has(&app));
    // The row of the last removal follows the journal.
    use super::super::removed::{FIRST, Just, List, What};
    let just = Just {
        full_name: app.package.full_name.clone(),
        name: "One".into(),
        version: String::new(),
        icon: crate::appicons::Known::default(),
        back: Some(Back::Here),
        family: family(&app),
        fate: fates[0].clone(),
        time: 0,
    };
    let past = by.look().expect("the journal");
    let icon = |_: &Past| crate::appicons::Known::default();
    let list = List::new(&[just], &past, &|_| true, &|_| String::new(), &icon);
    let row = list.entry(FIRST).expect("a row");
    assert_eq!(row.what, What::Stayed);
    assert!(!row.can_return());
    assert_eq!(list.summary(), "Just now: 1 not removed.");
}

/// What the door says is said on the page: nothing is removed, and why.
#[test]
fn a_door_that_stays_shut_is_told_as_it_is() {
    let refused = |why| Failure::from(door::Failure::Refused(why));
    for why in [Closed::NotYet, Closed::NotHere, Closed::Raised] {
        assert_eq!(refused(Refused::Closed(why)), Failure::Closed(why));
    }
    assert_eq!(refused(Refused::Busy), Failure::Busy);
    assert_eq!(Failure::from(door::Failure::InUse), Failure::InUse);
    assert!(matches!(refused(Refused::NotAllowed), Failure::Other(_)));
    // No test gets to the real engine, in a test machine neither.
    assert!(matches!(this_pc()().err(), Some(Failure::Closed(_))));
}

#[test]
fn a_look_makes_no_journal() {
    let env = Env::new();
    assert_eq!(env.by().look(), Ok(Vec::new()));
    assert!(!Path::new(&env.dir()).exists());
}

#[test]
fn an_agreed_app_goes_is_in_the_journal_and_can_be_put_back() {
    let env = Env::new();
    let (here, stays) = (
        env.install("App.One", Back::Here),
        env.install("App.Two", Back::Store),
    );
    let mut by = env.by();
    let asked = by.ask(std::slice::from_ref(&here)).expect("asked");
    assert_eq!(asked[0].goes.as_ref().map(|s| s.back), Ok(Back::Here));
    assert!(env.has(&here), "asking removes nothing");
    assert!(states(&mut by).is_empty());

    let fates = by.remove(&asked).expect("a removal");
    let [Fate::Removed(at)] = fates[..] else {
        panic!("{fates:?}");
    };
    assert!(!env.has(&here) && env.has(&stays));
    let past = by.look().expect("the journal");
    assert_eq!((past.len(), past[0].at), (1, at));
    assert_eq!(past[0].state, PastState::Removed);
    assert_eq!(past[0].full_name, here.package.full_name);

    assert_eq!(by.put_back(at), Ok(()));
    assert!(!by.look().expect("the journal")[0].refused);
    assert!(env.has(&here));
    assert_eq!(states(&mut by), [PastState::Returned]);
}

#[test]
fn a_failed_try_says_so_and_leaves_the_record() {
    let env = Env::new();
    let app = env.install("App.One", Back::Store);
    let mut by = env.by();
    let asked = by.ask(&[app]).expect("asked");
    let fates = by.remove(&asked).expect("a removal");
    let [Fate::Removed(at)] = fates[..] else {
        panic!("{fates:?}");
    };
    assert!(!by.look().expect("the journal")[0].refused);
    assert_eq!(by.put_back(at), Err(NotBack::Failed));
    assert_eq!(states(&mut by), [PastState::Removed]);
    // A later look, by a new Mister Cleaner too, still knows of the try.
    assert!(env.by().look().expect("the journal")[0].refused);
}

#[test]
fn an_app_updated_after_the_question_stays_and_the_others_go() {
    let env = Env::new();
    let (first, second) = (
        env.install("App.One", Back::Store),
        env.install("App.Two", Back::Store),
    );
    let mut by = env.by();
    let asked = by.ask(&[first.clone(), second.clone()]).expect("asked");
    let newer = app_of("App.One", 2);
    env.fake.update_app(&package(&first), &package(&newer));
    let fates = by.remove(&asked).expect("a removal");
    assert_eq!(fates[0], Fate::Stays(Stay::Updated));
    assert!(matches!(fates[1], Fate::Removed(_)), "{fates:?}");
    assert!(env.has(&newer) && !env.has(&second));
}

/// The full name is gone, and the app isn't: "removed" would be wrong.
#[test]
fn an_app_updated_in_the_moment_of_its_removal_is_never_said_to_be_removed() {
    let env = Env::new();
    let app = env.install("App.One", Back::Store);
    let newer = app_of("App.One", 2);
    let (id, there) = (package(&newer), info(&newer, Back::Store));
    env.fake
        .after_op(Op::RemovePackage, 0, move |f| f.put_package(&id, there));
    let mut by = env.by();
    let asked = by.ask(&[app]).expect("asked");
    let fates = by.remove(&asked).expect("a removal");
    assert!(!matches!(fates[0], Fate::Removed(_)), "{fates:?}");
    assert!(env.has(&newer));
}

#[test]
fn the_question_knows_an_app_that_was_updated_or_went() {
    let env = Env::new();
    let (updated, gone) = (
        env.install("App.One", Back::Store),
        env.install("App.Two", Back::Store),
    );
    env.fake
        .update_app(&package(&updated), &package(&app_of("App.One", 2)));
    env.fake.take_package(&package(&gone));
    let asked = env.by().ask(&[updated, gone]).expect("asked");
    let why: Vec<_> = asked.iter().map(|a| a.goes.clone().err()).collect();
    assert_eq!(why, [Some(Stay::Updated), Some(Stay::Gone)]);
}

/// "Updated" and "gone" are said of what was seen: an app that couldn't be read is neither.
#[test]
fn an_app_that_couldnt_be_read_is_never_said_to_be_updated() {
    let env = Env::new();
    let app = env.install("App.One", Back::Store);
    let mut by = env.by();
    let asked = by.ask(std::slice::from_ref(&app)).expect("asked");
    env.fake.no_app_read(true);
    let fates = by.remove(&asked).expect("no removal");
    assert_eq!(fates, [Fate::Stays(Stay::Unread)]);
    assert_eq!(by.missing(&app), Stay::Unread);
    let again = by.ask(std::slice::from_ref(&app)).expect("asked");
    assert_eq!(again[0].goes.as_ref().err(), Some(&Stay::Unread));
    // This version is known to be gone; whether another is there isn't.
    env.fake.no_app_read(false);
    env.fake.take_package(&package(&app));
    env.fake.hide_apps(true);
    assert_eq!(by.missing(&app), Stay::Unread);
    env.fake.hide_apps(false);
    assert_eq!(by.missing(&app), Stay::Gone);
}

/// The program would stay, and be said to be removed: neither asked about nor removed.
#[test]
fn a_package_that_is_only_an_entry_never_goes() {
    for program in [Program::Elsewhere, Program::Unread] {
        let env = Env::new();
        let mut app = env.install("App.One", Back::Store);
        app.package.program = program;
        let mut by = env.by();
        let asked = by.ask(std::slice::from_ref(&app)).expect("asked");
        assert_eq!(asked[0].goes.as_ref().err(), Some(&Stay::Needed));
        let fates = by.remove(&asked).expect("no removal");
        assert_eq!(fates, [Fate::Stays(Stay::Needed)]);
        assert!(env.has(&app));
    }
}

/// Mister Cleaner ended in the middle: the journal tells the page, which says it by itself.
#[test]
fn a_removal_that_was_cut_is_told_with_what_became_of_its_apps() {
    use super::super::words::unfinished;
    let env = Env::new();
    let (first, second) = (
        env.install("App.One", Back::Store),
        env.install("App.Two", Back::Store),
    );
    let mut by = env.by();
    let asked = by.ask(&[first, second.clone()]).expect("asked");
    env.fake.crash_before(Op::RemovePackage);
    let crash = std::panic::AssertUnwindSafe(|| by.remove(&asked));
    assert!(std::panic::catch_unwind(crash).is_err());
    let past = env.by().look().expect("the journal");
    // The second one's turn never came.
    let told: Vec<_> = past.iter().map(|p| (p.state, p.cut)).collect();
    assert_eq!(told, [(PastState::NotKnown, true)]);
    assert!(env.has(&second));
    let time = past[0].time;
    let said = unfinished(&past, time + 60_000).expect("told");
    assert!(said.contains("ended while it removed apps"), "{said}");
    // Long after it is old news; what isn't known still isn't.
    let said = unfinished(&past, time + (8 * 24 * 60 * 60 * 1000)).expect("told");
    assert!(said.contains("hasn't said yet") && said.contains("App.One"));
}

/// What isn't known after a put-back that was cut is whether it is back.
#[test]
fn a_put_back_that_was_cut_isnt_called_a_removal_nobody_knows_of() {
    let env = Env::new();
    let app = env.install("App.One", Back::Here);
    let mut by = env.by();
    let asked = by.ask(std::slice::from_ref(&app)).expect("asked");
    let fates = by.remove(&asked).expect("a removal");
    let [Fate::Removed(at)] = fates[..] else {
        panic!("{fates:?}");
    };
    env.fake.crash_before(Op::RegisterApp);
    let crash = std::panic::AssertUnwindSafe(|| by.put_back(at));
    assert!(std::panic::catch_unwind(crash).is_err());
    env.fake.no_app_read(true);
    let past = env.by().look().expect("the journal");
    assert_eq!(past[0].state, PastState::MaybeBack);
    use super::super::removed::{FIRST, List, What};
    let icon = |_: &Past| crate::appicons::Known::default();
    let list = List::new(&[], &past, &|_| false, &|_| String::new(), &icon);
    let row = list.entry(FIRST).expect("a row");
    assert_eq!(row.what, What::MaybeBack);
    let said = row.sentence();
    assert!(!said.contains("whether it removed") && said.contains("whether it is back"));
    assert!(!row.can_return());
    // Read again: it isn't back, and its removal stands.
    env.fake.no_app_read(false);
    assert_eq!(states(&mut env.by()), [PastState::Removed]);
}

#[test]
fn an_app_that_comes_back_otherwise_than_was_said_stays() {
    let env = Env::new();
    let app = env.install("App.One", Back::Here);
    let mut by = env.by();
    let asked = by.ask(std::slice::from_ref(&app)).expect("asked");
    env.fake
        .put_package(&package(&app), info(&app, Back::Nowhere));
    let fates = by.remove(&asked).expect("a removal");
    assert_eq!(fates, [Fate::Stays(Stay::Changed)]);
    assert!(env.has(&app));
}

#[test]
fn edge_and_what_windows_needs_never_go() {
    let env = Env::new();
    let edge = env.install("Microsoft.MicrosoftEdge.Stable", Back::Store);
    let store = env.install("Microsoft.WindowsStore", Back::Store);
    let apps = [edge.clone(), store.clone()];
    let mut by = env.by();
    let asked = by.ask(&apps).expect("asked");
    for a in &asked {
        assert_eq!(
            a.goes.as_ref().err(),
            Some(&Stay::Needed),
            "{}",
            a.app.name()
        );
    }
    let fates = by.remove(&asked).expect("no removal");
    assert_eq!(fates, vec![Fate::Stays(Stay::Needed); 2]);
    assert!(env.has(&edge) && env.has(&store));
}

#[test]
fn an_open_app_stays_and_says_so() {
    let env = Env::new();
    let app = env.install("App.One", Back::Store);
    let open = SysError::new(ErrorKind::InUse, "it is open");
    env.fake.fail(Op::RemovePackage, 0, open);
    let mut by = env.by();
    let asked = by.ask(std::slice::from_ref(&app)).expect("asked");
    let fates = by.remove(&asked).expect("a removal");
    assert_eq!(fates, [Fate::Stays(Stay::InUse)]);
    assert!(env.has(&app));
}

#[test]
fn without_an_answer_nothing_is_claimed_nor_put_back() {
    let env = Env::new();
    let app = env.install("App.One", Back::Here);
    let none = SysError::new(ErrorKind::NoAnswer, "no answer");
    env.fake.fail(Op::RemovePackage, 0, none);
    let mut by = env.by();
    let asked = by.ask(&[app]).expect("asked");
    let fates = by.remove(&asked).expect("a removal");
    let [Fate::NotKnown(at)] = fates[..] else {
        panic!("{fates:?}");
    };
    assert_eq!(states(&mut by), [PastState::NotKnown]);
    assert_eq!(by.put_back(at), Err(NotBack::NotKnownYet));
}

#[test]
fn a_journal_in_use_or_an_administrator_stops_every_order() {
    let env = Env::new();
    let app = env.install("App.One", Back::Store);
    let mut by = env.by();
    let asked = by.ask(std::slice::from_ref(&app)).expect("asked");
    let page = by.open().expect("the journal");
    assert_eq!(by.look(), Err(Failure::Busy));
    assert_eq!(by.remove(&asked), Err(Failure::Busy));
    let busy = NotBack::Order(Failure::Busy);
    assert_eq!(by.put_back((1, 1)), Err(busy));
    drop(page);
    // Another Mister Cleaner has a place of its own, and the same journal.
    let other = door::try_there(Act::RemoveApps, env.tmp.path(), env.fake.clone());
    let other = other.expect("the journal");
    assert_eq!(by.remove(&asked), Err(Failure::InUse));
    drop(other);
    env.fake.raise();
    let raised = Failure::Closed(Closed::Raised);
    assert_eq!(by.remove(&asked), Err(raised.clone()));
    assert_eq!(by.put_back((1, 1)), Err(NotBack::Order(raised)));
    assert!(env.has(&app));
}

#[test]
fn what_couldnt_be_written_down_is_looked_at() {
    let env = Env::new();
    let (gone, there) = (app_of("App.One", 1), env.install("App.Two", Back::Store));
    let by = env.by();
    assert_eq!(by.after_all(&gone), Fate::Unwritten);
    assert_eq!(by.after_all(&there), Fate::Stays(Stay::NotTried));
}

/// The journal may have the first apps of a run that ended with an error: they can be put back.
#[test]
fn after_an_error_what_the_journal_has_counts_first() {
    let env = Env::new();
    let (first, second) = (
        env.install("App.One", Back::Here),
        env.install("App.Two", Back::Store),
    );
    let mut by = env.by();
    let asked = by.ask(&[first, second.clone()]).expect("asked");
    let fates = by.remove(&asked[..1]).expect("a removal");
    let [Fate::Removed(at)] = fates[..] else {
        panic!("{fates:?}");
    };
    // Its place is kept until the journal was read: no other page comes in between.
    let kept = by.open().expect("the journal").close();
    assert_eq!(by.look(), Err(Failure::Busy));
    let found = by.after_error(&asked, &[0, 1], at.0 - 1, kept);
    assert_eq!(found, [Fate::Removed(at), Fate::Stays(Stay::NotTried)]);
    // One of an older batch isn't this run's.
    let kept = by.open().expect("the journal").close();
    let found = by.after_error(&asked, &[0], at.0, kept);
    assert_eq!(found, [Fate::Unwritten]);
}

#[test]
fn an_app_the_person_installed_meanwhile_isnt_said_to_be_put_back() {
    let env = Env::new();
    let app = env.install("App.One", Back::Here);
    let mut by = env.by();
    let asked = by.ask(std::slice::from_ref(&app)).expect("asked");
    let fates = by.remove(&asked).expect("a removal");
    let [Fate::Removed(at)] = fates[..] else {
        panic!("{fates:?}");
    };
    env.fake.put_package(&package(&app), info(&app, Back::Here));
    assert_eq!(by.put_back(at), Err(NotBack::There));
}

/// Put back, and gone again: it can be put back while a way back exists now, and only when Windows
/// can say that it isn't there.
#[test]
fn an_app_gone_again_is_put_back_only_where_there_is_a_way_now() {
    for (back, name) in [
        (Back::Here, "App.One"),
        (Back::Store, "App.One"),
        // Out of the Store, as is known today.
        (Back::Store, "Microsoft.MSPaint"),
    ] {
        let env = Env::new();
        let app = env.install(name, back);
        let kept = info(&app, back);
        env.fake.keep_app(&package(&app), kept.clone());
        let mut by = env.by();
        let asked = by.ask(std::slice::from_ref(&app)).expect("asked");
        let fates = by.remove(&asked).expect("a removal");
        let [Fate::Removed(at)] = fates[..] else {
            panic!("{fates:?}");
        };
        let today = |by: &mut dyn Remover| by.look().expect("the journal")[0].today;
        if name != "App.One" {
            assert_eq!(today(&mut by), Today::Gone(Some(Back::Nowhere)));
            continue;
        }
        by.put_back(at).expect("put back");
        assert_eq!(today(&mut by), Today::There);
        assert_eq!(by.put_back(at), Err(NotBack::There));

        env.fake.take_package(&package(&app));
        assert_eq!(states(&mut by), [PastState::Returned]);
        assert_eq!(today(&mut by), Today::Gone(Some(back)));
        env.fake.hide_apps(true);
        assert_eq!(today(&mut by), Today::Unread);
        assert!(matches!(by.put_back(at), Err(NotBack::Other(_))));
        env.fake.hide_apps(false);

        // Windows doesn't have the files any more.
        env.fake.forget_app(&family(&app));
        let left = (back == Back::Store).then_some(Back::Store);
        assert_eq!(today(&mut by), Today::Gone(left));
        assert_eq!(by.put_back(at), Err(NotBack::Failed));
        if back == Back::Here {
            // Known before it is tried: the journal gets no line for it.
            assert_eq!(states(&mut by), [PastState::Returned]);
        }
        assert!(!env.has(&app));

        env.fake.keep_app(&package(&app), kept);
        by.put_back(at).expect("put back again");
        assert!(env.has(&app));
        assert_eq!(states(&mut by), [PastState::Returned]);
    }
}

#[test]
fn an_order_that_breaks_is_told_and_the_next_can_start() {
    let ctx = egui::Context::default();
    let mut worker = Worker::new(Arc::new(|| panic!("made up")));
    assert!(worker.start(&ctx, Order::Remove(Vec::new())));
    assert!(!worker.start(&ctx, Order::Look), "one at a time");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let news = loop {
        if let Some(news) = worker.news() {
            break news;
        }
        assert!(std::time::Instant::now() < end, "never told");
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert!(matches!(news, News::Removed(_, Err(Failure::Broke), _)));
    assert!(!worker.busy());
}
