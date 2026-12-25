//! A clean in the panel, frame by frame on Custom Clean's page with the stand-in for the engine.

use std::cell::RefCell;
use std::rc::Rc;

use egui::accesskit::Node;
use egui::{Context, Event, PointerButton, Pos2, RawInput, Vec2};

use super::super::custom;
use super::*;
use crate::cleaning::catalog::Row;
use crate::cleaning::clean::demo::{Demo, Order, State};
use crate::cleaning::clean::{Failed, Held, PastState, PutBack};
use crate::cleaning::state::{Run, Tab};
use crate::pages::PageState;
use crate::text::Seen;

/// The stand-in, shared with the test that looks at what it was ordered.
struct Shared(Rc<RefCell<Demo>>);

impl Cleaner for Shared {
    fn look(&mut self, order: u64, items: Vec<Selected>) {
        self.0.borrow_mut().look(order, items);
    }
    fn clean(&mut self, order: u64, look: u64, how: How) {
        self.0.borrow_mut().clean(order, look, how);
    }
    fn stop(&mut self, order: u64) {
        self.0.borrow_mut().stop(order);
    }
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
    fn ask_files(&mut self, order: u64, of: Of) {
        self.0.borrow_mut().ask_files(order, of);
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
    /// The nodes' ids, in the same order.
    ids: Vec<egui::accesskit::NodeId>,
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
        // The applications are found, and none is there: this PC isn't searched.
        st.custom.found(Vec::new());
        let mut h = Harness {
            ctx,
            st,
            demo,
            nodes: Vec::new(),
            ids: Vec::new(),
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
            (self.ids, self.nodes) = u.nodes.into_iter().unzip();
        }
    }

    fn press(&mut self, key: Key) {
        self.press_with(key, Modifiers::NONE);
    }

    fn press_with(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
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

    /// A screen reader's press of a node.
    fn ask(id: egui::accesskit::NodeId) -> Event {
        Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
            action: egui::accesskit::Action::Click,
            target_tree: egui::accesskit::TreeId::ROOT,
            target_node: id,
            data: None,
        })
    }

    /// Its press of each node called one of `names`, on or off, as the last tree had them; the first of
    /// a name.
    fn asks(&self, names: &[&str]) -> Vec<Event> {
        let of = |name: &&str| {
            let at = self.nodes.iter().position(|n| n.label() == Some(name));
            Self::ask(self.ids[at.unwrap_or_else(|| panic!("no {name:?}"))])
        };
        names.iter().map(of).collect()
    }

    /// Where the open box and all in it are in the tree.
    fn boxed(&self) -> Vec<usize> {
        let mut inside: Vec<usize> = (0..self.nodes.len())
            .filter(|i| self.nodes[*i].role() == Role::Dialog)
            .collect();
        let mut at = 0;
        while let Some(i) = inside.get(at).copied() {
            at += 1;
            let of = |id| self.ids.iter().position(|n| n == id).expect("its node");
            inside.extend(self.nodes[i].children().iter().map(of));
        }
        inside
    }

    /// Its press of a button in the open box.
    fn asks_box(&self, name: &str) -> Vec<Event> {
        let named = |i: &usize| {
            let n = &self.nodes[*i];
            n.role() == Role::Button && n.label() == Some(name)
        };
        let at = self.boxed().into_iter().find(named);
        vec![Self::ask(self.ids[at.expect("a button in the box")])]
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

/// Every state is drawn inside the window, or in a view that scrolls inside it, and each says something.
#[test]
fn every_state_keeps_inside_the_window() {
    for (name, state) in State::ALL {
        let h = Harness::at(state);
        assert!(!h.drawn.is_empty(), "{name}");
        for d in &h.drawn {
            let scrolls = d.clip.min.y > 0.0 && d.clip.max.y < WINDOW.y;
            assert!(
                d.pos.x >= 0.0 && (scrolls || d.pos.y + 13.0 <= WINDOW.y),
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
    h.demo.borrow_mut().late = true;
    h.says("Cleaning...");
    h.says("1,204 of 2,000 done.");
    let bar = h.nodes.iter().find(|n| n.role() == Role::ProgressIndicator);
    assert_eq!(bar.expect("a bar").numeric_value(), Some(60.0));
    assert!(h.button("Analyze").is_none(), "Stop is in its place");
    h.click("Stop");
    h.says("Stopping...");
    assert!(h.button("Stop").is_none(), "it can't be pressed twice");
    let stops = h.orders().iter().filter(|o| **o == Order::Stop).count();
    assert_eq!(stops, 1);
    h.answer(0);
    h.says("796 files weren't looked at any more.");
    assert!(h.off("Undo"), "the list is read first");
    h.answer(0);
    h.says("Kept, so you can undo.");
    h.click("Undo");
    assert!(h.orders().contains(&Order::Undo(vec![9])));
}

/// An undo and a deletion for good stop as a clean does: once, "Stopping..." until the answer is
/// there, then what was done and that the rest is still kept, and it can be undone from the list.
#[test]
fn an_undo_and_a_deletion_can_be_stopped() {
    for (state, title, done, rest, left) in [
        (
            State::PuttingBack,
            "Putting files back...",
            "Stopped. 127 files are back.",
            "85 files weren't begun: they are still kept, and can be undone.",
            files(85, 48 << 20),
        ),
        (
            State::Deleting,
            "Deleting for good...",
            "Stopped. Deleted: 90 files",
            "122 files weren't begun: they are still kept, and can be undone.",
            files(122, 48 << 20),
        ),
    ] {
        let mut h = Harness::at(state);
        h.says(title);
        h.demo.borrow_mut().late = true;
        assert!(h.button("Analyze").is_none(), "Stop is in its place");
        h.click("Stop");
        h.says("Stopping...");
        assert!(h.button("Stop").is_none(), "it can't be pressed twice");
        assert!(h.button("Past cleans").is_none(), "it isn't over yet");
        assert!(
            !h.said().contains("still kept"),
            "nothing is told before its answer"
        );
        assert_eq!(h.orders().iter().filter(|o| **o == Order::Stop).count(), 1);
        h.demo.borrow_mut().late = false;
        h.demo.borrow_mut().answer(0);
        h.settle();
        h.says(done);
        h.says(rest);
        assert!(!h.said().contains("Nothing was changed"));
        assert_eq!(
            crate::cleaning::clean::words::held(&h.st.clean.past[0]),
            left
        );
        h.click_text("212");
        h.click("Undo");
        let undos = h
            .orders()
            .iter()
            .filter(|o| matches!(o, Order::Undo(_)))
            .count();
        assert_eq!(undos, 1 + usize::from(state == State::PuttingBack));
    }
}

/// A stop that comes when the order is through already changes nothing of its answer.
#[test]
fn a_stop_that_comes_too_late_is_no_stop() {
    let mut h = Harness::fresh(State::Past);
    h.demo.borrow_mut().late = true;
    h.st.clean.act(Act::Undo(vec![5]));
    h.settle();
    h.click("Stop");
    h.demo.borrow_mut().late = false;
    h.demo.borrow_mut().answer(0);
    h.settle();
    h.says("Undone: 212 files are back where they were.");
    assert!(!h.said().contains("Stopped"));
}

/// Cancel while it is looked at orders no clean, and Analyze has the panel again.
#[test]
fn cancelling_the_look_cleans_nothing() {
    let mut h = Harness::at(State::Checking);
    h.says("Checking what can be cleaned...");
    h.click("Cancel");
    assert_eq!(h.st.clean.view, View::Analyze);
    assert_eq!(h.orders().last(), Some(&Order::Stop));
    assert!(!h.orders().iter().any(|o| matches!(o, Order::Clean(..))));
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

/// The order itself asks whether cleaning is there, not only the button: without the stand-in's leave
/// nobody orders a look or a clean, whatever called for it.
#[test]
fn without_its_switch_no_clean_is_ordered() {
    const { assert!(!crate::abilities::CLEAN) };
    let mut h = Harness::fresh(State::Question);
    h.st.clean = Clean::with(Box::new(Shared(Rc::clone(&h.demo))));
    h.settle();
    let before = h.orders();
    h.st.clean.start_look();
    h.st.clean.look(Vec::new());
    h.st.clean.clean(1, How::Keep);
    h.st.clean.delete(vec![5]);
    h.settle();
    assert_eq!(h.orders(), before);
    assert_eq!(h.st.clean.view, View::Analyze);
    h.says("Run Cleaner isn't available yet.");
}

/// Every file can be read before the yes: the question waits meanwhile, nothing else can be ordered,
/// and Back leads to it again.
#[test]
fn the_files_can_be_read_before_the_yes() {
    let boxed = |h: &Harness| h.nodes.iter().any(|n| n.role() == Role::Dialog);
    let mut h = Harness::at(State::Question);
    let look = h.st.clean.question.as_ref().expect("a question").look;
    h.read();
    h.click("Show the files");
    assert!(!boxed(&h));
    assert!(h.orders().contains(&Order::Files(Of::Look(look))));
    h.says("setup-7f31.tmp");
    h.says("Goes");
    h.says("Go back to answer the question.");
    for name in ["Analyze", "Past cleans", "Run Cleaner"] {
        assert!(h.button(name).is_none(), "{name}");
    }
    assert!(h.st.clean.holds_ticks());
    h.press(Key::Backspace);
    assert!(boxed(&h), "the question is asked again");
    assert_eq!(h.st.clean.question.as_ref().unwrap().look, look);
    assert!(!h.orders().iter().any(|o| matches!(o, Order::Clean(..))));
}

/// "Delete them now", stopped while it deletes: what it didn't come to is kept, and can be undone.
#[test]
fn a_deletion_stopped_in_the_middle_can_be_undone_in_part() {
    let mut h = Harness::at(State::DeleteNowStopped);
    let said = h.said().replace('\n', " ");
    for part in [
        "Stopped. Deleted for good: 200 files",
        "203 files and 18 registry entries are still kept, and they can be undone.",
    ] {
        assert!(said.contains(part), "{part:?} not in {said}");
    }
    assert!(!said.contains("Mister Cleaner can't undo"), "{said}");
    h.click("Undo");
    assert!(h.orders().contains(&Order::Undo(vec![9])));
    h.says("Undone: 203 files and 18 registry entries are back");
}

/// A clean that went to its end and skipped everything says so, offers no undo and isn't in the list; one
/// that doesn't know of all it did says that, there and in the list.
#[test]
fn a_result_goes_by_its_numbers() {
    let h = Harness::at(State::AllSkipped);
    h.says("Nothing was cleaned.");
    h.says("18 registry entries stay, as they had changed since the look.");
    assert!(h.button("Undo").is_none());
    assert!(h.st.clean.past.iter().all(|p| p.clean != 9));
    let mut h = Harness::at(State::Unsettled);
    let said = h.said().replace('\n', " ");
    assert!(
        said.contains("What became of 2 files isn't known"),
        "{said}"
    );
    assert!(said.contains("1 registry key was left half done"), "{said}");
    h.click("Past cleans");
    let said = h.said().replace('\n', " ");
    assert!(
        said.contains("what became of 2 files isn't known"),
        "{said}"
    );
}

/// Room comes back only with a whole clean, all its files at once: also those put back before.
#[test]
fn a_whole_undo_makes_room() {
    let mut h = Harness::at(State::Full);
    h.click("Past cleans");
    // 12 files of it are still kept.
    h.click_text("1,120");
    h.click("Undo");
    h.says("Undone: 12 files are back");
    h.click("Run Cleaner");
    h.says("Clean 1,120 files");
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
                // Analyze's own line says that it "deletes nothing".
                let text = text.to_lowercase().replace("deletes nothing", "");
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
    let opened = Order::Files(Of::Clean(5));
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
    assert!(h.orders().contains(&Order::Files(Of::Clean(5))));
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
    let mut h = Harness::at(State::UndoFailed);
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
    h.says("127 of 212 done.");
    let bar = h.nodes.iter().find(|n| n.role() == Role::ProgressIndicator);
    assert_eq!(bar.expect("a bar").numeric_value(), Some(59.0));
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
    h.says("can be undone");
    h.press(Key::Backspace);
    assert_eq!(h.st.clean.view, View::Analyze);
}

/// When no more fit, the way to the earlier cleans is right there.
#[test]
fn no_more_fit_leads_to_the_earlier_cleans() {
    let mut h = Harness::at(State::Full);
    h.says("no more files fit");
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
    assert!(!flat(&h).contains("Edge is open") && !flat(&h).contains("Edge session"));

    h = Harness::at(State::BackgroundResult);
    let was = "Microsoft Edge was still running in the background: its files were left";
    assert!(
        flat(&h).contains(was) && flat(&h).contains(STAYS),
        "{}",
        h.said()
    );
    h.says(
        "Microsoft Edge - Internet Cache (still running in the background: 812 files stayed, 340 MB)",
    );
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

/// A result's rows say why something stayed, to the last word, at each scale; the counts of a row of
/// which something went stand beside it.
#[test]
fn a_results_reasons_are_whole() {
    for scale in [1.0, 1.25, 1.5] {
        for (state, want, count) in [
            (
                State::BackgroundResult,
                "Microsoft Edge - Internet Cache (still running in the background: 812 files \
                 stayed, 340 MB)",
                None,
            ),
            (
                State::Result,
                "System - Temporary Files (9 stayed: 6 in use, 3 too recent)",
                Some("391"),
            ),
            (
                State::AllSkipped,
                "Windows Explorer - Thumbnail Cache (10 stayed: 10 changed since)",
                None,
            ),
        ] {
            let mut h = Harness::at(state);
            h.ctx.set_pixels_per_point(scale);
            h.settle();
            let row = h.drawn.iter().find(|s| s.text == want);
            let row = row.unwrap_or_else(|| panic!("{scale}, {want}: {}", h.said()));
            let beside = |s: &&text::Seen| s.pos.y == row.pos.y && s.pos.x > row.pos.x;
            let beside: Vec<_> = h.drawn.iter().filter(beside).map(|s| &s.text).collect();
            match count {
                Some(n) => assert!(beside.iter().any(|s| *s == n), "{scale}: {beside:?}"),
                None => assert!(beside.is_empty(), "{scale}, {want}: {beside:?}"),
            }
        }
    }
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
            h.read();
            let yes = match state {
                State::Question => "Clean 412 files".into(),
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
            assert!(
                st.question.is_none() && st.confirm.is_none(),
                "{state:?} {name}"
            );
            h.frame(vec![]);
            assert!(!boxed(&h), "{state:?} {name}");
        }
    }
}

/// Waiting answers come one by one, as `h.answer` lets them.
fn late(h: &Harness) {
    h.demo.borrow_mut().late = true;
}

/// The clean is ordered by the number of the look the person said yes to, the newest one.
#[test]
fn a_clean_names_the_look_that_was_asked_about() {
    let mut h = Harness::at(State::Question);
    let look = |h: &Harness| h.st.clean.question.as_ref().expect("a question").look;
    let first = look(&h);
    h.click("Look again");
    let second = look(&h);
    assert!(second > first, "{first} {second}");
    let button = {
        let mut all = h.nodes.iter().filter(|n| n.role() == Role::Button);
        let clean = |n: &&Node| n.label().is_some_and(|l| l.starts_with("Clean "));
        all.find(clean).and_then(|n| n.label()).expect("its button")
    }
    .to_string();
    h.click(&button);
    let cleans: Vec<Order> = h.orders();
    let cleans: Vec<&Order> = cleans
        .iter()
        .filter(|o| matches!(o, Order::Clean(..)))
        .collect();
    assert_eq!(cleans, [&Order::Clean(second, How::Keep)]);
}

/// A look that was cancelled asks nothing any more, also when its answer was on its way already.
#[test]
fn a_cancelled_look_never_asks() {
    let mut h = Harness::fresh(State::Question);
    late(&h);
    h.click("Run Cleaner");
    let old = h.demo.borrow_mut().waiting.remove(0);
    h.click("Cancel");
    h.click("Run Cleaner");
    h.demo.borrow_mut().waiting.insert(0, old);
    h.answer(0);
    assert!(h.st.clean.question.is_none(), "the first look's answer");
    assert_eq!(h.st.clean.view, View::Checking);
    h.answer(0);
    assert!(h.st.clean.question.is_some());
}

/// Looked at again from the question: it is drawn again by itself, and its answer, late, belongs to
/// a question that was cancelled meanwhile no more.
#[test]
fn looking_again_waits_for_its_own_answer() {
    let mut h = Harness::at(State::Question);
    late(&h);
    h.click("Look again");
    assert!(h.st.clean.waits());
    let answer = h.demo.borrow_mut().waiting.remove(0);
    h.click("Cancel");
    h.demo.borrow_mut().waiting.push(answer);
    h.answer(0);
    assert!(h.st.clean.question.is_none() && !h.st.clean.waits());
}

/// A clean that ended and nobody knows how far it came: never "nothing was changed", no second try,
/// and under it the list, read again, with what was kept until then.
#[test]
fn a_clean_that_was_not_finished_says_so() {
    let mut h = Harness::at(State::CleanUnfinished);
    h.says("This couldn't be finished.");
    assert!(!h.said().contains("Nothing was changed"));
    assert!(h.button("Try again").is_none());
    assert_eq!(
        h.orders().last(),
        Some(&Order::Past),
        "the list is read again"
    );
    assert!(h.button("Run Cleaner").is_some() && h.button("Past cleans").is_some());
    h.says("Select a clean to undo it");
    h.click_text("Today, 10:42");
    h.click("Undo");
    assert!(h.orders().contains(&Order::Undo(vec![9])));
}

/// A result is undone or deleted only once the list of the earlier cleans has it.
#[test]
fn a_result_waits_for_the_list() {
    let mut h = Harness::at(State::Question);
    late(&h);
    h.click("Clean 412 files");
    h.answer(0);
    h.says("Reading the list of cleans...");
    assert!(h.off("Undo") && h.off("Delete for good now"));
    let order = h.demo.borrow_mut().waiting.remove(0).0;
    let failed = (order, News::Failed(Failed::InUse));
    h.demo.borrow_mut().waiting.push(failed);
    h.answer(0);
    h.says("Kept, so you can undo.");
    h.says("The list of cleans couldn't be read.");
    assert!(h.off("Undo") && !h.said().contains("Nothing was changed"));
    h.demo.borrow_mut().late = false;
    h.click("Past cleans");
    h.click("Back");
    h.click("Undo");
    assert!(h.orders().contains(&Order::Undo(vec![9])));
}

/// Deleting the files of the clean just done asks as everywhere, with its own numbers.
#[test]
fn a_result_asks_before_it_is_deleted() {
    let mut h = Harness::at(State::Result);
    let all = h.st.clean.last.as_ref().expect("a clean").all.files;
    let (title, button) = words::delete_question(files(all, 0), 1);
    h.click("Delete for good now");
    h.says(&title);
    h.press(Key::Enter);
    assert!(!h.orders().iter().any(|o| matches!(o, Order::Delete(_))));
    h.click(&button);
    assert!(h.orders().contains(&Order::Delete(vec![9])));
}

/// The files of an item that can't be read say so over the result, which is still there after.
#[test]
fn an_items_files_that_cannot_be_read_keep_the_result() {
    let mut h = Harness::at(State::Result);
    late(&h);
    h.st.clean.act(Act::Files(Of::Item(0), "An item".into()));
    let order = h.demo.borrow_mut().waiting.remove(0).0;
    let failed = (order, News::Failed(Failed::InUse));
    h.demo.borrow_mut().waiting.push(failed);
    h.answer(0);
    h.says("couldn't be read");
    assert!(!h.said().contains("Nothing was changed") && !h.st.clean.waits());
    // The result is under it: the list of cleans hasn't taken its place.
    assert_eq!(h.st.clean.view, View::Done);
    h.click("Back");
    h.says("Kept, so you can undo.");
}

/// The panel's own "Look again" and "Try again" are about what is ticked then, not about what was
/// ticked before: a box can be unticked in between.
#[test]
fn looking_again_takes_the_ticks_as_they_are() {
    for (state, again) in [
        (State::OnlyBackground, "Look again"),
        (State::Failed, "Try again"),
    ] {
        let mut h = Harness::fresh(state);
        h.click("Run Cleaner");
        let looked = |h: &Harness| h.demo.borrow().looked.last().expect("a look").clone();
        let before = looked(&h);
        let ticked = h.st.custom.rows(Tab::Windows).1.iter().position(|on| *on);
        let row = ticked.expect("a ticked box");
        h.st.custom.set(Tab::Windows, &[row], false);
        h.click(again);
        assert_eq!(looked(&h), before[1..], "{again}");
    }
}

/// Run Cleaner pressed before the Applications tab was open: the applications are found first, and what
/// is ticked of them is looked at too.
#[test]
fn run_cleaner_finds_the_applications_first() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join(r"Program Files\Delta")).unwrap();
    let mut h = Harness::fresh(State::Question);
    h.st.custom = crate::cleaning::state::tests::custom(tmp.path());
    h.click("Run Cleaner");
    // Only a hang reaches this.
    let until = std::time::Instant::now() + Duration::from_secs(60);
    while h.st.clean.question.is_none() {
        assert!(std::time::Instant::now() < until, "{:?}", h.st.clean.view);
        std::thread::sleep(Duration::from_millis(5));
        h.frame(vec![]);
    }
    let looked = h.demo.borrow().looked.clone();
    assert_eq!(looked.len(), 1, "one look");
    let last = looked[0].last().map(String::as_str);
    assert_eq!(last, Some("Utilities - Delta Logs"));
    assert!(looked[0].len() > 1, "the Windows tab's too");
}

/// While they are looked for it says so, everything else is off, and Cancel ends it: nothing is
/// looked at when they are there after all.
#[test]
fn waiting_for_the_applications_can_be_cancelled() {
    let looks = |h: &Harness| h.orders().iter().filter(|o| **o == Order::Look).count();
    let waiting = || {
        let mut h = Harness::fresh(State::Finding);
        h.st.custom = crate::cleaning::state::Custom::default();
        h.st.clean.show_state(State::Finding);
        h.settle();
        h.says("Looking for installed applications...");
        assert!(h.off("Run Cleaner") && h.button("Analyze").is_none());
        assert_eq!(looks(&h), 0);
        h
    };
    let mut h = waiting();
    h.click("Cancel");
    h.st.custom.found(Vec::new());
    h.settle();
    assert_eq!((looks(&h), &h.st.clean.view), (0, &View::Analyze));
    assert!(!h.orders().contains(&Order::Stop), "nothing was ordered");
    let mut h = waiting();
    h.st.custom.found(Vec::new());
    h.settle();
    assert_eq!(looks(&h), 1);
}

/// The search failed: what is ticked isn't known, so nothing is looked at, and it says why. Trying
/// again looks once they are there.
#[test]
fn without_the_applications_nothing_is_looked_at() {
    let mut h = Harness::fresh(State::Finding);
    h.st.custom.not_found();
    h.st.clean.show_state(State::Finding);
    h.settle();
    let said = h.said().replace('\n', " ");
    assert!(said.contains(words::APPS_UNKNOWN), "{said}");
    assert!(!h.orders().contains(&Order::Look));
    h.st.custom.found(Vec::new());
    h.click("Try again");
    assert!(h.orders().contains(&Order::Look));
}

/// While the page works, no box can be ticked, by the mouse or the keys: a clean is of what was asked
/// about. Before and after, they can.
#[test]
fn ticks_are_locked_while_it_works() {
    for state in [
        State::Finding,
        State::Checking,
        State::Cleaning,
        State::PuttingBack,
        State::Deleting,
        State::Past,
    ] {
        let mut h = Harness::fresh(state);
        if state == State::Finding {
            h.st.custom = crate::cleaning::state::Custom::default();
        }
        h.st.clean.show_state(state);
        h.settle();
        let ticks = |h: &Harness| h.st.custom.rows(Tab::Windows).1.to_vec();
        let (rows, on) = h.st.custom.rows(Tab::Windows);
        let row = rows.iter().zip(on).find_map(|(r, on)| match r {
            Row::Item { label, .. } if *on => Some(label.clone()),
            _ => None,
        });
        let name = row.expect("a ticked row");
        let before = ticks(&h);
        let drawn = h.drawn.iter().find(|d| d.text == name && d.pos.x < 326.0);
        let y = drawn.expect("the row").pos.y + 6.0;
        let works = h.st.clean.at_work();
        assert_eq!(works, state != State::Past, "{state:?}");
        h.click_at(pos2(super::super::CHECK_X + 6.0, y));
        assert_eq!(ticks(&h) == before, works, "{state:?}: the mouse");
        let before = ticks(&h);
        h.press(Key::Space);
        assert_eq!(ticks(&h) == before, works, "{state:?}: the keys");
    }
}

/// A clean of registry entries only: counted in the result, in the list and by its undo, and never
/// told as one of no files.
#[test]
fn a_registry_clean_is_told_as_one() {
    let mut h = Harness::at(State::Registry);
    h.click("Clean 18 entries");
    h.says("Cleaned: 18 registry entries, in");
    h.says("A small backup is kept, so you can undo.");
    h.click("Past cleans");
    h.click_text("Today, 10:42");
    h.says("Deleting takes the backup of 18 registry entries.");
    h.click("Back");
    h.click("Undo");
    h.says("Undone: 18 registry entries are back where they were.");
}

/// Each row of a result has the icon it has in the list on the left: its own, or its group's.
#[test]
fn a_results_rows_have_their_icons() {
    let h = Harness::at(State::Result);
    let (rows, _) = h.st.custom.rows(Tab::Windows);
    let mut seen = 0;
    let mut of_group = None;
    for row in rows {
        match row {
            Row::Group { icon, .. } => of_group = icon.as_ref(),
            Row::Item {
                group, label, icon, ..
            } => {
                let want = icon.as_ref().or(of_group);
                let name = format!("{group} - {label}");
                assert_eq!(h.st.custom.icon(&name), want, "{name}");
                seen += usize::from(want.is_some());
            }
        }
    }
    assert!(seen > 5, "{seen} rows with an icon");
    let of = h.st.clean.last.as_ref().expect("a clean");
    let shown = ItemRows {
        of,
        list: &h.st.custom,
    };
    let named = |name: &str| {
        of.items
            .iter()
            .position(|i| i.label == name)
            .expect("a row")
    };
    for name in [
        "System - Temporary Files",
        "Windows Explorer - Run (in Start Menu)",
        "Windows Explorer - Thumbnail Cache",
    ] {
        assert!(shown.icon(named(name)).is_some(), "{name}");
    }
    assert!(RESULT_COLS[0].icon);
}

/// An item's emptied folders have a column, so one that only lost folders doesn't show zeros alone.
#[test]
fn the_result_counts_folders() {
    let h = Harness::at(State::Result);
    let of = h.st.clean.last.as_ref().unwrap();
    let rows = ItemRows {
        of,
        list: &h.st.custom,
    };
    let temp = of.items.iter().position(|i| i.counts.folders == 4).unwrap();
    let col = RESULT_COLS
        .iter()
        .position(|c| c.title == "Folders")
        .unwrap();
    assert_eq!(rows.cell(temp, col), "4");
    assert!(matches!(rows.key(temp, col), SortKey::Num(n) if n == 4.0));
    assert!(rows.name(temp).contains("4 empty folders"));
}

/// "Delete them now" that couldn't delete two files: they can only be deleted, and the line counts
/// those two.
#[test]
fn a_clean_that_could_not_delete_all_offers_the_rest() {
    let mut h = Harness::at(State::DeletedPartly);
    h.says("Cleaned: 403 files, 4 empty folders and 18 registry entries");
    h.says("Not all of it could be deleted for good.");
    h.says("Deleting the 2 kept files frees about 1.0 MB.");
    let flat = h.said().replace('\n', " ");
    assert!(flat.contains(&words::only_deletable(files(2, 0))), "{flat}");
    assert!(h.off("Undo"), "the engine refuses it");
    h.click("Delete for good now");
    h.says("Delete 2 kept files for good?");
}

/// The clean ends just as Stop is pressed again: Analyze is in its place then, and isn't started by
/// that press. The result stays.
#[test]
fn a_late_press_of_stop_starts_no_analyze() {
    let mut h = Harness::at(State::Cleaning);
    let stop = h.button("Stop").and_then(|n| n.bounds()).expect("Stop");
    h.click("Stop");
    assert_eq!(h.st.clean.view, View::Done);
    let analyze = h.button("Analyze").and_then(|n| n.bounds());
    assert_eq!(analyze, Some(stop), "the same place");
    h.click_at_once("Analyze");
    assert_eq!(h.st.clean.view, View::Done);
    assert!(matches!(h.st.custom.run, Run::Idle));
    let tmp = tempfile::tempdir().unwrap();
    h.st.custom = crate::cleaning::state::tests::custom(tmp.path());
    h.read();
    h.click_at_once("Analyze");
    assert_eq!(h.st.clean.view, View::Analyze);
}

/// A new Analyze ends the last result: Back from Past cleans doesn't bring it up again.
#[test]
fn a_new_analyze_ends_the_last_result() {
    let mut h = Harness::at(State::Result);
    // Of a made-up account: this PC isn't looked at.
    let tmp = tempfile::tempdir().unwrap();
    h.st.custom = crate::cleaning::state::tests::custom(tmp.path());
    h.click("Analyze");
    h.st.clean.act(Act::Past);
    h.settle();
    h.says("Past cleans");
    h.st.clean.act(Act::Back);
    h.settle();
    assert_eq!(h.st.clean.view, View::Analyze);
}

/// What is off while something is under way says why.
#[test]
fn what_is_off_says_why() {
    for (state, why) in [
        (State::Checking, "Off while it checks."),
        (State::Cleaning, "Off while it cleans."),
        (State::PuttingBack, "Off while files are put back."),
        (State::Deleting, "Off while files are deleted."),
    ] {
        let h = Harness::at(state);
        assert!(h.off("Run Cleaner"), "{state:?}");
        h.says(why);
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

/// A screen reader presses by name, wherever something is. Under a question nothing of the page is to be
/// had: it is told as off, and a press that comes anyway changes nothing.
#[test]
fn a_reader_changes_nothing_under_the_question() {
    for state in [State::Question, State::DeleteKept] {
        let mut h = Harness::at(state);
        h.read();
        let boxed = |h: &Harness| h.nodes.iter().filter(|n| n.role() == Role::Dialog).count();
        assert_eq!(boxed(&h), 1);
        assert!(h.st.clean.holds_ticks());
        let mut names = vec!["Analyze", "Past cleans", "Run Cleaner"];
        if state == State::DeleteKept {
            names.extend(["Back", "Undo", "Delete for good now"]);
        }
        for name in names {
            let n = h.nodes.iter().find(|n| n.label() == Some(name));
            assert!(n.is_some_and(|n| n.is_disabled()), "{state:?}: {name}");
        }
        // And all else that takes a press: the tabs, the lists, each row and its tick.
        let inside = h.boxed();
        let takes = |i: &usize| {
            let n = &h.nodes[*i];
            !inside.contains(i) && n.supports_action(egui::accesskit::Action::Click)
        };
        let behind: Vec<_> = (0..h.nodes.len())
            .filter(takes)
            .map(|i| (h.ids[i], h.nodes[i].is_disabled(), i))
            .collect();
        assert!(behind.len() > 10, "{}", behind.len());
        let was = |h: &Harness| {
            let ticks = [Tab::Windows, Tab::Applications].map(|t| h.st.custom.rows(t).1.to_vec());
            let list = h.st.custom_lists.each_ref().map(|l| format!("{:?}", l.sel));
            let view = format!("{:?}", h.st.clean.view);
            (ticks, list, view, h.st.custom_tab, h.orders().len())
        };
        let before = was(&h);
        for (id, off, i) in behind {
            let node = format!("{state:?}: {:?}", h.nodes[i].label());
            assert!(off, "{node}");
            h.frame(vec![Harness::ask(id)]);
            h.settle();
            assert_eq!(was(&h), before, "{node}");
            assert!(matches!(h.st.custom.run, Run::Idle), "{node}");
            assert_eq!(boxed(&h), 1, "{node}");
        }
        // The box's own answers.
        h.frame(h.asks_box("Cancel"));
        h.settle();
        assert_eq!(boxed(&h), 0);
        assert!(h.button("Analyze").is_some());
        let (name, view) = (
            if state == State::Question {
                "Past cleans"
            } else {
                "Back"
            },
            was(&h).2,
        );
        h.frame(h.asks(&[name]));
        h.settle();
        assert_ne!(was(&h).2, view, "the page takes presses again");
    }
}

/// The keys of a page's list are its own only while nothing is asked over it: Ctrl+A, which it takes before
/// it was clicked, and those it moves by.
#[test]
fn the_keys_change_no_list_under_a_question() {
    for state in [State::Question, State::DeleteKept] {
        let mut h = Harness::at(state);
        h.read();
        let was = |h: &Harness| {
            let list = h.st.custom_lists.each_ref().map(|l| format!("{:?}", l.sel));
            (list, format!("{:?}", h.st.clean.past_table.list.sel))
        };
        let before = was(&h);
        let all = (Key::A, Modifiers::COMMAND);
        let moves = [Key::ArrowDown, Key::ArrowUp, Key::End, Key::Home];
        let moves = moves.map(|k| [(k, Modifiers::NONE), (k, Modifiers::SHIFT)]);
        for (key, held) in [all].into_iter().chain(moves.into_iter().flatten()) {
            h.press_with(key, held);
            assert_eq!(was(&h), before, "{state:?}: {held:?} {key:?}");
        }
        h.click("Cancel");
        assert_eq!(was(&h), before);
        h.press_with(all.0, all.1);
        assert_ne!(was(&h), before, "{state:?}: the page has its keys again");
    }
}

/// A press that a reader made while the question was still there never lands on the page: not with the
/// answer, nor before the reader was told that the box is gone.
#[test]
fn a_press_as_the_question_closes_lands_on_nothing() {
    let past = |h: &Harness| matches!(h.st.clean.view, View::Past { .. });
    for together in [true, false] {
        let mut h = Harness::at(State::DeleteKept);
        h.read();
        let (mut answer, back) = (h.asks_box("Cancel"), h.asks(&["Back"]));
        if together {
            answer.extend(back);
            h.frame(answer);
        } else {
            h.frame(answer);
            h.frame(back);
        }
        assert!(h.st.clean.confirm.is_none());
        assert!(past(&h), "together: {together}");
        // Told that it is gone, a press is one again.
        h.settle();
        h.frame(h.asks(&["Back"]));
        assert!(!past(&h));
    }
}

/// Two presses in one frame, the first of which opens a question: the second changes nothing under it.
#[test]
fn the_press_that_opens_a_question_is_the_last_one() {
    let mut h = Harness::at(State::Selected);
    h.frame(h.asks(&["Delete for good now", "Analyze"]));
    assert!(h.st.clean.confirm.is_some());
    assert!(matches!(h.st.clean.view, View::Past { .. }));
    assert!(matches!(h.st.custom.run, Run::Idle));
}

/// "Look again" in the question looks at what the question is about.
#[test]
fn the_questions_look_again_is_about_the_same_ticks() {
    let mut h = Harness::fresh(State::Question);
    h.click("Run Cleaner");
    let looked = |h: &Harness| h.demo.borrow().looked.last().expect("a look").clone();
    let before = looked(&h);
    let ticked = h.st.custom.rows(Tab::Windows).1.iter().position(|on| *on);
    let row = ticked.expect("a ticked box");
    h.st.custom.set(Tab::Windows, &[row], false);
    h.click("Look again");
    assert_eq!(h.demo.borrow().looked.len(), 2);
    assert_eq!(looked(&h), before);
}
