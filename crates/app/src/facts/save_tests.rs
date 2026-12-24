//! Saving a page or a section as text, through the page as a person has it: its buttons, its menu
//! and the box, with made-up answers in place of Windows' box.

use std::cell::RefCell;
use std::sync::mpsc::{Receiver, channel};

use egui::accesskit::{Node, Role, Toggled};
use egui::{Key, Modifiers, Pos2, vec2};
use mcl_sysinfo::{Page, Row, Section, copy};

use super::save::{Outcome, Saving};
use super::sort_tests::Harness;

const SECRET: &str = "SER-4711";

thread_local! {
    /// The name and the content each asked place was asked for.
    static ASKED: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
    /// What comes back next; none: no answer yet.
    static ANSWER: RefCell<Option<Outcome>> = const { RefCell::new(None) };
}

fn made_up(_: &egui::Context, name: String, bytes: Vec<u8>) -> Receiver<Outcome> {
    let text = String::from_utf8(bytes).expect("UTF-8");
    ASKED.with(|a| a.borrow_mut().push((name, text)));
    let (tell, answer) = channel();
    if let Some(outcome) = ANSWER.with(|a| a.borrow_mut().take()) {
        tell.send(outcome).expect("the view waits");
    } else {
        // An answer that is still to come: its sender lives on.
        std::mem::forget(tell);
    }
    answer
}

fn answers(outcome: Outcome) {
    ANSWER.with(|a| *a.borrow_mut() = Some(outcome));
}

fn asked() -> Vec<(String, String)> {
    ASKED.with(|a| a.borrow_mut().drain(..).collect())
}

fn page(speed: &str) -> Page {
    Page {
        id: "ram".into(),
        title: "RAM".into(),
        note: None,
        sections: vec![
            Section::new("Memory").row(Row::new("Speed", speed)),
            Section::new("Modules").row(Row::new("Serial number", SECRET).private()),
        ],
    }
}

fn harness() -> Harness {
    let mut h = Harness::new(page("3200 MT/s"));
    h.view.saving = Saving::asking(made_up);
    h
}

/// The one node of this role whose name or words start so.
fn find(h: &Harness, role: Role, name: &str) -> Option<Node> {
    let starts = |n: &Node| {
        n.label()
            .or(n.value())
            .is_some_and(|said| said.starts_with(name))
    };
    h.role(role).into_iter().map(|(_, n)| n).find(starts)
}

fn center(n: &Node) -> Pos2 {
    let b = n.bounds().expect("its place");
    Pos2::new(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32)
}

fn press(h: &mut Harness, role: Role, name: &str) {
    let at = find(h, role, name).unwrap_or_else(|| panic!("no {name}"));
    h.click(center(&at));
    h.frame(vec![]);
}

fn is_open(h: &Harness) -> bool {
    !h.role(Role::Dialog).is_empty()
}

fn as_file(text: &str) -> String {
    format!("\u{FEFF}{}\r\n", text.replace('\n', "\r\n"))
}

/// The button opens the box, which hides the identifying details unless told otherwise; the file
/// is the page's copy, and nobody is asked for a place before the box was answered.
#[test]
fn the_page_is_saved_with_its_details_hidden() {
    let mut h = harness();
    press(&mut h, Role::Button, "Save...");
    assert!(is_open(&h));
    assert!(asked().is_empty(), "asked for a place already");
    let hide = find(&h, Role::CheckBox, "Hide identifying details").expect("the check box");
    assert_eq!(hide.toggled(), Some(Toggled::True));
    assert!(find(&h, Role::Label, "1 detail that identifies").is_some());
    answers(Outcome::Saved);
    press(&mut h, Role::Button, "Save as...");
    let hidden = as_file(&copy::page_text(&page("3200 MT/s"), true));
    assert_eq!(asked(), [("System Info - RAM.txt".into(), hidden)]);
    assert!(!is_open(&h));
    assert_eq!(h.view.flash.as_ref().map(|f| f.0.as_str()), Some("Saved"));
}

/// Unticked in the box, the details are in the file, and the page's own switch says so too.
#[test]
fn the_details_are_saved_when_the_person_says_so() {
    let mut h = harness();
    press(&mut h, Role::Button, "Save...");
    untick(&mut h);
    press(&mut h, Role::Button, "Save as...");
    let all = asked();
    assert!(all[0].1.contains(SECRET), "{}", all[0].1);
}

/// Unticks "Hide identifying details" in the open box: the page's own is behind it.
fn untick(h: &mut Harness) {
    let boxes = h.role(Role::CheckBox);
    let own = boxes
        .iter()
        .find(|(_, n)| n.label() == Some("Hide identifying details"))
        .map(|(_, n)| center(n))
        .expect("the box's check box");
    h.click(own);
    h.frame(vec![]);
    assert!(!h.view.hide_private);
}

/// Unticked, and then left, in the box or in Windows' one, or after a failure: the page's own
/// switch is as it was, so the next copy hides the details.
#[test]
fn a_cancelled_box_puts_the_switch_back() {
    let mut h = harness();
    press(&mut h, Role::Button, "Save...");
    untick(&mut h);
    h.key(Key::Escape, Modifiers::NONE);
    h.frame(vec![]);
    assert!(!is_open(&h) && h.view.hide_private, "left in the box");

    press(&mut h, Role::Button, "Save...");
    untick(&mut h);
    answers(Outcome::Cancelled);
    press(&mut h, Role::Button, "Save as...");
    h.frame(vec![]);
    assert!(!is_open(&h) && h.view.hide_private, "left in Windows' box");

    press(&mut h, Role::Button, "Save...");
    untick(&mut h);
    answers(Outcome::Failed("the disk is full.".into()));
    press(&mut h, Role::Button, "Save as...");
    h.frame(vec![]);
    assert!(
        is_open(&h) && !h.view.hide_private,
        "the choice stays for the next try"
    );
    h.key(Key::Escape, Modifiers::NONE);
    h.frame(vec![]);
    assert!(!is_open(&h) && h.view.hide_private, "left after a failure");
    asked();
}

/// The thread that saves stopped on an error of its own: the box doesn't say that nothing was
/// saved, which nobody knows.
#[test]
fn an_error_of_our_own_claims_nothing_about_the_file() {
    let mut h = harness();
    h.view.saving = Saving::asking(|_, _, _| channel().1);
    press(&mut h, Role::Button, "Save...");
    press(&mut h, Role::Button, "Save as...");
    h.frame(vec![]);
    assert!(is_open(&h));
    assert!(find(&h, Role::Label, "Mister Cleaner had an error").is_some());
    assert!(find(&h, Role::Label, "Nothing was saved").is_none());
    assert!(h.view.flash.is_none());
}

/// The file has the values the page had when the box opened, not those a second later.
#[test]
fn the_values_are_those_of_the_moment() {
    let mut h = harness();
    press(&mut h, Role::Button, "Save...");
    h.page = page("4800 MT/s");
    h.frame(vec![]);
    press(&mut h, Role::Button, "Save as...");
    let all = asked();
    assert!(all[0].1.contains("3200") && !all[0].1.contains("4800"));
}

/// A file that couldn't be written: the box is there again and says why, and can be left.
#[test]
fn a_failure_opens_the_box_again_with_its_reason() {
    let mut h = harness();
    press(&mut h, Role::Button, "Save...");
    answers(Outcome::Failed("the disk is full.".into()));
    press(&mut h, Role::Button, "Save as...");
    h.frame(vec![]);
    assert!(is_open(&h));
    assert!(find(&h, Role::Label, "Nothing was saved: the disk is full.").is_some());
    assert!(h.view.flash.is_none());
    h.key(Key::Escape, Modifiers::NONE);
    h.frame(vec![]);
    assert!(!is_open(&h));
    assert_eq!(asked().len(), 1);
}

/// No place chosen: nothing is said, and the page can be saved again. While Windows' box is
/// open, no second one opens.
#[test]
fn only_one_place_is_asked_for_at_a_time() {
    let mut h = harness();
    press(&mut h, Role::Button, "Save...");
    press(&mut h, Role::Button, "Save as...");
    assert!(h.view.saving.busy());
    h.key(Key::S, Modifiers::COMMAND);
    h.frame(vec![]);
    assert!(!is_open(&h), "a second box");
    assert_eq!(asked().len(), 1);

    let mut h = harness();
    press(&mut h, Role::Button, "Save...");
    answers(Outcome::Cancelled);
    press(&mut h, Role::Button, "Save as...");
    h.frame(vec![]);
    assert!(!h.view.saving.busy() && h.view.flash.is_none());
    h.key(Key::S, Modifiers::COMMAND);
    h.frame(vec![]);
    assert!(is_open(&h));
    asked();
}

/// The menu saves the section it was opened on, alone.
#[test]
fn a_section_is_saved_from_its_menu() {
    let mut h = harness();
    let at = center(&find(&h, Role::Button, "Memory").expect("its heading"));
    h.right_click(at);
    h.frame(vec![]);
    press(&mut h, Role::MenuItem, "Save section...");
    assert!(find(&h, Role::Label, "Nothing here is known to identify").is_some());
    press(&mut h, Role::Button, "Save as...");
    let text = as_file(&copy::section_text(&page("3200 MT/s"), 0, true));
    assert_eq!(asked(), [("System Info - RAM - Memory.txt".into(), text)]);
}

/// The buttons on a heading: the mouse saves a section without the menu, and the heading doesn't
/// fold under it.
#[test]
fn a_section_is_saved_from_its_heading() {
    let mut h = harness();
    let saves: Vec<Pos2> = h
        .texts
        .iter()
        .filter(|(_, t)| t == "Save")
        .map(|(r, _)| r.center())
        .collect();
    assert_eq!(saves.len(), 2, "one for each section");
    h.click(saves[1] + vec2(0.0, 1.0));
    h.frame(vec![]);
    press(&mut h, Role::Button, "Save as...");
    let all = asked();
    assert_eq!(all[0].0, "System Info - RAM - Modules.txt");
    assert!(!all[0].1.contains(SECRET), "{}", all[0].1);
    assert!(h.texts.iter().any(|(_, t)| t == SECRET), "it folded");
}

/// The page behind the box takes no click: its selection stays.
#[test]
fn a_click_on_the_box_leaves_the_page_alone() {
    let mut h = harness();
    h.key(Key::A, Modifiers::COMMAND);
    press(&mut h, Role::Button, "Save...");
    assert!(h.view.sel.is_some());
    let said = find(&h, Role::Label, "A plain text file").expect("its words");
    h.click(center(&said));
    assert!(h.view.sel.is_some(), "the selection is gone");
    assert!(is_open(&h));
}
