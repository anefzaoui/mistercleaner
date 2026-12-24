//! The page run headless: its states, what can be pressed, and what an act that isn't there does.

use super::*;
use crate::text::take_drawn;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput};
use mcl_restore::fake::{FakePc, FakeRestore};
use std::cell::RefCell;

const SIZE: (f32, f32) = (1008.0, 669.0);

/// One frame of the page; the texts it drew.
fn frame(ctx: &Context, st: &mut State, size: (f32, f32), events: Vec<Event>) -> Vec<String> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(size.0, size.1))),
        events,
        ..Default::default()
    };
    let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(size.0, size.1 - 42.0));
    // As if the page had been drawn in the frame before: nothing makes it read again.
    st.seen = Some(ctx.cumulative_frame_nr());
    take_drawn();
    let mut out = ctx.run_ui(input, |ui| restore(ui, area, st));
    out.textures_delta.clear();
    take_drawn().into_iter().map(|s| s.text).collect()
}

/// The page in the made-up state `which`.
fn shown(which: &str) -> (Context, State) {
    let (ctx, mut st) = (Context::default(), State::default());
    st.made_up(which);
    (ctx, st)
}

fn press(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

fn click(ctx: &Context, st: &mut State, at: Pos2) -> Vec<String> {
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(ctx, st, SIZE, vec![Event::PointerMoved(at)]);
    frame(ctx, st, SIZE, vec![button(true)]);
    frame(ctx, st, SIZE, vec![button(false)])
}

fn has(drawn: &[String], want: &str) {
    assert!(drawn.iter().any(|d| d == want), "{want:?} in {drawn:?}");
}

#[test]
fn the_points_and_the_drives_show_with_every_column() {
    let (ctx, mut st) = shown("1");
    let drawn = frame(&ctx, &mut st, SIZE, vec![]);
    for want in [
        "5 restore points, the newest made 2026-12-22 17:30",
        "Description",
        "Kind",
        "Date",
        "Number",
        "Before the new printer",
        "Made by hand",
        "2026-12-22 17:30",
        "46",
        "Windows (C:)",
        "On",
        "6.5 GB (54%)",
        "12 GB (5% of it)",
        "Files (D:)",
        "Off",
        "None",
    ] {
        has(&drawn, want);
    }
    assert_eq!(DriveRows(&st).share(0, 2), Some(6.5 / 12.0));
    assert_eq!(DriveRows(&st).share(0, 3), None);
}

#[test]
fn each_state_says_what_happened() {
    for (which, want) in [
        ("none", "There are no restore points yet."),
        (
            "off",
            "There are no restore points: System Restore is off on every drive.",
        ),
        ("policy", "Off by a policy"),
        (
            "rights",
            "Windows shows the restore points only to an administrator.",
        ),
        ("rights", "Administrators only"),
        ("server", "This Windows has no System Restore."),
        ("reading", "Reading the restore points…"),
        ("reading", "Reading the drives…"),
        (
            "late",
            "Windows didn't answer in time. Press F5 to try again.",
        ),
        ("late", "Not read in time"),
        (
            "failed",
            "The restore points couldn't be read: Windows gave an error (0x80041001). Press F5 to \
             try again.",
        ),
        ("dates", "Not known"),
        ("dates", "No description"),
        (
            "dates",
            "5 restore points, the newest made 2026-12-22 17:30. 1 more couldn't be read",
        ),
    ] {
        let (ctx, mut st) = shown(which);
        let drawn = frame(&ctx, &mut st, SIZE, vec![]);
        has(&drawn, want);
    }
}

/// Without the rights the page says what it can't read, what helps, and offers the prompt, which
/// isn't there yet; with them, none of that shows.
#[test]
fn missing_rights_are_said_with_what_helps() {
    let (ctx, mut st) = shown("rights");
    let drawn = frame(&ctx, &mut st, SIZE, vec![]);
    let all = drawn.join(" ");
    assert!(all.contains("Run as administrator"), "{all}");
    assert!(all.contains(RIGHTS_OFF), "{all}");
    has(&drawn, "Ask Windows...");
    // The protection was read all the same.
    has(&drawn, "On");
    let (ctx, mut st) = shown("1");
    let all = frame(&ctx, &mut st, SIZE, vec![]).join(" ");
    assert!(!all.contains("administrator"), "{all}");
}

/// Why the acts are off, and why the newest point stays, show whole at every size.
#[test]
fn the_reasons_show_whole() {
    for size in [SIZE, (1400.0, 900.0)] {
        for which in ["1", "rights"] {
            let (ctx, mut st) = shown(which);
            let all = frame(&ctx, &mut st, size, vec![]).join(" ");
            for want in [OFF, NEWEST, WIZARD, ROOM_NOTE] {
                assert!(all.contains(want), "{want} in {all}");
            }
        }
    }
}

#[test]
fn many_points_scroll() {
    let (ctx, mut st) = shown("many");
    let drawn = frame(&ctx, &mut st, SIZE, vec![]);
    has(&drawn, "Scheduled Checkpoint 60");
    assert!(!drawn.contains(&"Scheduled Checkpoint 1".to_string()));
    click(&ctx, &mut st, pos2(400.0, 200.0));
    frame(&ctx, &mut st, SIZE, vec![press(Key::End)]);
    let drawn = frame(&ctx, &mut st, SIZE, vec![]);
    has(&drawn, "Scheduled Checkpoint 1");
}

/// The date sorts by the moment and the number by its value; what isn't known comes last.
#[test]
fn the_columns_sort_by_what_they_mean() {
    let (_, st) = shown("dates");
    let rows = PointRows(&st);
    assert_eq!(rows.key(45, 2), SortKey::Missing);
    let moment = |id| match rows.key(id, 2) {
        SortKey::Num(n) => n,
        other => panic!("{other:?}"),
    };
    assert!(moment(46) > moment(38));
    assert_eq!(rows.key(41, 0), SortKey::Missing);
    assert_eq!(rows.key(46, 3), SortKey::Num(46.0));
}

#[test]
fn a_screen_reader_hears_a_row_whole() {
    let (_, st) = shown("1");
    assert_eq!(
        PointRows(&st).name(46),
        "Before the new printer, Made by hand, made 2026-12-22 17:30, number 46"
    );
    assert_eq!(
        DriveRows(&st).name(0),
        "Windows (C:), protection: On, room used: 6.5 GB (54%), limit: 12 GB (5% of it)"
    );
    assert_eq!(PointRows(&st).note(46), Some(Keep::Newest.says()));
    assert_eq!(PointRows(&st).note(45), None);
}

/// A new reading keeps the selection by the point's own number, and forgets a point that went.
#[test]
fn a_new_reading_keeps_the_selection() {
    let (ctx, mut st) = shown("1");
    // The second row.
    click(&ctx, &mut st, pos2(400.0, 168.0));
    assert_eq!(st.picked().unwrap().number, 45);
    let Some(Ok(mut points)) = st.points.clone() else {
        panic!("the points");
    };
    points.all.remove(0);
    st.take(Part::Points(Ok(points.clone()), Vec::new()));
    frame(&ctx, &mut st, SIZE, vec![]);
    assert_eq!(st.picked().unwrap().number, 45);
    points.all.remove(0);
    st.take(Part::Points(Ok(points), Vec::new()));
    frame(&ctx, &mut st, SIZE, vec![]);
    assert_eq!(st.picked(), None);
}

/// Coming back to the window asks no drive again (a sleeping disk would wake up); F5 does.
#[test]
fn the_window_used_again_reads_nothing_and_f5_reads() {
    let (ctx, mut st) = shown("none");
    for focused in [false, true] {
        frame(&ctx, &mut st, SIZE, vec![Event::WindowFocused(focused)]);
        assert!(st.list().is_empty(), "read again");
    }
    // In a test a reading gives the made-up points.
    frame(&ctx, &mut st, SIZE, vec![press(Key::F5)]);
    assert_eq!(st.list().len(), 5);
}

/// A drive that goes leaves the others their rows, and so the selection.
#[test]
fn a_drive_keeps_its_row_when_another_goes() {
    let (_, mut st) = shown("1");
    let mut drives = st.all_drives().to_vec();
    drives.remove(0);
    st.take(Part::Drives(Some(drives)));
    assert_eq!(DriveRows(&st).cell(1, 0), "Files (D:)");
    assert_eq!(DriveRows(&st).cell(0, 0), "");
}

/// Create, Remove and Ask Windows are off: a click opens no question and starts nothing. Restore
/// is on, and from made-up points it opens nothing either.
#[test]
fn the_buttons_that_are_off_do_nothing() {
    for which in ["1", "rights"] {
        let (ctx, mut st) = shown(which);
        st.point_list.list.sel.set(41);
        for y in [119.0, 157.0, 195.0, 542.0, 600.0] {
            click(&ctx, &mut st, pos2(938.0, y));
            assert!(st.asking.is_none(), "{which}, {y}");
            assert!(st.busy.is_none() && st.opening.is_none(), "{which}, {y}");
            assert_eq!(st.said, None, "{which}, {y}");
        }
    }
}

/// Whoever gets as far as "yes" is stopped by the constant itself: Windows is never reached.
#[test]
fn an_act_that_isnt_there_starts_nothing() {
    let (ctx, mut st) = shown("1");
    let point = st.list()[2].clone();
    for act in [Act::Make, Act::Remove(point)] {
        let on = there(&act);
        assert!(!on, "{act:?}");
        st.begin_on(&ctx, act, on, || -> FakeRestore {
            panic!("Windows was reached")
        });
        assert!(st.busy.is_none());
        assert!(st.said.as_ref().unwrap().contains("Nothing was changed"));
    }
}

/// The question names the point, and Escape closes it.
#[test]
fn the_question_names_the_point_and_closes() {
    let (ctx, mut st) = shown("ask-remove");
    frame(&ctx, &mut st, SIZE, vec![]);
    let all = frame(&ctx, &mut st, SIZE, vec![]).join(" ");
    for want in ["number 42", "2026-12-15 02:10", "This can't be undone"] {
        assert!(all.contains(want), "{want} in {all}");
    }
    frame(&ctx, &mut st, SIZE, vec![press(Key::Escape)]);
    assert!(st.asking.is_none());
    assert!(st.busy.is_none());
}

/// Waits for the act's thread (seen, not timed).
fn ended(st: &mut State) -> String {
    while !st.look_at_act() {
        std::thread::sleep(Duration::from_millis(1));
    }
    st.said.clone().unwrap()
}

/// With the constants on, as a test plays it: the acts run on a played System Restore, and the page
/// says how they ended.
#[test]
fn the_acts_run_on_a_played_windows() {
    let (ctx, mut st) = shown("1");
    let points = read::points(&FakePc::default()).unwrap();
    st.begin_on(&ctx, Act::Make, true, FakeRestore::default);
    assert!(st.busy.as_ref().unwrap().progress.is_some());
    assert_eq!(ended(&mut st), "The restore point is made.");
    let old = points.by_number(41).unwrap().clone();
    st.begin_on(&ctx, Act::Remove(old), true, FakeRestore::default);
    assert_eq!(ended(&mut st), "The restore point is removed.");
    let newest = points.newest().unwrap().clone();
    st.begin_on(&ctx, Act::Remove(newest), true, FakeRestore::default);
    assert!(ended(&mut st).starts_with("Nothing was removed. The newest"));
    // One that fails in itself is never said to be done.
    st.begin_on(&ctx, Act::Make, true, || -> FakeRestore {
        panic!("made up")
    });
    assert!(ended(&mut st).contains("isn't known"));
}

/// The reading tells the drives, then the points, then the room, and stops when nobody listens.
#[test]
fn the_reading_comes_in_pieces() {
    let told = RefCell::new(Vec::new());
    let local = |t: i64| Some(format!("at {t}"));
    let pc = FakePc::default();
    read_from(&pc, &local, &|n| {
        told.borrow_mut().push(n);
        true
    });
    let told = told.into_inner();
    let [
        News::Rows(Part::Drives(Some(first))),
        News::Rows(Part::Points(Ok(points), made)),
        News::Rows(Part::Room(last)),
    ] = &told[..]
    else {
        panic!("{told:?}");
    };
    assert!(first.iter().all(|d| d.room == Room::Reading));
    assert!(last.iter().all(|d| d.room != Room::Reading));
    assert_eq!((points.all.len(), made.len()), (5, 5));
    assert_eq!(made[0], "at 1797960600");

    let pc = FakePc::default();
    read_from(&pc, &local, &|_| false);
    assert!(pc.asked.borrow().is_empty(), "asked on with nobody there");
}

#[test]
fn a_share_never_rounds_to_nothing_or_all() {
    for (share, want) in [
        (0.0, "0"),
        (0.004, "under 1"),
        (0.546, "55"),
        (0.999, "99"),
        (1.0, "100"),
    ] {
        assert_eq!(percent(share), want);
    }
}
