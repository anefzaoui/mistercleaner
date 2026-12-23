//! A clean in the panel, frame by frame on Custom Clean's page with the stand-in for the engine.

use std::cell::RefCell;
use std::rc::Rc;

use egui::accesskit::Node;
use egui::{Context, Event, PointerButton, Pos2, RawInput, Vec2};

use super::super::custom;
use super::*;
use crate::cleaning::clean::Can;
use crate::cleaning::clean::demo::{Demo, Order, State};
use crate::pages::PageState;
use crate::text::Seen;

/// The stand-in, shared with the test that looks at what it was ordered.
struct Shared(Rc<RefCell<Demo>>);

impl Cleaner for Shared {
    fn look(&mut self, items: Vec<Selected>) {
        self.0.borrow_mut().look(items);
    }
    fn clean(&mut self, how: How) {
        self.0.borrow_mut().clean(how);
    }
    fn stop(&mut self) {
        self.0.borrow_mut().stop();
    }
    fn undo(&mut self, cleans: Vec<u64>) {
        self.0.borrow_mut().undo(cleans);
    }
    fn put_back_anyway(&mut self, cleans: Vec<u64>) {
        self.0.borrow_mut().put_back_anyway(cleans);
    }
    fn delete_for_good(&mut self, cleans: Vec<u64>) {
        self.0.borrow_mut().delete_for_good(cleans);
    }
    fn ask_past(&mut self) {
        self.0.borrow_mut().ask_past();
    }
    fn ask_files(&mut self, of: Of) {
        self.0.borrow_mut().ask_files(of);
    }
    fn damage_seen(&mut self) {
        self.0.borrow_mut().damage_seen();
    }
    fn progress(&self) -> Option<Progress> {
        self.0.borrow().progress()
    }
    fn news(&mut self) -> Option<News> {
        self.0.borrow_mut().news()
    }
    fn can(&self) -> Can {
        self.0.borrow().can()
    }
}

struct Harness {
    ctx: Context,
    st: PageState,
    demo: Rc<RefCell<Demo>>,
    nodes: Vec<Node>,
    drawn: Vec<Seen>,
}

const WINDOW: Vec2 = vec2(1008.0, 751.0);

impl Harness {
    /// The page as clicks brought it to `state`.
    fn at(state: State) -> Harness {
        let mut h = Harness::fresh(state);
        h.st.clean.show_state(state);
        h.settle();
        h
    }

    /// The page before anything was pressed.
    fn fresh(state: State) -> Harness {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let demo = Rc::new(RefCell::new(Demo::new(state)));
        let mut st = PageState {
            custom_started: true,
            ..PageState::default()
        };
        st.clean = Clean::with(Box::new(Shared(Rc::clone(&demo))));
        let mut h = Harness {
            ctx,
            st,
            demo,
            nodes: Vec::new(),
            drawn: Vec::new(),
        };
        h.settle();
        h
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.frame(vec![]);
        }
    }

    fn frame(&mut self, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WINDOW)),
            events,
            ..Default::default()
        };
        text::take_drawn();
        let st = &mut self.st;
        let mut out = self.ctx.run_ui(input, |ui| {
            let r = Rect::from_min_max(pos2(106.0, 60.0), pos2(WINDOW.x, WINDOW.y - 42.0));
            custom(ui, r, st);
        });
        out.textures_delta.clear();
        self.drawn = text::take_drawn();
        if let Some(u) = out.platform_output.accesskit_update {
            self.nodes = u.nodes.into_iter().map(|(_, n)| n).collect();
        }
    }

    fn press(&mut self, key: Key) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
        }
        self.settle();
    }

    fn click_at(&mut self, pos: Pos2) {
        for pressed in [true, false] {
            self.frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
        self.frame(vec![Event::PointerGone]);
        self.settle();
    }

    fn button(&self, name: &str) -> Option<&Node> {
        let mut all = self.nodes.iter();
        all.find(|n| n.role() == Role::Button && n.label() == Some(name))
    }

    fn click(&mut self, name: &str) {
        let b = self.button(name).unwrap_or_else(|| panic!("no {name:?}"));
        let b = b.bounds().expect("its place");
        let at = pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
        self.click_at(at);
    }

    /// Clicks where `text` is drawn.
    fn click_text(&mut self, text: &str) {
        let found = self.drawn.iter().find(|d| d.text == text);
        let at = found.unwrap_or_else(|| panic!("no {text:?}")).pos + vec2(2.0, 6.0);
        self.click_at(at);
    }

    fn said(&self) -> String {
        let said: Vec<&str> = self.drawn.iter().map(|d| d.text.as_str()).collect();
        said.join("\n")
    }

    fn says(&self, text: &str) {
        assert!(
            self.said().contains(text),
            "{text:?} not in:\n{}",
            self.said()
        );
    }

    fn orders(&self) -> Vec<Order> {
        self.demo.borrow().orders.clone()
    }
}

/// Every state is drawn inside the window, and each says something.
#[test]
fn every_state_keeps_inside_the_window() {
    for (name, state) in State::ALL {
        let h = Harness::at(state);
        assert!(!h.drawn.is_empty(), "{name}");
        for d in &h.drawn {
            assert!(
                d.pos.x >= 0.0 && d.pos.y + 13.0 <= WINDOW.y,
                "{name}: {}",
                d.text
            );
        }
    }
}

/// How far a clean is can be read by a screen reader; Stop is said once, and takes no second
/// press.
#[test]
fn a_clean_shows_how_far_it_is_and_stops_once() {
    let mut h = Harness::at(State::Cleaning);
    h.says("Cleaning...");
    h.says("1,204 of 2,000 files. 3 stayed so far.");
    let bar = h.nodes.iter().find(|n| n.role() == Role::ProgressIndicator);
    assert_eq!(bar.expect("a bar").numeric_value(), Some(60.0));
    assert!(h.button("Analyze").is_none(), "Stop is in its place");
    h.click("Stop");
    h.says("Stopping...");
    assert!(h.button("Stop").is_none(), "it can't be pressed twice");
    let stops = h.orders().iter().filter(|o| **o == Order::Stop).count();
    assert_eq!(stops, 1);
}

/// Cancel while it is looked at orders no clean, and Analyze has the panel again.
#[test]
fn cancelling_the_look_cleans_nothing() {
    let mut h = Harness::at(State::Checking);
    h.says("Checking what can be cleaned...");
    h.click("Cancel");
    assert_eq!(h.st.clean.view, View::Analyze);
    assert_eq!(h.orders().last(), Some(&Order::Stop));
    assert!(!h.orders().iter().any(|o| matches!(o, Order::Clean(_))));
}

/// The result names what went and what stayed, and says that no space is free yet; Undo there
/// is for that clean alone.
#[test]
fn the_result_can_be_undone() {
    let mut h = Harness::at(State::Result);
    h.says("No space is free yet.");
    h.says("System - Temporary Files (9 stayed: 6 in use, 3 too recent)");
    h.click("Undo");
    assert!(h.orders().contains(&Order::Undo(vec![9])));
    assert!(matches!(h.st.clean.view, View::Past { .. }));
    assert!(h.st.clean.last.is_none(), "the result isn't true any more");
}

/// The first line's number of files that stayed is that of the running programs and of the rows
/// together, however the clean ended.
#[test]
fn what_stayed_adds_up() {
    use crate::cleaning::clean::{OpenProgram, Why};
    for (state, programs, rows) in [
        (State::BackgroundResult, 812, 9),
        (State::Result, 23, 9),
        (State::Stopped, 23, 9),
        (State::Broke, 23, 9),
        (State::Deleted, 23, 9),
    ] {
        let h = Harness::at(state);
        let c = h.st.clean.last.as_ref().expect("a clean");
        let running: u64 = OpenProgram::of(&c.items).iter().map(|p| p.files).sum();
        let left = c.items.iter().flat_map(|i| &i.counts.left);
        let own: u64 = left.filter(|(w, _)| *w != Why::Gone).map(|(_, n)| n).sum();
        assert_eq!((running, own), (programs, rows), "{state:?}");
        let first = words::cleaned(c);
        let all = format!(" {} stayed.", running + own);
        assert!(first.ends_with(&all), "{state:?}: {first}");
        h.says(&format!("({own} stayed: "));
        h.says(&format!("{running} files"));
    }
}

/// What was deleted at once offers neither.
#[test]
fn what_was_deleted_offers_no_undo() {
    let h = Harness::at(State::Deleted);
    h.says(words::NO_WAY_BACK);
    assert!(h.button("Undo").is_none() && h.button("Delete for good now").is_none());
}

/// Deleting for good asks each time, names the number of files and says there is no way back;
/// Enter alone deletes nothing.
#[test]
fn deleting_for_good_asks_every_time() {
    let mut h = Harness::at(State::Result);
    let files = h.st.clean.last.as_ref().expect("a clean").all.files;
    let (title, button) = words::delete_question(files);
    assert!(title.contains(&super::super::count_text(files)), "{title}");
    for _ in 0..2 {
        h.click("Delete for good now");
        h.says(&title);
        h.says("can't undo this");
        h.press(Key::Enter);
        assert!(!h.orders().iter().any(|o| matches!(o, Order::Delete(_))));
        if h.st.clean.confirm.is_some() {
            h.press(Key::Escape);
        }
        assert!(h.st.clean.confirm.is_none());
    }
    h.click("Delete for good now");
    h.click(&button);
    assert!(h.orders().contains(&Order::Delete(vec![9])));
}

/// The earlier cleans: only those that still keep files can be undone or deleted.
#[test]
fn only_cleans_that_keep_files_can_be_undone() {
    let mut h = Harness::fresh(State::Past);
    h.click("Past cleans");
    assert!(h.button("Undo").is_none(), "nothing is selected");
    h.click_text(&words::state(crate::cleaning::clean::PastState::Deleted));
    assert!(h.button("Undo").is_none(), "its files are gone");
    h.click_text("212");
    assert!(h.button("Delete for good now").is_some());
    h.click("Undo");
    assert!(h.orders().contains(&Order::Undo(vec![5])));
    h.click("Back");
    assert_eq!(h.st.clean.view, View::Analyze);
}

/// What can be done with a selected clean is there as buttons, not only in the menu.
#[test]
fn a_selected_clean_has_its_buttons() {
    let h = Harness::at(State::Selected);
    for name in ["Back", "Undo", "Delete for good now"] {
        assert!(h.button(name).is_some(), "{name}");
    }
    h.says("This frees about 96 MB.");
}

/// Of a clean that was partly undone, only what is still kept can be deleted, and only that much
/// is freed.
#[test]
fn a_partly_undone_clean_frees_only_what_it_keeps() {
    let mut h = Harness::fresh(State::Past);
    h.click("Past cleans");
    h.click_text("1,120");
    h.says("This frees about 7.0 MB.");
    h.click("Delete for good now");
    h.says("Delete 12 kept files for good?");
    h.click("Delete 12 files");
    h.says("Deleted: 12 files, about 7.0 MB freed.");
}

/// What a power cut left half put back can be put back anyway, after a question that names what
/// is lost; any other undo that leaves files offers no such thing.
#[test]
fn what_was_cut_off_can_be_put_back_anyway() {
    let mut h = Harness::at(State::PutBack);
    assert!(h.button("Put back anyway").is_none(), "a newer file stays");
    h = Harness::at(State::Cut);
    h.says("the kept copy is whole");
    h.click("Put back anyway");
    h.says("What was written there since then is replaced.");
    h.press(Key::Enter);
    let anyway = Order::Anyway(vec![9]);
    assert!(!h.orders().contains(&anyway), "Enter alone does nothing");
    h.click(&words::anyway_question(1).1);
    assert!(h.orders().contains(&anyway));
    assert!(h.button("Put back anyway").is_none());
}

/// Without an earlier clean there is no button for them.
#[test]
fn past_cleans_shows_only_when_there_are_any() {
    let mut h = Harness::fresh(State::Question);
    assert!(h.button("Past cleans").is_some());
    h.st.clean.past.clear();
    h.settle();
    assert!(h.button("Past cleans").is_none());
    // A build with no cleaner: Run Cleaner stays off too.
    h.st.clean = Clean::default();
    h.settle();
    assert!(h.button("Past cleans").is_none() && h.button("Run Cleaner").is_none());
    h.says("Run Cleaner isn't available yet.");
}

/// How far it is can be read by a screen reader, and nothing else can be ordered meanwhile.
#[test]
fn an_undo_shows_how_far_it_is() {
    let h = Harness::at(State::PuttingBack);
    h.says("Putting files back...");
    h.says("127 of 403 files.");
    let bar = h.nodes.iter().find(|n| n.role() == Role::ProgressIndicator);
    assert_eq!(bar.expect("a bar").numeric_value(), Some(31.0));
    for name in ["Analyze", "Past cleans", "Run Cleaner"] {
        assert!(h.button(name).is_none(), "{name}");
    }
}

/// Enter shows the files of a clean; the keys lead back to the list, then to Analyze.
#[test]
fn the_files_of_a_clean_lead_back_to_the_list() {
    let mut h = Harness::fresh(State::Past);
    h.click("Past cleans");
    h.click_text("212");
    h.press(Key::Enter);
    h.says("setup-7f31.tmp");
    assert!(h.orders().contains(&Order::Files(Of::Clean(5))));
    h.press(Key::Backspace);
    assert!(h.st.clean.files.is_none());
    assert!(matches!(h.st.clean.view, View::Past { .. }));
    h.says("can be undone until 28 December");
    h.press(Key::Backspace);
    assert_eq!(h.st.clean.view, View::Analyze);
}

/// When no more fit, the way to the earlier cleans is right there.
#[test]
fn no_more_fit_leads_to_the_earlier_cleans() {
    let mut h = Harness::at(State::Full);
    h.says("no more fit");
    h.click("Past cleans");
    assert!(matches!(h.st.clean.view, View::Past { .. }));
}

/// The files of an item, and back to the result with the keys.
#[test]
fn the_files_of_an_item_lead_back_to_the_result() {
    let mut h = Harness::at(State::Files);
    h.says("setup-7f31.tmp");
    h.says("Stayed: a program has it open");
    h.press(Key::Backspace);
    assert!(h.st.clean.files.is_none());
    assert_eq!(h.st.clean.view, View::Done);
    h.says("No space is free yet.");
}

/// Edge goes on for a while after its last window closed. The person sees no window, so nothing
/// says it is open: not the question, not the result, and not when there is nothing else to clean.
#[test]
fn a_program_without_a_window_says_what_stays() {
    const STAYS: &str = "812 files, 340 MB";
    let mut h = Harness::at(State::Background);
    // Broken over two lines.
    let flat = |h: &Harness| h.said().replace('\n', " ");
    let runs = "Microsoft Edge is still running in the background";
    assert!(
        flat(&h).contains(runs) && flat(&h).contains(STAYS),
        "{}",
        h.said()
    );
    assert!(!flat(&h).contains("Edge is open") && !flat(&h).contains("Edge history"));

    h = Harness::at(State::BackgroundResult);
    let was = "Microsoft Edge was still running in the background: its files were left";
    assert!(
        flat(&h).contains(was) && flat(&h).contains(STAYS),
        "{}",
        h.said()
    );
    h.says("Microsoft Edge - Internet Cache (still running in the background: 812 files stayed");
    assert!(!flat(&h).contains("open:"), "{}", h.said());

    h = Harness::at(State::OnlyBackground);
    h.says("Nothing to clean.");
    assert!(
        flat(&h).contains(runs) && flat(&h).contains(STAYS),
        "{}",
        h.said()
    );
    // Nobody thinks the others were left because of Edge.
    h.says("The 2 other ticked items have nothing to clean.");
    // Closed meanwhile: now it can be asked about.
    h.click("Look again");
    assert!(h.st.clean.question.is_some());
}

/// An answer closes the box in the same pass: the keys are never on the page behind an open one.
#[test]
fn an_answer_closes_the_box_at_once() {
    let boxed = |h: &Harness| h.nodes.iter().any(|n| n.role() == Role::Dialog);
    for state in [State::Question, State::DeleteKept, State::Cut] {
        for cancel in [true, false] {
            let mut h = Harness::at(state);
            if state == State::Cut {
                h.click("Put back anyway");
            }
            assert!(boxed(&h), "{state:?}");
            let yes = match state {
                State::Question => "Clean 412 files".into(),
                State::Cut => words::anyway_question(1).1,
                _ => words::delete_question(403).1,
            };
            let name = if cancel { "Cancel" } else { &yes };
            let b = h
                .button(name)
                .expect("its button")
                .bounds()
                .expect("its place");
            let pos = pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
            let button = |pressed| Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            h.frame(vec![Event::PointerMoved(pos), button(true)]);
            // This pass has the answer.
            h.frame(vec![button(false)]);
            let st = &h.st.clean;
            assert!(
                st.question.is_none() && st.confirm.is_none(),
                "{state:?} {name}"
            );
            h.frame(vec![]);
            assert!(!boxed(&h), "{state:?} {name}");
        }
    }
}

/// What failed says so and can be tried again.
#[test]
fn a_failure_can_be_tried_again() {
    let mut h = Harness::at(State::Failed);
    let looks = |h: &Harness| h.orders().iter().filter(|o| **o == Order::Look).count();
    let before = looks(&h);
    h.click("Try again");
    assert_eq!(looks(&h), before + 1);
}

/// Reading of the damage, by Close or by going to the list, is told to the engine once.
#[test]
fn damage_that_was_read_is_told_to_the_engine() {
    for close in [true, false] {
        let mut h = Harness::at(State::StartDamage);
        assert!(matches!(h.st.clean.for_bar()[..], [ForBar::Say(_)]));
        if close {
            h.st.clean.notice_closed(About::KeptList);
        } else {
            h.st.clean.notice_asked(notice::Act::PastCleans);
        }
        assert_eq!(h.st.clean.for_bar(), [ForBar::Over(About::KeptList)]);
        let seen = h
            .orders()
            .iter()
            .filter(|o| **o == Order::DamageSeen)
            .count();
        assert_eq!(seen, 1);
    }
}

/// Undone in the list instead of from the bar: the notice of that clean goes, and only that one's.
#[test]
fn an_order_for_the_clean_takes_its_notice_away() {
    let mut h = Harness::at(State::StartClean);
    h.st.clean.for_bar();
    h.st.clean.act(Act::Undo(vec![4]));
    assert_eq!(h.st.clean.for_bar(), []);
    h.settle();
    h.st.clean.act(Act::Undo(vec![5, 3]));
    assert_eq!(h.st.clean.for_bar(), [ForBar::Over(About::CutClean)]);
}

/// While something else is under way, the bar's button orders nothing and its notice stays.
#[test]
fn the_bar_waits_for_the_order_under_way() {
    let mut h = Harness::at(State::StartClean);
    h.st.clean.for_bar();
    h.st.clean.view = View::Deleting;
    h.st.clean.notice_asked(notice::Act::Undo(5));
    assert!(!h.orders().contains(&Order::Undo(vec![5])));
    assert_eq!(h.st.clean.for_bar(), []);
}
