//! What the start says of a clean that was cut off (#19), in the bar above the page: whatever
//! section is open, and never in the way.

use super::*;
use crate::cleaning::clean::demo::{Demo, State};
use crate::pages::custom::Clean;

/// The window on another section than Custom Clean, with what the start found.
fn start(dir: &Path, state: State) -> Window {
    let mut w = Window::open(dir, (Some("options"), None));
    w.app.state.clean = Clean::with(Box::new(Demo::new(state))).offering(true);
    // The applications are found, and none is there: this PC isn't searched.
    w.app.state.custom.found(Vec::new());
    w.frame(vec![]);
    w
}

fn bar_says(w: &Window) -> String {
    let bar = w.app.prefs.bar.waiting();
    bar.iter().map(|n| n.text.as_str()).collect()
}

/// A clean that was cut off is told on the section that is open; its Undo goes to Custom Clean,
/// undoes that clean and takes the notice away.
#[test]
fn a_clean_cut_off_is_told_and_undone_from_the_bar() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = start(dir.path(), State::StartClean);
    assert!(w.drawn().contains("A clean was cut off"));
    assert_eq!(w.app.section, Section::Options, "it stays where it was");
    w.click_on(button_id("Undo"));
    assert_eq!(w.app.section, Section::Custom);
    assert!(
        w.drawn()
            .contains("Undone: 212 files and 18 registry entries are back")
    );
    assert_eq!(bar_says(&w), "");
}

/// Run Cleaner is pressed and the person goes to another section: its question opens there unseen.
/// The bar then orders nothing, and its notice stays; answered, its button works.
#[test]
fn the_bar_orders_nothing_while_a_question_is_open() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = start(dir.path(), State::StartClean);
    w.app.section = Section::Custom;
    w.frame(vec![]);
    // The middle of Run Cleaner, which keeps its place from the window's corner.
    let at = pos2(937.0, 680.0);
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    w.frame(vec![Event::PointerMoved(at)]);
    w.frame(vec![button(true)]);
    w.frame(vec![button(false)]);
    w.app.section = Section::Options;
    w.frame(vec![]);
    w.click_on(button_id("Undo"));
    w.app.section = Section::Custom;
    w.frame(vec![]);
    let drawn = w.drawn();
    assert!(drawn.contains("Clean 412 files, about"), "{drawn}");
    assert!(!drawn.contains("Undone"), "{drawn}");
    assert!(bar_says(&w).contains("cut off"), "the notice stays");
    assert!(drawn.contains("First answer the question in Custom Clean."));
    w.press(Key::Escape);
    w.click_on(button_id("Undo"));
    assert!(w.drawn().contains("Undone: 212 files"));
}

/// An undo that was cut off goes on from there.
#[test]
fn an_undo_cut_off_goes_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = start(dir.path(), State::StartUndo);
    assert!(bar_says(&w).contains("1,108 of 1,120 files are back."));
    w.click_on(button_id("Go on"));
    assert!(w.drawn().contains("Undone: 12 files are back"));
    assert_eq!(bar_says(&w), "");
}

/// A finished deletion has nothing to press but Close, which changes nothing.
#[test]
fn a_finished_deletion_is_only_told() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = start(dir.path(), State::StartDeletion);
    assert!(w.app.prefs.bar.waiting()[0].act.is_none());
    w.click_on(button_id("Close"));
    assert_eq!(
        (bar_says(&w).as_str(), w.app.section),
        ("", Section::Options)
    );
}

/// Of a deletion that was cut off most can still be there: the notice says how much, and leads to it. It
/// is gone then, and the damaged list's notice isn't taken for read.
#[test]
fn a_deletion_cut_off_leads_to_what_is_still_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = start(dir.path(), State::StartDeletionCut);
    let said = bar_says(&w);
    assert!(said.contains("768 files are gone for good."), "{said}");
    assert!(said.contains("1,236 files are still kept"), "{said}");
    assert!(!said.contains("finished"), "{said}");
    w.click_on(button_id("Past cleans"));
    assert_eq!(w.app.section, Section::Custom);
    let drawn = w.drawn();
    assert!(
        drawn.contains("partly deleted: 1,236 files are still kept"),
        "{drawn}"
    );
    assert_eq!(bar_says(&w), "");
}

/// What the start couldn't finish deleting leads to the list, where only a deletion is offered.
#[test]
fn a_deletion_the_start_could_not_finish_can_be_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = start(dir.path(), State::StartDeletionStuck);
    let said = bar_says(&w);
    assert!(said.contains("2 files couldn't be deleted yet"), "{said}");
    assert!(!said.contains("finished"), "{said}");
    w.click_on(button_id("Past cleans"));
    let drawn = w.drawn();
    assert!(drawn.contains("2 files couldn't be deleted yet"), "{drawn}");
}

/// The record has steps and no orders. An undo cut off between two of them isn't told; the list has the
/// true numbers all the same.
#[test]
fn what_the_record_cannot_prove_is_not_told() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = start(dir.path(), State::StartUntold);
    assert_eq!(bar_says(&w), "");
    w.app.section = Section::Custom;
    w.app.state.clean.show_state(State::Past);
    w.frame(vec![]);
    let drawn = w.drawn();
    assert!(
        drawn.contains("partly undone: 84 files are still kept"),
        "{drawn}"
    );
}

/// A registry key left half done stays kept after the bar's Undo, and is said to.
#[test]
fn a_half_done_key_stays_kept_after_the_undo() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = start(dir.path(), State::StartHalf);
    assert!(bar_says(&w).contains("1 registry key was left half done"));
    w.click_on(button_id("Undo"));
    let drawn = w.drawn().replace('\n', " ");
    assert!(drawn.contains("cut off in the middle of it"), "{drawn}");
    assert!(
        drawn.contains("partly undone: 1 registry entry is still kept"),
        "{drawn}"
    );
}

/// A list that a newer Mister Cleaner wrote is told at the start, on any section.
#[test]
fn a_newer_list_is_told() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = start(dir.path(), State::StartNewer);
    assert!(bar_says(&w).contains("use the newer one"));
    assert!(w.app.prefs.bar.waiting()[0].act.is_none());
    w.click_on(button_id("Close"));
    assert_eq!(bar_says(&w), "");
}

/// The damaged list leads to the earlier cleans.
#[test]
fn a_damaged_list_leads_to_the_past_cleans() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = start(dir.path(), State::StartDamage);
    w.click_on(button_id("Past cleans"));
    assert_eq!(w.app.section, Section::Custom);
    assert!(w.drawn().contains("Select a clean to undo it"));
    assert_eq!(bar_says(&w), "");
}

/// Nothing was cut off, or no build with a cleaner: no bar.
#[test]
fn a_quiet_start_says_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut w = start(dir.path(), State::Past);
    assert_eq!(bar_says(&w), "");
    w.app.state.clean = Clean::default();
    w.frame(vec![]);
    assert_eq!(bar_says(&w), "");
}
