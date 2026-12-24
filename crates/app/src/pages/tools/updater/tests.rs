//! The Software Updater page run headless with made-up answers: its states, its boxes, and that
//! nothing is asked or updated by itself.

use super::*;
use crate::text::take_drawn;
use egui::{Context, RawInput};
use mcl_updater::act::Wanted;

const SIZE: (f32, f32) = (1008.0, 669.0);

/// One frame of the page; the texts it drew.
fn frame(ctx: &Context, st: &mut State, events: Vec<egui::Event>) -> Vec<String> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(SIZE.0, SIZE.1))),
        events,
        ..Default::default()
    };
    let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(SIZE.0, SIZE.1 - 42.0));
    take_drawn();
    let mut out = ctx.run_ui(input, |ui| updater(ui, area, st));
    out.textures_delta.clear();
    take_drawn().into_iter().map(|s| s.text).collect()
}

/// The page in the made-up state `which`.
fn shown(which: &str) -> (Context, State) {
    let mut st = State::default();
    st.made_up(which);
    (Context::default(), st)
}

fn click(ctx: &Context, st: &mut State, at: Pos2) {
    // A click finds what the frame before has drawn.
    frame(ctx, st, vec![]);
    for pressed in [true, false] {
        let button = egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(ctx, st, vec![egui::Event::PointerMoved(at), button]);
    }
}

fn row(st: &State, name: &str) -> usize {
    let found = st.items.iter().position(|i| i.update.program.name == name);
    found.unwrap_or_else(|| panic!("no row {name}"))
}

/// Everything the page says, its broken lines put together again.
fn said(which: &str) -> String {
    let (ctx, mut st) = shown(which);
    frame(&ctx, &mut st, vec![]).join(" ")
}

#[test]
fn the_list_shows_every_program_with_both_versions() {
    let (ctx, mut st) = shown("1");
    let drawn = frame(&ctx, &mut st, vec![]);
    for want in [
        "7 programs have a newer version, 1 held back",
        "Software Name",
        "Installed Version",
        "Latest Version",
        "Note",
        "Example Chat",
        "4.9.1",
        "4.10.0",
        "Not known",
        "Installed version not known",
    ] {
        assert!(drawn.iter().any(|d| d == want), "{want} in {drawn:?}");
    }
    // Right of what fits, a sideways scroll away.
    let chat = row(&st, "Example Chat");
    assert_eq!(st.cell(chat, 5), "Example Software Ltd");
    assert_eq!(st.cell(chat, 6), "winget");
    // The one that is up to date isn't listed.
    assert!(!drawn.iter().any(|d| d == "Text Editor"));
}

/// Before anything is asked the page says who is asked, and what is sent.
#[test]
fn it_says_what_is_sent_before_it_is_asked() {
    let s = said("ask");
    for want in [
        "Nothing has been asked yet",
        "This goes online",
        "Microsoft's community collection",
        "sees your internet address",
        "Check now",
    ] {
        assert!(s.contains(want), "{want} in {s}");
    }
}

#[test]
fn each_state_says_what_happened() {
    for (which, want) in [
        (
            "none",
            "winget has no newer version of the programs it knows.",
        ),
        ("unread", "Not read: 2"),
        ("reading", "Looking for newer versions: 34 of 87"),
        ("old", "This Windows has no winget"),
        ("missing", "isn't there for this account"),
        ("admin", "runs as administrator"),
        ("nointerface", "can't ask winget yet"),
        ("policy", "switched off on this PC"),
        ("terms", "never accepts them for you"),
        ("terms", "https://example.com/terms"),
        ("offline", "0x80072EE7"),
        ("late", "didn't answer in time"),
        ("error", "0x8A150001"),
        ("failed", "Its log says more"),
        (
            "results",
            "3 updated, 1 not updated. Windows needs a restart.",
        ),
    ] {
        let s = said(which);
        assert!(s.contains(want), "{which}: {want} in {s}");
    }
}

/// With programs that couldn't be read, nobody says that all of them are up to date.
#[test]
fn an_empty_list_says_what_couldnt_be_read() {
    let (ctx, mut st) = shown("none");
    for (unread, want) in [
        (1, "No newer version found, but 1 program couldn't be read."),
        (
            3,
            "No newer version found, but 3 programs couldn't be read.",
        ),
    ] {
        st.shown = Shown::List { known: 8, unread };
        let drawn = frame(&ctx, &mut st, vec![]);
        assert!(drawn.iter().any(|d| d == want), "{want} in {drawn:?}");
        assert!(!drawn.iter().any(|d| d.contains("of the programs it knows")));
    }
}

#[test]
fn only_sure_updates_are_ticked_at_first() {
    let (_, st) = shown("1");
    for (name, ticked) in [
        ("Example Chat", true),
        ("Web Browser", false),
        ("Game Launcher", false),
        ("Archive Tool", false),
    ] {
        assert_eq!(st.ticked(row(&st, name)), ticked, "{name}");
    }
}

/// The box beside the titles ticks all but what winget holds back, and then none.
#[test]
fn all_never_ticks_what_is_held_back() {
    let (ctx, mut st) = shown("1");
    let all = pos2(268.0 + 13.0 + 6.0, 104.0 + 17.0 + 4.0);
    frame(&ctx, &mut st, vec![]);
    click(&ctx, &mut st, all);
    let held = row(&st, "Archive Tool");
    for i in 0..st.items.len() {
        assert_eq!(st.ticked(i), i != held, "{i}");
    }
    assert_eq!(st.boxes(), Some(true));
    click(&ctx, &mut st, all);
    assert!((0..st.items.len()).all(|i| !st.ticked(i)));
    st.tick(&[held], true);
    assert!(!st.ticked(held));
}

/// 4.10 comes after 4.9, as numbers and not as letters.
#[test]
fn versions_sort_by_their_numbers() {
    let versions = ["4.10.0", "4.9.1", "17.2.1", "4.9", "24.08"];
    let mut list = crate::list::ListState::default();
    list.sort = Some((0, true));
    let sorted = list.sorted(&[0, 1, 2, 3, 4], |id, _| SortKey::text(versions[id]));
    let sorted: Vec<&str> = sorted.into_iter().map(|id| versions[id]).collect();
    assert_eq!(sorted, ["4.9", "4.9.1", "4.10.0", "17.2.1", "24.08"]);
}

/// Both update buttons, clicked: no question, no thread.
#[test]
fn the_update_buttons_do_nothing() {
    let (ctx, mut st) = shown("1");
    st.table.list.sel.set(0);
    for y in [157.0, 195.0] {
        click(&ctx, &mut st, pos2(938.0, y));
        assert!(st.question.is_none() && st.act.is_none() && st.went.is_none());
    }
}

/// The act asks its constant itself: a plan that comes to it another way starts nothing.
#[test]
fn a_plan_starts_nothing_while_the_act_is_off() {
    let (ctx, mut st) = shown("question");
    let (plan, _) = st.question.clone().unwrap();
    assert!(!plan.wanted.is_empty());
    let drawn = frame(&ctx, &mut st, vec![]);
    let title = format!("Update {} programs?", plan.wanted.len());
    assert!(drawn.contains(&title), "{title} in {drawn:?}");
    st.begin(&ctx, plan);
    assert!(st.act.is_none() && st.went.is_none());
}

#[test]
fn results_stand_on_their_rows_and_failed_ones_stay_ticked() {
    let (_, st) = shown("results");
    let rows: Vec<(bool, String)> = st
        .items
        .iter()
        .filter(|i| i.done.is_some())
        .map(|i| (i.ticked, i.note()))
        .collect();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0], (false, "Updated to 4.10.0".into()));
    assert!(rows[1].0 && rows[1].1.starts_with("Not updated"));
    assert!(!rows[2].0 && rows[2].1.contains("restarts"));
}

/// A result finds its row by the program's id.
#[test]
fn a_result_for_another_program_changes_nothing() {
    let (_, mut st) = shown("1");
    let other = Wanted {
        id: "Nobody.Knows".into(),
        name: "Example Chat".into(),
        from: None,
        to: "9".into(),
    };
    done(&mut st.items, &demo::updated(&[other])[0]);
    assert!(st.items.iter().all(|i| i.done.is_none()));
}

/// Cancel goes back to the page before the question, and drops the reading.
#[test]
fn cancel_goes_back() {
    let (ctx, mut st) = shown("reading");
    click(&ctx, &mut st, pos2(938.0, 119.0));
    assert!(matches!(st.shown, Shown::Ask) && st.asking.is_none());
}
