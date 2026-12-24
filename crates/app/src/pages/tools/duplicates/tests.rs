//! The page run headless on a made-up disk: this PC is never searched.

use super::*;
use crate::text::take_drawn;
use egui::{Context, RawInput};

/// One frame of the page; the texts it drew.
fn frame(ctx: &Context, st: &mut State, size: (f32, f32), events: Vec<egui::Event>) -> Vec<String> {
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(size.0, size.1));
    let input = RawInput {
        screen_rect: Some(screen),
        events,
        ..Default::default()
    };
    take_drawn();
    let area = Rect::from_min_max(pos2(256.0, 60.0), pos2(size.0, size.1 - 42.0));
    let mut out = ctx.run_ui(input, |ui| duplicates(ui, area, st));
    out.textures_delta.clear();
    take_drawn().into_iter().map(|s| s.text).collect()
}

fn made_up(which: &str) -> State {
    let mut st = State {
        started: true,
        ..State::default()
    };
    for folder in tool::first_folders() {
        st.add(folder, true);
    }
    st.made_up(which);
    st
}

const SIZE: (f32, f32) = (1008.0, 751.0);

#[test]
fn a_new_page_has_the_accounts_folders_and_nothing_ticked() {
    let st = made_up("new");
    assert_eq!(st.folders.len(), 3);
    assert!(st.choice.is_empty() && st.rows.is_empty());
    let mut st = made_up("none");
    let found = mcl_duplicates::search(
        &tool::demo::disk(),
        &st.settings().unwrap(),
        &[],
        &mut |_| true,
    );
    st.take(Ended::Found(found.unwrap()));
    assert_eq!(st.found.groups.len(), 4);
    assert!(st.choice.is_empty(), "nothing is ticked by itself");
}

#[test]
fn every_state_is_drawn_and_says_what_it_is() {
    for (which, want) in [
        ("new", "Choose the folders, then Search."),
        ("folders", "Left out"),
        ("reading", "Comparing the content: 43 %."),
        ("none", "No duplicates found."),
        ("cancelled", "Stopped before the end."),
        ("failed", "The search broke off. Search again."),
        ("1", "equal files"),
        ("question", "Delete 1 duplicate file?"),
    ] {
        for size in [SIZE, (1400.0, 900.0)] {
            let (ctx, mut st) = (Context::default(), made_up(which));
            frame(&ctx, &mut st, size, vec![]);
            let drawn = frame(&ctx, &mut st, size, vec![]);
            assert!(drawn.iter().any(|d| d.contains(want)), "{which}: {drawn:?}");
        }
    }
}

/// "No duplicates found." only when everything was looked at.
#[test]
fn a_search_that_missed_something_doesnt_say_there_are_none() {
    let none = "No duplicates found.";
    let said = |change: &dyn Fn(&mut Found)| {
        let mut found = Found::default();
        change(&mut found);
        let mut st = made_up("none");
        st.take(Ended::Found(found));
        (st.message().unwrap().to_string(), st.summary())
    };
    assert_eq!(said(&|_| {}).0, none);
    assert_ne!(said(&|f| f.cancelled = true).0, none);
    assert_ne!(said(&|f| f.cut = true).0, none);
    assert_ne!(said(&|f| f.left_out.unread = 1).0, none);
    assert_ne!(said(&|f| f.left_out.changed = 1).0, none);
    assert_ne!(said(&|f| f.left_out.twice = 1).0, none);
    let (message, summary) = said(&|f| f.left_out.cloud = 1);
    assert_ne!(message, none);
    assert!(summary.contains("Cloud folders weren't searched"));
    assert!(said(&|f| f.left_out.not_there = 1).1.contains("not found"));
}

#[test]
fn a_row_shows_name_folder_size_date_and_icon() {
    let st = made_up("1");
    let rows = Results(&st);
    let setup = (0..st.rows.len()).find(|id| rows.cell(*id, 1) == "Setup.exe" && rows.has_box(*id));
    let id = setup.unwrap();
    assert!(rows.cell(id, 2).starts_with(r"C:\Users\someone\Downloads"));
    assert_eq!(rows.cell(id, 3), "6.9 MB");
    assert!(!rows.cell(id, 4).is_empty());
    let icon = rows.icon(id).unwrap();
    assert_eq!(icon.files.len(), 1, "a program's own icon");
    for id in 0..st.rows.len() {
        let heading = matches!(st.rows[id], Row::Heading(_));
        assert_eq!(rows.icon(id).is_some(), !heading);
        assert_eq!(rows.has_box(id), !heading);
    }
}

/// By a box, the keys or the menu, the last file of a group isn't ticked, and the page says why.
#[test]
fn the_last_file_of_a_group_cant_be_ticked() {
    let mut st = made_up("1");
    let g = st.found.groups.iter().position(|g| g.files().len() == 3);
    let g = g.unwrap();
    st.choice = Choice::default();
    st.turn(&[(g, 0), (g, 1), (g, 2)]);
    assert!(st.choice.is_empty(), "all at once: none");
    assert!(st.status().contains("has to stay"));
    st.turn(&[(g, 0), (g, 1)]);
    assert_eq!(st.choice.len(), 2);
    st.turn(&[(g, 2)]);
    assert!(!st.choice.is_ticked((g, 2)));
    assert!(st.status().contains("has to stay"));
    st.turn(&[(g, 0)]);
    assert!(!st.choice.is_ticked((g, 0)));
    st.turn(&[(g, 2)]);
    assert!(st.choice.is_ticked((g, 2)));
}

#[test]
fn files_that_werent_compared_have_no_box() {
    let mut st = made_up("1");
    st.by.content = false;
    let settings = st.settings().unwrap();
    let found = mcl_duplicates::search(&tool::demo::disk(), &settings, &[], &mut |_| true);
    st.take(Ended::Found(found.unwrap()));
    assert!(!st.rows.is_empty());
    let rows = Results(&st);
    assert!((0..st.rows.len()).all(|id| !rows.has_box(id)));
    assert!(rows.cell(0, 0).contains("possible"));
    st.tick(&[(0, 0)]);
    assert!(st.choice.is_empty());
    assert!(st.summary().contains("0 bytes to free"), "{}", st.summary());
}

#[test]
fn a_size_is_typed_in_mb() {
    assert_eq!(limit(""), Ok(None));
    assert_eq!(limit(" 2 "), Ok(Some(2 << 20)));
    assert_eq!(limit("0,5"), Ok(Some(1 << 19)));
    for bad in ["x", "-1", "NaN", "inf", "1e300"] {
        assert_eq!(limit(bad), Err(()), "{bad}");
    }
    let mut st = made_up("new");
    st.under = "3".into();
    st.over = "2".into();
    assert!(st.settings().unwrap_err().contains("No file fits"));
    st.over = "x".into();
    assert!(st.settings().unwrap_err().contains("number of MB"));
}

#[test]
fn a_folder_is_on_the_list_once() {
    let mut st = made_up("new");
    st.typed = r"D:\Photos".into();
    st.put(true);
    st.typed = r#" "d:\photos\" "#.into();
    st.put(false);
    let photos: Vec<bool> = st
        .folders
        .iter()
        .filter(|f| normal(&f.path) == normal(Path::new(r"D:\Photos")))
        .map(|f| f.include)
        .collect();
    assert_eq!(photos, [false], "the last word counts");
    let before = st.folders.len();
    st.typed = r"\\server\share".into();
    st.put(true);
    assert_eq!(st.folders.len(), before);
    assert!(st.note.is_some());
}

/// Whatever is ticked, the button takes no click, and the question's own button is off.
#[test]
fn delete_is_off() {
    let (ctx, mut st) = (Context::default(), made_up("1"));
    assert!(!st.choice.is_empty());
    let drawn = frame(&ctx, &mut st, SIZE, vec![]);
    assert!(drawn.iter().any(|d| d == OFF), "{drawn:?}");
    let at = pos2(SIZE.0 - 294.0 + 10.0, SIZE.1 - 42.0 - 44.0 + 15.0);
    let press = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&ctx, &mut st, SIZE, vec![egui::Event::PointerMoved(at)]);
    frame(&ctx, &mut st, SIZE, vec![press(true)]);
    frame(&ctx, &mut st, SIZE, vec![press(false)]);
    assert!(st.asking.is_none());
}
