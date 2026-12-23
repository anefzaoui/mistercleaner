//! A clean on Custom Clean's page (#19): looking first, the question, how far it is, and what it
//! did, item by item and file by file. Our own design (docs/spec/run-cleaner.md); the page only
//! orders and shows, whoever is behind [`Cleaner`] does the work. The earlier cleans are in
//! past.rs.

use std::time::Duration;

use egui::accesskit::{Live, Role};
use egui::{Id, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};

use super::past::{self, Confirm, Doing};
use super::{PANEL_TEXT_X, RES_BOTTOM, ROW_H, button, button_off, lines, progress_bar, question};
use crate::cleaning::clean::{
    Cleaned, Cleaner, Cutoff, End, Failed, File, How, Kept, News, Of, Past, Progress, words,
};
use crate::cleaning::task::Selected;
use crate::list::{Command, Output, SortKey};
use crate::metrics::Place;
use crate::notice::{self, About, Notice};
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
    Checking,
    /// Nothing to ask about: why. `full`: earlier cleans keep all that can be kept. `again`: it
    /// may be different once a program has ended.
    Nothing {
        said: Vec<String>,
        full: bool,
        again: bool,
    },
    Cleaning {
        stopping: bool,
    },
    /// The last clean.
    Done,
    Failed(Failed),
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

/// Which of the buttons under the panel was pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Button {
    /// Analyze, or Cancel while it runs.
    Analyze,
    Clean,
}

/// What was asked for in the panel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Back,
    Past,
    /// Looks at the same items again.
    Again,
    Undo(Vec<u64>),
    AskAnyway(Cut),
    AskDelete(Vec<u64>),
    Files(Of, String),
}

/// The files of an item or of an earlier clean, over what the panel showed.
struct Files {
    title: String,
    /// None until they are told.
    all: Option<Vec<File>>,
    table: table::State,
}

/// What the bar above the page is to do for cleaning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ForBar {
    Say(Notice),
    /// It is dealt with.
    Over(About),
}

/// Cleaning, as the page has it across frames.
#[derive(Default)]
pub struct Clean {
    /// Who cleans; none in a build people get, where Run Cleaner stays off.
    pub(super) cleaner: Option<Box<dyn Cleaner>>,
    pub(super) question: Option<question::Question>,
    /// The answer chosen beforehand in the next question.
    remembered: How,
    pub(super) view: View,
    /// What the last clean did, while it can be gone back to.
    last: Option<Cleaned>,
    pub(super) past: Vec<Past>,
    pub(super) confirm: Option<Confirm>,
    files: Option<Files>,
    /// The items to look at again.
    items: Vec<Selected>,
    result_table: table::State,
    past_table: table::State,
    for_bar: Vec<ForBar>,
    /// The clean that a notice in the bar is about: an order for it makes the notice old.
    noticed: Vec<(About, u64)>,
}

impl Clean {
    pub(crate) fn with(mut cleaner: Box<dyn Cleaner>) -> Clean {
        cleaner.ask_past();
        Clean {
            cleaner: Some(cleaner),
            ..Clean::default()
        }
    }

    /// The stand-in, when `MCL_CLEAN_DEMO` asks for one of its states.
    pub fn start() -> Clean {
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
        if state.found().is_some() {
            return;
        }
        if !matches!(state, S::Past | S::Selected) {
            self.look(Vec::new());
            self.hear();
        }
        let how = match state {
            S::Deleted => How::DeleteNow,
            _ => How::Keep,
        };
        if matches!(
            state,
            S::Cleaning
                | S::Stopped
                | S::Broke
                | S::Result
                | S::Deleted
                | S::Files
                | S::DeleteKept
                | S::PuttingBack
                | S::PutBack
                | S::Cut
                | S::BackgroundResult
        ) {
            self.clean(how);
            self.hear();
        }
        let last = self.last.as_ref().and_then(|c| c.clean);
        match (state, last) {
            (S::Past, _) => self.act(Act::Past),
            (S::Selected, _) => {
                self.act(Act::Past);
                if let Some(p) = self.past.first() {
                    self.past_table.list.sel.set(p.clean as usize);
                }
            }
            (S::Files, _) => self.act(Act::Files(Of::Item(0), "System - Temporary Files".into())),
            (S::DeleteKept, Some(n)) => self.act(Act::AskDelete(vec![n])),
            (S::PuttingBack | S::PutBack | S::Cut, Some(n)) => self.act(Act::Undo(vec![n])),
            _ => {}
        }
        self.hear();
    }

    pub(super) fn can_clean(&self) -> bool {
        self.cleaner.is_some()
    }

    /// An order is under way.
    pub(super) fn at_work(&self) -> bool {
        matches!(
            self.view,
            View::Checking | View::Cleaning { .. } | View::PuttingBack | View::Deleting
        )
    }

    /// Looks at what cleaning `items` would do; the question comes when that is known.
    pub(super) fn look(&mut self, items: Vec<Selected>) {
        let Some(cleaner) = &mut self.cleaner else {
            return;
        };
        self.files = None;
        self.view = View::Checking;
        self.items.clone_from(&items);
        cleaner.look(items);
    }

    fn clean(&mut self, how: How) {
        self.question = None;
        if let Some(cleaner) = &mut self.cleaner {
            self.view = View::Cleaning { stopping: false };
            cleaner.clean(how);
        }
    }

    /// Takes in what the cleaner tells.
    pub fn hear(&mut self) {
        while let Some(news) = self.cleaner.as_mut().and_then(|c| c.news()) {
            match news {
                News::Looked(l) => {
                    let (full, all) = (l.full(), &l.all);
                    if full || all.files + all.registry == 0 {
                        self.question = None;
                        let said = if full {
                            words::full(l.held)
                        } else {
                            words::nothing(all)
                        };
                        let mut said = vec![said];
                        said.extend(l.open.iter().map(words::open));
                        if !full && !l.open.is_empty() && l.empty > 0 {
                            said.push(words::others_empty(l.empty));
                        }
                        self.view = View::Nothing {
                            said,
                            full,
                            again: !l.open.is_empty(),
                        };
                    } else if let Some(q) = &mut self.question {
                        q.looked_again(l);
                    } else if let Some(cleaner) = &self.cleaner {
                        self.view = View::Analyze;
                        self.question =
                            Some(question::Question::new(l, cleaner.can(), self.remembered));
                    }
                }
                News::Cleaned(c) => {
                    self.result_table = table::State::default();
                    self.last = Some(c);
                    self.view = View::Done;
                    self.ask_past();
                }
                News::Failed(why) => {
                    self.question = None;
                    self.view = View::Failed(why);
                }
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
                News::Found(f) => {
                    let (about, act) = match f.what {
                        Cutoff::Clean { files: 0, .. } => (About::CutClean, None),
                        Cutoff::Clean { clean, .. } => {
                            self.noticed.push((About::CutClean, clean));
                            (About::CutClean, Some(notice::Act::Undo(clean)))
                        }
                        Cutoff::Undo { clean, .. } => {
                            self.noticed.push((About::CutUndo, clean));
                            (About::CutUndo, Some(notice::Act::GoOn(clean)))
                        }
                        Cutoff::Deletion { .. } => (About::CutDeletion, None),
                        Cutoff::Damage => (About::KeptList, Some(notice::Act::PastCleans)),
                    };
                    self.for_bar.push(ForBar::Say(Notice {
                        about,
                        text: words::found(f),
                        hint: None,
                        act,
                    }));
                }
            }
        }
    }

    /// What the bar is to do, since the last call.
    pub fn for_bar(&mut self) -> Vec<ForBar> {
        std::mem::take(&mut self.for_bar)
    }

    /// The person closed a notice of cleaning's in the bar.
    pub fn notice_closed(&mut self, about: About) {
        self.for_bar.push(ForBar::Over(about));
        if about == About::KeptList
            && let Some(cleaner) = &mut self.cleaner
        {
            cleaner.damage_seen();
        }
    }

    /// The person pressed the bar's button. While another order is under way the page only shows
    /// that one, and the notice stays: there is one order at a time.
    pub fn notice_asked(&mut self, act: notice::Act) {
        if self.at_work() {
            return;
        }
        match act {
            notice::Act::Undo(clean) | notice::Act::GoOn(clean) => {
                self.act(Act::Undo(vec![clean]));
            }
            notice::Act::PastCleans => {
                self.files = None;
                self.act(Act::Past);
                self.notice_closed(About::KeptList);
            }
            notice::Act::StartFresh | notice::Act::SaveAgain => {}
        }
    }

    /// An order for these cleans: what the bar still says of them is old.
    fn ordered(&mut self, cleans: &[u64]) {
        let for_bar = &mut self.for_bar;
        self.noticed.retain(|(about, clean)| {
            let old = cleans.contains(clean);
            if old {
                for_bar.push(ForBar::Over(*about));
            }
            !old
        });
    }

    /// After an undo or a deletion: the list as it is now, and what was done above it. The last
    /// result isn't true any more.
    fn after(&mut self, said: Vec<String>, cut: Option<Cut>) {
        self.last = None;
        self.view = View::Past { said, cut };
        self.ask_past();
    }

    fn ask_past(&mut self) {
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
            Act::Back => {
                self.view = if self.last.is_some() {
                    View::Done
                } else {
                    View::Analyze
                };
            }
            Act::Past => {
                self.view = View::Past {
                    said: Vec::new(),
                    cut: None,
                };
            }
            Act::Again => {
                let items = self.items.clone();
                self.look(items);
            }
            Act::Undo(cleans) => {
                self.files = None;
                self.view = View::PuttingBack;
                cleaner.undo(cleans.clone());
                self.ordered(&cleans);
            }
            Act::AskAnyway(c) => self.confirm = Some(Confirm::anyway(c.cleans, c.files)),
            Act::AskDelete(cleans) => self.confirm = Confirm::of(&self.past, &cleans),
            Act::Files(of, title) => {
                self.files = Some(Files {
                    title,
                    all: None,
                    table: table::State::default(),
                });
                cleaner.ask_files(of);
            }
        }
    }

    /// Asks the question, if there is one, over the whole window. `items`: what it is about.
    pub(super) fn ask(&mut self, ui: &Ui, items: impl FnOnce() -> Vec<Selected>) {
        if let Some(c) = &mut self.confirm {
            match past::confirm(ui, c) {
                Some(true) => {
                    let (doing, cleans) = (c.doing, std::mem::take(&mut c.cleans));
                    self.ordered(&cleans);
                    self.confirm = None;
                    self.files = None;
                    self.view = match doing {
                        Doing::DeleteForGood => View::Deleting,
                        Doing::PutBackAnyway => View::PuttingBack,
                    };
                    if let Some(cleaner) = &mut self.cleaner {
                        match doing {
                            Doing::DeleteForGood => cleaner.delete_for_good(cleans),
                            Doing::PutBackAnyway => cleaner.put_back_anyway(cleans),
                        }
                    }
                    ui.ctx().request_repaint();
                }
                Some(false) => self.confirm = None,
                None => {}
            }
            return;
        }
        let Some(q) = &mut self.question else {
            return;
        };
        match question::show(ui, q) {
            Some(question::Answer::LookAgain) => {
                if let Some(cleaner) = &mut self.cleaner {
                    cleaner.look(items());
                }
            }
            Some(question::Answer::Cancel) => {
                if q.looking()
                    && let Some(cleaner) = &mut self.cleaner
                {
                    cleaner.stop();
                }
                self.question = None;
            }
            Some(question::Answer::Clean(how)) => {
                if q.remember {
                    self.remembered = how;
                }
                self.clean(how);
            }
            None => return,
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
        let asked = self.question.is_some() || self.confirm.is_some();
        let goes_back = self.files.is_some() || matches!(self.view, View::Past { .. });
        let back = goes_back
            && !asked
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
                View::Checking => at_work(ui, p, "Checking what can be cleaned...", &progress),
                View::Cleaning { stopping: true } => at_work(ui, p, "Stopping...", &progress),
                View::Cleaning { .. } => at_work(ui, p, "Cleaning...", &progress),
                View::PuttingBack => at_work(ui, p, "Putting files back...", &progress),
                View::Deleting => at_work(ui, p, "Deleting for good...", &progress),
                View::Nothing { said, full, again } => {
                    let mut n = 0;
                    for (i, line) in said.iter().enumerate() {
                        n = say(ui, p, n, line, i == 0);
                    }
                    let mut b = Vec::new();
                    if *full {
                        b.push(("Past cleans", Act::Past));
                    }
                    if *again {
                        b.push(("Look again", Act::Again));
                    }
                    under(ui, p, n, &b, "")
                }
                View::Failed(why) => {
                    let (said, again) = words::failed(why);
                    let n = say(ui, p, 0, &said, true);
                    under(
                        ui,
                        p,
                        n,
                        &[("Try again", Act::Again)][..usize::from(again)],
                        "",
                    )
                }
                View::Done => match &self.last {
                    Some(c) => result(ui, p, c, &mut self.result_table),
                    None => None,
                },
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

    /// Draws the buttons under the panel and does what is only cleaning's. `analyze`: what the
    /// first one says, `busy` while Analyze runs.
    pub(super) fn buttons(
        &mut self,
        ui: &mut Ui,
        p: Place,
        analyze: &str,
        busy: bool,
    ) -> Option<Button> {
        let t = theme::get();
        let from_left = |x: f32| {
            Rect::from_min_max(
                pos2(p.x(x), p.bottom(582.0)),
                pos2(p.x(x + 121.0), p.bottom(614.0)),
            )
        };
        let mut pressed = None;
        let first = from_left(330.0);
        match self.view {
            View::Checking => {
                if button(ui, first, "Cancel") {
                    self.view = View::Analyze;
                    if let Some(cleaner) = &mut self.cleaner {
                        cleaner.stop();
                    }
                }
            }
            View::Cleaning { stopping: false } => {
                if button(ui, first, "Stop") {
                    self.view = View::Cleaning { stopping: true };
                    if let Some(cleaner) = &mut self.cleaner {
                        cleaner.stop();
                    }
                }
            }
            View::Cleaning { stopping: true } => button_off(ui, first, "Stop"),
            // Neither can be stopped.
            View::PuttingBack | View::Deleting => button_off(ui, first, analyze),
            _ => {
                if button(ui, first, analyze) {
                    self.view = View::Analyze;
                    self.files = None;
                    pressed = Some(Button::Analyze);
                }
            }
        }
        // The earlier cleans, once there are any.
        let free = !busy && !self.at_work();
        if !self.past.is_empty() {
            let second = from_left(461.0);
            if !free {
                button_off(ui, second, "Past cleans");
            } else if button(ui, second, "Past cleans") {
                self.files = None;
                self.act(Act::Past);
            }
        }
        let run = Rect::from_min_max(
            pos2(p.right(877.0), p.bottom(582.0)),
            pos2(p.right(998.0), p.bottom(614.0)),
        );
        if self.cleaner.is_none() {
            // Cleaning needs the change engine, which isn't wired to the system yet.
            button_off(ui, run, "Run Cleaner");
            text::draw_right(
                ui,
                p.right(867.0),
                p.bottom(591.0),
                "Run Cleaner isn't available yet.",
                UI,
                t.panel_dim,
                t.content_bg,
            );
        } else if !free {
            button_off(ui, run, "Run Cleaner");
        } else if button(ui, run, "Run Cleaner") {
            pressed = Some(Button::Clean);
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
    let mut n = say(ui, p, 0, title, true);
    if let Some(item) = &g.item {
        n = say(ui, p, n, item, false);
    }
    if g.of > 0 {
        let left = match g.left {
            0 => String::new(),
            n => format!(" {} stayed so far.", super::count_text(n)),
        };
        let done = format!(
            "{} of {}.{left}",
            super::count_text(g.done),
            words::files(g.of)
        );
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

const RESULT_COLS: [Col; 4] = [
    Col {
        fill: true,
        ..Col::new("Item", 600.0)
    },
    number("Size"),
    number("Files"),
    number("Registry"),
];

pub(super) const fn number(title: &'static str) -> Col {
    Col {
        right: true,
        ..Col::new(title, 90.0)
    }
}

impl Rows for Cleaned {
    fn cell(&self, id: usize, col: usize) -> String {
        let i = &self.items[id];
        match col {
            0 => words::item(i),
            1 => super::size_text(i.counts.bytes),
            2 => super::count_text(i.counts.files),
            _ => super::count_text(i.counts.registry),
        }
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let i = &self.items[id];
        match col {
            0 => SortKey::text(&i.label),
            1 => SortKey::Num(i.counts.bytes as f64),
            2 => SortKey::Num(i.counts.files as f64),
            _ => SortKey::Num(i.counts.registry as f64),
        }
    }

    fn name(&self, id: usize) -> String {
        let c = |col| self.cell(id, col);
        format!(
            "{}, {}, {} files, {} registry entries",
            c(0),
            c(1),
            c(2),
            c(3)
        )
    }
}

/// What the last clean did.
fn result(ui: &mut Ui, p: Place, c: &Cleaned, st: &mut table::State) -> Option<Act> {
    if c.end == End::Whole {
        progress_bar(ui, p, 1.0);
    }
    let mut n = say(ui, p, 0, &words::cleaned(c), true);
    for line in words::cleaned_then(c) {
        n = say(ui, p, n, &line, false);
    }
    let mut act = None;
    if let Some(clean) = c.clean {
        let one = vec![clean];
        let undo = ("Undo", Act::Undo(one.clone()));
        let delete = ("Delete for good now", Act::AskDelete(one));
        // Registry entries alone take no room: nothing to delete.
        let (all, note) = if c.all.files > 0 {
            (vec![undo, delete], words::frees(c.all.bytes))
        } else {
            (vec![undo], String::new())
        };
        act = under(ui, p, n, &all, &note);
    }
    let ids: Vec<usize> = (0..c.items.len()).collect();
    let shown = Shown {
        n,
        buttons: c.clean.is_some(),
        id: "clean-result",
        label: "What was cleaned",
        cols: &RESULT_COLS,
        ids: &ids,
        message: ids.is_empty().then_some("Nothing was cleaned."),
        menu: &[Command::ShowFiles, Command::Copy],
    };
    let out = table(ui, p, &shown, c, st);
    let show = match out.command {
        Some((Command::ShowFiles, rows)) => rows.first().copied(),
        _ => out.open,
    };
    act.or(show.map(|id| Act::Files(Of::Item(id), c.items[id].label.clone())))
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

/// The files of an item or of an earlier clean.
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
