//! The page run headless with made-up results, and one whole check of a made-up PC.

use super::*;
use crate::cleaning::state::made_up as custom;
use crate::text::take_drawn;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput};

const SIZE: (f32, f32) = (1008.0, 751.0);

/// One frame of the page with `events`: every text on it, whichever way it is drawn.
fn frame(ctx: &Context, st: &mut PageState, size: (f32, f32), events: Vec<Event>) -> Vec<String> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(size.0, size.1))),
        events,
        ..Default::default()
    };
    let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(size.0, size.1 - 42.0));
    take_drawn();
    let mut out = ctx.run_ui(input, |ui| health(ui, area, st));
    out.textures_delta.clear();
    let mut all: Vec<String> = take_drawn().into_iter().map(|s| s.text).collect();
    for s in &out.shapes {
        texts(&s.shape, &mut all);
    }
    all
}

fn texts(shape: &egui::Shape, all: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(t) => all.push(t.galley.text().to_string()),
        egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, all)),
        _ => {}
    }
}

/// The page in the made-up state `which`.
fn shown(which: &str) -> (Context, PageState) {
    let (ctx, mut st) = (Context::default(), PageState::default());
    ctx.set_fonts(crate::fonts());
    made_up(&mut st, which);
    st.startup.read_now(&ctx);
    let until = Instant::now() + Duration::from_secs(30);
    while st.startup.look(&ctx) {
        assert!(Instant::now() < until, "still reading");
        std::thread::sleep(Duration::from_millis(2));
    }
    frame(&ctx, &mut st, SIZE, vec![]);
    (ctx, st)
}

fn click(ctx: &Context, st: &mut PageState, at: Pos2) -> Vec<String> {
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(ctx, st, SIZE, vec![Event::PointerMoved(at)]);
    frame(ctx, st, SIZE, vec![button(true)]);
    frame(ctx, st, SIZE, vec![button(false)]);
    frame(ctx, st, SIZE, vec![])
}

fn has(all: &[String], want: &str) -> bool {
    all.iter().any(|s| s.contains(want))
}

/// The bottom buttons' middles, in a window of [`SIZE`].
fn bottom(x: f32) -> Pos2 {
    let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(SIZE.0, SIZE.1 - 42.0));
    let p = Place::new(area);
    pos2(if x > 500.0 { p.right(x) } else { p.x(x) }, p.bottom(598.0))
}

#[test]
fn each_state_says_what_it_is() {
    for (which, wants) in [
        ("cancelled", vec![CANCELLED, "Start"]),
        (
            "checking",
            vec!["Checking your PC", "Cancel", "2 of 4 answered"],
        ),
        (
            "summary",
            vec![
                SUMMARY,
                "Privacy",
                "Space",
                "Speed",
                "Security",
                "3 of 4",
                "off for the public network",
                "not built yet",
                CLEAN_OFF,
            ],
        ),
        ("clean", vec!["files to clean", "4 of 4"]),
        (
            "gaps",
            vec![
                "Couldn't be checked: Antivirus",
                "14 places couldn't be looked at",
                "It stopped before it was through",
                "Not read whole: HKLM:Run",
            ],
        ),
        ("failed", vec!["?", "not known", "didn't answer in time"]),
        ("privacy", vec!["Example Browser", "Internet Cache", "Back"]),
        ("space", vec!["Temporary Files", "Back"]),
        ("speed", vec!["Example Chat", "Open Tools > Startup"]),
        (
            "security",
            vec![PROGRAMS, "Not built yet", "Needs a look", OPEN],
        ),
        ("gaps-security", vec!["Not known"]),
    ] {
        let (ctx, mut st) = shown(which);
        let all = frame(&ctx, &mut st, SIZE, vec![]);
        for want in wants {
            assert!(has(&all, want), "{which}: {want} in {all:?}");
        }
    }
}

/// Every safe item unticked: the card, and the page behind it, say that nothing was looked at.
#[test]
fn unticked_items_are_never_shown_as_clean() {
    let (found, _) = demo::found("unticked").unwrap();
    for topic in [Topic::Privacy, Topic::Space] {
        let c = card_of(&found, topic);
        assert_eq!((&*c.number, &*c.counts), ("?", "not looked at"));
    }
    let (ctx, mut st) = shown("unticked-privacy");
    let all = frame(&ctx, &mut st, SIZE, vec![]);
    assert!(has(&all, "unticked on Custom Clean"), "{all:?}");
    assert!(!has(&all, "was found"), "{all:?}");
}

/// The page behind Speed says what was read, with a list and without one.
#[test]
fn speed_says_which_places_were_read() {
    for which in ["speed", "clean"] {
        let (ctx, mut st) = shown(which);
        st.health.open = Some(Topic::Speed);
        let all = frame(&ctx, &mut st, SIZE, vec![]);
        assert!(has(&all, STARTUP_PLACES), "{which}: {all:?}");
        assert!(!has(&all, "found that starts with Windows"), "{all:?}");
    }
}

/// Without a list, the page behind Speed gives the check's reason, and no key it doesn't have.
#[test]
fn speed_without_a_list_gives_the_reason() {
    let (ctx, mut st) = shown("failed");
    st.health.open = Some(Topic::Speed);
    let all = frame(&ctx, &mut st, SIZE, vec![]);
    assert!(has(&all, "didn't answer in time"), "{all:?}");
    assert!(!has(&all, "F5") && !has(&all, "Example Chat"), "{all:?}");
    // Places that weren't read, and nothing in the others: not "nothing was found".
    if let Stage::Done(found) = &mut st.health.stage {
        found.startup = Ok(mcl_health::cards::Startup {
            unread: vec!["HKCU:Run".into()],
            ..Default::default()
        });
    }
    let all = frame(&ctx, &mut st, SIZE, vec![]);
    assert!(has(&all, "didn't give the whole list"), "{all:?}");
}

/// The antivirus and the firewall have their own program's icon where Windows names one.
#[test]
fn a_protection_has_its_own_programs_icon() {
    let mut all = demo::protections();
    all[0].program = Some(r"C:\Program Files\Example Shield\av.exe".into());
    let rows = Protections::of(&all);
    assert_eq!(rows.icon(0).unwrap().exe, all[0].program);
    assert!((0..=all.len()).all(|id| rows.icon(id).is_some()));
}

/// A check that gave nothing: no card, and no row, reads as fine.
#[test]
fn nothing_known_is_never_shown_as_fine() {
    let (found, _) = demo::found("failed").unwrap();
    for topic in Topic::ALL {
        assert_eq!(card_of(&found, topic).number, "?", "{topic:?}");
    }
    let rows = Protections::of(&found.protections);
    for id in 0..=found.protections.len() {
        assert_ne!(rows.cell(id, 1), "On");
    }
}

/// Two ways to the same number: a card's and the sum of the rows behind it.
#[test]
fn a_cards_number_is_its_rows_sum() {
    let (found, _) = demo::found("summary").unwrap();
    for topic in [Topic::Privacy, Topic::Space] {
        let rows = Files::of(&found.items, topic);
        let ids = rows.largest_first();
        let bytes: u64 = ids
            .iter()
            .map(|id| rows.item(*id).unwrap().finding.bytes)
            .sum();
        assert_eq!(card_of(&found, topic).number, size_text(bytes));
        // The longest bar is the largest row's, and it comes first.
        assert_eq!(rows.share(ids[0], 2), Some(1.0));
        assert!(ids.iter().all(|id| rows.icon(*id).is_some()));
    }
}

#[test]
fn a_card_opens_its_page_and_back_closes_it() {
    let (ctx, mut st) = shown("summary");
    // The first card's button: 16 px in, 27 px above the card's foot.
    let p = Place::new(Rect::from_min_max(
        pos2(106.0, 60.0),
        pos2(SIZE.0, SIZE.1 - 42.0),
    ));
    let foot = p.y(124.0) + ((p.bottom(570.0) - p.y(124.0) - 14.0) / 2.0).floor();
    click(&ctx, &mut st, pos2(p.x(200.0), foot - 27.0));
    assert_eq!(st.health.open, Some(Topic::Privacy));
    click(&ctx, &mut st, bottom(180.0));
    assert_eq!(st.health.open, None);
    // Escape goes back too.
    st.health.open = Some(Topic::Speed);
    let escape = Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    };
    frame(&ctx, &mut st, SIZE, vec![escape]);
    assert_eq!(st.health.open, None);
}

/// Run Cleaner is off: a click on it changes nothing, on the summary and behind a card.
#[test]
fn run_cleaner_takes_no_click() {
    for which in ["summary", "privacy", "space"] {
        let (ctx, mut st) = shown(which);
        let before = (frame(&ctx, &mut st, SIZE, vec![]), st.health.open);
        let after = click(&ctx, &mut st, bottom(938.0));
        assert_eq!((after, st.health.open), before, "{which}");
        assert!(matches!(st.health.stage, Stage::Done(_)));
        assert!(st.go.is_none());
    }
}

#[test]
fn speed_leads_to_startup() {
    let (ctx, mut st) = shown("speed");
    click(&ctx, &mut st, bottom(918.0));
    assert!(st.go == Some((Section::Tools, "startup")));
}

/// Windows' page is asked for once, and one that didn't open is said (a test opens none).
#[test]
fn a_page_of_windows_that_didnt_open_is_said() {
    let (ctx, mut st) = shown("security");
    click(&ctx, &mut st, bottom(918.0));
    let until = Instant::now() + Duration::from_secs(30);
    while !st.health.not_opened {
        assert!(Instant::now() < until, "no answer");
        std::thread::sleep(Duration::from_millis(2));
        frame(&ctx, &mut st, SIZE, vec![]);
    }
    let all = frame(&ctx, &mut st, SIZE, vec![]);
    assert!(has(&all, "Windows didn't open its page."), "{all:?}");
}

/// What is wrong with the cards' words as drawn: cut short, outside every card, or over another.
fn faults(ctx: &Context, st: &mut PageState, size: (f32, f32)) -> Vec<String> {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(size.0, size.1))),
        ..Default::default()
    };
    let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(size.0, size.1 - 42.0));
    let mut out = ctx.run_ui(input, |ui| health(ui, area, st));
    out.textures_delta.clear();
    let mut words = Vec::new();
    for s in &out.shapes {
        placed(&s.shape, &mut words);
    }
    // The cards: the page's heading is above them, the buttons at the bottom are GDI's.
    let cards = cards(Place::new(area));
    words.retain(|(_, r, _)| r.bottom() > cards[0].top());
    assert!(words.len() >= 4 * 5, "{} texts", words.len());
    let mut wrong = Vec::new();
    for (i, (s, r, cut)) in words.iter().enumerate() {
        if *cut {
            wrong.push(format!("cut: {s}"));
        }
        if !cards.iter().any(|c| c.contains_rect(*r)) {
            wrong.push(format!("outside: {s}"));
        }
        for (other, o, _) in &words[i + 1..] {
            // Two lines' rectangles may share an edge.
            if r.shrink(1.0).intersects(o.shrink(1.0)) {
                wrong.push(format!("over each other: {s} / {other}"));
            }
        }
    }
    wrong
}

fn placed(shape: &egui::Shape, all: &mut Vec<(String, Rect, bool)>) {
    match shape {
        egui::Shape::Text(t) => {
            let at = t.galley.rect.translate(t.pos.to_vec2());
            all.push((t.galley.text().to_string(), at, t.galley.elided));
        }
        egui::Shape::Vec(v) => v.iter().for_each(|s| placed(s, all)),
        _ => {}
    }
}

/// Every word of every card shows whole, in the default window and a larger one.
#[test]
fn the_cards_words_fit() {
    for size in [SIZE, (1400.0, 900.0)] {
        for which in ["summary", "gaps", "failed", "clean", "unticked"] {
            let (ctx, mut st) = shown(which);
            frame(&ctx, &mut st, size, vec![]);
            let wrong = faults(&ctx, &mut st, size);
            assert!(wrong.is_empty(), "{which} {size:?}: {wrong:?}");
        }
    }
    // The check itself sees a text that doesn't fit.
    let (ctx, mut st) = shown("failed");
    if let Stage::Done(found) = &mut st.health.stage {
        found.startup = Err("A reason far too long for its card. ".repeat(40));
    }
    let wrong = faults(&ctx, &mut st, SIZE);
    assert!(wrong.iter().any(|w| w.starts_with("cut: ")), "{wrong:?}");
}

/// A whole check of a made-up PC in a temporary folder: the files are counted, nothing is
/// touched, and the protections are the made-up ones.
#[test]
fn a_check_looks_and_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join(r"Program Files\Delta")).unwrap();
    let log = tmp.path().join(r"Users\tester\AppData\Local\Delta\a.log");
    std::fs::create_dir_all(log.parent().unwrap()).unwrap();
    std::fs::write(&log, [0u8; 10]).unwrap();

    let (ctx, mut st) = (Context::default(), PageState::default());
    ctx.set_fonts(crate::fonts());
    st.custom = custom::page(tmp.path());
    frame(&ctx, &mut st, SIZE, vec![]);
    let start = pos2((106.0 + SIZE.0) / 2.0, 60.0 + 390.0);
    click(&ctx, &mut st, start);
    let until = Instant::now() + Duration::from_secs(60);
    while !matches!(st.health.stage, Stage::Done(_)) {
        assert!(Instant::now() < until, "still checking");
        assert!(!matches!(st.health.stage, Stage::Start | Stage::Cancelled));
        std::thread::sleep(Duration::from_millis(2));
        frame(&ctx, &mut st, SIZE, vec![]);
    }
    let Stage::Done(found) = &st.health.stage else {
        unreachable!()
    };
    let delta = found
        .items
        .iter()
        .find(|i| i.finding.label == "Delta Logs")
        .expect("the program's logs");
    assert_eq!((delta.finding.files, delta.finding.bytes), (1, 10));
    assert_eq!(delta.topic, Topic::Space);
    assert_eq!(found.protections, demo::protections());
    assert_eq!(found.startup.as_ref().unwrap().on, 10);
    assert_eq!(std::fs::read(&log).unwrap(), [0u8; 10]);
    // Custom Clean's own results are left as they were.
    assert!(matches!(st.custom.run, crate::cleaning::Run::Idle));
}

#[test]
fn cancel_ends_the_check_and_keeps_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (ctx, mut st) = (Context::default(), PageState::default());
    ctx.set_fonts(crate::fonts());
    st.custom = custom::page(tmp.path());
    let wake: Wake = Arc::new(|| {});
    let mut out = ctx.run_ui(RawInput::default(), |ui| {
        act(ui, &mut st, Asked::Start, &wake);
        act(ui, &mut st, Asked::Cancel, &wake);
    });
    out.textures_delta.clear();
    let all = frame(&ctx, &mut st, SIZE, vec![]);
    assert!(has(&all, CANCELLED), "{all:?}");
    assert!(matches!(st.health.stage, Stage::Cancelled));
    custom::settle(&mut st.custom, &wake);
}
