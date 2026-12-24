//! The Drive Wiper page run headless with made-up drives: its states, its ticks, and that nothing
//! starts.

use super::*;
use crate::text::take_drawn;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, RawInput};

const SIZE: (f32, f32) = (1008.0, 669.0);

struct Harness {
    ctx: Context,
    st: State,
    size: (f32, f32),
}

impl Harness {
    fn new(which: &str) -> Harness {
        let mut st = State::default();
        st.made_up(which);
        let ctx = Context::default();
        // As if it had been drawn in the frame before: it doesn't read again.
        st.seen = Some(ctx.cumulative_frame_nr());
        Harness {
            ctx,
            st,
            size: SIZE,
        }
    }

    /// One frame; the texts Windows drew, and those egui did.
    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Pos2)> {
        let (w, h) = self.size;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w, h))),
            events,
            ..Default::default()
        };
        take_drawn();
        let st = &mut self.st;
        let area = Rect::from_min_max(pos2(256.0, 60.0), pos2(w, h - 42.0));
        let mut out = self.ctx.run_ui(input, |ui| wiper(ui, area, st));
        out.textures_delta.clear();
        let mut drawn: Vec<_> = take_drawn().into_iter().map(|s| (s.text, s.pos)).collect();
        drawn.extend(out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_owned(), t.pos)),
            _ => None,
        }));
        drawn
    }

    fn text(&mut self) -> String {
        let all: Vec<String> = self.frame(vec![]).into_iter().map(|t| t.0).collect();
        all.join(" ")
    }

    fn click(&mut self, at: Pos2) {
        for pressed in [true, false] {
            self.frame(vec![
                Event::PointerMoved(at),
                Event::PointerButton {
                    pos: at,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::default(),
                },
            ]);
        }
    }

    /// Where `text` is drawn.
    fn find(&mut self, text: &str) -> Pos2 {
        let all = self.frame(vec![]);
        all.iter()
            .find(|t| t.0 == text)
            .unwrap_or_else(|| panic!("{text:?} in {all:?}"))
            .1
    }

    fn ticked(&self) -> Vec<&str> {
        let ticked = self.st.items.iter().filter(|i| self.st.ticked(i.id));
        ticked.map(|i| i.drive.place()).collect()
    }
}

#[test]
fn each_state_says_what_it_is() {
    for (which, want) in [
        ("1", "Photos (D:)"),
        ("1", "What wiping free space can't do"),
        ("1", OFF),
        ("none", "No drive was found."),
        ("reading", "Reading this PC's drives…"),
        ("late", "Local disk (C:)"),
        (
            "late",
            "Not every drive answered, so one may be missing here.",
        ),
        (
            "failed",
            "The drives couldn't be read. Press F5 to try again.",
        ),
        ("whole", "Wiping a whole drive isn't there yet."),
        ("running", "Photos (D:), drive 1 of 2, time 2 of 3:"),
        ("stopping", "stopping, and removing the files"),
        ("done", "was written over 3 times."),
        ("done", "Games (E:): "),
        ("stopped", "Games (E:): not begun."),
        (
            "pulled",
            "the drive didn't answer any more, or was pulled out",
        ),
        ("ask", "This can't be undone"),
    ] {
        let mut h = Harness::new(which);
        h.frame(vec![]);
        let text = h.text();
        assert!(text.contains(want), "{which}: {want:?} in {text}");
    }
}

/// Every limit is on the page whole, in the smallest window and a larger one.
#[test]
fn what_it_cant_do_shows_whole() {
    for size in [SIZE, (1400.0, 900.0)] {
        let mut h = Harness::new("1");
        h.size = size;
        let text = h.text();
        for limit in LIMITS {
            assert!(text.contains(limit), "{limit:?} in {text}");
        }
    }
}

#[test]
fn nothing_is_ticked_at_first() {
    let h = Harness::new("1");
    assert!(h.ticked().is_empty());
    assert_eq!((h.st.what, h.st.times), (What::FreeSpace, Times::One));
    assert_eq!(h.st.plan(), Err(NoPlan::NothingTicked));
}

/// A click on a name selects, one on its box ticks; a drive that can't be wiped has no box.
#[test]
fn only_the_box_ticks_and_only_where_there_is_one() {
    let mut h = Harness::new("1");
    let name = h.find("Photos (D:)");
    h.click(name + vec2(5.0, 5.0));
    assert!(h.ticked().is_empty());
    let boxes = 256.0 + LEFT + 1.0 + 20.0;
    h.click(pos2(boxes, name.y + 5.0));
    assert_eq!(h.ticked(), ["D:"]);
    // Full, and not read.
    for no in ["Backup (F:)", "Local disk (H:)"] {
        let y = h.find(no).y + 5.0;
        h.click(pos2(boxes, y));
    }
    assert_eq!(h.ticked(), ["D:"]);
    let all: Vec<usize> = h.st.items.iter().map(|i| i.id).collect();
    h.st.toggle(&all);
    assert_eq!(h.ticked(), ["C:", "D:", "E:", "G:"]);
    h.st.toggle(&all);
    assert!(h.ticked().is_empty());
}

/// Whole drive: no box anywhere, no plan, and each drive in use says why it never will be offered.
#[test]
fn a_whole_drive_cant_be_ticked() {
    let mut h = Harness::new("ticked");
    assert_eq!(h.ticked(), ["D:", "E:"]);
    let at = h.find("Whole drive");
    h.click(at + vec2(5.0, 5.0));
    assert_eq!(h.st.what, What::WholeDrive);
    assert!(h.ticked().is_empty());
    assert_eq!(h.st.plan(), Err(NoPlan::NotBuilt));
    let says: Vec<String> = h.st.items.iter().map(|i| h.st.happens(&i.drive)).collect();
    assert_eq!(
        says,
        [
            "Never: Windows runs from it",
            "Not there yet",
            "Never: it has a page file",
            "Not there yet",
            "Not there yet",
            "Never: what is on it couldn't be told",
        ]
    );
}

/// The switch is off: neither the button nor the question's own starts anything, by click or key.
#[test]
fn nothing_starts() {
    let mut h = Harness::new("ticked");
    let at = h.find("Wipe");
    h.click(at + vec2(5.0, 5.0));
    assert!(h.st.asking.is_none() && h.st.job.is_none());

    let mut h = Harness::new("ask");
    h.frame(vec![]);
    let at = h.find("Wipe free space");
    h.click(at + vec2(5.0, 5.0));
    assert!(h.st.asking.is_some() && h.st.job.is_none());
}

#[test]
fn the_question_names_each_drive_what_is_written_and_what_stays() {
    let h = Harness::new("ask");
    let words = &h.st.asking.as_ref().expect("asked").1;
    // Photos: 742 GB free, 2 GB of them kept, three times.
    assert_eq!(
        words[0],
        "Photos (D:): 740 GB of free space is written over 3 times, 2.1 TB in all. 2.0 GB stays \
         free for Windows and isn't written over."
    );
    // Games is an SSD with a page file: once, and more is kept.
    assert_eq!(
        words[1],
        "Games (E:): 104 GB of free space is written over once only, as it is an SSD. 16 GB stays \
         free for Windows and isn't written over."
    );
    // What is lost for good is said as a loss.
    assert!(words[2].starts_with("You may lose your restore points"));
    for limit in LIMITS {
        assert!(words.iter().any(|w| w == limit), "{limit}");
    }
}

/// A drive keeps its tick when the list is read again, also under another letter; one that went
/// takes its tick out of the plan.
#[test]
fn a_new_reading_keeps_the_ticks_by_volume() {
    let mut h = Harness::new("ticked");
    let mut drives = work::made_up_drives();
    drives.remove(2);
    drives[1].root = r"Z:\".into();
    h.st.rows(drives);
    assert_eq!(h.ticked(), ["Z:"]);
}

#[test]
fn a_screen_reader_hears_the_whole_row() {
    let h = Harness::new("1");
    assert_eq!(
        h.st.name(h.st.items[1].id),
        "Photos (D:), Hard disk, 742 GB free of 1.8 TB, 60 % used, 740 GB written over, 2.0 GB \
         kept free"
    );
}

/// How the last wipe ended is said until something else is picked.
#[test]
fn a_new_choice_makes_room_for_the_limits() {
    let mut h = Harness::new("done");
    assert!(!h.text().contains(LIMITS[0]));
    let at = h.find("7 times");
    h.click(at + vec2(5.0, 5.0));
    assert_eq!(h.st.times, Times::Seven);
    assert!(h.text().contains(LIMITS[0]));
    // While one runs, nothing can be picked.
    let mut h = Harness::new("running");
    let at = h.find("7 times");
    h.click(at + vec2(5.0, 5.0));
    assert_eq!(h.st.times, Times::Three);
}
