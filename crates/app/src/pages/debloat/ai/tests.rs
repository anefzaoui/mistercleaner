use super::*;
use crate::pages::debloat::State as Section;
use crate::pages::debloat::headless::Page;
use egui::Event;
use egui::accesskit::Role;

fn page(source: read::Source) -> Page {
    let ai = State {
        facts: Facts::from(source),
        ..State::default()
    };
    let st = Section {
        ai,
        ..Section::default()
    };
    Page::of("ai", st, "Reading Windows' AI features")
}

#[test]
fn each_feature_is_under_its_group_with_its_state() {
    let p = page(demo::copilot_pc);
    for words in [
        "Recall and Click to Do",
        "AI inside apps",
        "Available",
        "This PC has a neural processor",
        "This page only shows them",
    ] {
        assert!(p.shows(words), "{words}: {:?}", p.drawn);
    }
    assert!(p.says("Copilot, state: Installed, known from: "));
    assert!(p.says("Recall, state: Off, known from: Windows' optional features. Saves"));
    assert!(p.says("Microsoft 365 Copilot, state: Not installed"));
}

#[test]
fn what_couldnt_be_read_is_never_off() {
    let p = page(Ai::default);
    assert!(p.shows("0 here, 0 off, 0 not on this PC. 10 not known"));
    assert!(p.says("Recall, state: Not known"));
}

/// What the page can do to Windows: nothing. No tick box, no switch.
#[test]
fn the_page_offers_nothing_that_changes_windows() {
    let p = page(demo::copilot_pc);
    let acts = [Role::CheckBox, Role::Switch];
    assert!(p.said.iter().all(|(role, ..)| !acts.contains(role)));
}

#[test]
fn a_row_can_be_copied_and_the_states_sort() {
    let mut p = page(demo::copilot_pc);
    p.click("Click to Do");
    p.frame(vec![Event::Copy]);
    assert_eq!(p.copied.len(), 1);
    assert!(p.copied[0].contains("Click to Do") && p.copied[0].contains("Depends on the PC"));
    let y = |p: &Page, name: &str| {
        let seen = p.drawn.iter().find(|s| s.text == name);
        seen.unwrap_or_else(|| panic!("{name}")).pos.y
    };
    assert!(y(&p, "Recall") < y(&p, "Click to Do"));
    // Recall is off: after what may run.
    p.click("State");
    assert!(y(&p, "Recall") > y(&p, "Click to Do"));
}
