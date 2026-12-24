//! The question, run frame by frame on Custom Clean's page with the stand-in for the engine.

use egui::accesskit::{Node, NodeId};
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput, Vec2};

use super::super::{Clean, custom};
use super::*;
use crate::cleaning::clean::demo::{Demo, State};
use crate::cleaning::clean::{Cleaner, CutFile, News, Of, Progress};
use crate::cleaning::task::Selected;
use crate::pages::PageState;
use crate::text::Seen;

/// The window's client area as it opens.
const WINDOW: Vec2 = vec2(1008.0, 751.0);

/// The stand-in, and how often it was asked to look.
struct Counting {
    demo: Demo,
    looks: std::rc::Rc<std::cell::Cell<usize>>,
}

impl Cleaner for Counting {
    fn look(&mut self, order: u64, items: Vec<Selected>) {
        self.looks.set(self.looks.get() + 1);
        self.demo.look(order, items);
    }

    fn news(&mut self) -> Option<(u64, News)> {
        self.demo.news()
    }

    fn clean(&mut self, order: u64, look: u64, how: How) {
        self.demo.clean(order, look, how);
    }

    fn stop(&mut self, order: u64) {
        self.demo.stop(order);
    }

    fn undo(&mut self, order: u64, cleans: Vec<u64>) {
        self.demo.undo(order, cleans);
    }

    fn put_back_anyway(&mut self, order: u64, files: Vec<CutFile>) {
        self.demo.put_back_anyway(order, files);
    }

    fn delete_for_good(&mut self, order: u64, cleans: Vec<u64>) {
        self.demo.delete_for_good(order, cleans);
    }

    fn ask_past(&mut self, order: u64) {
        self.demo.ask_past(order);
    }

    fn ask_files(&mut self, order: u64, of: Of) {
        self.demo.ask_files(order, of);
    }

    fn progress(&self) -> Option<Progress> {
        self.demo.progress()
    }
}

struct Harness {
    ctx: Context,
    st: PageState,
    size: Vec2,
    looks: std::rc::Rc<std::cell::Cell<usize>>,
    nodes: Vec<(NodeId, Node)>,
    focus: Option<NodeId>,
    drawn: Vec<Seen>,
}

impl Harness {
    fn new(state: State) -> Harness {
        Harness::sized(state, WINDOW)
    }

    fn sized(state: State, size: Vec2) -> Harness {
        Harness::that(state, size, matches!(state, State::DeleteNow | State::Long))
    }

    /// `deletes`: with deleting for good.
    fn that(state: State, size: Vec2, deletes: bool) -> Harness {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let looks = std::rc::Rc::default();
        let cleaner = Counting {
            demo: Demo::new(state),
            looks: std::rc::Rc::clone(&looks),
        };
        let mut st = PageState {
            custom_started: true,
            ..PageState::default()
        };
        st.clean = Clean::with(Box::new(cleaner)).offering(deletes);
        // The applications are found, and none is there: this PC isn't searched.
        st.custom.found(Vec::new());
        st.clean.look(Vec::new());
        let mut h = Harness {
            ctx,
            st,
            size,
            looks,
            nodes: Vec::new(),
            focus: None,
            drawn: Vec::new(),
        };
        h.frame(vec![]);
        h.frame(vec![]);
        h
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.frame_at(None, events);
    }

    /// As long as a person takes to read what is new: the question takes no click before.
    fn read(&mut self) {
        let now = self.ctx.input(|i| i.time);
        self.frame_at(Some(now + 1.0), vec![]);
        self.frame(vec![]);
    }

    fn frame_at(&mut self, time: Option<f64>, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time,
            events,
            ..Default::default()
        };
        text::take_drawn();
        let (st, size) = (&mut self.st, self.size);
        let mut out = self.ctx.run_ui(input, |ui| {
            let r = Rect::from_min_max(pos2(106.0, 60.0), pos2(size.x, size.y - 42.0));
            custom(ui, r, st);
        });
        out.textures_delta.clear();
        self.drawn = text::take_drawn();
        if let Some(u) = out.platform_output.accesskit_update {
            self.focus = Some(u.focus);
            self.nodes = u.nodes;
        }
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers,
            }]);
        }
        self.frame(vec![]);
    }

    fn press(&mut self, key: Key) {
        self.key(key, Modifiers::NONE);
    }

    fn click(&mut self, pos: Pos2) {
        self.read();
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
        self.frame(vec![]);
    }

    /// The box's node, with everything in it.
    fn dialog(&self) -> Option<&Node> {
        let mut all = self.nodes.iter();
        all.find(|(_, n)| n.role() == Role::Dialog).map(|(_, n)| n)
    }

    fn node(&self, name: &str) -> &Node {
        let mut all = self.nodes.iter().filter(|(_, n)| n.label() == Some(name));
        let found = all.next().unwrap_or_else(|| panic!("no {name:?}"));
        assert!(all.next().is_none(), "two {name:?}");
        &found.1
    }

    fn click_on(&mut self, name: &str) {
        let b = self.node(name).bounds().expect("its place");
        let at = pos2((b.x0 + b.x1) as f32 / 2.0, (b.y0 + b.y1) as f32 / 2.0);
        self.click(at);
    }

    /// What has the keys, by its name.
    fn keys_on(&self) -> String {
        let id = self.focus.expect("a focus");
        let node = self.nodes.iter().find(|(i, _)| *i == id);
        let node = &node.expect("the focused node").1;
        node.label().unwrap_or_default().to_string()
    }

    fn said(&self) -> String {
        let said: Vec<&str> = self.drawn.iter().map(|d| d.text.as_str()).collect();
        said.join("\n")
    }

    fn open(&self) -> bool {
        assert_eq!(self.st.clean.question.is_some(), self.dialog().is_some());
        self.st.clean.question.is_some()
    }
}

/// The page people get has nobody who cleans: Run Cleaner is off, and a click on it does nothing.
#[test]
fn run_cleaner_is_off_without_a_cleaner() {
    let mut h = Harness::new(State::Question);
    h.press(Key::Escape);
    h.st.clean = Clean::default();
    h.frame(vec![]);
    assert!(h.said().contains("Run Cleaner isn't available yet."));
    // The button's middle.
    h.click(pos2(937.0, 680.0));
    assert!(!h.open());
    assert_eq!(h.looks.get(), 1);
}

/// With one who can, a click looks first and then asks: nothing is cleaned without the answer.
#[test]
fn run_cleaner_looks_and_asks() {
    let mut h = Harness::new(State::Question);
    h.press(Key::Escape);
    assert!(!h.open());
    assert!(!h.said().contains("isn't available"));
    h.click(pos2(937.0, 680.0));
    assert_eq!(h.looks.get(), 2);
    assert!(h.open());
}

#[test]
fn the_box_says_what_goes_and_what_stays() {
    let h = Harness::new(State::Question);
    let said = h.said();
    for line in [
        "Clean 412 files, about 2.1 GB?",
        KEEP,
        "Look again",
        "34 files need administrator rights. That isn't possible yet.",
        "Clean 412 files",
        "Cancel",
    ] {
        assert!(said.lines().any(|l| l == line), "{line:?} not in:\n{said}");
    }
    // Broken over two lines.
    let firefox = "Firefox is open: its files will be left (23 files, 90 MB). Close it to clean \
                   them too.";
    assert!(said.replace('\n', " ").contains(firefox), "{said}");
    // One thing can be done with the files: nothing to choose, and no "then" to wait for.
    assert!(!said.contains("until then"), "{said}");
    assert!(!said.contains(DELETE));
}

/// One file is "it", in the answers too.
#[test]
fn one_file_is_it() {
    let mut h = Harness::new(State::One);
    let said = h.said();
    assert!(
        said.lines().any(|l| l == "Keep it, so you can undo."),
        "{said}"
    );
    assert!(!said.contains("them"), "{said}");
    let q = h.st.clean.question.as_mut().expect("the question");
    q.deletes = true;
    let answers: Vec<_> = q.parts().into_iter().filter_map(|p| p.answer).collect();
    let words: Vec<_> = answers.iter().map(|(_, words)| *words).collect();
    assert_eq!(words, ["Keep it, so you can undo.", "Delete it now."]);
}

/// A program that is open keeps its files, so nothing of it is lost: in every state the box can
/// have, with every line opened. Closed and looked at again, its losses are named.
#[test]
fn an_open_program_is_never_under_you_lose() {
    let mut seen = 0;
    for (name, state) in State::ALL {
        let h = Harness::new(state);
        let Some(q) = &h.st.clean.question else {
            continue;
        };
        for program in &q.looked.open {
            seen += 1;
            let lost = q.looked.loses.iter().find(|l| l.contains(&program.name));
            assert_eq!(lost, None, "{name}: {} is open", program.name);
        }
    }
    assert!(seen >= 3, "no open program in any state");
    let mut h = Harness::new(State::Question);
    h.click_on("Look again");
    let said = h.said();
    assert!(
        said.contains("Firefox saved passwords, Firefox session"),
        "{said}"
    );
}

/// Enter does nothing until the keys are on a button: the box has them, or the safe answer.
#[test]
fn enter_cleans_nothing_at_first() {
    for state in [State::Question, State::DeleteNow, State::Registry] {
        let mut h = Harness::new(state);
        h.press(Key::Enter);
        h.press(Key::Space);
        assert!(h.open(), "{state:?}");
        assert_eq!(h.st.clean.question.as_ref().unwrap().how, How::Keep);
    }
}

#[test]
fn escape_cancel_and_the_cross_cancel() {
    let ways: [fn(&mut Harness); 3] = [
        |h| h.press(Key::Escape),
        |h| h.click_on("Cancel"),
        |h| h.click_on("Close"),
    ];
    for (n, way) in ways.iter().enumerate() {
        let mut h = Harness::new(State::Question);
        way(&mut h);
        assert!(!h.open(), "way {n}");
        assert_eq!(h.looks.get(), 1);
    }
}

/// Tab goes through the box and round again, never to the page behind it.
#[test]
fn tab_stays_in_the_box() {
    let mut h = Harness::new(State::DeleteNow);
    assert_eq!(h.keys_on(), KEEP);
    let mut round = Vec::new();
    for _ in 0..6 {
        h.press(Key::Tab);
        round.push(h.keys_on());
    }
    let want = ["Look again", "Clean 412 files", "Cancel"];
    assert_eq!(round[..3], want);
    let inside = |s: &str| {
        want.contains(&s)
            || s == KEEP
            || s == "Show the files"
            || s.starts_with("Clean 412 files, about")
    };
    assert!(round.iter().all(|s| inside(s)), "{round:?}");
    assert!(round[3..].contains(&KEEP.to_string()), "{round:?}");
}

/// The answers are one stop; the arrows change the answer.
#[test]
fn the_arrows_choose_the_answer() {
    let mut h = Harness::new(State::DeleteNow);
    h.press(Key::ArrowDown);
    assert_eq!(h.keys_on(), DELETE);
    assert_eq!(h.node(DELETE).toggled(), Some(Toggled::True));
    assert_eq!(h.node(KEEP).toggled(), Some(Toggled::False));
    h.press(Key::ArrowUp);
    assert_eq!(h.keys_on(), KEEP);
    assert_eq!(h.node(KEEP).toggled(), Some(Toggled::True));
}

/// Keeping is chosen first in every question, whatever was answered before, and nothing offers to
/// change that.
#[test]
fn keeping_is_always_chosen_first() {
    let mut h = Harness::new(State::DeleteNow);
    assert!(!h.said().contains("Remember"));
    h.click_on(DELETE);
    h.click_on("Delete 412 files");
    assert!(!h.open());
    h.click(pos2(937.0, 680.0));
    assert!(h.open(), "the question comes every time");
    assert_eq!(h.st.clean.question.as_ref().unwrap().how, How::Keep);
}

/// "Delete them now" keeps nothing: chosen, the title, the button and every line say so, of the
/// registry entries too. The other answer keeps a backup and says that.
#[test]
fn deleting_now_promises_no_backup() {
    let mut h = Harness::new(State::DeleteNow);
    let flat = |h: &Harness| h.said().replace('\n', " ");
    assert!(flat(&h).contains("18 registry entries. A small backup is kept, so you can undo"));
    h.click_on(DELETE);
    assert!(
        flat(&h).contains("18 registry entries too; no backup stays."),
        "{}",
        h.said()
    );
    assert!(!flat(&h).contains("A small backup"), "{}", h.said());
    assert!(flat(&h).contains("Delete 412 files, about 2.1 GB?"));
    assert_eq!(h.node("Delete 412 files").role(), Role::Button);
    h.click_on(KEEP);
    assert_eq!(h.node("Clean 412 files").role(), Role::Button);
}

/// What is lost is named whole, never counted: on the screen and to a reader.
#[test]
fn every_loss_has_its_name() {
    for state in [State::Question, State::DeleteNow, State::Long] {
        let h = Harness::new(state);
        let q = h.st.clean.question.as_ref().expect("the question");
        let all = q.looked.loses.join(", ");
        assert!(h.said().replace('\n', " ").contains(&all), "{state:?}");
        assert!(q.description().contains(&all), "{state:?}");
    }
}

/// Everything that goes is named with its number and size, also what costs the person nothing, and
/// the numbers add up to the title's.
#[test]
fn everything_that_goes_is_named() {
    for state in [State::Question, State::DeleteNow, State::Long] {
        let h = Harness::new(state);
        let q = h.st.clean.question.as_ref().expect("the question");
        let said = h.said().replace('\n', " ");
        for g in &q.looked.goes {
            assert!(said.contains(&g.label), "{state:?}: {}", g.label);
        }
        let all: u64 = q.looked.goes.iter().map(|g| g.what.files).sum();
        assert_eq!(all, q.looked.all.files, "{state:?}");
    }
    let h = Harness::new(State::Question);
    let nodes: Vec<&str> = h.nodes.iter().filter_map(|(_, n)| n.value()).collect();
    for line in [
        "Goes System - Temporary Files: 356 files and 4 empty folders, 2.0 GB.",
        "Goes Google Chrome - Session: 4 files, 20 MB.",
    ] {
        assert!(nodes.contains(&line), "{line:?} not in {nodes:#?}");
    }
}

/// Each answer's words have a node of their own: a description alone reaches no reader on
/// Windows 7 and 8.1.
#[test]
fn an_answers_words_have_their_own_node() {
    let h = Harness::new(State::DeleteNow);
    for part in [
        "The space is freed only when",
        "The space is freed at once.",
    ] {
        // A paragraph's text is its node's value.
        let mut said = h.nodes.iter().filter_map(|(_, n)| n.value());
        assert!(said.any(|l| l.starts_with(part)), "{part:?} has no node");
    }
}

/// A look that ended early says so: the number isn't all there is.
#[test]
fn an_early_end_of_the_look_is_told() {
    let mut h = Harness::new(State::Question);
    assert!(!h.said().contains("Not everything"));
    h.st.clean.question.as_mut().unwrap().looked.partial = true;
    h.frame(vec![]);
    assert!(h.said().replace('\n', " ").contains(words::MORE));
    h.press(Key::Escape);
    h.st.clean.looked(
        9,
        Looked {
            partial: true,
            ..Looked::default()
        },
    );
    h.frame(vec![]);
    let said = h.said();
    assert!(said.contains(words::NOTHING_YET), "{said}");
    assert!(!said.contains("Nothing to clean"), "{said}");
    assert!(said.contains("Look again"));
}

/// Looked at again, there may be more to lose than was asked about: "Delete them now" has to be chosen
/// anew.
#[test]
fn looking_again_chooses_keeping_again() {
    let mut h = Harness::new(State::DeleteNow);
    h.st.clean.question.as_mut().unwrap().choose_delete();
    h.frame(vec![]);
    assert!(h.said().contains("Delete 412 files, about"));
    h.click_on("Look again");
    h.frame(vec![]);
    let said = h.said();
    assert!(said.contains("Clean 435 files, about"), "{said}");
    assert_eq!(h.st.clean.question.as_ref().unwrap().how, How::Keep);
}

/// Files that no item listed are in the number: the question says how many, and why.
#[test]
fn side_files_of_a_database_are_told() {
    let mut h = Harness::new(State::Question);
    h.st.clean.question.as_mut().unwrap().looked.added = 1;
    h.frame(vec![]);
    let said = h.said().replace('\n', " ");
    assert!(said.contains(&words::added(1)), "{said}");
    let h = Harness::new(State::One);
    assert!(!h.said().contains("database"));
}

/// This version leaves databases whole: the question and the result say once how much stays for that,
/// and none of it is in the number.
#[test]
fn files_of_databases_stay_and_are_told() {
    let h = Harness::new(State::Question);
    let line = words::databases((24, 90 << 20)).unwrap();
    assert!(h.said().replace('\n', " ").contains(&line), "{}", h.said());
    assert!(h.said().contains("Clean 412 files, about 2.1 GB?"));
    assert!(h.dialog().unwrap().description().unwrap().contains(&line));
}

/// Look again only looks: one order more, the box stays, and its numbers are the new ones.
#[test]
fn look_again_only_looks() {
    let mut h = Harness::new(State::Question);
    h.click_on("Look again");
    assert_eq!(h.looks.get(), 2);
    assert!(h.open());
    let said = h.said();
    assert!(said.contains("Clean 435 files, about 2.2 GB?"), "{said}");
    assert!(!said.contains("Firefox is open"), "{said}");
    // Its button is gone: the keys are on the box, which has the new number.
    assert_eq!(h.keys_on(), "Clean 435 files, about 2.2 GB?");
}

/// While it looks again the old number can't be cleaned.
#[test]
fn the_old_number_cannot_be_cleaned_while_it_looks() {
    let mut h = Harness::new(State::Question);
    h.st.clean.question.as_mut().unwrap().looking = true;
    h.frame(vec![]);
    h.click_on("Clean 412 files");
    assert!(h.open());
}

/// Nor can its files be read: they are the old look's.
#[test]
fn the_old_files_cannot_be_read_while_it_looks() {
    let mut h = Harness::new(State::Question);
    let q = h.st.clean.question.as_mut().unwrap();
    q.looking = true;
    assert_eq!(q.act(Does::Files), None);
    q.looking = false;
    assert_eq!(q.act(Does::Files), Some(Answer::Files));
}

#[test]
fn every_reason_can_be_seen() {
    let mut h = Harness::new(State::Long);
    let texts = |h: &Harness| h.st.clean.question.as_ref().unwrap().description();
    assert!(!texts(&h).contains("on another drive"));
    h.st.clean.question.as_mut().unwrap().act(Does::Reasons);
    assert!(texts(&h).contains("1 file is on another drive and can't be kept."));
}

/// A reader is told the question as the box's name and all it says as its description.
#[test]
fn a_reader_has_the_whole_question() {
    let h = Harness::new(State::DeleteNow);
    let d = h.dialog().expect("the box");
    assert_eq!(d.label(), Some("Clean 412 files, about 2.1 GB?"));
    assert!(d.is_modal());
    let all = d.description().expect("a description");
    for part in [
        "The space is freed only when they are deleted for good.",
        "You lose: Chrome session, Sample Editor recent files, Edge session, Sample Player history, \
         Recent documents, Run dialog history",
        "Goes: 7 items, listed below.",
        "Stays: Firefox is open: its files will be left (23 files, 90 MB). Close it to clean them too.",
        "Also: 18 registry entries.",
        "Mister Cleaner can't undo this.",
    ] {
        assert!(all.contains(part), "{part:?} not in:\n{all}");
    }
}

/// In the smallest window at 125 % on a 1024 x 768 screen, with the longest question, the buttons
/// and the number are in the window, no line leaves the box, and the keys bring what they are on
/// into view.
#[test]
fn a_long_question_fits_a_small_window() {
    let size = vec2(819.0, 560.0);
    let mut h = Harness::sized(State::Long, size);
    h.st.clean.question.as_mut().unwrap().act(Does::Reasons);
    h.frame(vec![]);
    let bounds = |h: &Harness, name: &str| {
        let b = h.node(name).bounds().expect("its place");
        Rect::from_min_max(
            pos2(b.x0 as f32, b.y0 as f32),
            pos2(b.x1 as f32, b.y1 as f32),
        )
    };
    let window = Rect::from_min_size(Pos2::ZERO, size);
    let r = bounds(&h, "Clean 200,000 files, about 512 GB?");
    assert!(window.contains_rect(r), "{r:?}");
    for b in ["Clean 200,000 files", "Cancel"] {
        assert!(r.contains_rect(bounds(&h, b)), "{b}");
    }
    let drawn = h.drawn.clone();
    let mut out = h.ctx.run_ui(RawInput::default(), |ui| {
        let start = drawn
            .iter()
            .position(|d| d.text.starts_with("Clean 200,000"));
        for d in &drawn[start.expect("the question")..] {
            let right = d.pos.x + text::width(ui, &d.text, d.style);
            assert!(right <= r.max.x - 4.0, "{d:?} ends at {right}");
        }
    });
    out.textures_delta.clear();
    // The last thing in the words that takes the keys: scrolled away at first.
    const LAST: &str = "Look again";
    let mut stops = 0;
    while h.keys_on() != LAST {
        h.press(Key::Tab);
        stops += 1;
        assert!(stops < 12, "never on {LAST:?}");
    }
    h.frame(vec![]);
    h.frame(vec![]);
    let b = bounds(&h, LAST);
    assert!(
        b.max.y <= r.max.y - 4.0 && b.min.y >= r.min.y,
        "{b:?} in {r:?}"
    );
}

#[test]
fn nothing_to_clean_asks_nothing_and_says_why() {
    let h = Harness::new(State::Nothing);
    assert!(!h.open());
    let said = h.said().replace('\n', " ");
    assert!(
        said.contains("Nothing to clean. 9 files stay: 6 too recent, 3 read-only."),
        "{said}"
    );
}

/// Registry entries only: nothing is said about space or files.
#[test]
fn registry_entries_have_their_own_words() {
    let h = Harness::new(State::Registry);
    let said = h.said();
    assert!(said.contains("Clean 18 registry entries?"), "{said}");
    assert!(!said.contains("space") && !said.contains(KEEP), "{said}");
}

/// More files than can be kept at once: title and button have the number that goes now, and the
/// rest is told. With no room at all, nothing is asked and the page says what to do.
#[test]
fn files_that_do_not_fit_are_told_before() {
    let h = Harness::new(State::TooMany);
    let said = h.said();
    for line in [
        "Clean 38,000 files, about 6.1 GB?",
        "Clean 38,000 files",
        "38,000 of 63,120 files now, the rest in the next clean.",
    ] {
        assert!(said.lines().any(|l| l == line), "{line:?} not in:\n{said}");
    }
    let h = Harness::new(State::Full);
    assert!(!h.open());
    let said = h.said().replace('\n', " ");
    let want = "no more files fit. Earlier cleans take up 50,000 places.";
    assert!(said.contains(want), "{said}");
}
