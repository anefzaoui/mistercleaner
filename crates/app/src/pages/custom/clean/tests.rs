//! The earlier cleans in the panel, frame by frame on Custom Clean's page with the stand-in for the engine.

use std::cell::RefCell;
use std::rc::Rc;

use egui::accesskit::Node;
use egui::{Context, Event, PointerButton, Pos2, RawInput, Vec2};

use super::super::custom;
use super::*;
use crate::cleaning::clean::PastState;
use crate::cleaning::clean::demo::{Demo, Order, State};
use crate::pages::PageState;
use crate::text::Seen;

/// The stand-in, shared with the test that looks at what it was ordered.
struct Shared(Rc<RefCell<Demo>>);

impl Cleaner for Shared {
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
    fn ask_files(&mut self, clean: u64) {
        self.0.borrow_mut().ask_files(clean);
    }
    fn progress(&self) -> Option<Progress> {
        self.0.borrow().progress()
    }
    fn news(&mut self) -> Option<News> {
        self.0.borrow_mut().news()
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

/// How far it is can be read by a screen reader, and nothing else can be ordered meanwhile.
#[test]
fn an_undo_shows_how_far_it_is() {
    let h = Harness::at(State::PuttingBack);
    h.says("Putting files back...");
    h.says("127 of 212 files.");
    let bar = h.nodes.iter().find(|n| n.role() == Role::ProgressIndicator);
    assert_eq!(bar.expect("a bar").numeric_value(), Some(59.0));
    assert!(h.button("Analyze").is_none() && h.button("Past cleans").is_none());
}

/// Deleting for good asks each time, names the number of files and says there is no way back;
/// Enter alone deletes nothing.
#[test]
fn deleting_for_good_asks_every_time() {
    let mut h = Harness::fresh(State::Past);
    h.click("Past cleans");
    h.click_text("212");
    let (title, button) = words::delete_question(212);
    assert!(title.contains("212"), "{title}");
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
    assert!(h.orders().contains(&Order::Delete(vec![5])));
    h.says("Deleted: 212 files, about 96 MB freed.");
}

/// The earlier cleans: only those that still keep files can be undone or deleted.
#[test]
fn only_cleans_that_keep_files_can_be_undone() {
    let mut h = Harness::fresh(State::Past);
    h.click("Past cleans");
    assert!(h.button("Undo").is_none(), "nothing is selected");
    h.click_text(&words::state(PastState::Deleted));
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
    let anyway = Order::Anyway(vec![5]);
    assert!(!h.orders().contains(&anyway), "Enter alone does nothing");
    h.click(&words::anyway_question(1).1);
    assert!(h.orders().contains(&anyway));
    assert!(h.button("Put back anyway").is_none());
}

/// Nobody cleaned yet, or a build with no cleaner: no button for the earlier cleans, and Run
/// Cleaner stays off.
#[test]
fn past_cleans_shows_only_when_there_are_any() {
    let mut h = Harness::fresh(State::Past);
    assert!(h.button("Past cleans").is_some());
    h.st.clean.past.clear();
    h.settle();
    assert!(h.button("Past cleans").is_none());
    h.st.clean = Clean::default();
    h.settle();
    assert!(h.button("Past cleans").is_none() && h.button("Run Cleaner").is_none());
    h.says("Run Cleaner isn't available yet.");
}

/// The files of a clean, and back to the list with the keys, then to Analyze.
#[test]
fn the_files_of_a_clean_lead_back_to_the_list() {
    let mut h = Harness::at(State::Files);
    h.says("setup-7f31.tmp");
    h.says("Kept");
    h.press(Key::Backspace);
    assert!(h.st.clean.files.is_none());
    assert!(matches!(h.st.clean.view, View::Past { .. }));
    h.says("can be undone until 28 December");
    h.press(Key::Backspace);
    assert_eq!(h.st.clean.view, View::Analyze);
}

/// An answer closes the box in the same pass: the keys are never on the page behind an open one.
#[test]
fn an_answer_closes_the_box_at_once() {
    let boxed = |h: &Harness| h.nodes.iter().any(|n| n.role() == Role::Dialog);
    for state in [State::DeleteKept, State::Cut] {
        for cancel in [true, false] {
            let mut h = Harness::at(state);
            if state == State::Cut {
                h.click("Put back anyway");
            }
            assert!(boxed(&h), "{state:?}");
            let yes = match state {
                State::Cut => words::anyway_question(1).1,
                _ => words::delete_question(212).1,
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
            assert!(st.confirm.is_none(), "{state:?} {name}");
            h.frame(vec![]);
            assert!(!boxed(&h), "{state:?} {name}");
        }
    }
}
