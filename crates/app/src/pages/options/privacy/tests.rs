use std::time::{Duration, Instant};

use egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Sense};

use super::*;

const TEXT: &str = "---- Mister Cleaner crash report ----\nTime: x\n";

/// A crashes folder with a report, and its dump, for each second, the ones of `shown` offered already.
fn folder(seconds: &[u32], shown: &[u32]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let name = |s: &u32, ending: &str| format!("2026-12-01_00-00-{s:02}-crash.{ending}");
    for s in seconds {
        std::fs::write(dir.path().join(name(s, "txt")), TEXT).unwrap();
        std::fs::write(dir.path().join(name(s, "dmp")), "MDMP and more").unwrap();
    }
    let list: Vec<String> = shown.iter().map(|s| name(s, "txt")).collect();
    std::fs::write(dir.path().join("offered.txt"), list.join("\r\n")).unwrap();
    dir
}

fn names(dir: &Path) -> Vec<String> {
    let mut all: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    all.sort();
    all
}

/// The page, alone in a window.
struct Page {
    ctx: Context,
    st: State,
}

impl Page {
    fn new(st: State) -> Page {
        Page {
            ctx: Context::default(),
            st,
        }
    }

    /// A frame of it, and the texts drawn.
    fn frame(&mut self, events: Vec<Event>) -> String {
        let full = Rect::from_min_size(Pos2::ZERO, vec2(752.0, 560.0));
        let input = RawInput {
            screen_rect: Some(full),
            events,
            ..Default::default()
        };
        text::take_drawn();
        let st = &mut self.st;
        let mut out = self
            .ctx
            .run_ui(input, |ui| privacy(ui, full, "Privacy", st));
        out.textures_delta.clear();
        let drawn = text::take_drawn();
        let drawn: Vec<String> = drawn.into_iter().map(|d| d.text).collect();
        drawn.join("\n")
    }

    /// Frames until no thread of the page works.
    fn settled(&mut self) -> String {
        let limit = Instant::now() + Duration::from_secs(60);
        loop {
            let drawn = self.frame(vec![]);
            if self.st.work.is_none() {
                return drawn;
            }
            assert!(Instant::now() < limit, "the page's thread never answered");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Where the page takes a click: its one button, when that is on.
    fn button(&mut self) -> Option<Rect> {
        self.frame(vec![]);
        self.frame(vec![]);
        self.ctx.viewport(|v| {
            let layers = v.prev_pass.widgets.layers();
            let mut all = layers.flat_map(|(_, w)| w);
            all.find(|w| w.enabled && w.sense.contains(Sense::CLICK))
                .map(|w| w.rect)
        })
    }

    fn click(&mut self, pos: Pos2) {
        let press = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![press(true)]);
        self.frame(vec![press(false)]);
    }

    fn press(&mut self, key: Key) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
        }
    }
}

/// The page says how many there are and what they take; its button asks first, Escape deletes nothing,
/// and the box's own button removes from the disk what was shown, and only that.
#[test]
fn the_button_asks_then_deletes_what_was_shown() {
    let dir = folder(&[1, 2, 3], &[1, 2]);
    let before = names(dir.path());
    let mut st = State::default();
    st.keep_in(dir.path().to_owned());
    let mut page = Page::new(st);
    let drawn = page.settled();
    assert!(drawn.contains("3 reports, "), "{drawn}");
    assert!(drawn.contains("1 report wasn't shown yet"), "{drawn}");

    let button = page.button().expect("a button that is on").center();
    page.click(button);
    let drawn = page.frame(vec![]);
    assert!(drawn.contains("Delete 2 reports?"), "{drawn}");
    page.press(Key::Escape);
    page.settled();
    assert!(page.st.asking.is_none());
    assert_eq!(names(dir.path()), before);

    page.click(button);
    page.press(Key::Tab);
    page.press(Key::Enter);
    let drawn = page.settled();
    assert!(drawn.contains("2 reports deleted ("), "{drawn}");
    assert!(drawn.contains("1 report, "), "{drawn}");
    let left = [
        "2026-12-01_00-00-03-crash.dmp",
        "2026-12-01_00-00-03-crash.txt",
        "offered.txt",
    ];
    assert_eq!(names(dir.path()), left);
    // Only one that wasn't shown is left: nothing to delete.
    assert_eq!(page.button(), None);
}

/// A report another program holds isn't taken for none.
#[test]
fn a_report_that_cant_be_read_is_said() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = folder(&[1], &[1]);
    let path = dir.path().join("2026-12-01_00-00-01-crash.txt");
    let mut alone = std::fs::OpenOptions::new();
    let held = alone.read(true).share_mode(0).open(path).unwrap();
    let mut st = State::default();
    st.keep_in(dir.path().to_owned());
    let mut page = Page::new(st);
    let drawn = page.settled();
    assert!(!drawn.contains("None is kept."), "{drawn}");
    assert!(drawn.contains("1 report couldn't be read"), "{drawn}");
    assert_eq!(page.button(), None);
    drop(held);
}

/// A run without a folder of its own (a second copy) reads nothing and offers nothing.
#[test]
fn without_a_folder_nothing_is_read() {
    let mut page = Page::new(State::default());
    let drawn = page.settled();
    assert!(drawn.contains("can't look after"), "{drawn}");
    assert_eq!(page.st.stands, Stands::None);
    assert_eq!(page.button(), None);
}

/// Every made-up state draws, and never starts a thread.
#[test]
fn the_made_up_states_draw() {
    for (state, says) in [
        ("some", "4 reports, 12 MB"),
        ("ask", "Delete 4 reports?"),
        ("unseen", "1 report wasn't shown yet"),
        ("unread", "None could be read."),
        ("none", "None is kept."),
        ("reading", "Counting them..."),
        ("failed", "can't be read"),
        ("off", "can't look after"),
        ("deleted", "4 reports deleted (12 MB)."),
    ] {
        let mut page = Page::new(State::default());
        page.frame(vec![]);
        assert!(set_demo(&mut page.st, state), "{state}");
        let drawn = page.frame(vec![]);
        assert!(drawn.contains(says), "{state}: {drawn}");
        assert!(page.st.work.is_none(), "{state}");
    }
}

/// A start removes the reports over the limits from the disk, with the app's own call into Windows.
#[test]
fn old_reports_are_removed_from_the_disk() {
    let all: Vec<u32> = (0..=MOST as u32).collect();
    let dir = folder(&all, &all);
    let seen = crate::crashui::offered(dir.path());
    let gone = tidy::tidy(dir.path(), &seen, crate::win32::DUMP_FILE).unwrap();
    assert_eq!((gone.reports, gone.failed), (1, 0));
    let left = names(dir.path());
    assert_eq!(left.len(), MOST * 2 + 1);
    assert!(!left.iter().any(|n| n.contains("_00-00-00-")), "{left:?}");
}
