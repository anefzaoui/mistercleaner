//! Saving a page, or one section of it, as a text file (#77): a box that says what will be in the
//! file and offers to hide the identifying details, then Windows' own "Save as". The text is the
//! page's as it was when the box opened (mcl-sysinfo's `save.rs`); it is written on the thread
//! that asked where, so the window never waits for a disk.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::accesskit::Role;
use egui::{CornerRadius, Id, Rect, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use mcl_sysinfo::save::File;

use crate::list;
use crate::pages::dialog::{self, Dialog, Plain, Pressed, Words};
use crate::text::{self, UI};
use crate::theme;
use crate::widgets as w;

/// What came of asking where to save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Saved,
    /// Windows' box was closed without a place.
    Cancelled,
    /// Why nothing was saved.
    Failed(String),
}

/// Asks where, with this name suggested, and writes there; the answer comes later.
type Ask = fn(&egui::Context, String, Vec<u8>) -> Receiver<Outcome>;

/// The box.
struct Offer {
    /// "Save the Summary page as text".
    title: String,
    file: File,
    /// What the last try came to, when it didn't save.
    failed: Option<String>,
    /// The page's switch for copies as it was before the box: put back when nothing is saved.
    before: Option<bool>,
    scroll: f32,
}

/// What is being saved.
pub struct Saving {
    open: Option<Offer>,
    /// Windows' box is open, or the file is being written.
    waiting: Option<(Offer, Receiver<Outcome>)>,
    ask: Ask,
}

impl Default for Saving {
    fn default() -> Saving {
        Saving {
            open: None,
            waiting: None,
            ask,
        }
    }
}

impl Saving {
    /// Opens the box, unless a file is being saved already.
    pub fn offer(&mut self, title: String, file: File) {
        if !self.busy() {
            self.open = Some(Offer {
                title,
                file,
                failed: None,
                before: None,
                scroll: 0.0,
            });
        }
    }

    /// The box is open, or a file is being saved: the page behind takes no click.
    pub fn busy(&self) -> bool {
        self.open.is_some() || self.waiting.is_some()
    }

    /// Draws the box while it is open, and takes the answer of Windows' one. True once a file was
    /// saved. `hide` is the page's own switch for copies: the box shows and changes the same one,
    /// and puts it back when nothing is saved after all.
    pub fn show(&mut self, ui: &Ui, hide: &mut bool) -> bool {
        let mut saved = false;
        if let Some((mut offer, answer)) = self.waiting.take() {
            match answer.try_recv() {
                Err(TryRecvError::Empty) => self.waiting = Some((offer, answer)),
                Ok(Outcome::Saved) => saved = true,
                Ok(Outcome::Cancelled) => *hide = offer.before.unwrap_or(*hide),
                Ok(Outcome::Failed(why)) => {
                    offer.failed = Some(format!("Nothing was saved: {why}"));
                    self.open = Some(offer);
                }
                // Its thread ended without a word: the log says why, and nobody knows how far it
                // came.
                Err(TryRecvError::Disconnected) => {
                    offer.failed = Some(UNKNOWN.into());
                    self.open = Some(offer);
                }
            }
        }
        let Some(offer) = &mut self.open else {
            return saved;
        };
        let before = *offer.before.get_or_insert(*hide);
        let id = Id::unique("facts-save");
        let said = said(offer);
        let title = offer.title.clone();
        let description = format!("{} {}", said.join(" "), about(offer.file.details, *hide));
        let box_ = Dialog {
            id,
            title: &title,
            description: &description,
            button: "Save as...",
            on: true,
        };
        let mut words = Ticked {
            id: id.with("hide"),
            said: &said,
            details: offer.file.details,
            hide,
        };
        match dialog::show(ui, &box_, &mut offer.scroll, &mut words) {
            Some(Pressed::Do) => {
                let offer = self.open.take().expect("the box is open");
                let bytes = offer.file.bytes(*hide);
                let answer = (self.ask)(ui.ctx(), offer.file.name.clone(), bytes);
                self.waiting = Some((offer, answer));
                ui.ctx().request_repaint();
            }
            Some(Pressed::Cancel) => {
                self.open = None;
                *hide = before;
            }
            None => {}
        }
        saved
    }
}

/// What the box says when the thread that saves stopped on an error of its own.
const UNKNOWN: &str = "Mister Cleaner had an error while saving (the log says more). The file may be there or not: look in its folder.";

/// What the box says above its check box.
fn said(offer: &Offer) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(why) = &offer.failed {
        out.push(why.clone());
        out.push("You can try again with another place or name.".into());
    }
    out.push("A plain text file with the values as they were when this box opened.".into());
    out
}

/// What the check box does to this file.
fn about(details: usize, hide: bool) -> String {
    let n = match details {
        0 => return "Nothing here is known to identify this PC or you.".into(),
        1 => "1 detail that identifies this PC or you".to_string(),
        n => format!("{n} details that identify this PC or you"),
    };
    let what = "such as a serial number, an address or a name";
    if hide {
        format!("{n}, {what}, will read [hidden].")
    } else {
        format!("{n}, {what}, will be in the file. Look at it before you give it to anyone.")
    }
}

/// The check box's words, as on the page.
const HIDE: &str = "Hide identifying details";
const BOX: f32 = 12.0;
const TICK_H: f32 = 24.0;

/// The box's words, with the check box under them.
struct Ticked<'a> {
    id: Id,
    said: &'a [String],
    details: usize,
    hide: &'a mut bool,
}

impl Words for Ticked<'_> {
    fn height(&mut self, ui: &Ui, width: f32) -> f32 {
        // Room for the longer of its two sentences: the box keeps its size when it is ticked.
        let about = [true, false].map(|hide| {
            let s = [about(self.details, hide)];
            Plain(&s).height(ui, width)
        });
        Plain(self.said).height(ui, width) + TICK_H + about[0].max(about[1])
    }

    fn draw(&mut self, ui: &mut Ui, at: Rect) -> Option<Rect> {
        let t = theme::get();
        Plain(self.said).draw(ui, at);
        let y = at.min.y + Plain(self.said).height(ui, at.width());
        let wide = BOX + 8.0 + text::width(ui, HIDE, UI);
        let row = Rect::from_min_size(pos2(at.min.x, y), vec2(wide, TICK_H - 6.0));
        let resp = ui.interact(row, self.id, Sense::click());
        if resp.clicked() {
            *self.hide = !*self.hide;
        }
        let ticked = *self.hide;
        resp.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, ticked, HIDE));
        let square = Rect::from_min_size(pos2(row.min.x, y + 2.0), vec2(BOX, BOX));
        w::fill_px(ui, square, t.box_border);
        w::fill_px(ui, square.shrink(1.0), t.box_fill);
        if ticked {
            super::tick(ui, square, t.tick);
        }
        let words = pos2(square.max.x + 8.0, y + 1.0);
        text::draw(ui, words, HIDE, UI, t.text, t.content_bg);
        if resp.has_focus() && list::keyboard_in_use(ui.ctx()) {
            list::focus_mark(ui, row.expand2(vec2(2.0, 1.0)), t.text);
        }
        let about = [about(self.details, ticked)];
        let mut under = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt("about"));
        let top = pos2(at.min.x, y + TICK_H);
        Plain(&about).draw(&mut under, Rect::from_min_max(top, at.max));
        resp.has_focus().then_some(row)
    }
}

/// Asks with Windows' own box, on a thread of its own, and writes the file there.
fn ask(ctx: &egui::Context, name: String, bytes: Vec<u8>) -> Receiver<Outcome> {
    let (tell, answer) = channel();
    #[cfg(windows)]
    let owner = crate::win32::save_as::owner();
    let ctx = ctx.clone();
    let failed = tell.clone();
    let spawned = std::thread::Builder::new()
        .name("sysinfo-save".into())
        .spawn(move || {
            #[cfg(windows)]
            let chosen = crate::win32::save_as::choose(owner, &name);
            #[cfg(not(windows))]
            let chosen: Result<Option<PathBuf>, String> = Err(format!(
                "Mister Cleaner saves {name} on Windows only, which has the box to choose a place."
            ));
            let _ = tell.send(written(chosen, &bytes));
            ctx.request_repaint();
        });
    if let Err(e) = spawned {
        let _ = failed.send(Outcome::Failed(format!("{e}.")));
    }
    answer
}

/// Writes `bytes` to the place that was chosen.
fn written(chosen: Result<Option<PathBuf>, String>, bytes: &[u8]) -> Outcome {
    let place = match chosen {
        Ok(Some(place)) => place,
        Ok(None) => return Outcome::Cancelled,
        Err(why) => {
            tracing::warn!("System Info couldn't ask where to save: {why}");
            return Outcome::Failed(why);
        }
    };
    match write(&place, bytes) {
        Ok(()) => Outcome::Saved,
        Err(e) => {
            // Without the place: it may be a folder named after a person.
            tracing::warn!("System Info couldn't save a text file: {e}");
            Outcome::Failed(format!("{e}."))
        }
    }
}

/// Writes the file whole or not at all: first beside its place, then into it. A file that was
/// there (Windows' box asked about it) stays as it was when anything fails.
fn write(place: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut beside = place.as_os_str().to_owned();
    beside.push(format!(".{}.tmp", std::process::id()));
    let beside = PathBuf::from(beside);
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&beside)?;
    let done = out
        .write_all(bytes)
        .and_then(|()| out.sync_all())
        .and_then(|()| {
            drop(out);
            std::fs::rename(&beside, place)
        });
    if done.is_err() {
        // This call's own file, made above.
        let _ = std::fs::remove_file(&beside);
    }
    done
}

/// A small "Save" button on a section's heading: an arrow down onto a line, and the word.
pub fn button(ui: &Ui, r: Rect, hovered: bool) {
    let t = theme::get();
    let p = ui.painter();
    if hovered {
        p.rect_filled(r, CornerRadius::same(3), t.button_hover_bg);
        p.rect_stroke(
            r,
            CornerRadius::same(3),
            Stroke::new(1.0, t.button_hover_border),
            StrokeKind::Inside,
        );
    }
    let c = if hovered { t.text } else { t.text_dim };
    let line = Stroke::new(1.0, c);
    let (x, y) = (r.min.x + 12.0, (r.center().y - 6.0).round());
    let to = |dx: f32, dy: f32| pos2(x + dx, y + dy);
    p.line_segment([to(0.0, 0.0), to(0.0, 7.0)], line);
    p.line_segment([to(-3.5, 3.5), to(0.0, 7.0)], line);
    p.line_segment([to(3.5, 3.5), to(0.0, 7.0)], line);
    p.line_segment([to(-5.0, 10.5), to(5.0, 10.5)], line);
    p.text(
        pos2(r.min.x + 23.0, r.center().y),
        egui::Align2::LEFT_CENTER,
        "Save",
        w::font(super::TEXT_PX),
        c,
    );
}

#[cfg(test)]
impl Saving {
    /// One whose answers come from `ask`, never from a box of Windows'.
    pub fn asking(ask: Ask) -> Saving {
        Saving {
            ask,
            ..Saving::default()
        }
    }
}

#[cfg(test)]
mod file_tests {
    use super::*;

    /// The names in a folder.
    fn names(dir: &Path) -> Vec<String> {
        let all = std::fs::read_dir(dir).expect("the test's folder");
        all.map(|e| e.expect("an entry").file_name().to_string_lossy().into())
            .collect()
    }

    /// A new file, then one in its place: only the file is there after each.
    #[test]
    fn a_file_is_written_whole_over_the_one_before() {
        let dir = tempfile::tempdir().expect("a folder");
        let place = dir.path().join("facts.txt");
        for text in ["a first, longer text", "a second"] {
            let done = written(Ok(Some(place.clone())), text.as_bytes());
            assert_eq!(done, Outcome::Saved);
            assert_eq!(std::fs::read_to_string(&place).expect("the file"), text);
            assert_eq!(names(dir.path()), ["facts.txt"]);
        }
    }

    /// Where the file can't be put, what is there stays, nothing is left beside it, and the
    /// answer says why.
    #[test]
    fn a_failure_leaves_everything_as_it_was() {
        let dir = tempfile::tempdir().expect("a folder");
        // A folder with something in it has the file's name.
        let place = dir.path().join("facts.txt");
        std::fs::create_dir(&place).expect("a folder in it");
        std::fs::write(place.join("kept"), "kept").expect("a file in that");
        let done = written(Ok(Some(place.clone())), b"text");
        assert!(matches!(&done, Outcome::Failed(why) if !why.is_empty()));
        assert_eq!(names(dir.path()), ["facts.txt"]);
        assert_eq!(names(&place), ["kept"]);
        // A folder that isn't there.
        let gone = dir.path().join("gone").join("facts.txt");
        let done = written(Ok(Some(gone)), b"text");
        assert!(matches!(done, Outcome::Failed(_)));
        assert_eq!(names(dir.path()), ["facts.txt"]);
    }

    #[test]
    fn no_place_is_no_failure() {
        assert_eq!(written(Ok(None), b"text"), Outcome::Cancelled);
        let why = "Windows' box didn't open.".to_string();
        assert_eq!(written(Err(why.clone()), b""), Outcome::Failed(why));
    }
}
