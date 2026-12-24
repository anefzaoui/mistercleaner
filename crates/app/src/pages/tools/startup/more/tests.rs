//! The other tabs run headless with made-up entries: their states, the tick, and what a new
//! reading keeps. (The table's own behaviour is tested in `pages/table/tests.rs`.)

use super::super::{State, startup};
use super::*;
use crate::text::take_drawn;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput};

const SIZE: (f32, f32) = (1008.0, 669.0);
/// The tick, at that size.
const TICK_AT: Pos2 = pos2(885.0, 565.0);

/// One frame of the whole page, as if it had been drawn in the frame before.
fn frame(ctx: &Context, st: &mut State, size: (f32, f32), events: Vec<Event>) -> Vec<String> {
    for list in &mut st.more.0 {
        (list.seen, list.focused) = (Some(ctx.cumulative_frame_nr()), true);
    }
    (st.seen, st.focused) = (Some(ctx.cumulative_frame_nr()), true);
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(size.0, size.1))),
        events,
        ..Default::default()
    };
    let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(size.0, size.1 - 42.0));
    take_drawn();
    let mut out = ctx.run_ui(input, |ui| startup(ui, area, st));
    out.textures_delta.clear();
    take_drawn().into_iter().map(|s| s.text).collect()
}

fn click(ctx: &Context, st: &mut State, at: Pos2) -> Vec<String> {
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::default(),
    };
    frame(ctx, st, SIZE, vec![Event::PointerMoved(at), button(true)]);
    frame(ctx, st, SIZE, vec![button(false)]);
    frame(ctx, st, SIZE, vec![])
}

/// The page in the made-up state `state` of one of its other tabs.
fn shown(state: &str) -> (Context, State) {
    let (ctx, mut st) = (Context::default(), State::default());
    st.tab = tab_of(state).unwrap();
    st.more.of(st.tab).unwrap().made_up(state);
    (ctx, st)
}

fn texts(state: &str) -> Vec<String> {
    let (ctx, mut st) = shown(state);
    frame(&ctx, &mut st, SIZE, vec![])
}

fn has(drawn: &[String], want: &str) -> bool {
    drawn.iter().any(|d| d == want)
}

#[test]
fn each_list_shows_its_columns_and_counts() {
    for (state, wanted) in [
        (
            "tasks",
            [
                "7 tasks, 1 switched off, 1 not known to be on or off. Not shown: 2 of Windows' own",
                "Task",
                "Starts",
                "Browser Update",
                "Show Windows' own",
            ],
        ),
        (
            "menu",
            [
                "7 entries, 2 switched off. Not shown: 1 of Windows' own",
                "For",
                "Entry",
                "Open Code Folder",
                "Inside a folder",
            ],
        ),
        (
            "services",
            [
                "6 services, 2 switched off, 1 not known to be on or off. Not shown: 2 of Microsoft's",
                "Running",
                "Service",
                "Media Library",
                "Show Microsoft's",
            ],
        ),
    ] {
        let drawn = texts(state);
        for want in wanted.into_iter().chain(["Enabled", "Publisher", "File"]) {
            assert!(has(&drawn, want), "{state}: {want} in {drawn:?}");
        }
    }
}

#[test]
fn each_state_says_what_happened() {
    for (state, want) in [
        ("tasks,none", "There are no scheduled tasks."),
        ("menu,none", "Nothing is added to the context menu."),
        ("services,none", "There are no services."),
        ("tasks,reading", "Reading the scheduled tasks…"),
        ("menu,reading", "Reading the context menu's entries…"),
        ("services,reading", "Reading the services…"),
        (
            "tasks,failed",
            "The list couldn't be read. Press F5 to try again.",
        ),
    ] {
        let drawn = texts(state);
        assert!(has(&drawn, want), "{state}: {want} in {drawn:?}");
    }
    // What couldn't be read, beside the list, whole.
    let drawn = texts("tasks,unread").join(" ");
    assert!(
        drawn.contains(
            r"Tasks that only administrators may see aren't here. Not read: \Example\Locked, Drives."
        ),
        "{drawn}"
    );
}

/// Late: what wasn't looked at is shown, and says so; each row has an icon.
#[test]
fn a_late_reading_hides_nothing_it_doesnt_know() {
    let (_, st) = shown("services,late");
    let list = &st.more.0[2];
    assert_eq!(list.items.iter().filter(|i| list.shows(i)).count(), 8);
    let last = list.items.last().unwrap().id;
    assert!(list.cell(last, 5).starts_with("Not read in time: C:\\"));
    assert!(list.items.iter().all(|i| list.icon(i.id).is_some()));
}

/// The tick shows Windows' own and hides them again; it changes nothing else.
#[test]
fn the_tick_shows_windows_own() {
    let (ctx, mut st) = shown("tasks");
    let before = frame(&ctx, &mut st, SIZE, vec![]);
    assert!(!has(&before, "ScheduledDefrag"));
    let with = click(&ctx, &mut st, TICK_AT);
    assert!(has(&with, "ScheduledDefrag"), "{with:?}");
    assert!(has(
        &with,
        "9 tasks, 1 switched off, 1 not known to be on or off"
    ));
    assert_eq!(click(&ctx, &mut st, TICK_AT), before);
}

/// A row stays selected when Windows' own come in around it.
#[test]
fn the_selection_stays_with_its_row() {
    let (ctx, mut st) = shown("tasks");
    frame(&ctx, &mut st, SIZE, vec![]);
    click(&ctx, &mut st, pos2(400.0, 205.0));
    let selected = |st: &State| {
        let list = &st.more.0[0];
        let ids: Vec<usize> = list.items.iter().map(|i| i.id).collect();
        list.table.list.sel.ids_in(&ids)
    };
    let one = selected(&st);
    assert_eq!(one.len(), 1);
    click(&ctx, &mut st, TICK_AT);
    assert_eq!(selected(&st), one);
}

fn row(id: &str, file: &str, rule: mcl_startup::Rule) -> Row {
    Row {
        id: id.into(),
        name: id.into(),
        on: Some(true),
        starts: "Every day".into(),
        running: None,
        notes: Vec::new(),
        runs: vec![mcl_startup::Runs::Command(file.into())],
        given: Some(Vec::new()),
        icon: None,
        package: None,
        publisher: None,
        rule,
    }
}

fn looked(own: bool) -> Looked {
    Looked {
        details: crate::tools::startup::Details {
            file: "x".into(),
            publisher: Some("Someone".into()),
            why: None,
            icon: Known::default(),
        },
        own,
    }
}

fn listed(rows: Vec<Row>) -> News<Told, Looked> {
    News::Rows(Ok(Listed {
        rows,
        ..Listed::default()
    }))
}

/// While the files are being looked at, an entry that may be Windows' own isn't shown yet, and one
/// that can't be is.
#[test]
fn what_may_be_windows_own_waits_until_it_is_known() {
    use mcl_startup::Rule;
    let task = |in_windows_folder| Rule::Task { in_windows_folder };
    let mut list = Shown::new(List::Tasks);
    list.stands = Some(Stands::Reading);
    list.news(listed(vec![
        row("maybe", "a", task(true)),
        row("own", "b", task(true)),
        row("mine", "c", task(false)),
    ]));
    let names = |list: &Shown| -> Vec<String> {
        let shown = list.items.iter().filter(|i| list.shows(i));
        shown.map(|i| i.row.name.clone()).collect()
    };
    assert_eq!(names(&list), ["mine"]);
    list.news(News::Detail(0, looked(false)));
    list.news(News::Detail(1, looked(true)));
    assert_eq!(names(&list), ["maybe", "mine"]);
    // News for a row that isn't there changes nothing.
    list.news(News::Detail(9, looked(true)));
    list.stands = Some(Stands::Done);
    list.items.retain(|i| i.row.name == "own");
    assert_eq!(list.message(), TASKS.only_own);
}

#[test]
fn a_new_reading_keeps_what_hasnt_changed() {
    let rule = mcl_startup::Rule::Service;
    let mut list = Shown::new(List::Services);
    list.news(listed(vec![row("a", "a", rule), row("b", "b", rule)]));
    list.news(News::Detail(0, looked(false)));
    list.news(News::Detail(1, looked(false)));
    let ids: Vec<usize> = list.items.iter().map(|i| i.id).collect();
    list.news(listed(vec![
        row("new", "n", rule),
        row("a", "a", rule),
        row("b", "other", rule),
    ]));
    assert_eq!([list.items[1].id, list.items[2].id], ids[..]);
    let known: Vec<bool> = list.items.iter().map(|i| i.looked.is_some()).collect();
    assert_eq!(known, [false, true, false]);
    // No list this time: the one from before stays, and the page says so.
    list.news(News::Rows(Err("no".into())));
    assert_eq!(list.items.len(), 3);
    assert!(list.said().contains("the one from before"));
    list.items.clear();
    list.stands = Some(Stands::Done);
    assert!(list.message().starts_with("Windows didn't give this list"));
}

/// A reading that was left behind: the next one starts with what it didn't come to.
#[test]
fn the_next_reading_goes_on_where_one_was_left_behind() {
    let rule = mcl_startup::Rule::Service;
    let rows = || ["a", "b", "c", "d"].map(|n| row(n, n, rule)).to_vec();
    let mut list = Shown::new(List::Services);
    let order_of = |before: &Before| order(&rows(), &before.known, &before.stuck);
    assert_eq!(order_of(&list.begin()), [0, 1, 2, 3]);
    list.news(listed(rows()));
    list.news(News::Detail(0, looked(false)));
    list.left_behind();
    assert_eq!(order_of(&list.begin()), [2, 3, 1, 0], "b was in the way");
    // The page counts along in the reading's own order.
    list.news(listed(rows()));
    for i in [2, 3] {
        list.news(News::Detail(i, looked(false)));
    }
    list.left_behind();
    assert_eq!(order_of(&list.begin()), [0, 2, 3, 1], "b again");
    list.news(listed(rows()));
    for i in [0, 2, 3, 1] {
        list.news(News::Detail(i, looked(false)));
    }
    assert_eq!(order_of(&list.begin()), [0, 1, 2, 3], "all of it was read");
    // Left behind before there was a list: nobody's fault.
    list.left_behind();
    assert!(list.stuck.is_empty());
}

#[test]
fn a_screen_reader_hears_the_name_first_then_the_rest() {
    let (_, st) = shown("services");
    let list = &st.more.0[2];
    assert_eq!(
        list.name(list.items[0].id),
        "Browser Elevation Service, on, running, When a program asks for it, \
         Example Browser Project, C:\\Program Files\\Browser\\elevation.exe"
    );
    let (_, st) = shown("tasks");
    let list = &st.more.0[0];
    assert_eq!(
        list.note(list.items[0].id).unwrap(),
        r"In Task Scheduler's folder \Example."
    );
    assert!(list.dim(list.items[1].id));
}

/// Long words beside the list end above the tick, in the narrowest window.
#[test]
fn what_is_said_beside_the_list_ends_above_the_tick() {
    let (ctx, mut st) = shown("menu");
    st.more.0[1].notes = vec!["many words ".repeat(80)];
    let drawn = frame(&ctx, &mut st, SIZE, vec![]);
    assert!(has(&drawn, "…"));
    assert!(has(&drawn, "Show Windows' own"));
}

/// Enable, Disable, Delete and Save are off on these tabs too.
#[test]
fn the_buttons_do_nothing() {
    for state in ["tasks", "menu", "services"] {
        let (ctx, mut st) = shown(state);
        let before = frame(&ctx, &mut st, SIZE, vec![]);
        for y in [119.0, 157.0, 195.0, 600.0] {
            assert_eq!(click(&ctx, &mut st, pos2(938.0, y)), before, "{state}");
        }
    }
}
