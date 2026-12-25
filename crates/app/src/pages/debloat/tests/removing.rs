//! Removing apps from the page, run headless: the boxes, the question, the result.

use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use mcl_changes::{Back, PackageInfo};
use mcl_debloat::apps::{Additions, Linux, Place, Program, Signed};

use super::super::work::{
    Asked, At, Closed, Failure, Fate, NotBack, Past, PastState, Remover, Stay, Today, family,
};
use super::*;

mod waiting;

/// What the page asked for, by the apps' names.
#[derive(Default)]
struct Log {
    asked: Vec<Vec<String>>,
    removed: Vec<Vec<String>>,
    returned: Vec<At>,
    past: Vec<Past>,
    /// Another page is at work: the journal can't be read.
    busy: bool,
}

type Shared = Arc<Mutex<Log>>;

struct By(Shared);

fn names_of<'a>(apps: impl Iterator<Item = &'a App>) -> Vec<String> {
    apps.map(|a| a.name().to_owned()).collect()
}

impl Remover for By {
    fn look(&mut self) -> Result<Vec<Past>, Failure> {
        let log = self.0.lock().unwrap();
        match log.busy {
            true => Err(Failure::Busy),
            false => Ok(log.past.clone()),
        }
    }

    fn ask(&mut self, apps: &[App]) -> Result<Vec<Asked>, Failure> {
        self.0.lock().unwrap().asked.push(names_of(apps.iter()));
        let goes = |a: &App| match a.name() {
            "Lamp" | "Binder" => Ok(Back::Nowhere),
            "Weather" => Err(Stay::Updated),
            _ => Ok(Back::Store),
        };
        Ok(apps.iter().map(|a| Asked::made_up(a, goes(a))).collect())
    }

    fn remove(&mut self, agreed: &[Asked]) -> Result<Vec<Fate>, Failure> {
        let mut log = self.0.lock().unwrap();
        log.removed.push(names_of(agreed.iter().map(|a| &a.app)));
        let mut fates = Vec::new();
        for (a, seq) in agreed.iter().zip(1..) {
            if a.app.name() == "Paint" {
                fates.push(Fate::Stays(Stay::InUse));
                continue;
            }
            log.past.push(past((7, seq), &a.app, PastState::Removed));
            fates.push(Fate::Removed((7, seq)));
        }
        Ok(fates)
    }

    fn put_back(&mut self, at: At) -> Result<(), NotBack> {
        self.0.lock().unwrap().returned.push(at);
        Err(NotBack::Failed)
    }
}

fn past(at: At, app: &App, state: PastState) -> Past {
    Past {
        at,
        time: 1_796_122_800_000,
        full_name: app.package.full_name.clone(),
        info: PackageInfo {
            name: app.name().into(),
            publisher: String::new(),
            version: app.version(),
            family: Some(family(app)),
            back: Back::Store,
            needed: false,
            work: None,
        },
        state,
        today: match state {
            PastState::Removed | PastState::Gone => Today::Gone(Some(Back::Store)),
            _ => Today::There,
        },
        cut: false,
        refused: false,
    }
}

fn package(name: &str, shown: &str) -> Package {
    Package {
        name: name.into(),
        full_name: format!("{name}_1"),
        publisher_id: "8wekyb3d8bbwe".into(),
        signed: Signed::Other,
        from_store: Some(shown != "Lamp" && shown != "Kite"),
        additions: Additions::None,
        linux: Linux::No,
        program: match shown {
            "Edge" => Program::Elsewhere,
            _ => Program::Here,
        },
        place: Place::Elsewhere,
        ..app(shown, "Works")
    }
}

fn packages() -> Vec<Package> {
    vec![
        package("Microsoft.WindowsCalculator", "Calculator"),
        package("Microsoft.MicrosoftEdge.Stable", "Edge"),
        package("Microsoft.MicrosoftStickyNotes", "Notes"),
        package("Microsoft.Paint", "Paint"),
        package("Microsoft.BingWeather", "Weather"),
        package("MadeUp.Kite", "Kite"),
        package("MadeUp.Lamp", "Lamp"),
        package("Microsoft.WindowsStore", "Store"),
    ]
}

fn whole() -> Result<Found, NoList> {
    Ok(packages().into())
}

static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn page(closed: Option<Closed>, list: read::ReadList) -> (Page, Shared) {
    page_after(closed, list, Vec::new())
}

/// The page with these removals in the journal.
fn page_after(closed: Option<Closed>, list: read::ReadList, past: Vec<Past>) -> (Page, Shared) {
    let log = Shared::default();
    log.lock().unwrap().past = past;
    (page_with(way(closed, &log), list), log)
}

fn way(closed: Option<Closed>, log: &Shared) -> Way {
    let (by, free) = (log.clone(), log.clone());
    Way {
        closed,
        make: Arc::new(move || Ok(Box::new(By(by.clone())))),
        free: Box::new(move || !free.lock().unwrap().busy),
        open: |page| OPENED.lock().unwrap().push(page.to_owned()),
    }
}

fn page_with(way: Way, list: read::ReadList) -> Page {
    let mut p = Page::of(list);
    p.st.removing = Some(Removing::new(way));
    p.until("measured", |p| p.st.facts.sizes_changed() >= 8);
    p.frame(vec![]);
    p.frame(vec![]);
    p
}

impl Page {
    /// The box left of the app `name`.
    fn tick(&mut self, name: &str) {
        let at = self.at(name);
        let left = self.at("Name").x - 25.0;
        self.click(pos2(left, at.y));
        self.frame(vec![]);
    }

    fn ticked(&self) -> Vec<String> {
        let ticked = self.st.removing.as_ref().unwrap().ticked();
        let rows = self.st.view.rows.iter();
        let rows = rows.filter(|r| ticked.contains(&r.app.package.full_name));
        rows.map(|r| r.app.name().to_owned()).collect()
    }

    fn node(&self, name: &str) -> &Node {
        let found = self.nodes.iter().find(|n| n.name == name);
        found.unwrap_or_else(|| panic!("no {name}: {:?}", self.said))
    }

    /// Clicks a button or box by its name for screen readers, once what is there can have been read:
    /// a question takes no click before (`dialog.rs`).
    fn press(&mut self, name: &str) {
        let now = self.ctx.input(|i| i.time);
        self.frame_at(Some(now + 1.0), vec![]);
        let at = self.node(name).place.center();
        self.click(at);
        self.frame(vec![]);
    }

    /// The same, once it is on: a button of the page is off while the journal is looked at, for as
    /// long as that takes.
    fn press_on(&mut self, name: &str) {
        self.until(name, |p| p.nodes.iter().any(|n| n.name == name && n.on));
        self.press(name);
    }

    fn ask(&mut self, names: &[&str]) {
        for n in names {
            self.tick(n);
        }
        self.press_on(words::REMOVE);
        self.until("asked", |p| p.said.iter().any(|s| s == "Cancel"));
    }

    fn says(&self, words: &str) -> bool {
        self.said.iter().any(|s| s.contains(words))
    }

    /// A key with others held.
    fn keys(&mut self, key: Key, modifiers: Modifiers) {
        self.frame(vec![
            Event::ModifiersChanged(modifiers),
            Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            },
        ]);
        self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    }

    fn key(&mut self, key: Key) {
        self.frame(vec![Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]);
        self.frame(vec![]);
    }
}

#[test]
fn a_closed_page_has_no_box_and_a_button_that_does_nothing() {
    for why in [Closed::NotYet, Closed::NotHere, Closed::Raised] {
        let (mut p, log) = page(Some(why), whole);
        assert!(p.nodes.iter().all(|n| n.toggled.is_none()), "{why:?}");
        assert!(!p.node(words::REMOVE).on, "{why:?}");
        assert!(p.says(words::closed(why)), "{why:?}");
        p.tick("Calculator");
        p.press(words::REMOVE);
        assert!(p.ticked().is_empty());
        assert!(log.lock().unwrap().asked.is_empty());
    }
}

/// Without a way of its own the page of a test is closed, whatever machine it runs on.
#[test]
fn a_test_never_reaches_this_pc() {
    let mut p = Page::of(whole);
    p.until("measured", |p| p.st.facts.sizes_changed() == 8);
    p.frame(vec![]);
    p.tick("Calculator");
    assert!(p.ticked().is_empty());
    assert!(!p.node(words::REMOVE).on);
}

#[test]
fn another_accounts_apps_cant_be_ticked() {
    let (mut p, _) = page(None, || {
        Ok(Found {
            packages: packages(),
            unread: 0,
            account: Some(("Office Admin".into(), "Sam".into())),
        })
    });
    p.tick("Calculator");
    assert!(p.ticked().is_empty() && !p.node(words::REMOVE).on);
    assert!(p.says("the apps of Office Admin, not of Sam"));
}

#[test]
fn edge_and_what_windows_needs_have_no_box_and_say_why() {
    let (mut p, _) = page(None, whole);
    for name in ["Edge", "Store"] {
        p.tick(name);
        let row = p
            .nodes
            .iter()
            .find(|n| n.name.starts_with(&format!("{name}, ")));
        let row = row.expect("a row");
        assert_eq!(row.toggled, None, "{name}");
        assert!(row.name.contains("Can't be removed here."), "{}", row.name);
    }
    assert!(p.ticked().is_empty());
    p.tick("Calculator");
    assert_eq!(p.ticked(), ["Calculator"]);
    let row = p.nodes.iter().find(|n| n.name.starts_with("Calculator, "));
    assert_eq!(row.unwrap().toggled, Some(true));
    assert!(p.says("Ticked: 1 app"));
    p.tick("Calculator");
    assert!(p.ticked().is_empty());
}

#[test]
fn ticking_is_apart_from_selecting() {
    let (mut p, _) = page(None, whole);
    p.click(p.at("Paint"));
    p.tick("Calculator");
    assert_eq!(p.ticked(), ["Calculator"]);
    let paint = p.st.view.rows.iter().find(|r| r.app.name() == "Paint");
    let selected = &p.st.table.list.sel;
    assert!(selected.contains(paint.unwrap().id), "still selected");
}

/// Many at once: only those the Store may have again.
#[test]
fn an_app_not_from_the_store_is_ticked_only_by_itself() {
    let (mut p, _) = page(None, whole);
    p.click(p.at("Calculator"));
    p.keys(Key::A, Modifiers::COMMAND);
    p.key(Key::Space);
    assert_eq!(p.ticked(), ["Calculator", "Notes", "Paint", "Weather"]);
    assert!(p.says("2 apps weren't ticked"));
    p.key(Key::Space);
    assert!(p.ticked().is_empty(), "a second time unticks them");
    p.click(p.at("Lamp"));
    p.key(Key::Space);
    assert_eq!(p.ticked(), ["Lamp"]);
}

/// Nor is one that came from the Store and has left it.
#[test]
fn an_app_that_left_the_store_is_ticked_only_by_itself() {
    let (mut p, _) = page(None, || {
        let mut all = packages();
        all.push(package("Microsoft.MSPaint", "Easel"));
        Ok(all.into())
    });
    p.click(p.at("Calculator"));
    p.keys(Key::A, Modifiers::COMMAND);
    p.key(Key::Space);
    assert_eq!(p.ticked(), ["Calculator", "Notes", "Paint", "Weather"]);
    assert!(p.says("3 apps weren't ticked"));
    p.click(p.at("Easel"));
    p.key(Key::Space);
    assert!(p.ticked().contains(&"Easel".to_owned()));
}

#[test]
fn a_tick_the_search_hides_is_counted_and_said() {
    let (mut p, _) = page(None, whole);
    p.tick("Calculator");
    p.tick("Paint");
    p.st.search = "paint".into();
    p.frame(vec![]);
    p.frame(vec![]);
    assert!(
        p.says("Ticked: 2 apps. The search hides 1 of them."),
        "{:?}",
        p.said
    );
}

/// The list keeps its columns, and so what it is sorted by, while the search finds nothing.
#[test]
fn a_search_without_a_match_keeps_the_order() {
    let (mut p, _) = page(None, whole);
    let windows = ["Calculator", "Notes", "Paint"];
    p.click(p.at("Name"));
    p.click(p.at("Name"));
    p.frame(vec![]);
    let order = p.order(&windows);
    assert_eq!(order, ["Paint", "Notes", "Calculator"]);
    let left = p.at("Name").x;
    p.st.search = "nothing like it".into();
    p.frame(vec![]);
    p.frame(vec![]);
    assert!(p.shows("No app matches the search."));
    assert_eq!(p.at("Name").x, left);
    p.st.search.clear();
    p.frame(vec![]);
    p.frame(vec![]);
    assert_eq!(p.order(&windows), order);
}

#[test]
fn the_question_names_each_app_what_is_lost_and_the_way_back() {
    let (mut p, log) = page(None, whole);
    p.ask(&["Calculator", "Notes", "Lamp", "Weather"]);
    assert_eq!(
        log.lock().unwrap().asked,
        [["Calculator", "Notes", "Lamp", "Weather"]]
    );
    assert!(log.lock().unwrap().removed.is_empty());
    let at = |words: &str| {
        let found = p.said.iter().position(|s| s.contains(words));
        found.unwrap_or_else(|| panic!("{words}: {:?}", p.said))
    };
    let paragraph = |start: &str| {
        let mut all = p.nodes.iter().filter(|n| !n.name.contains('\n'));
        let one = all.find(|n| n.name.starts_with(start) && n.name.contains(". "));
        one.unwrap_or_else(|| panic!("no {start}")).place.min.y
    };
    // The loss comes first, above the apps.
    assert!(paragraph("What these apps keep") < paragraph("Notes, 0.0.0.0"));
    at("You may lose your notes");
    at("As far as is known, only its settings are lost.");
    at("It isn't known what this app keeps.");
    at("other accounts of this PC keep them");
    at("The Microsoft Store may still have it; look there before you remove it.");
    at("this copy didn't come from the Microsoft Store");
    at("It was updated meanwhile, so it stays.");
}

/// The safe answer is there beforehand: what can't be made good stays until its own box is ticked.
#[test]
fn a_loss_that_cant_be_made_good_needs_its_own_yes() {
    let (mut p, log) = page(None, whole);
    p.ask(&["Calculator", "Notes", "Lamp", "Weather"]);
    let notes = "Remove it, although your notes may be lost";
    let lamp = "Remove it, although Mister Cleaner can't put it back, and it isn't known what is lost with it";
    assert_eq!(p.node(notes).toggled, Some(false));
    assert_eq!(p.node(lamp).toggled, Some(false));
    p.press(notes);
    assert_eq!(p.node(notes).toggled, Some(true));
    p.press("Remove 2 apps");
    p.until("removed", |p| p.says("Back to the apps"));
    assert_eq!(log.lock().unwrap().removed, [["Calculator", "Notes"]]);
}

/// An app the Store no longer has goes with a yes of its own alone, also when nothing in it is lost.
/// Of any other one the Store's page is a press away, and the question stays.
#[test]
fn the_store_is_looked_at_before_the_yes() {
    let (mut p, log) = page(None, || {
        let mut all = packages();
        all.push(package("Microsoft.NetworkSpeedTest", "Binder"));
        Ok(all.into())
    });
    p.ask(&["Paint", "Binder", "Lamp"]);
    assert!(p.says("it wasn't in the Microsoft Store any more when we last looked"));
    let own = "Remove it, although Mister Cleaner can't put it back";
    assert_eq!(p.node(own).toggled, Some(false));
    let links: Vec<_> = p.nodes.iter().map(|n| n.name.as_str()).collect();
    let links = links.iter().filter(|n| n.starts_with(words::OPEN_STORE));
    assert_eq!(links.collect::<Vec<_>>(), [&"Open in the Store: Paint"]);
    p.press("Open in the Store: Paint");
    let page = "ms-windows-store://pdp/?PFN=Microsoft.Paint_8wekyb3d8bbwe";
    assert!(OPENED.lock().unwrap().iter().any(|s| s == page));
    assert!(log.lock().unwrap().removed.is_empty());
    p.press("Remove 1 app");
    p.until("tried", |p| p.says("Back to the apps"));
    assert_eq!(log.lock().unwrap().removed, [["Paint"]]);
}

#[test]
fn a_question_with_nothing_agreed_removes_nothing() {
    let (mut p, log) = page(None, whole);
    p.ask(&["Lamp"]);
    assert!(!p.node("Remove").on);
    p.press("Remove");
    p.press("Cancel");
    p.frame(vec![]);
    assert!(!p.says("Cancel"));
    assert_eq!(p.ticked(), ["Lamp"], "it stays ticked");
    assert!(log.lock().unwrap().removed.is_empty());
}

/// The second click of a double click on the page's button, or one meant for what was there before.
#[test]
fn a_click_before_the_question_can_be_read_removes_nothing() {
    let (mut p, log) = page(None, whole);
    p.ask(&["Calculator"]);
    let start = p.ctx.input(|i| i.time);
    for after in [0.05, 0.3] {
        let at = p.node("Remove 1 app").place.center();
        p.frame_at(Some(start + after), vec![]);
        p.click(at);
        p.frame(vec![]);
        assert!(p.says("Cancel"), "still asked");
        assert!(log.lock().unwrap().removed.is_empty(), "{after}");
    }
    p.press("Remove 1 app");
    p.until("removed", |p| p.says("Back to the apps"));
    assert_eq!(log.lock().unwrap().removed, [["Calculator"]]);
}

/// Neither a screen reader's press nor Ctrl+A reaches the list or the page's button.
#[test]
fn what_is_behind_the_question_stays_as_it_is() {
    let (mut p, log) = page(None, whole);
    p.click(p.at("Paint"));
    p.frame(vec![]);
    let row = |p: &Page, name: &str| {
        let start = format!("{name}, ");
        let row = p.nodes.iter().find(|n| n.name.starts_with(&start));
        row.expect("a row").id
    };
    let behind = [
        p.node(words::REMOVE).id,
        row(&p, "Calculator"),
        row(&p, "Notes"),
    ];
    let selected = |p: &Page| {
        let rows = p.st.view.rows.iter();
        let rows = rows.filter(|r| p.st.table.list.sel.contains(r.id));
        rows.map(|r| r.app.name().to_owned()).collect::<Vec<_>>()
    };
    p.ask(&["Calculator"]);
    let before = selected(&p);
    assert_eq!(before, ["Paint"]);
    let now = p.ctx.input(|i| i.time);
    p.frame_at(Some(now + 1.0), vec![]);
    for target_node in behind {
        p.frame(vec![Event::AccessKitActionRequest(
            egui::accesskit::ActionRequest {
                action: egui::accesskit::Action::Click,
                target_tree: egui::accesskit::TreeId::ROOT,
                target_node,
                data: None,
            },
        )]);
        p.frame(vec![]);
    }
    p.keys(Key::A, Modifiers::COMMAND);
    p.key(Key::Space);
    assert_eq!(selected(&p), before);
    assert_eq!(p.ticked(), ["Calculator"]);
    assert!(p.says("Cancel"), "still asked");
    let log = log.lock().unwrap();
    assert_eq!((log.asked.len(), log.removed.len()), (1, 0));
}

#[test]
fn enter_and_escape_never_remove() {
    let (mut p, log) = page(None, whole);
    p.ask(&["Calculator"]);
    p.key(Key::Enter);
    assert!(p.says("Cancel"), "still asked");
    p.key(Key::Escape);
    assert!(!p.says("Cancel"));
    assert!(log.lock().unwrap().removed.is_empty());
}

#[test]
fn the_result_says_what_became_of_each_app_and_reads_the_list_again() {
    static READS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    use std::sync::atomic::Ordering::SeqCst;
    let (mut p, log) = page(None, || {
        let mut all = packages();
        if READS.fetch_add(1, SeqCst) > 0 {
            all.retain(|p| p.name != "Microsoft.WindowsCalculator");
        }
        Ok(all.into())
    });
    p.ask(&["Calculator", "Paint"]);
    p.press("Remove 2 apps");
    p.until("removed", |p| p.says("Back to the apps"));
    p.until("read again", |_| READS.load(SeqCst) == 2);
    assert!(
        p.says("Just now: 1 removed, 1 not removed."),
        "{:?}",
        p.said
    );
    assert!(p.shows("Stays: it is open"));
    assert_eq!(p.order(&["Calculator", "Paint"]), ["Calculator", "Paint"]);

    // One that is gone can be tried again; one that stayed has nothing to put back.
    p.click(p.at("Paint"));
    p.frame(vec![]);
    assert!(!p.node("Put back").on && !p.node("Open in the Store").on);
    p.click(p.at("Calculator"));
    p.frame(vec![]);
    p.press("Open in the Store");
    let page = "ms-windows-store://pdp/?PFN=Microsoft.WindowsCalculator_8wekyb3d8bbwe";
    assert!(OPENED.lock().unwrap().iter().any(|s| s == page));
    p.press_on("Put back");
    p.until("tried", |p| p.says("Calculator couldn't be put back"));
    assert_eq!(log.lock().unwrap().returned, [(7, 1)]);

    p.press("Back to the apps");
    p.until("listed", |p| p.shows("Paint"));
    assert!(!p.shows("Calculator"));
    assert_eq!(p.ticked(), ["Paint"], "what stayed is still ticked");
}

#[test]
fn an_app_that_is_there_again_is_said_so_and_a_strange_name_opens_nothing() {
    use super::super::removed::{FIRST, List, What};
    let apps = Apps::new(packages());
    let app = &apps.apps[0];
    let mut old = past((1, 1), app, PastState::Removed);
    let list = |old: &Past, there: bool| {
        List::new(
            &[],
            std::slice::from_ref(old),
            &|_| there,
            &|_| String::new(),
            &|_| Known::default(),
        )
    };
    let again = list(&old, true);
    let again = again.entry(FIRST).unwrap();
    assert_eq!(again.what, What::Again);
    assert!(!again.can_return() && again.store_page().is_none());
    let gone = list(&old, false);
    assert!(gone.entry(FIRST).unwrap().can_return());
    assert!(gone.entry(FIRST).unwrap().store_page().is_some());
    old.info.family = Some("App&x=1 https://example.com/".into());
    assert_eq!(list(&old, false).entry(FIRST).unwrap().store_page(), None);
}

/// The journal keeps "put back" and "not removed": when Windows says that the app isn't there, the row
/// says that it is gone, whoever removed it, with the way back there is now.
#[test]
fn what_the_journal_has_as_there_is_said_to_be_gone_when_it_is() {
    use super::super::removed::{FIRST, List, What};
    let apps = Apps::new(packages());
    let app = &apps.apps[0];
    let row = |state, today, there: bool| {
        let old = Past {
            today,
            ..past((1, 1), app, state)
        };
        let none = |_: &Past| Known::default();
        let list = List::new(&[], &[old], &|_| there, &|_| String::new(), &none);
        let shown = list.cell(FIRST, 2);
        (list.entry(FIRST).unwrap().clone(), shown)
    };
    let gone = Today::Gone;
    for state in [PastState::Returned, PastState::Stayed] {
        let what = match state {
            PastState::Returned => What::GoneAgain,
            _ => What::Gone,
        };
        for (back, can) in [
            (Some(Back::Here), true),
            (Some(Back::Store), true),
            (Some(Back::Nowhere), false),
            (None, false),
        ] {
            let (e, shown) = row(state, gone(back), false);
            assert_eq!((&e.what, e.can_return()), (&what, can), "{back:?}");
            assert!(shown.to_lowercase().contains("gone"), "{shown}");
            let said = e.sentence();
            assert!(said.contains("is gone") && said.contains("whoever removed it"));
            // Whether or not there is a way back, what can be done is said.
            let next = ["try to put it back", "can't put it back", "Microsoft Store"];
            assert!(next.iter().any(|n| said.contains(n)), "{said}");
        }
        let (e, _) = row(state, gone(None), false);
        assert!(
            e.sentence()
                .contains("Windows doesn't say that it still has its files")
        );
        assert!(e.store_page().is_some());
        // The page's own list is newer: it has it.
        let (e, _) = row(state, gone(Some(Back::Here)), true);
        assert!(!e.can_return() && !e.sentence().contains("is gone"));
    }
}

/// The day of the removal had a way back that isn't there any more, or the other way round: a row says
/// and offers what holds today.
#[test]
fn a_gone_apps_way_back_is_todays() {
    use super::super::removed::{FIRST, List};
    let apps = Apps::new(packages());
    let app = &apps.apps[0];
    let none = |_: &Past| Known::default();
    for state in [PastState::Removed, PastState::Gone] {
        for then in [Back::Here, Back::Store, Back::Nowhere] {
            let row = |today| {
                let mut old = past((1, 1), app, state);
                (old.info.back, old.today) = (then, Today::Gone(today));
                let list = List::new(&[], &[old], &|_| false, &|_| String::new(), &none);
                list.entry(FIRST).unwrap().clone()
            };
            let never = row(Some(Back::Nowhere));
            assert!(!never.can_return() && never.store_page().is_none());
            assert!(!never.sentence().contains("may still have it"));
            let lost = row(None);
            assert!(!lost.can_return() && lost.store_page().is_some());
            assert!(lost.sentence().contains("Windows doesn't say"));
            for way in [Back::Here, Back::Store] {
                assert!(row(Some(way)).can_return(), "{then:?} {way:?}");
            }
        }
    }
}

/// An app Windows can't be asked about isn't called gone, nor can it be put back.
#[test]
fn an_app_that_cant_be_looked_at_isnt_called_gone() {
    use super::super::removed::{FIRST, List};
    let apps = Apps::new(packages());
    let app = &apps.apps[0];
    for state in [
        PastState::Removed,
        PastState::Gone,
        PastState::Stayed,
        PastState::Returned,
    ] {
        let old = Past {
            today: Today::Unread,
            ..past((1, 1), app, state)
        };
        let none = |_: &Past| Known::default();
        let list = List::new(&[], &[old], &|_| false, &|_| String::new(), &none);
        let e = list.entry(FIRST).unwrap();
        let said = e.sentence();
        assert!(said.contains("couldn't look"), "{said}");
        assert!(!said.contains("is gone"), "{said}");
        assert!(!list.cell(FIRST, 2).contains("Is gone"));
        assert!(!e.can_return() && e.store_page().is_none());
    }
}

/// Only an app's last removal can be taken back, and only what the Store may have is said of it.
#[test]
fn an_older_removal_of_the_same_app_offers_nothing() {
    use super::super::removed::{FIRST, Just, List};
    let apps = Apps::new(packages());
    let app = &apps.apps[0];
    let all = [
        past((9, 1), app, PastState::Removed),
        past((2, 1), app, PastState::Removed),
    ];
    let none = |_: &Past| Known::default();
    let list = List::new(&[], &all, &|_| false, &|_| String::new(), &none);
    let (newer, older) = (list.entry(FIRST).unwrap(), list.entry(FIRST + 1).unwrap());
    assert!(newer.can_return() && !older.can_return());
    assert!(older.sentence().contains("removed again later"));

    for (back, store) in [(Back::Store, true), (Back::Nowhere, false)] {
        let just = Just {
            full_name: String::new(),
            name: "Lamp".into(),
            version: String::new(),
            icon: Known::default(),
            back: Some(back),
            family: "MadeUp.Lamp_abc".into(),
            fate: Fate::Unwritten,
            time: 0,
        };
        let list = List::new(&[just], &[], &|_| false, &|_| String::new(), &none);
        let said = list.entry(FIRST).unwrap().sentence();
        assert_eq!(said.contains("Store"), store, "{said}");
    }
}

/// "Not known yet" is looked at again each time the results are opened, and the list of apps too.
#[test]
fn the_results_are_read_anew_when_they_are_opened() {
    static READS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    use std::sync::atomic::Ordering::SeqCst;
    let apps = Apps::new(packages());
    let mut old = past((1, 1), &apps.apps[0], PastState::NotKnown);
    old.info.family = Some("MadeUp.Gone_abc".into());
    let list: read::ReadList = || {
        READS.fetch_add(1, SeqCst);
        whole()
    };
    let (mut p, log) = page_after(None, list, vec![old.clone()]);
    p.until("looked", |p| {
        p.nodes.iter().any(|n| n.name == "Removed apps" && n.on)
    });
    p.press_on("Removed apps");
    p.until("not known", |p| p.shows("Not known yet"));
    p.until("read again", |_| READS.load(SeqCst) == 2);
    p.press("Back to the apps");
    p.until("listed", |p| {
        p.shows("Calculator") && READS.load(SeqCst) == 3
    });
    (old.state, old.today) = (PastState::Gone, Today::Gone(Some(Back::Store)));
    log.lock().unwrap().past = vec![old];
    p.until("ready", |p| p.node("Removed apps").on);
    p.press_on("Removed apps");
    p.until("settled", |p| p.shows("Is gone"));
}

/// Without opening the results: a removal that was cut is said on the list's page, once.
#[test]
fn a_cut_removal_is_said_by_the_page_itself_once() {
    let apps = Apps::new(packages());
    let mut old = past((1, 1), &apps.apps[0], PastState::Gone);
    old.time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("after 1970")
        .as_millis() as u64;
    old.cut = true;
    let words = "Mister Cleaner ended while it removed apps.";
    let (mut p, log) = page_after(None, whole, vec![old.clone()]);
    p.until("told", |p| p.says(words));
    assert!(p.shows("Calculator"), "the list is there");
    // Back on the list before the journal is read again: what is read then is no news either.
    let reading = log.lock().unwrap();
    p.press_on("Removed apps");
    p.until("listed", |p| p.says("Back to the apps"));
    assert!(!p.says(words));
    p.press("Back to the apps");
    p.until("back", |p| {
        p.shows("Calculator") && !p.says("Back to the apps")
    });
    drop(reading);
    p.until("ready", |p| {
        p.nodes.iter().any(|n| n.name == "Removed apps" && n.on)
    });
    assert!(!p.says(words), "said once");
    // One that ended by itself is no news.
    old.cut = false;
    let (mut p, _) = page_after(None, whole, vec![old]);
    p.until("looked", |p| {
        p.nodes.iter().any(|n| n.name == "Removed apps" && n.on)
    });
    assert!(!p.says(words));
}

/// Found gone later: whoever did it, never "removed".
#[test]
fn what_was_only_found_gone_isnt_said_to_be_removed() {
    use super::super::removed::{FIRST, List};
    let apps = Apps::new(packages());
    let old = past((1, 1), &apps.apps[0], PastState::Gone);
    let list = List::new(&[], &[old], &|_| false, &|_| String::new(), &|_| {
        Known::default()
    });
    assert_eq!(list.cell(FIRST, 2), "Is gone");
    let said = list.entry(FIRST).unwrap().sentence();
    assert!(said.contains("whoever removed it"), "{said}");
}

/// After a try that failed the row doesn't promise one as if nothing had happened; it can be tried.
#[test]
fn a_refused_return_is_said_at_a_later_look() {
    use super::super::removed::{FIRST, List};
    let apps = Apps::new(packages());
    let mut old = past((1, 1), &apps.apps[0], PastState::Removed);
    let row = |old: &Past| {
        let icon = |_: &Past| Known::default();
        let list = List::new(
            &[],
            std::slice::from_ref(old),
            &|_| false,
            &|_| String::new(),
            &icon,
        );
        list.entry(FIRST).unwrap().clone()
    };
    for back in [Back::Store, Back::Here] {
        (old.today, old.refused) = (Today::Gone(Some(back)), false);
        assert!(row(&old).sentence().contains("can try to put it back"));
        old.refused = true;
        let row = row(&old);
        let said = row.sentence();
        assert!(
            said.contains(words::REFUSED) && !said.contains("can try"),
            "{said}"
        );
        assert!(row.can_return());
    }
    // Where there is no way back at all, that is what counts.
    old.today = Today::Gone(Some(Back::Nowhere));
    assert!(!row(&old).sentence().contains(words::REFUSED));
}
