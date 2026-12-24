//! The Registry page run headless over the made-up PC: its states, ticks, menu and saving.

use super::*;
use crate::text::take_drawn;
use egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput};

const SIZE: (f32, f32) = (1008.0, 669.0);

struct Page {
    ctx: Context,
    st: State,
    time: f64,
    /// What the last frame drew.
    shapes: Vec<egui::epaint::ClippedShape>,
    /// What the last frame told a screen reader, when one is on.
    told: Option<egui::accesskit::TreeUpdate>,
}

impl Page {
    /// The page in the made-up state `which`.
    fn shown(which: &str) -> Page {
        let mut page = Page {
            ctx: Context::default(),
            st: State::default(),
            time: 0.0,
            shapes: Vec::new(),
            told: None,
        };
        page.st.started = true;
        page.st.account = Some("someone".into());
        page.st.start(&page.ctx);
        page.st.show_state(which);
        page.frame(vec![]);
        page
    }

    /// One frame; the texts it drew and where.
    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Pos2)> {
        // A press this long is still a click, and two clicks are no double click.
        self.time += 0.25;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(SIZE.0, SIZE.1))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        take_drawn();
        let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(SIZE.0, SIZE.1 - 42.0));
        let st = &mut self.st;
        let mut out = self.ctx.run_ui(input, |ui| registry(ui, area, st));
        out.textures_delta.clear();
        self.shapes = out.shapes;
        self.told = out.platform_output.accesskit_update.take();
        take_drawn().into_iter().map(|s| (s.text, s.pos)).collect()
    }

    fn click(&mut self, at: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
    }

    fn key(&mut self, key: Key) {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![event(true), event(false)]);
    }

    /// Whether the last frame drew a focus mark around `r`.
    fn marks(&self, r: Rect) -> bool {
        self.shapes.iter().any(|s| match &s.shape {
            egui::Shape::Mesh(mesh) => mesh.calc_bounds() == r,
            _ => false,
        })
    }

    fn says(&mut self, want: &str) -> bool {
        self.frame(vec![]).iter().any(|(s, _)| s == want)
    }
}

/// Row `n`'s box, as drawn: 13 px, 13 px into the first column.
fn row_box(n: usize) -> Pos2 {
    pos2(350.0, 160.0 + 20.0 * n as f32)
}

const ALL_BOX: Pos2 = pos2(350.0, 133.0);

#[test]
fn each_state_says_what_happened() {
    for (which, want) in [
        ("1", "Scan complete. 14 issues found, 9 ticked."),
        ("none", "Scan complete. No issues found."),
        ("stopped", "Scan stopped. 7 issues found, 3 ticked."),
        (
            "unread",
            "Scan complete. 14 issues found, 9 ticked. 2 places couldn't be read.",
        ),
        (
            "late",
            "Windows didn't answer in time. Nothing was changed; scan again.",
        ),
        (
            "failed",
            "The scan couldn't finish. Nothing was changed; the log has the details.",
        ),
    ] {
        let mut page = Page::shown(which);
        let drawn = page.frame(vec![]);
        assert!(drawn.iter().any(|(s, _)| s == want), "{which}: {drawn:?}");
    }
    let mut page = Page::shown("scanning");
    assert!(page.says("Cancel Scan"));
    assert!(!page.says("Scan for Issues"));
}

/// The page before its first scan: nothing said, no bar.
#[test]
fn before_a_scan_the_page_is_as_the_reference() {
    let mut page = Page::shown("1");
    page.st = State {
        started: true,
        ..State::default()
    };
    let drawn = page.frame(vec![]);
    assert!(
        !drawn
            .iter()
            .any(|(s, _)| s.contains('%') || s.contains("found"))
    );
    let title = |t: &str| drawn.iter().find(|(s, _)| s == t).map(|(_, at)| *at);
    for (name, x) in [
        ("Problem", 386.0),
        ("Data", 453.0),
        ("Registry Key", 505.0),
        ("User", 595.0),
    ] {
        assert_eq!(title(name), Some(pos2(x, 126.0)), "{name}");
    }
    assert!(
        drawn
            .iter()
            .any(|(s, _)| s == "Fixing isn't available yet.")
    );
}

#[test]
fn boxes_tick_one_all_and_with_space() {
    let mut page = Page::shown("1");
    let n = page.st.scan.issues.len();
    let before = page.st.ticked(0);
    page.click(row_box(0));
    assert_eq!(page.st.ticked(0), !before);
    assert_eq!(page.st.boxes(), Some(false));
    page.click(ALL_BOX);
    assert_eq!(page.st.scan.ticked(), n);
    assert_eq!(page.st.boxes(), Some(true));
    page.click(ALL_BOX);
    assert_eq!(page.st.scan.ticked(), 0);

    // A click on a row's text selects it and ticks nothing; Space ticks it.
    page.click(row_box(1) + vec2(60.0, 0.0));
    assert_eq!(page.st.scan.ticked(), 0);
    page.key(Key::Space);
    assert!(page.st.ticked(1));
    assert_eq!(page.st.scan.ticked(), 1);
}

#[test]
fn the_menu_ticks_by_kind() {
    let mut page = Page::shown("1");
    page.st.command(&page.ctx, Command::UncheckAll, &[0]);
    assert_eq!(page.st.scan.ticked(), 0);
    page.st.command(&page.ctx, Command::CheckKind, &[0]);
    let dlls = page.st.scan.same_kind(&[0]).len();
    assert_eq!(page.st.scan.ticked(), dlls);
    page.st.command(&page.ctx, Command::UncheckKind, &[0]);
    page.st.command(&page.ctx, Command::CheckAll, &[0]);
    assert_eq!(page.st.scan.ticked(), page.st.scan.issues.len());
}

/// The box beside the titles is a stop for Tab: who uses the keys sees where they are.
#[test]
fn the_box_for_all_shows_its_focus() {
    let mut page = Page::shown("1");
    let all = table::all_id(issues_id());
    let mark = Rect::from_min_max(pos2(342.0, 125.0), pos2(359.0, 142.0));
    // Focus that no key brought (a screen reader sets it) shows none, as in the rows.
    page.ctx.memory_mut(|m| m.request_focus(all));
    page.frame(vec![]);
    assert!(page.ctx.memory(|m| m.has_focus(all)));
    assert!(!page.marks(mark));
    page.ctx.memory_mut(|m| m.surrender_focus(all));
    let mut stops = 0;
    while !page.ctx.memory(|m| m.has_focus(all)) {
        assert!(!page.marks(mark), "not before Tab is there");
        page.key(Key::Tab);
        stops += 1;
        assert!(stops < 20, "Tab never reached the box");
    }
    page.frame(vec![]);
    assert!(page.marks(mark));
    page.key(Key::Space);
    assert!(page.st.scan.all_ticked(), "Space ticks all");
    // The mouse again: no mark.
    page.click(ALL_BOX);
    assert_eq!(page.st.scan.ticked(), 0);
    assert!(!page.marks(mark));
}

/// A Documents folder that doesn't answer, on a server that is off: the page goes on.
#[test]
fn saving_never_holds_the_page_up() {
    let mut page = Page::shown("1");
    let folder = tempfile::tempdir().unwrap();
    let files = || std::fs::read_dir(folder.path()).unwrap().count();
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let documents = folder.path().to_owned();
    page.st.save(&page.ctx, move || {
        let _ = wait.recv();
        Some(documents)
    });
    assert!(page.says("Saving the list..."));
    // One at a time; a new scan leaves the save and what is said about it.
    let other = folder.path().to_owned();
    page.st.save(&page.ctx, move || Some(other));
    page.st.start(&page.ctx);
    assert!(page.says("Saving the list..."));
    assert_eq!(files(), 0);

    drop(go);
    while page.st.saving.is_some() {
        page.frame(vec![]);
        std::thread::sleep(Duration::from_millis(1));
    }
    let said = page.st.saved.clone().unwrap();
    assert!(said.starts_with("Saved as "), "{said}");
    assert_eq!(files(), 1);
    // The next one is free to start, and a new scan takes the note away.
    page.st.save(&page.ctx, || None);
    assert!(page.st.saving.is_some());
    while page.st.saving.is_some() {
        page.frame(vec![]);
        std::thread::sleep(Duration::from_millis(1));
    }
    let said = page.st.saved.clone().unwrap();
    assert!(said.contains("didn't say where"), "{said}");
    page.st.start(&page.ctx);
    assert_eq!(page.st.saved, None);
}

/// The notes beside Fix: a save's end doesn't take the place of why Fix is off, and a screen
/// reader has both, whole where the page cuts them.
#[test]
fn the_notes_beside_fix_are_there_for_everyone() {
    use egui::accesskit::{Live, Role};
    const WHY: &str = "Fixing isn't available yet.";
    let mut page = Page::shown("1");
    page.ctx.enable_accesskit();
    let told = |page: &Page| -> Vec<String> {
        let nodes = &page.told.as_ref().unwrap().nodes;
        let notes = nodes.iter().filter(|(_, n)| n.role() == Role::Label);
        let notes = notes.filter(|(_, n)| n.live() == Some(Live::Polite));
        notes
            .filter_map(|(_, n)| n.value().map(str::to_owned))
            .collect()
    };
    assert!(page.says(WHY));
    assert_eq!(told(&page), [WHY]);

    let saved = format!(
        "Saved as C:\\Users\\someone\\{}\\list.txt",
        "long".repeat(20)
    );
    page.st.saved = Some(saved.clone());
    let drawn = page.frame(vec![]);
    let at = |from: &str| drawn.iter().find(|(s, _)| s.starts_with(from)).unwrap();
    let (first, why) = (at("Saved as "), at(WHY));
    assert!(first.0.ends_with('…'), "cut: {}", first.0);
    assert!(first.1.y + 13.0 <= why.1.y, "one under the other");
    let mut both = told(&page);
    both.sort();
    assert_eq!(both, [WHY.to_owned(), saved]);
}

/// Every row says why it is listed, why it isn't ticked, and what a fix needs.
#[test]
fn a_row_says_why_it_is_there() {
    let page = Page::shown("1");
    for (id, issue) in page.st.scan.issues.iter().enumerate() {
        let note = page.st.note(id).unwrap();
        assert!(note.starts_with(why(issue.finding.check)), "{note}");
        assert_eq!(note.contains("Not ticked"), !issue.ticked, "{note}");
        let everyone = page.st.cell(id, 4) == "Everyone";
        assert_eq!(note.contains("administrator"), everyone, "{note}");
        for col in 1..COLS.len() {
            assert!(!page.st.cell(id, col).is_empty(), "{id} {col}");
        }
    }
}

/// The checks that aren't there yet have no tick, also not through the heading, and say why.
#[test]
fn a_check_that_isnt_there_yet_cant_be_ticked() {
    let mut page = Page::shown("1");
    let there = CHECKS.map(|(_, c)| c.is_ok());
    assert_eq!(page.st.ticks, there);
    assert_eq!(there.iter().filter(|t| **t).count(), Check::ALL.len());
    // ActiveX and Class Issues: the third row under the heading.
    page.click(pos2(143.0, 68.0 + ROW_H * 3.5));
    assert_eq!(page.st.ticks, there);
    // The heading's icon: all off, then all on again.
    page.click(pos2(122.0, 68.0 + ROW_H * 0.5));
    assert_eq!(page.st.ticks, [false; 15]);
    page.click(pos2(122.0, 68.0 + ROW_H * 0.5));
    assert_eq!(page.st.ticks, there);
}
