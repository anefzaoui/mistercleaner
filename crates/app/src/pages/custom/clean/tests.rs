//! The earlier cleans in the panel, frame by frame on Custom Clean's page with the stand-in for the engine.

use std::cell::RefCell;
use std::rc::Rc;

use egui::accesskit::Node;
use egui::{Context, Event, PointerButton, Pos2, RawInput, Vec2};

use super::super::custom;
use super::*;
use crate::cleaning::clean::demo::{Demo, Order, State};
use crate::cleaning::clean::{Failed, Held, PastState, PutBack};
use crate::pages::PageState;
use crate::text::Seen;

/// The stand-in, shared with the test that looks at what it was ordered.
struct Shared(Rc<RefCell<Demo>>);

impl Cleaner for Shared {
    fn undo(&mut self, order: u64, cleans: Vec<u64>) {
        self.0.borrow_mut().undo(order, cleans);
    }
    fn put_back_anyway(&mut self, order: u64, files: Vec<CutFile>) {
        self.0.borrow_mut().put_back_anyway(order, files);
    }
    fn delete_for_good(&mut self, order: u64, cleans: Vec<u64>) {
        self.0.borrow_mut().delete_for_good(order, cleans);
    }
    fn ask_past(&mut self, order: u64) {
        self.0.borrow_mut().ask_past(order);
    }
    fn ask_files(&mut self, order: u64, clean: u64) {
        self.0.borrow_mut().ask_files(order, clean);
    }
    fn progress(&self) -> Option<Progress> {
        self.0.borrow().progress()
    }
    fn news(&mut self) -> Option<(u64, News)> {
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

    /// The page before anything was pressed, with deleting for good.
    fn fresh(state: State) -> Harness {
        Harness::that(state, true)
    }

    fn that(state: State, deletes: bool) -> Harness {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let demo = Rc::new(RefCell::new(Demo::new(state)));
        let mut st = PageState {
            custom_started: true,
            ..PageState::default()
        };
        st.clean = Clean::with(Box::new(Shared(Rc::clone(&demo)))).offering(deletes);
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
        self.frame_at(None, events);
    }

    /// As long as a person takes to read what is new: a question takes no click before.
    fn read(&mut self) {
        let now = self.ctx.input(|i| i.time);
        self.frame_at(Some(now + 1.0), vec![]);
        self.frame(vec![]);
    }

    fn frame_at(&mut self, time: Option<f64>, mut events: Vec<Event>) {
        // What is held comes in an event of its own, as from winit.
        let held = events.iter().find_map(|e| match e {
            Event::PointerButton { modifiers, .. } | Event::Key { modifiers, .. } => {
                Some(*modifiers)
            }
            _ => None,
        });
        events.insert(0, Event::ModifiersChanged(held.unwrap_or_default()));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, WINDOW)),
            time,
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

    /// The button of this name that can be pressed.
    fn button(&self, name: &str) -> Option<&Node> {
        let mut all = self.nodes.iter();
        all.find(|n| n.role() == Role::Button && n.label() == Some(name) && !n.is_disabled())
    }

    fn buttons<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        let named = move |n: &&Node| n.role() == Role::Button && n.label() == Some(name);
        self.nodes.iter().filter(named)
    }

    /// It is there, and off.
    fn off(&self, name: &str) -> bool {
        let mut all = self.buttons(name).peekable();
        all.peek().is_some() && all.all(|n| n.is_disabled())
    }

    /// Presses `button` so many times at `text`, the last one drawn: a menu is over the page.
    fn press_on(&mut self, text: &str, button: PointerButton, modifiers: Modifiers, times: usize) {
        let found = self.drawn.iter().rev().find(|d| d.text == text);
        let pos = found.unwrap_or_else(|| panic!("no {text:?}")).pos + vec2(2.0, 6.0);
        // As long after the last click as a person takes: egui counts quick ones together,
        // wherever they were.
        for _ in 0..30 {
            self.frame(vec![]);
        }
        self.frame(vec![Event::PointerMoved(pos)]);
        for _ in 0..times {
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton {
                    pos,
                    button,
                    pressed,
                    modifiers,
                }]);
            }
        }
        self.frame(vec![Event::PointerGone]);
        self.settle();
    }

    /// The menu's `command` for the row with `text`.
    fn menu(&mut self, text: &str, command: &str) {
        self.press_on(text, PointerButton::Secondary, Modifiers::NONE, 1);
        self.press_on(command, PointerButton::Primary, Modifiers::NONE, 1);
    }

    /// Lets the stand-in's waiting answer `n` through.
    fn answer(&mut self, n: usize) {
        self.demo.borrow_mut().answer(n);
        self.settle();
    }

    fn click(&mut self, name: &str) {
        self.read();
        self.click_at_once(name);
    }

    /// As the second click of a double-click.
    fn click_at_once(&mut self, name: &str) {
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
    h.says("127 of 212 done.");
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
    let (title, button) = words::delete_question(files(212, 0), 1);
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
    let off = |h: &Harness| h.off("Undo") && h.off("Delete for good now");
    assert!(off(&h), "nothing is selected");
    let note = "Select a clean to undo it or to delete its files for good.";
    let told = |h: &Harness| h.nodes.iter().any(|n| n.value() == Some(note));
    assert!(told(&h), "a reader has it too");
    h.click_text("undone; 1 file can't come back: its kept copy is gone");
    assert!(off(&h) && told(&h), "nothing of it is left");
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
    h.says("Deleting the 212 kept files frees about 96 MB.");
}

/// Of a clean that was partly undone, only what is still kept can be deleted, and only that much
/// is freed.
#[test]
fn a_partly_undone_clean_frees_only_what_it_keeps() {
    let mut h = Harness::fresh(State::Past);
    h.click("Past cleans");
    h.click_text("1,120");
    h.says("Deleting the 12 kept files frees about 7.0 MB.");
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
    let flat = h.said().replace('\n', " ");
    for part in [
        "while this file was being put back, so it may be incomplete. Mister Cleaner still has it whole.",
        "What is in it now is replaced, with all that was written there since then:",
    ] {
        assert!(flat.contains(part), "{part:?} not in:\n{flat}");
    }
    assert!(
        h.said().replace('\n', "").contains("state-1.db"),
        "it is named"
    );
    h.press(Key::Enter);
    let anyway = Order::Anyway(vec![1]);
    assert!(!h.orders().contains(&anyway), "Enter alone does nothing");
    h.click(PUT_BACK_ONE);
    assert!(h.orders().contains(&anyway));
    assert!(h.button("Put back anyway").is_none());
    // The eleven with a newer file in their place weren't named, and stay.
    h.says("partly undone: 11 files are still kept");
}

/// Each file that would be replaced is named before the answer, however many there are: none is behind
/// "and 2 more", for a screen reader neither, and the box scrolls to the last.
#[test]
fn every_file_that_would_be_replaced_is_named() {
    let mut h = Harness::at(State::CutMany);
    let name = |n: u64| format!("state-{n}.db");
    for n in 1..=7 {
        let named = |node: &Node| node.value().is_some_and(|v| v.contains(&name(n)));
        assert!(h.nodes.iter().any(named), "{n} has no node");
    }
    let dialog = h.nodes.iter().find(|n| n.role() == Role::Dialog);
    let told = dialog.and_then(|d| d.description()).expect("a description");
    assert!((1..=7).all(|n| told.contains(&name(n))), "{told}");
    assert!(!h.said().contains(" more"), "{}", h.said());
    for _ in 0..3 {
        h.press(Key::PageDown);
    }
    h.says(&name(7));
    h.click("Put 7 files back");
    assert!(h.orders().contains(&Order::Anyway((1..=7).collect())));
}

/// The button of the question about one file.
const PUT_BACK_ONE: &str = "Put 1 file back";

fn files(files: u64, bytes: u64) -> Held {
    Held {
        files,
        bytes,
        ..Held::default()
    }
}

/// A clean of registry entries only is a clean like any other: counted, undone and deleted as such,
/// and never told as one of no files.
#[test]
fn a_clean_of_registry_entries_is_counted() {
    let mut h = Harness::at(State::PastRegistry);
    h.says("Registry");
    h.says("Deleting takes the backup of 18 registry entries.");
    let named = |h: &Harness, what: &str| {
        h.nodes
            .iter()
            .any(|n| n.label().is_some_and(|l| l.contains(what)))
    };
    assert!(named(&h, "18 registry entries"), "a reader has the number");
    assert!(named(&h, "212 files and 7 registry entries"));
    h.click("Delete for good now");
    h.says("Delete the backup of 18 registry entries for good?");
    h.press(Key::Escape);
    h.menu("18", "Show files");
    h.says("Last search");
    assert!(!h.said().contains("0 bytes"), "a key has no size");
    h.press(Key::Backspace);
    h.click("Undo");
    h.says("Undone: 18 registry entries are back where they were.");
    h.click_text("212");
    h.click("Delete for good now");
    h.says("The backup of 7 registry entries goes too.");
    h.click("Delete 212 files");
    h.says("Deleted: 212 files and the backup of 7 registry entries, about 96 MB freed.");
}

/// What was changed is never dropped without a word: an answer nobody waits for makes the list new.
#[test]
fn a_change_nobody_waited_for_makes_the_list_new() {
    let mut h = Harness::at(State::Past);
    let lists = |h: &Harness| h.orders().iter().filter(|o| **o == Order::Past).count();
    let before = lists(&h);
    h.demo
        .borrow_mut()
        .waiting
        .push((99, News::PutBack(PutBack::default())));
    h.answer(0);
    assert_eq!(lists(&h), before + 1);
}

/// What a deletion for good failed at is said with its number and why. It can't be undone any more, as
/// the engine refuses that: only deleting is offered, and tried again.
#[test]
fn a_failed_deletion_can_only_be_tried_again() {
    let mut h = Harness::at(State::DeletePartly);
    h.says("Deleted: 210 files");
    h.says("2 couldn't be deleted yet, and can't be undone any more: a program has it open.");
    h.says("partly deleted: 2 files couldn't be deleted yet");
    // Of this one: another clean in the list still keeps 12 files, and says so.
    let row = |h: &Harness| {
        let names = h.nodes.iter().filter_map(|n| n.label());
        let mut rows = names.filter(|l| l.contains("212 files"));
        rows.next().map(str::to_owned)
    };
    let failed = row(&h).expect("the clean");
    assert!(failed.contains("couldn't be deleted yet") && !failed.contains("still kept"));
    h.click_text("212");
    let flat = h.said().replace('\n', " ");
    let only = words::only_deletable(files(2, 0));
    assert!(flat.contains(&only), "{flat}");
    assert!(h.off("Undo"));
    h.menu("212", "Undo");
    assert!(!h.orders().iter().any(|o| matches!(o, Order::Undo(_))));
    h.press(Key::Escape);
    h.click("Delete for good now");
    h.says("Delete 2 kept files for good?");
    h.click("Delete 2 files");
    h.says("Deleted: 2 files, about 1.0 MB freed.");
    assert_eq!(row(&h), None, "nothing is left of it, for the engine too");
}

/// What the engine can't put back for longer is said with its own reason, and is told in the list
/// from then on: what is gone or not known never counts as kept.
#[test]
fn what_an_undo_cannot_put_back_stays_told() {
    let h = Harness::at(State::UndoRefused);
    h.says("202 of 212 files are back. 7 stay kept:");
    for reason in [
        "3 files: Windows doesn't allow it.",
        "4 files: it belongs to another account.",
        "1 file can't come back: the kept copy is gone.",
    ] {
        h.says(reason);
    }
    let said = h.said().replace('\n', " ");
    assert!(said.contains("2 files: what became of it when"), "{said}");
    h.says("partly undone: 7 files are still kept; 1 file can't come back");
    let past = &h.st.clean.past[0];
    assert_eq!((past.gone.files, past.unsure.files), (1, 2));
}

/// A file nobody knows about is neither deleted nor undone, and the page promises neither.
#[test]
fn what_is_not_known_can_neither_be_undone_nor_deleted() {
    let mut h = Harness::at(State::DeleteUnsure);
    h.says("Deleted: 211 files and the backup of 7 registry entries");
    let said = h.said().replace('\n', " ");
    for part in [
        "1 isn't deleted, and an undo doesn't put it back either",
        "What the deleted registry entries held is still in Mister Cleaner's own record.",
        "what became of 1 file isn't known",
    ] {
        assert!(said.contains(part), "{part:?} not in {said}");
    }
    h.click_text("212");
    assert!(h.off("Undo") && h.off("Delete for good now"));
}

/// Several cleans have one bar, which goes on where the last one ended.
#[test]
fn an_undo_of_several_cleans_has_one_bar() {
    let mut h = Harness::fresh(State::PuttingBack);
    h.click("Past cleans");
    h.st.clean.act(Act::Undo(vec![5, 3]));
    h.settle();
    h.says("252 of 304 done.");
}

/// Undo gives back, and deleting takes away for ever: the two don't stand side by side, and don't
/// look the same.
#[test]
fn undoing_and_deleting_stand_apart() {
    let h = Harness::at(State::Selected);
    let place = |name: &str| h.button(name).unwrap().bounds().unwrap();
    let (back, undo, delete) = (place("Back"), place("Undo"), place(DELETE));
    let gap = delete.x0 - undo.x1;
    assert!(gap >= 4.0 * (undo.x0 - back.x1), "{gap}");
    let color = |name: &str| h.drawn.iter().find(|d| d.text == name).unwrap().fg;
    assert_eq!(color(DELETE), theme::get().delete);
    assert_ne!(color("Undo"), color(DELETE));
}

/// Of a clean with both, an undo puts back what is still kept, and leaves the rest to a deletion.
#[test]
fn an_undo_leaves_what_a_deletion_failed_at() {
    let mut h = Harness::fresh(State::Past);
    let mut past = h.st.clean.past.clone();
    past[0].state = PastState::PartlyDeleted {
        kept: files(10, 4096),
        stuck: files(2, 4096),
    };
    h.demo.borrow_mut().set_past(past.clone());
    h.st.clean.past = past;
    h.click("Past cleans");
    h.click_text("212");
    h.says("Deleting the 12 kept files frees about 8.0 KB.");
    h.click("Undo");
    h.says("Undone: 10 files are back where they were.");
    h.says("partly deleted: 2 files couldn't be deleted yet");
}

/// "Delete for good now" in the menu, double-clicked: the question opens under the pointer, and the
/// second click doesn't answer it.
#[test]
fn a_double_click_deletes_nothing() {
    let mut h = Harness::fresh(State::Past);
    h.click("Past cleans");
    h.menu("88", "Delete for good now");
    h.says("Delete 88 kept files for good?");
    h.click_at_once("Delete 88 files");
    let deleted = |h: &Harness| h.orders().contains(&Order::Delete(vec![3]));
    assert!(!deleted(&h) && h.st.clean.confirm.is_some());
    h.click("Delete 88 files");
    assert!(deleted(&h));
}

/// Builds take what they offer from the two switches, which are off until the engine's side of each is
/// through its tests: neither has a button, whatever an undo left.
#[test]
fn a_build_offers_what_the_switches_say() {
    let on = [DELETING_FOR_GOOD, PUT_BACK_ANYWAY];
    assert_eq!(on, [false; 2], "#19 says when");
    let mut h = Harness::fresh(State::Cut);
    let page = Clean::with(Box::new(Shared(Rc::clone(&h.demo))));
    h.st.clean = page;
    h.click("Past cleans");
    h.click_text("212");
    assert!(h.button("Delete for good now").is_none());
    h.click("Undo");
    h.says("the kept copy is whole");
    assert!(h.button("Put back anyway").is_none());
    let file = CutFile {
        clean: 5,
        id: 1,
        path: "x".into(),
        registry: false,
    };
    h.st.clean.act(Act::AskAnyway(vec![file]));
    h.st.clean.act(Act::AskDelete(vec![3]));
    assert!(h.st.clean.confirm.is_none());
}

/// However the list is sorted, an undo of several goes from the newest clean to the oldest: a later one
/// may have taken the same file.
#[test]
fn an_undo_goes_newest_first() {
    let mut h = Harness::fresh(State::Past);
    h.click("Past cleans");
    // The smallest first: 14, 96, then 640 MB.
    h.click_text("Size");
    let place = |h: &Harness, text: &str| {
        let drawn = h.drawn.iter().find(|d| d.text == text);
        drawn.unwrap_or_else(|| panic!("no {text:?}")).pos.y
    };
    if place(&h, "88") > place(&h, "1,120") {
        h.click_text("Size");
    }
    assert!(place(&h, "88") < place(&h, "212") && place(&h, "212") < place(&h, "1,120"));
    h.click_text("88");
    for files in ["212", "1,120"] {
        let more = Modifiers::CTRL | Modifiers::COMMAND;
        h.press_on(files, PointerButton::Primary, more, 1);
    }
    h.menu("212", "Undo");
    assert!(
        h.orders().contains(&Order::Undo(vec![5, 4, 3])),
        "{:?}",
        h.orders()
    );
}

/// Without deleting for good, as builds are until it has been through its power cuts: in no state
/// does the page, its menu or a screen reader's text mention it, and an order for it does nothing.
/// What is kept is said to take its room.
#[test]
fn without_deleting_for_good_nothing_mentions_it() {
    for (name, state) in State::ALL {
        let mut h = Harness::that(state, false);
        h.st.clean.show_state(state);
        h.settle();
        let quiet = |h: &Harness| {
            let read = h
                .nodes
                .iter()
                .flat_map(|n| [n.label(), n.value(), n.description()]);
            let all = read
                .flatten()
                .chain(h.drawn.iter().map(|d| d.text.as_str()));
            for text in all {
                let text = text.to_lowercase();
                let words = ["delete", "deleting", "deletion", "for good"];
                assert!(!words.iter().any(|w| text.contains(w)), "{name}: {text}");
            }
        };
        quiet(&h);
        if state == State::Past {
            h.says("Select a clean to undo it.");
            h.click_text("212");
            h.says("The 212 kept files still take about 96 MB.");
            assert!(h.button("Undo").is_some());
            h.press_on("212", PointerButton::Secondary, Modifiers::NONE, 1);
            h.says("Show files");
            quiet(&h);
            h.press(Key::Escape);
        }
        h.st.clean.act(Act::AskDelete(vec![5]));
        let asked = h.st.clean.confirm.as_ref().map(|c| &c.doing);
        assert!(!matches!(asked, Some(Doing::DeleteForGood(_))), "{name}");
    }
}

/// Enter and a double-click on a clean show its files.
#[test]
fn a_clean_opens_with_enter_and_a_double_click() {
    let opened = Order::Files(5);
    let mut h = Harness::fresh(State::Past);
    h.click("Past cleans");
    h.click_text("212");
    assert!(!h.orders().contains(&opened));
    h.press(Key::Enter);
    assert!(h.orders().contains(&opened));
    let mut h = Harness::fresh(State::Past);
    h.click("Past cleans");
    h.press_on("212", PointerButton::Primary, Modifiers::NONE, 2);
    assert!(h.orders().contains(&opened));
}

/// The menu does the same as the buttons.
#[test]
fn the_menu_shows_files_undoes_and_deletes() {
    let mut h = Harness::fresh(State::Past);
    h.click("Past cleans");
    h.menu("212", "Show files");
    assert!(h.orders().contains(&Order::Files(5)));
    h.press(Key::Backspace);
    h.menu("88", "Delete for good now");
    h.says("Delete 88 kept files for good?");
    h.says("Cleaned: 15 December, 09:10 (88 files, 14 MB).");
    h.press(Key::Escape);
    h.menu("212", "Undo");
    assert!(h.orders().contains(&Order::Undo(vec![5])));
}

/// Several cleans at once: the buttons are for all of them that keep files, and the question
/// counts the cleans and the files.
#[test]
fn several_cleans_go_together() {
    let mut h = Harness::fresh(State::Past);
    h.click("Past cleans");
    h.click_text("212");
    for files in ["88", "2,004"] {
        h.press_on(
            files,
            PointerButton::Primary,
            Modifiers::CTRL | Modifiers::COMMAND,
            1,
        );
    }
    h.says("Deleting the 300 kept files frees about 110 MB.");
    h.click("Delete for good now");
    h.says("Delete 300 kept files of 2 cleans for good?");
    h.says("Cleaned: 21 December, 21:40 (212 files, 96 MB).");
    h.says("Cleaned: 15 December, 09:10 (88 files, 14 MB).");
    h.press(Key::Escape);
    h.click("Undo");
    assert!(h.orders().contains(&Order::Undo(vec![5, 3])));
    h.says("Undone: 300 files and 4 empty folders are back");
}

/// With the keys alone: down the list, then Shift+Tab back to Undo.
#[test]
fn undo_is_reached_with_the_keys() {
    let mut h = Harness::fresh(State::Past);
    h.click("Past cleans");
    h.click_text("212");
    let undo = Some(small_id("Undo"));
    let mut tabs = 0;
    while h.ctx.memory(|m| m.focused()) != undo {
        h.press(Key::Tab);
        tabs += 1;
        assert!(tabs < 40, "Tab never reaches it");
    }
    h.press(Key::Enter);
    assert!(h.orders().contains(&Order::Undo(vec![5])));
}

/// The files of one clean never stand under the title of another, however late they come.
#[test]
fn a_late_list_of_files_is_dropped() {
    let mut h = Harness::fresh(State::Past);
    h.click("Past cleans");
    h.demo.borrow_mut().late = true;
    h.menu("212", "Show files");
    h.press(Key::Backspace);
    h.menu("88", "Show files");
    h.says("Reading the list of files...");
    // The first one's.
    h.answer(0);
    h.says("Reading the list of files...");
    assert!(!h.said().contains("clean-5"));
    h.answer(0);
    h.says("clean-3");
}

/// After an undo the old list takes no orders until the new one is there.
#[test]
fn an_old_list_takes_no_orders() {
    let mut h = Harness::at(State::Selected);
    h.demo.borrow_mut().late = true;
    h.click("Undo");
    assert!(h.st.clean.waits(), "it is drawn again by itself");
    h.answer(0);
    h.says("Undone: 212 files are back");
    h.says("Reading the list of cleans...");
    assert!(h.off("Undo") && h.off("Delete for good now"));
    let before = h.orders();
    h.st.clean.act(Act::Undo(vec![5]));
    h.st.clean.act(Act::AskDelete(vec![5]));
    assert_eq!(h.orders(), before);
    assert!(h.st.clean.confirm.is_none());
    h.answer(0);
    assert!(!h.st.clean.waits());
    h.click_text("88");
    assert!(h.button("Undo").is_some());
}

/// A question that is open when the list changes asks about the list as it is, or not at all.
#[test]
fn a_question_follows_the_list() {
    let mut h = Harness::at(State::DeleteKept);
    let list = |h: &mut Harness, state| {
        let mut past = h.st.clean.past.clone();
        past[0].state = state;
        h.st.clean.ask_past();
        // The stand-in's own answer first, then the changed one in its place.
        let mut demo = h.demo.borrow_mut();
        demo.waiting.pop();
        let order = h.st.clean.past_asked;
        demo.waiting.push((order, News::Past(past)));
    };
    h.demo.borrow_mut().late = true;
    let partly = PastState::PartlyUndone(files(12, 4096));
    list(&mut h, partly);
    h.answer(0);
    h.says("Delete 12 kept files for good?");
    list(&mut h, PastState::Undone);
    h.answer(0);
    assert!(h.st.clean.confirm.is_none());
}

/// An order that fails as a whole says why, and leaves the list usable.
#[test]
fn a_failed_undo_can_be_tried_again() {
    let mut h = Harness::at(State::Failed);
    h.says("Nothing was changed");
    assert!(!h.st.clean.waits());
    h.click_text("212");
    h.click("Undo");
    let undos = h
        .orders()
        .iter()
        .filter(|o| matches!(o, Order::Undo(_)))
        .count();
    assert_eq!(undos, 2);
}

/// The list can't be read after an undo or a deletion: what was done is still said, the old list
/// is gone and takes no orders, and Past cleans asks again.
#[test]
fn a_list_that_cannot_be_read_keeps_what_was_done() {
    for (press, done) in [
        ("Undo", "Undone: 212 files are back"),
        ("Delete for good now", "Deleted: 212 files"),
    ] {
        let mut h = Harness::fresh(State::Unread);
        h.click("Past cleans");
        h.click_text("212");
        h.click(press);
        if press != "Undo" {
            h.click(&words::delete_question(files(212, 0), 1).1);
        }
        h.says(done);
        h.says("The list of cleans couldn't be read.");
        assert!(!h.said().contains("Nothing was changed"), "{press}");
        assert!(!h.said().contains("can be undone"), "{press}: the old list");
        assert!(h.off("Undo") && h.off("Delete for good now"), "{press}");
        assert!(!h.st.clean.waits());
        let before = h.orders();
        h.st.clean.act(Act::Undo(vec![3]));
        h.st.clean.act(Act::AskDelete(vec![3]));
        assert_eq!(h.orders(), before, "{press}");
        assert!(h.st.clean.confirm.is_none());
        h.click("Past cleans");
        h.says(done);
        h.click_text("88");
        assert!(h.button("Undo").is_some() && h.button("Delete for good now").is_some());
    }
}

/// While the list is asked for again its button stays, and asks once: the keys keep their place.
#[test]
fn the_button_stays_while_the_list_is_asked_for_again() {
    let mut h = Harness::fresh(State::Unread);
    h.click("Past cleans");
    h.click_text("212");
    h.click("Undo");
    h.says("The list of cleans couldn't be read.");
    h.demo.borrow_mut().late = true;
    h.click("Past cleans");
    h.says("Reading the list of cleans...");
    let asked = h.orders();
    h.click("Past cleans");
    assert_eq!(h.orders(), asked, "one is on its way");
    h.click("Back");
    assert!(h.button("Past cleans").is_some());
    h.answer(0);
    h.click("Past cleans");
    h.says("can be undone");
}

/// The first list that can't be read: the button is there, and asks again.
#[test]
fn a_first_list_that_cannot_be_read_is_asked_for_again() {
    let mut h = Harness::fresh(State::Past);
    h.demo.borrow_mut().late = true;
    h.st.clean.past.clear();
    h.st.clean.ask_past();
    {
        let mut demo = h.demo.borrow_mut();
        demo.waiting.pop();
        let order = h.st.clean.past_asked;
        demo.waiting.push((order, News::Failed(Failed::Busy)));
    }
    h.answer(0);
    h.demo.borrow_mut().late = false;
    h.click("Past cleans");
    h.says("can be undone");
}

/// An undo that ended early never says that nothing was changed, and the list is read again.
#[test]
fn an_undo_that_ended_early_says_so() {
    let mut h = Harness::at(State::Unfinished);
    h.says("This couldn't be finished.");
    assert!(!h.said().contains("Nothing was changed"));
    h.says("partly undone: 106 files are still kept");
    assert!(!h.st.clean.waits());
    h.click_text("212");
    h.says("Deleting the 106 kept files");
}

/// Files that can't be read lead back to the list, which is still true.
#[test]
fn files_that_cannot_be_read_say_so() {
    let mut h = Harness::fresh(State::Past);
    h.click("Past cleans");
    h.demo.borrow_mut().late = true;
    h.menu("212", "Show files");
    let order = h.demo.borrow_mut().waiting.pop().expect("the order").0;
    let failed = (order, News::Failed(Failed::InUse));
    h.demo.borrow_mut().waiting.push(failed);
    h.answer(0);
    h.says("The files of this clean couldn't be read.");
    assert!(!h.said().contains("Nothing was changed"));
    h.click_text("88");
    assert!(h.button("Undo").is_some());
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
    h.says("can be undone");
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
            h.read();
            let yes = match state {
                State::Cut => PUT_BACK_ONE.into(),
                _ => words::delete_question(files(212, 0), 1).1,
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
