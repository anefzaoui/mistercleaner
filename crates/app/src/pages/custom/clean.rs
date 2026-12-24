//! Cleaning on Custom Clean's page (#19): for now its earlier cleans, over what Analyze shows, with
//! what can still be done with them and their files. The page only orders and shows, whoever is
//! behind [`Cleaner`] does the work. The list of the earlier cleans is in past.rs.

use std::time::Duration;

use egui::accesskit::{Live, Role};
use egui::{Id, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};

use super::past::{self, Confirm, Doing, Listed};
use super::{PANEL_TEXT_X, RES_BOTTOM, ROW_H, button, button_off, lines, progress_bar};
#[cfg(debug_assertions)]
use crate::cleaning::clean::DELETING_FOR_GOOD;
use crate::cleaning::clean::{
    Cleaner, CutFile, Failed, Fate, File, News, Past, Progress, Whose, words,
};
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
    /// The earlier cleans, under what the last undo or deletion did, and the files it found that an
    /// earlier undo was cut off in.
    Past {
        said: Vec<String>,
        cut: Vec<CutFile>,
    },
    PuttingBack,
    Deleting,
}

/// What was asked for in the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Back,
    Past,
    Undo(Vec<u64>),
    /// These files of this clean, by their places in its list.
    UndoSome(u64, Vec<usize>),
    AskAnyway(Vec<CutFile>),
    AskDelete(Vec<u64>),
    /// The files of this clean, under this title.
    Files(u64, String),
}

/// The files of an earlier clean, over the list of them.
struct Files {
    clean: u64,
    /// The number of the order that asks for them.
    order: u64,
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
    of: Whose,
    /// It deletes for good too.
    deletes: bool,
    pub(super) view: View,
    pub(super) past: Vec<Past>,
    pub(super) confirm: Option<Confirm>,
    files: Option<Files>,
    past_table: table::State,
    /// The number of the last order. Each has its own, from 1 on, and an answer to any other than
    /// the one waited for is dropped.
    orders: u64,
    /// The undo or deletion under way, and the order for the list of cleans; 0 for none.
    work: u64,
    past_asked: u64,
    /// Why the list of cleans couldn't be read, until there is a new one; the old one is gone.
    unread: Option<Failed>,
}

impl Clean {
    /// `deletes`: it can delete for good too ([`DELETING_FOR_GOOD`]).
    pub(super) fn with(cleaner: Box<dyn Cleaner>, deletes: bool) -> Clean {
        let mut clean = Clean {
            cleaner: Some(cleaner),
            deletes,
            ..Clean::default()
        };
        clean.ask_past();
        clean
    }

    /// The Registry section's earlier fixes, in its page's panel (#20).
    pub(crate) fn fixes(cleaner: Box<dyn Cleaner>, deletes: bool) -> Clean {
        Clean {
            of: Whose::Fixes,
            ..Clean::with(cleaner, deletes)
        }
    }

    /// Gives an order, under a number of its own; 0 when there is nobody to give it to.
    fn order(&mut self, give: impl FnOnce(&mut dyn Cleaner, u64)) -> u64 {
        let Some(cleaner) = &mut self.cleaner else {
            return 0;
        };
        self.orders += 1;
        give(cleaner.as_mut(), self.orders);
        self.orders
    }

    pub(crate) fn ask_past(&mut self) {
        self.past_asked = self.order(|c, n| c.ask_past(n));
    }

    /// An answer is waited for.
    fn waits(&self) -> bool {
        self.at_work()
            || self.past_asked > 0
            || self.files.as_ref().is_some_and(|f| f.all.is_none())
    }

    /// The stand-in, when `MCL_CLEAN_DEMO` asks for one of its states.
    pub(super) fn start() -> Clean {
        #[cfg(debug_assertions)]
        if let Some(state) = crate::cleaning::clean::demo::State::asked_for() {
            use crate::cleaning::clean::demo::{Demo, State};
            let deletes = DELETING_FOR_GOOD || State::deletes();
            let mut clean = Clean::with(Box::new(Demo::new(state, deletes)), deletes);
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
            S::Selected | S::PastRegistry => self.past_table.list.sel.set(newest as usize),
            S::Files => self.act(Act::Files(newest, words::moment(self.past[0].at))),
            S::DeleteKept => self.act(Act::AskDelete(vec![newest])),
            S::DeletePartly => {
                if self.deletes {
                    self.delete(vec![newest]);
                }
            }
            S::PuttingBack
            | S::PutBack
            | S::Cut
            | S::CutMany
            | S::Failed
            | S::Unfinished
            | S::Unread => {
                self.act(Act::Undo(vec![newest]));
            }
        }
        self.hear();
        if state == S::CutMany
            && let View::Past { cut, .. } = &self.view
        {
            self.act(Act::AskAnyway(cut.clone()));
        }
    }

    /// It has the panel.
    pub(crate) fn shown(&self) -> bool {
        self.view != View::Analyze
    }

    /// Gives the panel back; not while an order is under way.
    pub(crate) fn close(&mut self) {
        if !self.at_work() {
            self.view = View::Analyze;
            self.files = None;
        }
    }

    /// Brings the earlier fixes into the state `which`, for pictures.
    #[cfg(any(test, debug_assertions, feature = "dev"))]
    pub(crate) fn show_past(&mut self, which: &str) {
        self.hear();
        self.act(Act::Past);
        let Some((newest, at)) = self.past.first().map(|p| (p.clean, p.at)) else {
            return;
        };
        match which {
            "past-entries" => {
                self.act(Act::Files(newest, words::moment(at)));
                self.hear();
                if let Some(f) = &mut self.files {
                    f.table.list.sel.set(0);
                }
            }
            "past-undone" => {
                self.act(Act::UndoSome(newest, vec![0]));
                self.hear();
            }
            _ => self.past_table.list.sel.set(newest as usize),
        }
    }

    /// An order is under way.
    pub(crate) fn at_work(&self) -> bool {
        matches!(self.view, View::PuttingBack | View::Deleting)
    }

    /// Takes in what the cleaner tells: only the answers that are waited for.
    pub(crate) fn hear(&mut self) {
        while let Some((order, news)) = self.cleaner.as_mut().and_then(|c| c.news()) {
            let listed = self.files.as_ref().is_some_and(|f| f.order == order);
            match news {
                News::PutBack(b) if order == self.work => {
                    let said = self.of.put_back(&b);
                    self.after(said, b.cut);
                }
                News::Deleted(d) if order == self.work => {
                    self.after(words::deleted(&d), Vec::new());
                }
                News::Past(p) if order == self.past_asked => {
                    self.past_asked = 0;
                    self.unread = None;
                    self.past = p;
                    self.past_table.changed();
                    // What is asked is asked of the list as it is.
                    self.confirm = self.confirm.take().and_then(|c| c.renewed(&self.past));
                }
                News::Files(all) if listed => {
                    if let Some(f) = &mut self.files {
                        f.all = Some(all);
                    }
                }
                News::Failed(why) if order == self.work => {
                    // Nothing was changed: the list is still true, and it can be tried again.
                    self.work = 0;
                    self.view = View::Past {
                        said: vec![words::failed(&why)],
                        cut: Vec::new(),
                    };
                }
                News::Unfinished(why) if order == self.work => {
                    self.after(words::unfinished(&why), Vec::new());
                }
                News::Failed(why) | News::Unfinished(why) if order == self.past_asked => {
                    // What the last undo or deletion did stays said. The old list isn't true any
                    // more, nor is a question about it.
                    tracing::warn!("past cleans: the list can't be read: {why:?}");
                    self.past_asked = 0;
                    self.past.clear();
                    self.past_table.changed();
                    self.confirm = None;
                    self.unread = Some(why);
                }
                News::Failed(why) | News::Unfinished(why) if listed => {
                    self.files = None;
                    self.view = View::Past {
                        said: self.of.files_unread(&why),
                        cut: Vec::new(),
                    };
                }
                News::PutBack(_) | News::Deleted(_) => {
                    // Something was changed all the same: the list tells it.
                    tracing::warn!(
                        "past cleans: an answer to order {order}, which nobody waits for"
                    );
                    self.ask_past();
                }
                _ => tracing::debug!("past cleans: a late answer to order {order} is dropped"),
            }
        }
    }

    /// After an undo or a deletion: what was done, above the list, which is asked for anew. Until
    /// it is there the old one takes no orders.
    fn after(&mut self, said: Vec<String>, cut: Vec<CutFile>) {
        self.work = 0;
        self.view = View::Past { said, cut };
        self.ask_past();
    }

    pub(super) fn act(&mut self, act: Act) {
        if self.cleaner.is_none() {
            return;
        }
        // One order at a time, and none without a list that is true.
        let free = !self.at_work() && self.past_asked == 0 && self.unread.is_none();
        match act {
            Act::Back if self.files.is_some() => self.files = None,
            Act::Back => self.view = View::Analyze,
            Act::Past => {
                if self.unread.is_some() {
                    if self.past_asked == 0 {
                        self.ask_past();
                    }
                    // What was done stays said.
                    if matches!(self.view, View::Past { .. }) {
                        return;
                    }
                }
                self.view = View::Past {
                    said: Vec::new(),
                    cut: Vec::new(),
                };
            }
            Act::Undo(cleans) if free => {
                self.files = None;
                self.view = View::PuttingBack;
                self.work = self.order(|c, n| c.undo(n, cleans));
            }
            Act::UndoSome(clean, which) if free => {
                self.files = None;
                self.view = View::PuttingBack;
                self.work = self.order(|c, n| c.undo_some(n, clean, which));
            }
            Act::AskAnyway(files) if free => self.confirm = Some(Confirm::anyway(files)),
            Act::AskDelete(cleans) if free && self.deletes => {
                self.confirm = Confirm::delete(self.of, &self.past, &cleans);
            }
            Act::Undo(_) | Act::UndoSome(..) | Act::AskAnyway(_) | Act::AskDelete(_) => {}
            Act::Files(clean, title) => {
                let order = self.order(|c, n| c.ask_files(n, clean));
                self.files = Some(Files {
                    clean,
                    order,
                    title,
                    all: None,
                    table: table::State::default(),
                });
            }
        }
    }

    /// The person said yes to it.
    fn delete(&mut self, cleans: Vec<u64>) {
        self.view = View::Deleting;
        self.work = self.order(|c, n| c.delete_for_good(n, cleans));
    }

    /// Asks the question, if there is one, over the whole window.
    pub(crate) fn ask(&mut self, ui: &Ui) {
        let Some(yes) = self.confirm.as_mut().and_then(|c| past::confirm(ui, c)) else {
            return;
        };
        // Not one pass longer: the keys are the page's again.
        let asked = self.confirm.take();
        if let Some(c) = asked.filter(|_| yes) {
            self.files = None;
            match c.doing {
                Doing::DeleteForGood(cleans) => self.delete(cleans),
                Doing::PutBackAnyway(files) => {
                    self.view = View::PuttingBack;
                    self.work = self.order(|c, n| c.put_back_anyway(n, files));
                }
            }
        }
        ui.ctx().request_repaint();
    }

    /// Draws what the panel has to show of cleaning; whether there was something.
    pub(crate) fn panel(&mut self, ui: &mut Ui, p: Place) -> bool {
        let progress = self.cleaner.as_ref().and_then(|c| c.progress());
        let progress = progress.unwrap_or_default();
        if self.waits() {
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
            // One by one only what is still kept, and from a list that is true.
            let free = self.past_asked == 0 && self.unread.is_none();
            files(ui, p, f, self.of, free)
        } else {
            match &self.view {
                View::Analyze => return false,
                View::PuttingBack => at_work(ui, p, self.of, self.of.putting_back(), &progress),
                View::Deleting => at_work(ui, p, self.of, "Deleting for good...", &progress),
                View::Past { said, cut } => {
                    let list = match &self.unread {
                        _ if self.past_asked > 0 => Listed::Old(&self.past),
                        Some(why) => Listed::Unread(why),
                        None => Listed::True(&self.past),
                    };
                    past::list(
                        ui,
                        p,
                        said,
                        cut,
                        &list,
                        (self.of, self.deletes),
                        &mut self.past_table,
                    )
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
        let first = Rect::from_min_max(
            pos2(p.x(330.0), p.bottom(582.0)),
            pos2(p.x(451.0), p.bottom(614.0)),
        );
        let mut pressed = false;
        if self.at_work() {
            // Neither an undo nor a deletion can be stopped.
            button_off(ui, first, analyze);
        } else if button(ui, first, analyze) {
            self.view = View::Analyze;
            self.files = None;
            pressed = true;
        }
        self.past_button(ui, p, busy);
        pressed
    }

    /// The button that shows the earlier ones, once there are any, or nobody could say whether
    /// there are; whether it is there. `busy`: the page works on something else.
    pub(crate) fn past_button(&mut self, ui: &mut Ui, p: Place, busy: bool) -> bool {
        let there = !self.past.is_empty() || self.unread.is_some();
        if there {
            let second = Rect::from_min_max(
                pos2(p.x(461.0), p.bottom(582.0)),
                pos2(p.x(582.0), p.bottom(614.0)),
            );
            if busy || self.at_work() {
                button_off(ui, second, self.of.title());
            } else if button(ui, second, self.of.title()) {
                self.files = None;
                self.act(Act::Past);
            }
        }
        there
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

/// The buttons under line `n`, side by side; which was pressed. One without an [`Act`] is off.
pub(super) fn under(ui: &Ui, p: Place, n: usize, all: &[(&str, Option<Act>)]) -> Option<Act> {
    let (mut x, y) = (p.x(PANEL_TEXT_X), p.y(LINE_Y + LINE_H * n as f32 + 4.0));
    let mut pressed = None;
    for (label, act) in all {
        let w = text::width(ui, label, UI).ceil() + 24.0;
        let place = Rect::from_min_size(pos2(x, y), vec2(w, SMALL_H));
        if small(ui, place, label, act.is_some()) {
            pressed = act.clone();
        }
        x += w + 8.0;
    }
    pressed
}

fn small_id(label: &str) -> Id {
    Id::unique(("clean-panel", label))
}

/// A button in the panel; whether it was pressed. Tab passes over one that is off.
fn small(ui: &Ui, r: Rect, label: &str, on: bool) -> bool {
    let t = theme::get();
    let sense = if on { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(r, small_id(label), sense);
    resp.widget_info(|| egui::WidgetInfo::labeled(Role::Button, on, label));
    let (bg, border, fg) = match (on, resp.hovered()) {
        (false, _) => (t.action_off_bg, t.action_off_bg, t.action_off_text),
        (true, true) => (t.button_hover_bg, t.button_hover_border, t.text),
        (true, false) => (t.button_bg, t.button_border, t.text),
    };
    fill_px(ui, r, border);
    fill_px(ui, r.shrink(1.0), bg);
    text::draw_centered(ui, r.center().x, r.min.y + 5.0, label, UI, fg, bg);
    if on && resp.has_focus() && crate::list::keyboard_in_use(ui.ctx()) {
        crate::list::focus_mark(ui, r.shrink(3.0), t.text);
    }
    on && resp.clicked()
}

/// An order under way: the bar, what is done, the item and the numbers. A screen reader hears of
/// it at each quarter, never of each file.
fn at_work(ui: &mut Ui, p: Place, of: Whose, title: &str, g: &Progress) -> Option<Act> {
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
        let done = format!("{} of {}.", super::count_text(g.done), of.amount(g.of));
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

/// Whose a fix: an entry has no size.
const ENTRY_COLS: [Col; 3] = [
    Col::new("Entry", 260.0),
    FILE_COLS[2],
    Col::new("Key", 1_200.0),
];

struct FileRows<'a>(&'a [File], Whose);

impl FileRows<'_> {
    /// The folder and the name of file `id`.
    fn parts(&self, id: usize) -> (&str, &str) {
        let file = &self.0[id];
        let path = file.path.as_str();
        match file.value.as_deref() {
            Some("") => return (path, "(Default)"),
            Some(name) => return (path, name),
            None => {}
        }
        path.rsplit_once('\\').unwrap_or(("", path))
    }

    /// Column `col` as [`FILE_COLS`] has it.
    fn col(&self, col: usize) -> usize {
        match self.1 {
            Whose::Cleans => col,
            Whose::Fixes => [0, 2, 3][col],
        }
    }
}

impl Rows for FileRows<'_> {
    fn cell(&self, id: usize, col: usize) -> String {
        let f = &self.0[id];
        match self.col(col) {
            0 => self.parts(id).1.into(),
            1 if f.registry => String::new(),
            1 => super::size_text(f.bytes),
            2 => words::fate(f.fate).into(),
            _ => self.parts(id).0.into(),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        match self.col(col) {
            1 if self.0[id].registry => SortKey::Missing,
            1 => SortKey::Num(self.0[id].bytes as f64),
            _ => SortKey::text(&self.cell(id, col)),
        }
    }

    fn name(&self, id: usize) -> String {
        let f = &self.0[id];
        let ((folder, name), fate) = (self.parts(id), words::fate(f.fate));
        if f.registry {
            return format!("{name}, {fate}, in {folder}");
        }
        format!("{name}, {}, {fate}, in {folder}", super::size_text(f.bytes))
    }
}

/// The files of an earlier clean, or the entries of a fix with their own undo; `free`: it can be
/// given an order.
fn files(ui: &mut Ui, p: Place, f: &mut Files, of: Whose, free: bool) -> Option<Act> {
    let n = say(ui, p, 0, &f.title, true);
    let all = f.all.as_deref().unwrap_or_default();
    let ids: Vec<usize> = (0..all.len()).collect();
    let clean = f.clean;
    let undo = |ids: &[usize]| {
        let kept = ids.iter().copied().filter(|i| all[*i].fate == Fate::Kept);
        let kept: Vec<usize> = kept.collect();
        (free && !kept.is_empty()).then_some(Act::UndoSome(clean, kept))
    };
    let mut buttons = vec![("Back", Some(Act::Back))];
    let mut menu = vec![Command::Copy];
    if of.one_by_one() {
        buttons.push(("Undo", undo(&f.table.list.sel.ids_in(&ids))));
        menu.insert(0, Command::Undo);
    }
    let act = under(ui, p, n, &buttons);
    let shown = Shown {
        n,
        buttons: true,
        id: match of {
            Whose::Cleans => "clean-files",
            Whose::Fixes => "fix-entries",
        },
        label: of.files(),
        cols: match of {
            Whose::Cleans => &FILE_COLS,
            Whose::Fixes => &ENTRY_COLS,
        },
        ids: &ids,
        message: match &f.all {
            None => Some(of.reading_files()),
            Some(a) if a.is_empty() => Some(of.no_files()),
            Some(_) => None,
        },
        menu: &menu,
    };
    let out = table(ui, p, &shown, &FileRows(all, of), &mut f.table);
    act.or(match out.command {
        Some((Command::Undo, ids)) => undo(&ids),
        _ => None,
    })
}

#[cfg(all(test, windows))]
mod tests;
