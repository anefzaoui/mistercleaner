//! The Windows Update page run headless with made-up answers: its states, what asks what, and an
//! act's whole way against a made-up system. This PC's Windows Update is never asked: a test's
//! page has the made-up source from the start.

use std::sync::atomic::{AtomicUsize, Ordering};

use egui::{Context, RawInput};

use super::*;
use crate::text::take_drawn;

const SIZE: (f32, f32) = (1008.0, 669.0);

fn area(w: f32, h: f32) -> Rect {
    Rect::from_min_max(pos2(260.0, 60.0), pos2(w, h - 42.0))
}

/// One frame of the page; the texts it drew.
fn frame(ctx: &Context, st: &mut State, size: (f32, f32), events: Vec<egui::Event>) -> Vec<String> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(size.0, size.1))),
        events,
        ..Default::default()
    };
    take_drawn();
    let mut out = ctx.run_ui(input, |ui| winupdate(ui, area(size.0, size.1), st));
    out.textures_delta.clear();
    take_drawn().into_iter().map(|s| s.text).collect()
}

/// The page in the made-up state `which`.
fn shown(which: &str) -> (Context, State) {
    let (ctx, mut st) = (Context::default(), State::default());
    st.standing = (st.source.standing)();
    demo::show(&mut st, which);
    st.lay_all();
    // As if it had been drawn in the frame before.
    st.seen = Some(ctx.cumulative_frame_nr());
    (ctx, st)
}

/// Frames until nothing is going on any more.
fn settle(ctx: &Context, st: &mut State) -> Vec<String> {
    loop {
        let drawn = frame(ctx, st, SIZE, vec![]);
        if !st.is_busy() {
            return drawn;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn the_page_asks_nothing_until_the_button_is_pressed() {
    let (ctx, mut st) = (Context::default(), State::default());
    for _ in 0..3 {
        let drawn = frame(&ctx, &mut st, SIZE, vec![]).join(" ");
        assert!(drawn.contains("Nothing was asked yet."), "{drawn}");
        assert!(drawn.contains("over the internet"), "{drawn}");
        assert!(matches!(st.offered, Asked::Not));
    }
    // Nor does F5, which goes for the lists on this PC only.
    let f5 = egui::Event::Key {
        key: Key::F5,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    };
    frame(&ctx, &mut st, SIZE, vec![f5]);
    assert!(matches!(st.offered, Asked::Not));

    st.ask(&ctx);
    let drawn = settle(&ctx, &mut st).join(" ");
    assert!(drawn.contains("Security"), "{drawn}");
    assert!(matches!(st.offered, Asked::Have(_)));
    assert!(matches!(st.installed, Asked::Not));
}

#[test]
fn the_lists_on_this_pc_are_read_when_their_tab_opens() {
    let (ctx, mut st) = shown("new");
    st.tab = Tab::Installed;
    settle(&ctx, &mut st);
    assert!(matches!(st.installed, Asked::Have(_)));
    st.tab = Tab::History;
    settle(&ctx, &mut st);
    assert!(matches!(st.history, Asked::Have(_)));
    assert!(matches!(st.offered, Asked::Not), "nothing went online");
}

#[test]
fn each_state_says_what_happened() {
    for (which, want) in [
        ("asking", "Asking the update service."),
        ("none", "Windows offers nothing."),
        ("offline", "Try again later."),
        ("off", "Turn it on in Windows' Services"),
        ("partly", "Not everything answered"),
        ("partly", "2 more couldn't be read"),
        ("partly", "Windows waits for a restart"),
        ("managed", "updates.example.com"),
        ("win7", "Windows 7"),
        ("hidden", "Example Printer"),
        ("installed", "KB5970001"),
        ("history", "4 entries, 1 failed."),
        ("list", "Source: Microsoft Update."),
        ("question", "Install"),
        ("terms", "Example licence terms."),
        ("nopoint", "Go on without a restore point?"),
        (
            "results",
            "2 done, 1 failed. Windows has to restart to finish.",
        ),
    ] {
        let (ctx, mut st) = shown(which);
        let mut drawn = frame(&ctx, &mut st, SIZE, vec![]);
        // What a row or its note says without being drawn whole.
        for view in &st.views {
            for id in &view.ids {
                drawn.push(view.name(*id));
                drawn.extend(view.note(*id));
            }
        }
        let all = drawn.join(" ");
        assert!(all.contains(want), "{which}: {want} in {all}");
    }
}

/// The reason for the buttons shows whole, in the narrowest window and a larger one.
#[test]
fn the_reason_for_the_buttons_shows_whole() {
    for size in [SIZE, (1400.0, 900.0)] {
        for which in ["list", "hidden", "installed", "managed"] {
            let (ctx, mut st) = shown(which);
            let drawn = frame(&ctx, &mut st, size, vec![]).join(" ");
            assert!(drawn.contains(OFF), "{which}: {drawn}");
        }
        let (ctx, mut st) = shown("history");
        let drawn = frame(&ctx, &mut st, size, vec![]).join(" ");
        assert!(!drawn.contains(OFF), "the history has no act: {drawn}");
    }
}

#[test]
fn rows_stand_under_their_groups_and_hidden_ones_apart() {
    let (_, st) = shown("list");
    let view = &st.views[Tab::Offered as usize];
    let heads: Vec<String> = view
        .ids
        .iter()
        .filter(|id| **id < FIRST_ROW)
        .map(|id| view.heading(*id))
        .collect();
    assert_eq!(heads.len(), view.levels.iter().filter(|l| **l == 0).count());
    assert!(heads[0].starts_with("Security"), "{heads:?}");
    assert!(
        heads.iter().any(|h| h == "Drivers: 2 updates, 92 MB"),
        "{heads:?}"
    );
    assert_eq!(view.rows.len(), 7);
    assert_eq!(st.views[Tab::Hidden as usize].rows.len(), 2);
    let icons = view
        .rows
        .iter()
        .all(|r| r.icon.exe.is_some() || r.icon.device.is_some());
    assert!(icons, "each row has an icon");
}

#[test]
fn a_new_answer_keeps_the_selection_by_the_updates_id() {
    let (_, mut st) = shown("list");
    let view = &mut st.views[Tab::Offered as usize];
    let id = view.numbers["00000000-0000-4000-8000-000000000005"];
    view.table.list.sel.set(id);
    let Asked::Have(a) = &mut st.offered else {
        panic!("made up")
    };
    a.updates.remove(0);
    a.updates.reverse();
    st.lay(Tab::Offered);
    let chosen: Vec<String> = st.chosen().into_iter().map(|u| u.title).collect();
    assert_eq!(chosen, ["Example Devices - Net - 12.18.9.23"]);
}

#[test]
fn versions_and_sizes_sort_by_what_they_say() {
    let (_, st) = shown("list");
    let rows = &st.views[Tab::Offered as usize].rows;
    let of = |title: &str| rows.iter().find(|r| r.title().contains(title)).unwrap();
    assert_eq!(of("Net - ").cell(3), "12.18.9.23");
    assert_eq!(of("Sample Audio").cell(3), "Not given");
    assert_eq!(of("Cumulative").cell(3), "", "no driver, no version");
    assert!(matches!(of("Sample Audio").sort(3), SortKey::Missing));
    assert!(matches!(of("Cumulative").sort(1), SortKey::Num(n) if n == (812u64 << 20) as f64));
}

/// While the acts are off nothing asks and nothing starts, however it is called.
#[test]
fn an_act_that_is_off_never_starts() {
    let (ctx, mut st) = shown("list");
    st.on = |_| false;
    let view = &mut st.views[Tab::Offered as usize];
    view.table.list.sel.set(FIRST_ROW);
    assert_eq!(st.chosen().len(), 1);
    st.ask_about(Act::Install);
    assert!(matches!(st.acting, Acting::No));
    let plan = Plan::new(Act::Install, &st.chosen());
    st.go(&ctx, plan, false);
    assert!(matches!(st.acting, Acting::No));
}

/// An act's whole way: the question, no restore point, the second question, the results.
#[test]
fn an_act_asks_then_says_what_became_of_each_update() {
    static CALLS: AtomicUsize = AtomicUsize::new(0);
    let (ctx, mut st) = shown("list");
    st.on = |_| true;
    st.source.change = |plan, without, tell, _| {
        CALLS.fetch_add(1, Ordering::SeqCst);
        if !without {
            return Report::NoRestorePoint("made up".into());
        }
        tell(0, 50);
        let each = |_: &Update| Became::Done { restart: true };
        Report::Ran(plan.takes.iter().map(each).collect())
    };
    st.views[0].table.list.sel.set(FIRST_ROW);
    st.ask_about(Act::Install);
    let Acting::Asking { plan, no_point, .. } = &st.acting else {
        panic!("no question")
    };
    assert!(no_point.is_none());
    let plan = plan.clone();
    assert_eq!(CALLS.load(Ordering::SeqCst), 0, "nothing before the answer");

    st.go(&ctx, plan.clone(), false);
    settle(&ctx, &mut st);
    let Acting::Asking { no_point, .. } = &st.acting else {
        panic!("no second question")
    };
    assert_eq!(no_point.as_deref(), Some("made up"));

    st.go(&ctx, plan.clone(), true);
    settle(&ctx, &mut st);
    assert!(matches!(st.acting, Acting::No));
    assert_eq!(CALLS.load(Ordering::SeqCst), 2);
    let last = st.last.as_deref().unwrap();
    assert!(last.contains("1 done. Windows has to restart"), "{last}");
    let view = &st.views[0];
    assert!(view.results);
    assert!(view.row(FIRST_ROW).unwrap().result.is_some());
    // The other columns keep their places beside the new one.
    let cols = view.cols(Tab::Offered);
    let size = cols.iter().position(|c| c.title == "Size").unwrap();
    assert_eq!(view.own(size), Some(1));
}

/// A stop ends the question, and the page says so.
#[test]
fn a_stop_ends_the_question() {
    let (ctx, mut st) = shown("asking");
    assert!(st.is_busy());
    st.stop();
    assert!(st.is_stopping());
    let drawn = settle(&ctx, &mut st).join(" ");
    assert!(drawn.contains("Stopped. Nothing was changed."), "{drawn}");
}

/// A question that never comes back, not even after a stop, is let go of: the other lists open, and
/// it can be asked again.
#[test]
fn a_question_that_never_ends_doesnt_lock_the_page() {
    let (ctx, mut st) = shown("new");
    st.source.search = |what, _| {
        if what == What::Installed {
            return Ok(demo::installed());
        }
        loop {
            std::thread::park();
        }
    };
    st.ask(&ctx);
    frame(&ctx, &mut st, SIZE, vec![]);
    assert!(st.is_busy());
    // Without a stop it goes on: a long search is no fault.
    st.patience = Duration::ZERO;
    frame(&ctx, &mut st, SIZE, vec![]);
    assert!(st.is_busy());

    st.stop();
    std::thread::sleep(Duration::from_millis(5));
    let drawn = frame(&ctx, &mut st, SIZE, vec![]).join(" ");
    assert!(!st.is_busy());
    assert!(drawn.contains("let go of the question"), "{drawn}");
    st.tab = Tab::Installed;
    st.patience = super::PATIENCE;
    settle(&ctx, &mut st);
    assert!(matches!(st.installed, Asked::Have(_)));
    st.tab = Tab::Offered;
    st.source = demo::SOURCE;
    st.ask(&ctx);
    settle(&ctx, &mut st);
    assert!(matches!(st.offered, Asked::Have(_)));
}

/// An act that never comes back lets the lists go on, but no other act starts beside it.
#[test]
fn an_act_that_never_ends_keeps_only_the_other_acts_off() {
    let (ctx, mut st) = shown("list");
    st.on = |_| true;
    st.source.change = |_, _, _, _| {
        loop {
            std::thread::park();
        }
    };
    st.views[0].table.list.sel.set(FIRST_ROW);
    let plan = Plan::new(Act::Install, &st.chosen());
    st.go(&ctx, plan.clone(), false);
    st.stop();
    st.patience = Duration::ZERO;
    std::thread::sleep(Duration::from_millis(5));
    frame(&ctx, &mut st, SIZE, vec![]);
    assert!(!st.is_busy());
    st.ask_about(Act::Hide);
    assert!(matches!(st.acting, Acting::Left { .. }));
    st.go(&ctx, plan, false);
    assert!(matches!(st.acting, Acting::Left { .. }));
}

/// A list on this PC isn't blank while a search keeps it waiting.
#[test]
fn a_list_that_waits_for_the_search_says_so() {
    for tab in [Tab::Installed, Tab::History] {
        let (ctx, mut st) = shown("asking");
        st.tab = tab;
        let drawn = frame(&ctx, &mut st, SIZE, vec![]).join(" ");
        assert!(drawn.contains("once the check"), "{tab:?}: {drawn}");
    }
}

/// No sentence tells to try again twice.
#[test]
fn a_failure_says_once_to_try_again() {
    for code in [0x8024_402C_u32, 0x8024_4022, 0x8024_0016, 0x8024_000B] {
        let said = fail_text(Fail::Code(code as i32));
        assert!(said.to_lowercase().matches("again").count() <= 1, "{said}");
    }
}

/// The made-up source changes nothing, whatever it is asked.
#[test]
fn the_made_up_source_does_no_act() {
    let plan = Plan::new(Act::Install, &demo::offered().updates);
    let report = (demo::SOURCE.change)(&plan, true, &|_, _| {}, &|| false);
    assert!(matches!(report, Report::Refused(_)));
}
