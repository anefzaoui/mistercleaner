//! The Defrag page run headless on made-up drives: its states, the map's clicks and keys, and that
//! nothing on it starts an act.

use super::*;
use crate::text::take_drawn;
use egui::{Context, Event, Key, Modifiers, PointerButton, RawInput};
use mcl_defrag::{Drive, Progress, Stop, made_up};

const SIZE: (f32, f32) = (1008.0, 751.0);

struct Page {
    ctx: Context,
    st: State,
    size: (f32, f32),
}

impl Page {
    /// The page on drive `name` of the made-up ones, its list there already.
    fn on(name: &str) -> Page {
        let mut st = State::default();
        st.drives
            .set(made_up::drives().iter().map(|m| m.drive.clone()).collect());
        st.news();
        let i = st.drives.list.iter().position(|d| d.name == name).unwrap();
        st.chosen = i;
        st.table.list = ListState::with(Selection::one(i));
        Page {
            ctx: Context::default(),
            st,
            size: SIZE,
        }
    }

    /// Read already, without a thread.
    fn read(name: &str) -> Page {
        let mut p = Page::on(name);
        let done = drives::read(&p.drive(), &mut |_| true).unwrap();
        p.look(Look::Done(std::sync::Arc::new(done)));
        p
    }

    fn drive(&self) -> Drive {
        self.st.drives.list[self.st.chosen].clone()
    }

    fn look(&mut self, look: Look) {
        self.st.drives.looks[self.st.chosen] = look;
        self.st.table.changed();
    }

    /// One frame; the texts drawn, egui's own among them.
    fn frame(&mut self, events: Vec<Event>) -> Vec<String> {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size.into())),
            events,
            ..Default::default()
        };
        let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(self.size.0, self.size.1 - 42.0));
        take_drawn();
        let mut out = self.ctx.run_ui(input, |ui| defrag(ui, area, &mut self.st));
        out.textures_delta.clear();
        let mut all: Vec<String> = take_drawn().into_iter().map(|s| s.text).collect();
        all.extend(out.shapes.iter().filter_map(|s| match &s.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_owned()),
            _ => None,
        }));
        all
    }

    fn click(&mut self, p: Pos2) -> Vec<String> {
        let button = |pressed| Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::default(),
        };
        self.frame(vec![Event::PointerMoved(p), button(true)]);
        self.frame(vec![button(false)]);
        self.frame(vec![])
    }

    fn key(&mut self, key: Key) -> Vec<String> {
        let event = |pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::default(),
        };
        self.frame(vec![event(true)]);
        self.frame(vec![event(false)])
    }
}

fn has(drawn: &[String], want: &str) {
    assert!(
        drawn.iter().any(|d| d.contains(want)),
        "{want:?} in {drawn:?}"
    );
}

fn hasnt(drawn: &[String], what: &str) {
    assert!(
        !drawn.iter().any(|d| d.contains(what)),
        "{what:?} in {drawn:?}"
    );
}

/// The first block of the map, in the window.
const BLOCK: Pos2 = pos2(106.0 + SIDE + 5.0, 60.0 + MAP_Y + 5.0);
const ANALYZE: Pos2 = pos2(1008.0 - 16.0 - 118.0 - 55.0, 60.0 + TITLE_Y + 6.0);
const ACT: Pos2 = pos2(1008.0 - 16.0 - 55.0, 60.0 + TITLE_Y + 6.0);

#[test]
fn the_drives_show_their_facts_and_that_they_are_made_up() {
    let mut p = Page::on("D:");
    let drawn = p.frame(vec![]);
    for want in [
        words::MADE_UP,
        "Data (D:)",
        "Hard disk",
        "SSD",
        "Not known",
        "NTFS",
        "FAT32",
        "931 GB",
        "Not needed on an SSD",
        "Not analyzed",
        words::NOT_YET[2],
        words::DEFRAG_OFF,
    ] {
        has(&drawn, want);
    }
}

#[test]
fn an_analysed_drive_shows_the_map_the_plan_and_the_files() {
    let mut p = Page::read("D:");
    let drawn = p.frame(vec![]);
    for want in [
        "Fragmented ",
        "Can't be moved ",
        "File table 420 MB",
        "Whole ",
        "Free ",
        "A defragmentation would put ",
        "Files in pieces.",
        "Summer by the lake.mp4",
        r"\Videos",
        "Goes in one piece",
    ] {
        has(&drawn, want);
    }
    // The figures are the ones of the analysis, not only some text.
    let Look::Done(done) = p.st.look() else {
        panic!("read");
    };
    has(&drawn, &done.analysis.figures.fragmentation().text());
}

/// The lines count what the table lists, and say which files stay and why: never "nothing" above a
/// table with a row.
#[test]
fn the_lines_and_the_table_count_the_same_files() {
    let mut p = Page::read("D:");
    let drawn = p.frame(vec![]);
    let Look::Done(done) = p.st.look() else {
        panic!("read");
    };
    let listed = &done.analysis.fragmented;
    assert!(listed.iter().any(|f| f.still.is_some()), "one that stays");
    has(&drawn, &format!("{} of ", listed.len()));
    has(&drawn, "1 file stays: Windows' page file.");

    // Only the page file is in pieces.
    let mut a = done.analysis.clone();
    a.fragmented.retain(|f| f.still.is_some());
    a.figures.fragmented_files = 0;
    let only = Done::new(&p.drive(), a);
    let [found, plan] = words::plan(&only);
    assert!(found.starts_with("1 of "), "{found}");
    assert_eq!(
        plan,
        "A defragmentation would move nothing. 1 file stays: Windows' page file."
    );
}

#[test]
fn each_state_says_what_happened() {
    let progress = |clusters, of| {
        Look::Reading(Progress {
            files: 1204,
            clusters,
            of,
        })
    };
    for (look, want) in [
        (progress(0, 0), "Reading D: Finding the free space."),
        (
            progress(45, 100),
            "Reading D: 1,204 files so far, 45 % of the space in use.",
        ),
        (Look::Stopped, words::STOPPED),
        (
            Look::Failed(drives::Why::Stop(Stop::Windows(5))),
            "Windows didn't let the drive be read (error 5).",
        ),
        (Look::Failed(drives::Why::Late), "didn't answer in time"),
    ] {
        let mut p = Page::on("D:");
        p.look(look);
        has(&p.frame(vec![]), want);
    }
}

#[test]
fn an_ssd_is_explained_and_never_offered_a_defragmentation() {
    let mut p = Page::on("C:");
    let drawn = p.frame(vec![]);
    has(&drawn, "C: is an SSD");
    has(&drawn, "Optimize");
    has(&drawn, words::OPTIMIZE_OFF);
    assert!(!drawn.iter().any(|d| d == "Analyze"), "{drawn:?}");
    // The section's heading, and no button.
    assert_eq!(drawn.iter().filter(|d| *d == "Defrag").count(), 1);
    // Windows 7 has no retrim: nothing to offer.
    p.st.seven = true;
    let drawn = p.frame(vec![]);
    has(&drawn, "There is nothing more to do.");
    assert!(!drawn.iter().any(|d| d == "Optimize"), "{drawn:?}");
    hasnt(&drawn, words::OPTIMIZE_OFF);
}

#[test]
fn a_drive_without_a_plan_says_why() {
    for (name, want) in [
        ("G:", "marked this drive for a check"),
        ("H:", "whether this is a hard disk or an SSD"),
    ] {
        let mut p = Page::read(name);
        let drawn = p.frame(vec![]);
        has(&drawn, want);
        hasnt(&drawn, "A defragmentation would put");
    }
    let mut p = Page::read("F:");
    let drawn = p.frame(vec![]);
    has(&drawn, "There is nothing to defragment.");
    hasnt(&drawn, "Files in pieces.");
}

/// The page's own way: a click on Analyze, the thread, the result. Seen, not timed.
#[test]
fn analyze_reads_the_drive_and_cancel_ends_it() {
    let mut p = Page::on("D:");
    p.frame(vec![]);
    p.click(ANALYZE);
    while !matches!(p.st.look(), Look::Done(_)) {
        assert!(!matches!(p.st.look(), Look::Failed(_)));
        std::thread::sleep(std::time::Duration::from_millis(1));
        p.frame(vec![]);
    }
    has(&p.frame(vec![]), "A defragmentation would put ");

    let mut p = Page::on("D:");
    p.st.drives.read(p.st.chosen, &p.ctx.clone());
    // Another drive waits meanwhile.
    p.st.drives.read(2, &p.ctx.clone());
    assert!(matches!(p.st.drives.looks[2], Look::NotYet));
    p.st.drives.cancel();
    assert!(p.st.drives.busy().is_none());
    has(&p.frame(vec![]), words::STOPPED);
    // What the thread still says isn't heard.
    std::thread::sleep(std::time::Duration::from_millis(20));
    has(&p.frame(vec![]), words::STOPPED);
}

#[test]
fn a_block_picks_its_files_by_click_and_by_keys() {
    let mut p = Page::read("D:");
    p.frame(vec![]);
    let all = "Files in pieces. A click";
    // The drive's start holds the boot sector.
    has(&p.click(BLOCK), "with a part in block 1:");
    has(&p.key(Key::ArrowRight), "with a part in block 2:");
    let end = p.key(Key::End);
    has(&end, "No file in pieces lies in this block.");
    p.key(Key::ArrowDown);
    assert_eq!(p.key(Key::ArrowRight), end, "it stays at the end");
    has(&p.key(Key::Escape), all);
    has(&p.click(BLOCK), "with a part in block 1:");
    has(&p.click(BLOCK), all);
}

#[test]
fn another_drive_shows_its_own() {
    let mut p = Page::read("D:");
    p.frame(vec![]);
    p.click(BLOCK);
    // E:'s row in the table of drives.
    let drawn = p.click(pos2(200.0, 60.0 + DRIVES_Y + 26.0 + 2.0 * 20.0 + 10.0));
    assert_eq!(p.drive().name, "E:");
    assert_eq!(p.st.block, None);
    has(&drawn, words::NOT_YET[0]);
    hasnt(&drawn, "Summer by the lake.mp4");
}

/// Defrag and Optimize are off: a click there changes nothing and starts nothing.
#[test]
fn the_acts_take_no_click() {
    for name in ["C:", "D:"] {
        let mut p = Page::on(name);
        let before = p.frame(vec![]);
        assert_eq!(p.click(ACT), before, "{name}");
        assert!(p.st.drives.busy().is_none());
        let on = p.ctx.viewport(|v| {
            v.prev_pass
                .widgets
                .layers()
                .flat_map(|(_, w)| w)
                .any(|w| w.enabled && w.sense.contains(Sense::click()) && w.rect.contains(ACT))
        });
        assert!(!on, "{name}");
    }
}

/// Everything stands inside the smallest window and a large one, the table with rows to see.
#[test]
fn the_page_fits_its_window() {
    for size in [(1008.0, 669.0), SIZE, (1400.0, 900.0)] {
        let mut p = Page::read("E:");
        p.size = size;
        p.frame(vec![]);
        let drawn = p.frame(vec![]);
        has(&drawn, "Office PC, full.img");
        has(&drawn, words::DEFRAG_OFF);
        has(&drawn, "Under 15 % is free.");
    }
}
