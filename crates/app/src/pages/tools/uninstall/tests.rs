//! The Uninstall page run headless with made-up programs.

use super::*;
use crate::text::{Seen, take_drawn};
use egui::{Context, Event, RawInput};

const SIZE: (f32, f32) = (1008.0, 669.0);
/// Wide enough for every column.
const WIDE: (f32, f32) = (1400.0, 669.0);

/// One frame of the page; the texts it drew.
pub(super) fn frame(ctx: &Context, st: &mut State, events: Vec<Event>) -> Vec<String> {
    frame_in(SIZE, ctx, st, events)
}

fn frame_in(size: (f32, f32), ctx: &Context, st: &mut State, events: Vec<Event>) -> Vec<String> {
    let drawn = seen_in(size, ctx, st, events);
    drawn.into_iter().map(|s| s.text).collect()
}

/// One frame of the page in a window of this size: what it drew, and where.
pub(super) fn seen_in(
    size: (f32, f32),
    ctx: &Context,
    st: &mut State,
    events: Vec<Event>,
) -> Vec<Seen> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(size.0, size.1))),
        events,
        ..Default::default()
    };
    let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(size.0, size.1 - 42.0));
    st.due.still(ctx);
    take_drawn();
    let mut out = ctx.run_ui(input, |ui| uninstall(ui, area, st));
    out.textures_delta.clear();
    take_drawn()
}

fn shown(which: &str) -> (Context, State) {
    let mut st = State {
        // Not this PC's: Windows 7 is told less.
        windows: Some((10, 0)),
        ..State::default()
    };
    st.made_up(which);
    (Context::default(), st)
}

fn names(st: &State) -> Vec<String> {
    st.shown.iter().map(|id| st.cell(*id, 0)).collect()
}

#[test]
fn the_list_shows_its_columns_and_the_total() {
    let (ctx, mut st) = shown("1");
    let drawn = frame_in(WIDE, &ctx, &mut st, vec![]);
    for want in [
        "7 programs, 3.5 GB in the 6 that give a size",
        "Programs to Remove",
        "Publisher",
        "Install Date",
        "Size",
        "Version",
        "Example Chat",
        "2026-12-18",
        "413 MB",
    ] {
        assert!(drawn.iter().any(|d| d == want), "{want} in {drawn:?}");
    }
}

#[test]
fn each_state_says_what_happened() {
    for (which, want) in [
        ("none", "No installed programs found."),
        ("reading", "Reading the installed programs…"),
        (
            "late",
            "Windows didn't answer in time. Press F5 to try again.",
        ),
        (
            "failed",
            "The list couldn't be read. Press F5 to try again.",
        ),
        ("unread", "Windows didn't give this list."),
        ("unread", "Installed programs. Not read: HKLM, HKCU"),
        ("nomatch", "No program matches the search."),
        ("nomatch", "0 of 7 programs"),
        ("search", "3 of 7 programs, 2.6 GB"),
    ] {
        let (ctx, mut st) = shown(which);
        let drawn = frame(&ctx, &mut st, vec![]);
        assert!(
            drawn.iter().any(|d| d == want),
            "{which}: {want} in {drawn:?}"
        );
    }
}

/// The box says what it is for until something is typed.
#[test]
fn an_empty_search_box_names_itself() {
    for (which, named) in [("1", true), ("search", false)] {
        let (ctx, mut st) = shown(which);
        let drawn = frame(&ctx, &mut st, vec![]);
        assert_eq!(drawn.iter().any(|d| d == "Search"), named, "{which}");
    }
}

#[test]
fn the_reasons_show_whole() {
    let (ctx, mut st) = shown("1");
    let drawn = frame(&ctx, &mut st, vec![]).join(" ");
    assert!(drawn.contains(OFF) && drawn.contains(STORE), "{drawn}");
}

/// Windows 7 has no Store apps.
#[test]
fn store_apps_are_named_from_windows_8_on() {
    let (ctx, mut st) = shown("1");
    for (windows, named) in [((6, 1), false), ((6, 2), true), ((10, 0), true)] {
        st.windows = Some(windows);
        let drawn = frame(&ctx, &mut st, vec![]).join(" ");
        assert_eq!(drawn.contains(STORE), named, "{windows:?}");
        assert!(drawn.contains(OFF));
    }
}

/// Two of one name say whom each is for, in the list and to a screen reader.
#[test]
fn two_of_one_name_say_whose_they_are() {
    let (_, st) = shown("twice");
    let want = [
        "Example Chat (for everyone)",
        "Example Chat (for this account)",
    ];
    let names = names(&st);
    assert_eq!(names.len(), 8);
    for w in want {
        assert_eq!(names.iter().filter(|n| *n == w).count(), 1, "{names:?}");
        assert!(st.shown.iter().any(|id| st.name(*id).starts_with(w)));
    }
}

/// Sizes, dates and versions sort by what they are, not by their text; none known comes last.
#[test]
fn columns_sort_by_their_values() {
    let (ctx, mut st) = shown("1");
    let first = |st: &mut State, col: usize| -> Vec<String> {
        st.table.list.sort = Some((col, true));
        let drawn = frame_in(WIDE, &ctx, st, vec![]);
        let names = names(st);
        drawn
            .into_iter()
            .filter(|d| names.iter().any(|n| n == d))
            .collect()
    };
    let by_size = first(&mut st, 3);
    assert_eq!(
        by_size[..3],
        ["Archive Tools", "Media Player", "Web Browser"]
    );
    assert_eq!(by_size.last().unwrap(), "Printer Helper");
    let by_day = first(&mut st, 2);
    assert_eq!(by_day[..2], ["Media Player", "Archive Tools"]);
    let by_version = first(&mut st, 4);
    // 2.4, 3.0.21, 4.10.2, 9.20, 16.0.1 (its long name is cut), 148.0.1.
    assert_eq!(
        by_version,
        [
            "Game Launcher",
            "Media Player",
            "Example Chat",
            "Archive Tools",
            "Web Browser",
            "Printer Helper"
        ]
    );
}

#[test]
fn the_search_looks_in_names_and_publishers_for_every_word() {
    let (_, mut st) = shown("1");
    let mut found = |s: &str| {
        st.search = s.into();
        st.narrow();
        names(&st).len()
    };
    assert_eq!(found(""), 7);
    assert_eq!(found("  "), 7);
    assert_eq!(found("EXAMPLE"), 3, "one by its publisher only");
    assert_eq!(found("ltd chat"), 1);
    assert_eq!(found("zzz"), 0);
}

/// Typing in the box narrows the list, and its keys aren't the list's; Escape empties it.
#[test]
fn typing_narrows_the_list_and_escape_empties_the_box() {
    let (ctx, mut st) = shown("1");
    frame(&ctx, &mut st, vec![]);
    let p = pos2(940.0, 290.0);
    for pressed in [true, false] {
        let button = Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(&ctx, &mut st, vec![Event::PointerMoved(p), button]);
    }
    frame(&ctx, &mut st, vec![Event::Text("game".into())]);
    assert_eq!(names(&st), ["Game Launcher"]);
    assert!(st.table.list.sel.is_empty(), "the list took no key");
    let escape = Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::default(),
    };
    frame(&ctx, &mut st, vec![escape]);
    assert_eq!(st.search, "");
}

/// A new reading keeps a program's number, and so its selection.
#[test]
fn a_new_reading_keeps_the_numbers() {
    let (_, mut st) = shown("1");
    let chat = st.items.iter().find(|i| i.program.name == "Example Chat");
    let id = chat.unwrap().id;
    let (mut listed, _) = demo::uninstall();
    listed.programs.remove(0);
    st.rows(listed);
    assert_eq!(st.cell(id, 0), "Example Chat");
    assert_eq!(st.items.len(), 6);
    // Its icon stays too, until its files are looked at again.
    assert_eq!(st.icon(id).unwrap().kind, crate::appicons::Kind::App);
    assert!(st.items.iter().all(|i| i.icon.is_some()));
}

/// While the files are looked at a program has no icon yet; when that ended early, our drawing.
#[test]
fn an_icon_not_read_yet_is_awaited_and_one_not_read_in_time_is_drawn() {
    let (_, mut st) = shown("1");
    let id = st.shown[0];
    st.items[0].icon = None;
    st.stands = Some(Stands::Reading);
    assert!(st.icon(id).is_none());
    st.stands = Some(Stands::Late);
    assert_eq!(st.icon(id).unwrap().name, st.cell(id, 0));
}

/// Rows that stay after a reading that gave none are told to be older, until one gives them again. A
/// reading that ended after its list, while the icons were looked at, leaves nothing old.
#[test]
fn rows_of_an_earlier_reading_are_told_to_be_older() {
    const OLDER: &str = ". An older list: it couldn't be read again. Press F5 to try again";
    let (_, mut st) = shown("1");
    for stands in [Stands::Late, Stands::Failed] {
        st.stands = Some(stands);
        assert!(!st.count().contains("older"), "{stands:?}");
        st.told = false;
        assert!(st.count().ends_with(OLDER), "{stands:?}");
        st.rows(demo::uninstall().0);
        assert!(!st.count().contains("older"), "{stands:?}");
    }
    st.told = false;
    st.stands = Some(Stands::Reading);
    assert!(!st.count().contains("older"));
    // An empty page says it in its own words.
    st.stands = Some(Stands::Late);
    st.rows(crate::tools::uninstall::Listed::default());
    st.told = false;
    assert!(!st.count().contains("older"));
    // On the page itself.
    assert!(shown("old").1.summary.ends_with(OLDER));
}

/// More than is read, and entries that can't be, are told above the list.
#[test]
fn the_strip_tells_what_is_missing() {
    let (_, mut st) = shown("1");
    let (mut listed, _) = demo::uninstall();
    listed.programs.truncate(1);
    listed.unread = vec!["2 entries of HKLM".into()];
    listed.cut = vec!["HKCU"];
    st.rows(listed);
    assert_eq!(
        st.summary,
        "1 program, 12 MB. Not read: 2 entries of HKLM. Only the first 5,000 of: HKCU"
    );
}

#[test]
fn a_screen_reader_hears_the_name_first() {
    let (_, st) = shown("search");
    assert_eq!(
        st.name(st.shown[0]),
        "Example Chat, Example Software Ltd, version 4.10.2, installed 2026-12-18, 413 MB"
    );
}
