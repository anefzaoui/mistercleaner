//! The Startup page run headless with made-up entries: its states, and what a new reading keeps.

use super::*;
use crate::text::take_drawn;
use crate::tools::startup::Place as From;
use egui::{Context, Key, RawInput, pos2};

fn area(w: f32, h: f32) -> Rect {
    Rect::from_min_max(pos2(106.0, 60.0), pos2(w, h - 42.0))
}

/// One frame of the page; the texts it drew.
fn frame(ctx: &Context, st: &mut State, size: (f32, f32), events: Vec<egui::Event>) -> Vec<String> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(size.0, size.1))),
        events,
        ..Default::default()
    };
    take_drawn();
    let mut out = ctx.run_ui(input, |ui| startup(ui, area(size.0, size.1), st));
    out.textures_delta.clear();
    take_drawn().into_iter().map(|s| s.text).collect()
}

/// The page in the made-up state `which`: its own readings don't start.
fn shown(which: &str) -> (Context, State) {
    let (ctx, mut st) = (Context::default(), State::default());
    st.made_up(which);
    still(&ctx, &mut st);
    (ctx, st)
}

/// As if the page had been drawn in the frame before: nothing makes it read this PC.
fn still(ctx: &Context, st: &mut State) {
    st.due.still(ctx);
}

const SIZE: (f32, f32) = (1008.0, 669.0);

#[test]
fn the_list_shows_every_column_and_the_count() {
    let (ctx, mut st) = shown("1");
    let drawn = frame(&ctx, &mut st, SIZE, vec![]);
    for want in [
        "12 entries, 2 switched off. Account: someone",
        "Enabled",
        "Key",
        "Program",
        "Publisher",
        "File",
        "Example Chat",
        "HKCU:Run",
        "Startup User",
        "Example Software Ltd",
        "Yes",
        "No",
    ] {
        assert!(drawn.iter().any(|d| d == want), "{want} in {drawn:?}");
    }
}

#[test]
fn each_state_says_what_happened() {
    for (which, want) in [
        ("none", "Nothing starts with Windows."),
        ("reading", "Reading what starts with Windows…"),
        (
            "failed",
            "The list couldn't be read. Press F5 to try again.",
        ),
        ("unread", "Windows didn't give this list."),
        (
            "unread",
            "Programs that start with Windows. Account: someone. Not read: HKCU:Run, HKLM:Run",
        ),
        ("tasks", TABS[1].3),
        ("menu", TABS[2].3),
        ("services", TABS[3].3),
    ] {
        let (ctx, mut st) = shown(which);
        let drawn = frame(&ctx, &mut st, SIZE, vec![]);
        assert!(
            drawn.iter().any(|d| d == want),
            "{which}: {want} in {drawn:?}"
        );
    }
    // Late with rows: the ones whose file wasn't reached say so, the others stay whole.
    let (_, st) = shown("late");
    assert!(st.cell(st.items[0].id, 4).starts_with("\"C:\\"));
    assert!(
        st.cell(st.items[5].id, 4)
            .starts_with("Not read in time: C:\\")
    );
    let icons = st.items.iter().all(|i| st.icon(i.id).is_some());
    assert!(icons, "each row has an icon");
}

/// What there is to say beside the list shows whole in the narrowest and a larger window.
#[test]
fn the_reason_for_the_buttons_shows_whole() {
    for size in [SIZE, (1400.0, 900.0)] {
        let (ctx, mut st) = shown("1");
        let drawn = frame(&ctx, &mut st, size, vec![]).join(" ");
        let words = format!("{} {OFF}", switching::NOTHING_SELECTED);
        assert!(drawn.contains(&words), "{drawn}");
    }
}

/// The longest of the ordinary answers ends above the button at the column's end.
#[test]
fn an_open_switch_is_said_whole() {
    let (ctx, mut st) = shown("open");
    let said = st.switching.said().expect("something is said").to_string();
    let drawn = frame(&ctx, &mut st, SIZE, vec![]).join(" ");
    assert!(drawn.contains(&said), "{drawn}");
    assert!(said.contains("may be switched off or not"), "{said}");
    let words = format!(
        "{said} Undo takes back: {}.",
        st.switching.undoable().unwrap()
    );
    let mut lines = 0;
    let mut out = ctx.run_ui(RawInput::default(), |ui| {
        lines = crate::pages::table::wrap(ui, &words, 117.0).len();
    });
    out.textures_delta.clear();
    assert!(260.0 + 14.0 * lines as f32 <= 584.0, "{lines} lines");
}

/// A new reading: an entry keeps its number and what was known of it; a changed command
/// doesn't; one that went is gone.
#[test]
fn a_new_reading_keeps_what_hasnt_changed() {
    let made = |name: &str, command: &str| Entry::made_up(From::AccountRun, true, name, command);
    let listed = |entries| Listed {
        entries,
        ..Listed::default()
    };
    let details = |file: &str| Details {
        file: file.into(),
        publisher: Some("Someone".into()),
        why: None,
        icon: Known::default(),
    };
    let mut st = State::default();
    st.news(News::Rows(listed(vec![
        made("a", "a.exe"),
        made("b", "b.exe"),
        made("c", "c.exe"),
    ])));
    for i in 0..3 {
        st.news(News::Detail(i, details("x")));
    }
    let ids: Vec<usize> = st.items.iter().map(|i| i.id).collect();
    st.news(News::Rows(listed(vec![
        made("0", "new.exe"),
        made("b", "b.exe"),
        made("c", "other.exe"),
    ])));
    assert_eq!((st.items[1].id, st.items[2].id), (ids[1], ids[2]));
    assert!(!ids.contains(&st.items[0].id));
    let known: Vec<bool> = st.items.iter().map(|i| i.details.is_some()).collect();
    assert_eq!(known, [false, true, false]);
    // News for a row that isn't there changes nothing.
    st.news(News::Detail(9, details("y")));
    assert_eq!(st.items.len(), 3);
}

#[test]
fn a_screen_reader_hears_the_name_first_then_the_rest() {
    let (_, st) = shown("1");
    assert_eq!(
        st.name(st.items[1].id),
        "Game Launcher, off, Starts each time this account signs in, Sample Games, \
         C:\\Games\\Launcher\\launcher.exe -silent"
    );
    assert_eq!(
        st.note(st.items[1].id).unwrap(),
        "Starts each time this account signs in, but is switched off"
    );
}

#[test]
fn what_isnt_known_or_was_cut_is_said() {
    let mut unknown = Entry::made_up(From::AccountRun, true, "Chat", "c.exe");
    unknown.on = None;
    let mut st = State::default();
    st.rows(Listed {
        entries: vec![unknown],
        cut: vec!["HKCU:Run"],
        ..Listed::default()
    });
    assert_eq!(
        st.summary(),
        "1 entry, 1 not known to be on or off. Only the first 5,000 of: HKCU:Run"
    );
    let id = st.items[0].id;
    assert_eq!(st.cell(id, 0), "Unknown");
    assert!(!st.dim(id));
    assert!(st.name(id).contains("not known to be on or off"));
    assert!(st.note(id).unwrap().contains("couldn't be read"));
}

/// The tabs are clicked, and the list's page comes back as it was.
#[test]
fn a_click_shows_another_tab() {
    let (ctx, mut st) = shown("1");
    frame(&ctx, &mut st, SIZE, vec![]);
    let p = pos2(490.0, 120.0);
    let button = |pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::default(),
    };
    still(&ctx, &mut st);
    frame(
        &ctx,
        &mut st,
        SIZE,
        vec![egui::Event::PointerMoved(p), button(true)],
    );
    still(&ctx, &mut st);
    let drawn = frame(&ctx, &mut st, SIZE, vec![button(false)]);
    assert_eq!(st.tab, 1);
    assert!(drawn.iter().any(|d| d == TABS[1].3));
}

/// The list is read when the page opens, when the window is used again and with F5; not in every
/// frame. (A test's own reading is the made-up list.)
#[test]
fn the_list_is_read_when_the_page_opens_when_the_window_is_back_and_with_f5() {
    let (ctx, mut st) = (Context::default(), State::default());
    let run = |st: &mut State, focused: bool, events: Vec<egui::Event>| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(SIZE.0, SIZE.1))),
            focused,
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| startup(ui, area(SIZE.0, SIZE.1), st));
        out.textures_delta.clear();
        // Emptied after each look, so that only a new reading fills it.
        !std::mem::take(&mut st.items).is_empty()
    };
    let f5 = egui::Event::Key {
        key: Key::F5,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::default(),
    };
    assert!(run(&mut st, true, vec![]), "opened");
    assert!(!run(&mut st, true, vec![]), "shown on");
    assert!(run(&mut st, true, vec![f5]), "F5");
    assert!(!run(&mut st, false, vec![]), "another window is used");
    assert!(run(&mut st, true, vec![]), "back");
    // Another page was shown in between.
    st.due.away();
    assert!(run(&mut st, true, vec![]), "opened again");
}

/// With nothing selected every button is off: a click on each changes nothing and starts nothing.
#[test]
fn without_a_selection_the_buttons_do_nothing() {
    let (ctx, mut st) = shown("1");
    let before: Vec<Entry> = st.items.iter().map(|i| i.entry.clone()).collect();
    for y in [119.0, 157.0, 195.0, 233.0, 600.0] {
        for pressed in [true, false] {
            let p = pos2(938.0, y);
            let button = egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::default(),
            };
            still(&ctx, &mut st);
            let mut out = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(SIZE.0, SIZE.1))),
                    events: vec![egui::Event::PointerMoved(p), button],
                    ..Default::default()
                },
                |ui| startup(ui, area(SIZE.0, SIZE.1), &mut st),
            );
            out.textures_delta.clear();
            assert!(out.platform_output.commands.is_empty());
        }
    }
    let after: Vec<Entry> = st.items.iter().map(|i| i.entry.clone()).collect();
    assert_eq!(before, after);
    assert_eq!(st.tab, 0);
}

/// Frames until `there`.
fn until(ctx: &Context, st: &mut State, there: impl Fn(&State) -> bool) -> Vec<String> {
    let end = Instant::now() + std::time::Duration::from_secs(60);
    loop {
        still(ctx, st);
        let drawn = frame(ctx, st, SIZE, vec![]);
        if there(st) {
            return drawn;
        }
        assert!(Instant::now() < end, "it didn't come");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// A click on Disable asks first; after a yes the record is written and the list read again.
#[test]
fn disable_asks_then_switches_and_reads_the_list_again() {
    use mcl_changes::fake::FakeSystem;
    use mcl_changes::{RegKey, RegRoot};
    let (ctx, mut st) = shown("1");
    let (system, dir) = (FakeSystem::new(), tempfile::tempdir().unwrap());
    let (s, d) = (system.clone(), dir.path().to_path_buf());
    let entry = st.items[0].entry.clone();
    let mine = switching::tests::Entries::of(&[(&entry.name, &entry.command)]);
    let watch = mine.watch(&system);
    st.switching = Switching::with(
        Box::new(move |_| crate::own_changes::made_up(&d, s.clone())),
        watch,
    );
    frame(&ctx, &mut st, SIZE, vec![]);
    let id = st.items[0].id;
    assert_eq!(st.items[0].entry.name, "Example Chat");
    st.table.list = crate::list::ListState::with(crate::list::Selection::one(id));
    let at = pos2(938.0, 157.0);
    for pressed in [true, false] {
        still(&ctx, &mut st);
        let button = egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        let events = vec![egui::Event::PointerMoved(at), button];
        frame(&ctx, &mut st, SIZE, events);
    }
    until(&ctx, &mut st, |st| st.switching.shows_a_question());
    let drawn = frame(&ctx, &mut st, SIZE, vec![]).join("|");
    assert!(drawn.contains("Example Chat: switched off."), "{drawn}");
    let key = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    let key = RegKey::new(RegRoot::CurrentUser, key);
    assert_eq!(
        system.value(&key, "Example Chat"),
        None,
        "not before the yes"
    );
    st.items.clear();
    st.switching.answer(true);
    let drawn = until(&ctx, &mut st, |st| st.switching.idle()).join(" ");
    assert_eq!(
        system.value(&key, "Example Chat").map(|v| v.data[0]),
        Some(3)
    );
    assert_eq!(st.items.len(), 12, "read again");
    assert!(drawn.contains("Example Chat is switched off."), "{drawn}");
}

/// Another Mister Cleaner makes a change: the page says so under Undo, and looks again when the
/// window is used again.
#[test]
fn what_can_be_undone_is_looked_up_again() {
    use mcl_changes::fake::FakeSystem;
    let (ctx, mut st) = shown("1");
    let (system, dir) = (FakeSystem::new(), tempfile::tempdir().unwrap());
    let act = crate::own_changes::Act::SwitchStartup;
    let other = crate::own_changes::door::tried(act, dir.path(), system.clone());
    let watch = switching::tests::Entries::of(&[]).watch(&system);
    let at = dir.path().to_path_buf();
    st.switching = Switching::with(
        Box::new(move |_| crate::own_changes::made_up(&at, system.clone())),
        watch,
    );
    st.switching.look(&ctx);
    let drawn = until(&ctx, &mut st, |st| st.switching.unclear().is_some()).join(" ");
    assert!(drawn.contains("isn't known yet"), "{drawn}");
    drop(other);
    let drawn = until(&ctx, &mut st, |st| st.switching.idle()).join(" ");
    assert!(
        drawn.contains("isn't known yet"),
        "nothing was due: {drawn}"
    );
    st.due.away();
    frame(&ctx, &mut st, SIZE, vec![]);
    until(&ctx, &mut st, |st| {
        st.switching.idle() && st.switching.unclear().is_none()
    });
    assert_eq!(st.switching.no_undo(), Some("There is no switch to undo."));
}

/// A screen reader changes nothing under the question: not the tab, not what is selected.
#[test]
fn a_reader_changes_nothing_under_the_question() {
    use egui::accesskit::{Action, ActionRequest, NodeId, Role, TreeId};
    let (ctx, mut st) = shown("ask");
    ctx.enable_accesskit();
    let run = |st: &mut State, events: Vec<egui::Event>| {
        still(&ctx, st);
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(SIZE.0, SIZE.1))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| startup(ui, area(SIZE.0, SIZE.1), st));
        out.textures_delta.clear();
        out.platform_output.accesskit_update.expect("a tree").nodes
    };
    let click = |target_node: NodeId| {
        vec![egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::Click,
            target_tree: TreeId::ROOT,
            target_node,
            data: None,
        })]
    };
    run(&mut st, vec![]);
    let nodes = run(&mut st, vec![]);
    assert!(nodes.iter().any(|(_, n)| n.role() == Role::Dialog));
    let id = st.items[3].id;
    let row = crate::list::access::row_id(Id::unique("tools-startup"), id).accesskit_id();
    let row = nodes.iter().find(|(n, _)| *n == row);
    let tab = nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Tab && n.label() == Some(TABS[1].0));
    let switch = nodes.iter().find(|(_, n)| n.label() == Some("Disable"));
    let before = format!("{:?}", st.table.list.sel);
    for (id, n) in [row, tab, switch].map(|n| n.expect("its node")) {
        assert!(n.is_disabled(), "{:?}", n.label());
        run(&mut st, click(*id));
        run(&mut st, vec![]);
        assert_eq!(
            format!("{:?}", st.table.list.sel),
            before,
            "{:?}",
            n.label()
        );
        assert_eq!(st.tab, 0, "{:?}", n.label());
        assert!(st.switching.shows_a_question());
    }
    // Answered, the page is there again.
    st.switching.answer(false);
    run(&mut st, vec![]);
    run(&mut st, vec![]);
    run(&mut st, click(tab.expect("its node").0));
    assert_eq!(st.tab, 1);
}
