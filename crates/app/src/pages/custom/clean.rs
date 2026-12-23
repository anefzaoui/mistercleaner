//! Cleaning on Custom Clean's page (#19): for now its earlier cleans, over what Analyze shows, with
//! what can still be done with them and their files. The page only orders and shows, whoever is
//! behind [`Cleaner`] does the work. The list of the earlier cleans is in past.rs.

use std::time::Duration;

use egui::accesskit::{Live, Role};
use egui::{Id, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};

use super::past::{self, Confirm, Doing};
use super::{PANEL_TEXT_X, RES_BOTTOM, ROW_H, button, button_off, lines, progress_bar};
use crate::cleaning::clean::{Cleaner, File, Kept, News, Past, Progress, words};
use crate::list::{Command, Output, SortKey};
use crate::metrics::Place;
use crate::pages::table::{self, Col, Rows, Table};
use crate::text::{self, UI, UI_BOLD};
use crate::theme;
use crate::widgets::fill_px;

/// What the panel shows of cleaning.
#[derive(Debug, Default, PartialEq)]
pub(super) enum View {
    /// Nothing: Analyze has the panel.
    #[default]
    Analyze,
    /// The earlier cleans, under what the last undo or deletion did, and what it found half done.
    Past {
        said: Vec<String>,
        cut: Option<Cut>,
    },
    PuttingBack,
    Deleting,
}

/// What an earlier undo left half done: the cleans, and how many files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Cut {
    cleans: Vec<u64>,
    files: u64,
}

/// What was asked for in the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Back,
    Past,
    Undo(Vec<u64>),
    AskAnyway(Cut),
    AskDelete(Vec<u64>),
    /// The files of this clean, under this title.
    Files(u64, String),
}

/// The files of an earlier clean, over the list of them.
struct Files {
    title: String,
    /// None until they are told.
    all: Option<Vec<File>>,
    table: table::State,
}

/// Cleaning, as the page has it across frames.
#[derive(Default)]
pub struct Clean {
    /// Who cleans; none in a build people get.
    pub(super) cleaner: Option<Box<dyn Cleaner>>,
    pub(super) view: View,
    pub(super) past: Vec<Past>,
    pub(super) confirm: Option<Confirm>,
    files: Option<Files>,
    past_table: table::State,
}

impl Clean {
    pub(super) fn with(mut cleaner: Box<dyn Cleaner>) -> Clean {
        cleaner.ask_past();
        Clean {
            cleaner: Some(cleaner),
            ..Clean::default()
        }
    }

    /// The stand-in, when `MCL_CLEAN_DEMO` asks for one of its states.
    pub(super) fn start() -> Clean {
        #[cfg(debug_assertions)]
        if let Some(state) = crate::cleaning::clean::demo::State::asked_for() {
            let mut clean = Clean::with(Box::new(crate::cleaning::clean::demo::Demo::new(state)));
            clean.show_state(state);
            return clean;
        }
        Clean::default()
    }

    /// Brings the page into `state` as clicks would: none reaches a test copy.
    #[cfg(any(test, debug_assertions))]
    pub(super) fn show_state(&mut self, state: crate::cleaning::clean::demo::State) {
        use crate::cleaning::clean::demo::State as S;
        self.hear();
        self.act(Act::Past);
        let Some(newest) = self.past.first().map(|p| p.clean) else {
            return;
        };
        match state {
            S::Past => {}
            S::Selected => self.past_table.list.sel.set(newest as usize),
            S::Files => self.act(Act::Files(newest, words::moment(self.past[0].at))),
            S::DeleteKept => self.act(Act::AskDelete(vec![newest])),
            S::PuttingBack | S::PutBack | S::Cut => self.act(Act::Undo(vec![newest])),
        }
        self.hear();
    }

    /// An order is under way.
    pub(super) fn at_work(&self) -> bool {
        matches!(self.view, View::PuttingBack | View::Deleting)
    }

    /// Takes in what the cleaner tells.
    pub(super) fn hear(&mut self) {
        while let Some(news) = self.cleaner.as_mut().and_then(|c| c.news()) {
            match news {
                News::PutBack(b) => {
                    let half = b.left.iter().filter(|(why, _)| *why == Kept::Cut);
                    let files = half.map(|(_, n)| n).sum();
                    let said = words::put_back(&b);
                    self.after(
                        said,
                        (files > 0).then_some(Cut {
                            cleans: b.cut,
                            files,
                        }),
                    );
                }
                News::Deleted(d) => self.after(vec![words::deleted(&d)], None),
                News::Past(p) => {
                    self.past = p;
                    self.past_table.changed();
                }
                News::Files(all) => {
                    if let Some(f) = &mut self.files {
                        f.all = Some(all);
                    }
                }
            }
        }
    }

    /// After an undo or a deletion: the list as it is now, and what was done above it.
    fn after(&mut self, said: Vec<String>, cut: Option<Cut>) {
        self.view = View::Past { said, cut };
        if let Some(cleaner) = &mut self.cleaner {
            cleaner.ask_past();
        }
    }

    pub(super) fn act(&mut self, act: Act) {
        let Some(cleaner) = &mut self.cleaner else {
            return;
        };
        match act {
            Act::Back if self.files.is_some() => self.files = None,
            Act::Back => self.view = View::Analyze,
            Act::Past => {
                self.view = View::Past {
                    said: Vec::new(),
                    cut: None,
                };
            }
            Act::Undo(cleans) => {
                self.files = None;
                self.view = View::PuttingBack;
                cleaner.undo(cleans);
            }
            Act::AskAnyway(c) => self.confirm = Some(Confirm::anyway(c.cleans, c.files)),
            Act::AskDelete(cleans) => self.confirm = Confirm::of(&self.past, &cleans),
            Act::Files(clean, title) => {
                self.files = Some(Files {
                    title,
                    all: None,
                    table: table::State::default(),
                });
                cleaner.ask_files(clean);
            }
        }
    }

    /// Asks the question, if there is one, over the whole window.
    pub(super) fn ask(&mut self, ui: &Ui) {
        let Some(c) = &mut self.confirm else {
            return;
        };
        let Some(yes) = past::confirm(ui, c) else {
            return;
        };
        let (doing, cleans) = (c.doing, std::mem::take(&mut c.cleans));
        // Not one pass longer: the keys are the page's again.
        self.confirm = None;
        if yes && let Some(cleaner) = &mut self.cleaner {
            self.files = None;
            match doing {
                Doing::DeleteForGood => {
                    self.view = View::Deleting;
                    cleaner.delete_for_good(cleans);
                }
                Doing::PutBackAnyway => {
                    self.view = View::PuttingBack;
                    cleaner.put_back_anyway(cleans);
                }
            }
        }
        ui.ctx().request_repaint();
    }

    /// Draws what the panel has to show of cleaning; whether there was something.
    pub(super) fn panel(&mut self, ui: &mut Ui, p: Place) -> bool {
        let progress = self.cleaner.as_ref().and_then(|c| c.progress());
        let progress = progress.unwrap_or_default();
        if self.at_work() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        // Back, with the keys too, wherever its button is; not from under a question.
        let goes_back = self.files.is_some() || matches!(self.view, View::Past { .. });
        let back = goes_back
            && self.confirm.is_none()
            && !ui.ctx().text_edit_focused()
            && ui.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::Backspace)
                    || i.consume_key(Modifiers::ALT, Key::ArrowLeft)
            });
        let act = if let Some(f) = &mut self.files {
            files(ui, p, f)
        } else {
            match &self.view {
                View::Analyze => return false,
                View::PuttingBack => at_work(ui, p, "Putting files back...", &progress),
                View::Deleting => at_work(ui, p, "Deleting for good...", &progress),
                View::Past { said, cut } => {
                    past::list(ui, p, said, cut, &self.past, &mut self.past_table)
                }
            }
        };
        if let Some(act) = act.or(back.then_some(Act::Back)) {
            self.act(act);
            ui.ctx().request_repaint();
        }
        true
    }

    /// Draws the buttons left under the panel; whether the first one was pressed. `analyze`: what
    /// it says, `busy` while Analyze runs.
    pub(super) fn buttons(&mut self, ui: &mut Ui, p: Place, analyze: &str, busy: bool) -> bool {
        let from_left = |x: f32| {
            Rect::from_min_max(
                pos2(p.x(x), p.bottom(582.0)),
                pos2(p.x(x + 121.0), p.bottom(614.0)),
            )
        };
        let first = from_left(330.0);
        let mut pressed = false;
        if self.at_work() {
            // Neither an undo nor a deletion can be stopped.
            button_off(ui, first, analyze);
        } else if button(ui, first, analyze) {
            self.view = View::Analyze;
            self.files = None;
            pressed = true;
        }
        // The earlier cleans, once there are any.
        if !self.past.is_empty() {
            let second = from_left(461.0);
            if busy || self.at_work() {
                button_off(ui, second, "Past cleans");
            } else if button(ui, second, "Past cleans") {
                self.files = None;
                self.act(Act::Past);
            }
        }
        pressed
    }
}

/// Writes `s` in the panel from line `n` on, broken where it has to; the line after it. The first
/// line of a panel is said by a screen reader when it changes.
pub(super) fn say(ui: &Ui, p: Place, n: usize, s: &str, bold: bool) -> usize {
    let t = theme::get();
    let (style, color) = if bold {
        (UI_BOLD, t.panel_text)
    } else {
        (UI, t.panel_dim)
    };
    let x = p.x(PANEL_TEXT_X);
    let width = p.right(998.0) - 12.0 - x;
    let broken = lines(s, |l| text::width(ui, l, style) <= width);
    let top = p.y(LINE_Y + LINE_H * n as f32);
    for (i, line) in broken.iter().enumerate() {
        let at = pos2(x, top + LINE_H * i as f32);
        text::draw(ui, at, line, style, color, t.content_bg);
    }
    let place = Rect::from_min_size(pos2(x, top), vec2(width, LINE_H * broken.len() as f32));
    let id = Id::unique(("clean-panel-line", n));
    ui.interact(place, id, Sense::hover())
        .widget_info(|| egui::WidgetInfo::labeled(Role::Label, true, s));
    if n == 0 {
        ui.ctx()
            .accesskit_node_builder(id, |b| b.set_live(Live::Polite));
    }
    n + broken.len()
}

/// The panel's lines: the first one's top, and how far they are apart.
const LINE_Y: f32 = 116.0;
const LINE_H: f32 = 18.0;
/// The buttons in the panel, and the room they take.
const SMALL_H: f32 = 24.0;
const SMALL_ROW: f32 = SMALL_H + 14.0;

/// The buttons under line `n`, side by side, and `note` right of them; which was pressed.
pub(super) fn under(ui: &Ui, p: Place, n: usize, all: &[(&str, Act)], note: &str) -> Option<Act> {
    let t = theme::get();
    let (mut x, y) = (p.x(PANEL_TEXT_X), p.y(LINE_Y + LINE_H * n as f32 + 4.0));
    let mut pressed = None;
    for (label, act) in all {
        let w = text::width(ui, label, UI).ceil() + 24.0;
        if small(ui, Rect::from_min_size(pos2(x, y), vec2(w, SMALL_H)), label) {
            pressed = Some(act.clone());
        }
        x += w + 8.0;
    }
    if !note.is_empty() {
        text::draw(
            ui,
            pos2(x + 2.0, y + 5.0),
            note,
            UI,
            t.panel_dim,
            t.content_bg,
        );
    }
    pressed
}

/// A button in the panel; whether it was pressed.
fn small(ui: &Ui, r: Rect, label: &str) -> bool {
    let t = theme::get();
    let resp = ui.interact(r, Id::unique(("clean-panel", label)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(Role::Button, true, label));
    let (bg, border) = if resp.hovered() {
        (t.button_hover_bg, t.button_hover_border)
    } else {
        (t.button_bg, t.button_border)
    };
    fill_px(ui, r, border);
    fill_px(ui, r.shrink(1.0), bg);
    text::draw_centered(ui, r.center().x, r.min.y + 5.0, label, UI, t.text, bg);
    if resp.has_focus() && crate::list::keyboard_in_use(ui.ctx()) {
        crate::list::focus_mark(ui, r.shrink(3.0), t.text);
    }
    resp.clicked()
}

/// An order under way: the bar, what is done, the item and the numbers. A screen reader hears of
/// it at each quarter, never of each file.
fn at_work(ui: &mut Ui, p: Place, title: &str, g: &Progress) -> Option<Act> {
    let fraction = g.fraction();
    progress_bar(ui, p, fraction);
    let bar = Rect::from_min_max(p.at(330.0, 76.0), pos2(p.right(958.0), p.y(88.0)));
    let id = Id::unique("clean-progress");
    ui.interact(bar, id, Sense::hover());
    ui.ctx().accesskit_node_builder(id, |b| {
        b.set_role(Role::ProgressIndicator);
        b.set_label(title);
        b.set_numeric_value(f64::from((fraction * 100.0).floor()));
        b.set_min_numeric_value(0.0);
        b.set_max_numeric_value(100.0);
    });
    let n = say(ui, p, 0, title, true);
    if g.of > 0 {
        let done = format!("{} of {}.", super::count_text(g.done), words::files(g.of));
        say(ui, p, n, &done, false);
        let quarter = (fraction * 4.0).floor() as u32 * 25;
        let heard = Id::unique("clean-quarter");
        ui.interact(bar, heard, Sense::hover()).widget_info(|| {
            egui::WidgetInfo::labeled(Role::Label, true, format!("{quarter} percent"))
        });
        ui.ctx()
            .accesskit_node_builder(heard, |b| b.set_live(Live::Polite));
    }
    None
}

/// A table in the panel, under `n` lines and, with `buttons`, their row.
pub(super) struct Shown<'a> {
    pub n: usize,
    pub buttons: bool,
    pub id: &'static str,
    pub label: &'a str,
    pub cols: &'a [Col],
    pub ids: &'a [usize],
    pub message: Option<&'a str>,
    pub menu: &'a [Command],
}

pub(super) fn table(
    ui: &mut Ui,
    p: Place,
    s: &Shown,
    rows: &dyn Rows,
    st: &mut table::State,
) -> Output {
    let room = if s.buttons { SMALL_ROW } else { 6.0 };
    let top = p.y(LINE_Y + LINE_H * s.n as f32 + room);
    fill_px(
        ui,
        Rect::from_min_max(pos2(p.x(331.0), top - 1.0), pos2(p.right(997.0), top)),
        theme::get().panel_border,
    );
    let shown = Table {
        id: Id::unique(s.id),
        label: s.label,
        area: Rect::from_min_max(
            pos2(p.x(331.0), top),
            pos2(p.right(997.0), p.bottom(RES_BOTTOM + 5.0)),
        ),
        head_h: 28.0,
        row_h: ROW_H,
        cols: s.cols,
        ids: s.ids,
        levels: &[],
        message: s.message,
        menu: s.menu,
        take_keys: true,
        dev: s.id,
    };
    table::show(ui, &shown, rows, st)
}

pub(super) const fn number(title: &'static str) -> Col {
    Col {
        right: true,
        ..Col::new(title, 90.0)
    }
}

const FILE_COLS: [Col; 4] = [
    Col::new("File", 220.0),
    number("Size"),
    Col::new("What became of it", 260.0),
    Col::new("Folder", 1_200.0),
];

struct FileRows<'a>(&'a [File]);

impl FileRows<'_> {
    /// The folder and the name of file `id`.
    fn parts(&self, id: usize) -> (&str, &str) {
        let path = self.0[id].path.as_str();
        path.rsplit_once('\\').unwrap_or(("", path))
    }
}

impl Rows for FileRows<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        let f = &self.0[id];
        match col {
            0 => self.parts(id).1.into(),
            1 => super::size_text(f.bytes),
            2 => words::fate(f.fate).into(),
            _ => self.parts(id).0.into(),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        match col {
            1 => SortKey::Num(self.0[id].bytes as f64),
            _ => SortKey::text(&self.cell(id, col)),
        }
    }

    fn name(&self, id: usize) -> String {
        let c = |col| self.cell(id, col);
        format!("{}, {}, {}, in {}", c(0), c(1), c(2), c(3))
    }
}

/// The files of an earlier clean.
fn files(ui: &mut Ui, p: Place, f: &mut Files) -> Option<Act> {
    let n = say(ui, p, 0, &f.title, true);
    let act = under(ui, p, n, &[("Back", Act::Back)], "");
    let all = f.all.as_deref().unwrap_or_default();
    let ids: Vec<usize> = (0..all.len()).collect();
    let shown = Shown {
        n,
        buttons: true,
        id: "clean-files",
        label: "Files",
        cols: &FILE_COLS,
        ids: &ids,
        message: match &f.all {
            None => Some("Reading the list of files..."),
            Some(a) if a.is_empty() => Some("No files."),
            Some(_) => None,
        },
        menu: &[Command::Copy],
    };
    table(ui, p, &shown, &FileRows(all), &mut f.table);
    act
}

#[cfg(all(test, windows))]
mod tests;
