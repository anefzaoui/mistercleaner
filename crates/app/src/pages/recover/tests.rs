//! The page run headless, on made-up drives the real search looks through.

use std::time::{Duration, Instant};

use egui::{Context, Event, Modifiers, RawInput};
use mcl_recover::made_up::{Made, ROOT, files};
use mcl_recover::{Fs, State as Left};

use super::*;
use crate::text::Seen;

const SOURCE: Source = Source {
    drives: demo::drives,
    open: demo::open,
};

struct Page {
    ctx: Context,
    st: State,
    drawn: Vec<Seen>,
    /// The names of what is on the page, as screen readers get them.
    said: Vec<String>,
}

impl Page {
    fn of(source: Source) -> Page {
        let ctx = Context::default();
        ctx.enable_accesskit();
        let mut page = Page {
            ctx,
            st: State::of(source),
            drawn: Vec::new(),
            said: Vec::new(),
        };
        page.frame(vec![]);
        page
    }

    fn frame(&mut self, events: Vec<Event>) {
        let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(1008.0, 709.0));
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1008.0, 751.0))),
            events,
            ..RawInput::default()
        };
        let st = &mut self.st;
        text::take_drawn();
        let mut out = self.ctx.run_ui(input, |ui| recover(ui, area, st));
        out.textures_delta.clear();
        self.drawn = text::take_drawn();
        if let Some(update) = out.platform_output.accesskit_update.take() {
            let names = update.nodes.iter();
            self.said = names
                .filter_map(|(_, n)| n.label().or_else(|| n.value()).map(str::to_owned))
                .collect();
        }
    }

    fn until(&mut self, what: &str, done: impl Fn(&Page) -> bool) {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            self.frame(vec![]);
            if done(self) {
                return;
            }
            assert!(Instant::now() < end, "never {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Searches the drive at place `drive` to its end.
    fn searched(drive: usize, deep: bool) -> Page {
        let mut page = Page::of(SOURCE);
        (page.st.drive, page.st.deep) = (drive, deep);
        let ctx = page.ctx.clone();
        page.st.begin(&ctx);
        page.until("searched", |p| p.got().is_some());
        page.frame(vec![]);
        page
    }

    fn got(&self) -> Option<Arc<Got>> {
        match self.st.search.as_ref()?.now() {
            Now::Done(got) => Some(got),
            _ => None,
        }
    }

    /// The page has these words: for a screen reader, or drawn, on several lines too.
    fn says(&self, words: &str) -> bool {
        let drawn: Vec<&str> = self.drawn.iter().map(|d| d.text.as_str()).collect();
        self.said.iter().any(|s| s.contains(words)) || drawn.join(" ").contains(words)
    }

    fn click(&mut self, at: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(vec![Event::PointerMoved(at)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
    }

    fn choose(&mut self, name: &str) -> usize {
        let files = &self.st.view.of.as_ref().unwrap().scan.files;
        let id = files.iter().position(|f| f.name == name);
        let id = id.unwrap_or_else(|| panic!("no {name}"));
        self.st.table.list.sel.set(id);
        self.until("shown", |p| {
            let preview = p.st.preview.as_ref();
            preview.is_some_and(|p| p.now().is_some())
        });
        self.frame(vec![]);
        id
    }
}

#[test]
fn nothing_is_searched_by_itself_and_no_real_drive_is_there() {
    let page = Page::of(SOURCE);
    assert!(page.st.search.is_none());
    assert!(page.says("Choose a drive on the left"));
    assert!(page.says("Photos (E:)") && page.says("Stick (F:)") && page.says("Camera (G:)"));
    // As it is without made-up drives.
    let none = Source {
        drives: Vec::new,
        open: |_| Err(std::io::ErrorKind::Unsupported.into()),
    };
    let mut page = Page::of(none);
    assert!(page.says("There is no drive to search yet."));
    let ctx = page.ctx.clone();
    page.st.begin(&ctx);
    assert!(page.st.search.is_none());
}

/// Each made-up drive, through the real search: what is lost, poor and excellent is said.
#[test]
fn a_search_lists_what_was_deleted() {
    for drive in 0..3 {
        let page = Page::searched(drive, false);
        let v = &page.st.view;
        let state = |name: &str| {
            let files = &v.of.as_ref().unwrap().scan.files;
            files.iter().find(|f| f.name == name).map(|f| f.state)
        };
        assert_eq!(state("Red boat.png"), Some(Left::Excellent), "{drive}");
        assert_eq!(state("Boat 0013.jpg"), Some(Left::Poor), "{drive}");
        assert_eq!(state("Boat 0014.jpg"), Some(Left::Lost), "{drive}");
        assert_eq!(
            state("Red boat, small.png"),
            Some(Left::Excellent),
            "{drive}"
        );
        assert_eq!(state("Kept.png"), None, "{drive}: it isn't deleted");
        assert!(page.says("Files found"), "{drive}");
        for id in &v.ids {
            assert!((0..COLS.len()).all(|col| !v.cell(*id, col).is_empty()));
            assert!(v.icon(*id).is_some());
        }
    }
}

#[test]
fn the_kind_and_the_words_narrow_the_list() {
    let mut page = Page::searched(0, false);
    let all = page.st.view.ids.len();
    page.st.kind = LOOK_FOR
        .iter()
        .position(|g| *g == Some(Group::Music))
        .unwrap();
    page.frame(vec![]);
    let names = |p: &Page| {
        let mut all: Vec<String> =
            p.st.view
                .ids
                .iter()
                .map(|i| p.st.view.cell(*i, 0))
                .collect();
        all.sort();
        all
    };
    assert_eq!(names(&page), ["Gulls.mp3", "Harbour bell.wav"]);
    page.st.find = "BELL".into();
    page.frame(vec![]);
    assert_eq!(names(&page), ["Harbour bell.wav"]);
    let now = page.st.search.as_ref().map(Search::now);
    let said = summary(&page.st, now.as_ref());
    assert!(said.starts_with("1 file, "), "{said}");
    assert!(
        said.contains(&format!(" of {all} on Photos (E:)")),
        "{said}"
    );
    page.st.find = "nothing like it".into();
    page.frame(vec![]);
    assert!(page.says("No file matches."));
}

#[test]
fn the_deep_scan_adds_a_file_without_a_name() {
    let plain = Page::searched(0, false).st.view.ids.len();
    let page = Page::searched(0, true);
    let v = &page.st.view;
    assert_eq!(v.ids.len(), plain + 1);
    let id = *v.ids.last().unwrap();
    assert_eq!(v.cell(id, 0), "found-000001.png");
    assert_eq!([v.cell(id, 1), v.cell(id, 3)], ["Not known", "Not known"]);
}

#[test]
fn the_chosen_file_is_shown_with_what_is_left() {
    let mut page = Page::searched(0, false);
    page.choose("Red boat.png");
    assert!(page.says("The picture found"));
    assert!(page.says("220 x 160 pixels"));
    assert!(page.says("Excellent. Its content passes its own checksums from start to end."));
    page.choose("Before we leave.txt");
    assert!(page.says("- fill the water tank"));
    // What is at a lost file's place is someone else's: it isn't shown.
    page.choose("Boat 0014.jpg");
    assert!(page.says("Nothing of it is left to show."));
    assert!(page.says("Its whole place on the drive is used by other files now."));
    page.choose("Letters.zip");
    assert!(page.says("Windows had packed it: it can't be shown."));
}

#[test]
fn a_drive_that_cant_be_read_says_so() {
    let mut page = Page::of(Source {
        drives: demo::drives,
        open: |_| Err(std::io::Error::other("made up")),
    });
    let ctx = page.ctx.clone();
    page.st.begin(&ctx);
    page.until("failed", |p| p.says("The search didn't work."));
    assert!(page.says("The drive couldn't be opened: made up."));
}

#[test]
fn an_empty_drive_offers_the_deep_scan() {
    fn empty(_: char) -> std::io::Result<Box<dyn search::Image>> {
        Ok(Box::new(std::io::Cursor::new(Made::default().ntfs())))
    }
    let mut page = Page::of(Source {
        drives: demo::drives,
        open: empty,
    });
    let ctx = page.ctx.clone();
    page.st.begin(&ctx);
    page.until("searched", |p| p.got().is_some());
    page.frame(vec![]);
    assert!(page.says("No deleted file was found."));
    assert!(page.says("Deep scan looks through the free space too"));
}

/// The act is off: a click where its button is does nothing, and nothing is written.
#[test]
fn restore_takes_no_click() {
    let mut page = Page::searched(0, false);
    page.choose("Red boat.png");
    assert!(page.says("Restore..."));
    let area = Rect::from_min_max(pos2(106.0, 60.0), pos2(1008.0, 709.0));
    let at = pos2(area.max.x - 16.0 - 55.0, area.max.y - 26.0);
    page.click(at);
    let on = page.ctx.viewport(|v| {
        let widgets = v.prev_pass.widgets.layers().flat_map(|(_, w)| w);
        let mut here = widgets.filter(|w| w.rect.contains(at));
        here.any(|w| w.enabled && w.sense.contains(Sense::click()))
    });
    assert!(!on);
}

/// A new search, or a closed window, ends the one before.
#[test]
fn a_search_nobody_waits_for_stops() {
    let ctx = Context::default();
    let drive = demo::drives().remove(0);
    let search = Search::start(&ctx, SOURCE, drive, true);
    assert!(!search.stopping());
    let stopped = search.stop_flag();
    drop(search);
    assert!(stopped.load(std::sync::atomic::Ordering::SeqCst));
}

#[test]
fn a_folder_that_is_gone_is_said() {
    // The parent's record belongs to another folder now.
    let mut m = Made::default();
    let gone = m.folder(ROOT, "Gone", true);
    let below = m.folder(gone, "Below", true);
    m.file(below, "Boat.png", files::png(10, 10), true);
    let mut image = m.ntfs();
    // "Gone" is record 25, 1 KB each from cluster 4: its use number goes on.
    let at = 4 * 4096 + (24 + gone) * 1024 + 16;
    image[at] += 1;
    let mut disk = mcl_recover::Disk::new(std::io::Cursor::new(image)).unwrap();
    let scan = mcl_recover::quick(&mut disk, &mut |_, _, _| true).unwrap();
    let f = &scan.files[0];
    assert!(!f.folder_known);
    assert_eq!(folder(f), "?\\Below");
    assert_eq!(scan.fs, Some(Fs::Ntfs));
}
