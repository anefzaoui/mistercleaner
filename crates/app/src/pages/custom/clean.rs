//! A clean on Custom Clean's page (#19): looking first, the question, how far it is, and what it
//! did, item by item and file by file. Our own design (docs/spec/run-cleaner.md); the page only
//! orders and shows, whoever is behind [`Cleaner`] does the work. The earlier cleans are in
//! past.rs.

use std::time::Duration;

use egui::accesskit::{Live, Role};
use egui::{Id, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};

use super::past::{self, Confirm, Doing, Listed};
use super::{PANEL_TEXT_X, RES_BOTTOM, ROW_H, button, button_off, lines, progress_bar, question};
use crate::appicons::Known;
use crate::cleaning::clean::{
    Cleaned, Cleaner, CutFile, DELETING_FOR_GOOD, End, Failed, Fate, File, Held, How, Looked, News,
    Of, PUT_BACK_ANYWAY, Past, Progress, Whose, words,
};
use crate::cleaning::state::{Custom, Wake};
use crate::cleaning::task::Selected;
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
    /// The installed applications are looked for first: what is ticked of them isn't known before.
    /// `asked`: the search was started.
    Finding {
        asked: bool,
    },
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
    /// A look or a clean that failed: what is said of it, and whether trying again may help.
    Failed {
        said: Vec<String>,
        again: bool,
    },
    /// The earlier cleans, under what the last undo or deletion did, and the files it found that an
    /// earlier undo was cut off in.
    Past {
        said: Vec<String>,
        cut: Vec<CutFile>,
    },
    PuttingBack {
        stopping: bool,
    },
    Deleting {
        stopping: bool,
    },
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
    /// These files of this clean, by their places in its list.
    UndoSome(u64, Vec<usize>),
    AskAnyway(Vec<CutFile>),
    AskDelete(Vec<u64>),
    /// Whose files, under this title.
    Files(Of, String),
}

/// The files of an item or of an earlier clean, over what the panel showed.
struct Files {
    /// The number of the order that asks for them.
    order: u64,
    of: Of,
    title: String,
    /// None until they are told.
    all: Option<Vec<File>>,
    /// Why they couldn't be read.
    unread: Option<Failed>,
    table: table::State,
}

/// How long Analyze takes no press after Stop was in its place, in seconds.
const AFTER_STOP: f64 = 0.5;

/// Cleaning, as the page has it across frames.
#[derive(Default)]
pub struct Clean {
    /// Who cleans; none in a build people get, where Run Cleaner stays off.
    pub(super) cleaner: Option<Box<dyn Cleaner>>,
    of: Whose,
    /// It deletes for good too.
    deletes: bool,
    /// It can put back over what is in a file's place.
    over: bool,
    /// The stand-in or a test cleans, and nothing real: only then is a clean ordered while
    /// [`crate::abilities::CLEAN`] says that none is.
    pretend: bool,
    /// When Stop or Cancel was last where Analyze is.
    stop_shown: Option<f64>,
    pub(super) question: Option<question::Question>,
    /// What the last look was about: "Look again" in the question looks at the same.
    looked_at: Vec<Selected>,
    pub(super) view: View,
    /// What the last clean did, while it can be gone back to.
    last: Option<Cleaned>,
    pub(super) past: Vec<Past>,
    pub(super) confirm: Option<Confirm>,
    files: Option<Files>,
    result_table: table::State,
    past_table: table::State,
    /// The number of the last order. Each has its own, from 1 on, and an answer to any other than
    /// the one waited for is dropped.
    orders: u64,
    /// The look, the order that changes something, and the one for the list of cleans; 0 for none.
    look_asked: u64,
    work: u64,
    past_asked: u64,
    /// Why the list of cleans couldn't be read, until there is a new one; the old one is gone.
    unread: Option<Failed>,
}

impl Clean {
    /// What it offers is what the switches say ([`DELETING_FOR_GOOD`], [`PUT_BACK_ANYWAY`]).
    pub(super) fn with(cleaner: Box<dyn Cleaner>) -> Clean {
        let mut clean = Clean {
            cleaner: Some(cleaner),
            deletes: DELETING_FOR_GOOD,
            over: PUT_BACK_ANYWAY,
            ..Clean::default()
        };
        clean.ask_past();
        clean
    }

    /// The Registry section's earlier fixes, in its page's panel (#20).
    pub(crate) fn fixes(cleaner: Box<dyn Cleaner>, deletes: bool) -> Clean {
        Clean {
            of: Whose::Fixes,
            deletes,
            ..Clean::with(cleaner)
        }
    }

    /// The page as it will be with "Put back anyway", and with deleting for good if `deletes`: for
    /// tests and the stand-in only.
    #[cfg(any(test, debug_assertions))]
    pub(super) fn offering(mut self, deletes: bool) -> Clean {
        (self.deletes, self.over, self.pretend) = (deletes, true, true);
        self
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
            || self.look_asked > 0
            || self.past_asked > 0
            || (self.files.as_ref()).is_some_and(|f| f.all.is_none() && f.unread.is_none())
    }

    /// The stand-in, when `MCL_CLEAN_DEMO` asks for one of its states.
    pub(super) fn start() -> Clean {
        #[cfg(debug_assertions)]
        if let Some(state) = crate::cleaning::clean::demo::State::asked_for() {
            use crate::cleaning::clean::demo::{Demo, State};
            let deletes = DELETING_FOR_GOOD || State::deletes();
            let mut clean = Clean::with(Box::new(Demo::new(state))).offering(deletes);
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
        match state {
            S::Past
            | S::Selected
            | S::PastRegistry
            | S::DeleteKept
            | S::DeletePartly
            | S::DeleteUnsure
            | S::PuttingBack
            | S::UndoStopped
            | S::Deleting
            | S::DeleteStopped
            | S::PutBack
            | S::Cut
            | S::CutMany
            | S::UndoFailed
            | S::Unfinished
            | S::UndoRefused
            | S::Unread => {
                self.act(Act::Past);
                let Some(newest) = self.past.first().map(|p| p.clean) else {
                    return;
                };
                match state {
                    S::Past => {}
                    S::Selected | S::PastRegistry => {
                        self.past_table.list.sel.set(newest as usize);
                    }
                    S::DeleteKept => self.act(Act::AskDelete(vec![newest])),
                    S::DeletePartly | S::DeleteUnsure | S::Deleting | S::DeleteStopped => {
                        if self.deletes {
                            self.delete(vec![newest]);
                        }
                    }
                    _ => self.act(Act::Undo(vec![newest])),
                }
                if matches!(state, S::UndoStopped | S::DeleteStopped) {
                    self.stop_work();
                }
            }
            S::Finding => self.view = View::Finding { asked: true },
            _ => {
                self.look(Vec::new());
                self.hear();
                let how = match state {
                    S::Deleted | S::DeletedPartly | S::DeleteNowStopped if self.deletes => {
                        How::DeleteNow
                    }
                    _ => How::Keep,
                };
                if state == S::QuestionFiles
                    && let Some(look) = self.question.as_ref().map(|q| q.look)
                {
                    self.act(Act::Files(Of::Look(look), "All that goes".into()));
                }
                if state == S::DeleteNow
                    && let Some(q) = &mut self.question
                {
                    q.choose_delete();
                }
                if matches!(
                    state,
                    S::Cleaning
                        | S::CleanUnfinished
                        | S::Stopped
                        | S::Broke
                        | S::Result
                        | S::Deleted
                        | S::DeletedPartly
                        | S::DeleteNowStopped
                        | S::AllSkipped
                        | S::Unsettled
                        | S::Files
                        | S::BackgroundResult
                ) && let Some(look) = self.question.as_ref().map(|q| q.look)
                {
                    self.clean(look, how);
                    self.hear();
                }
                if state == S::Files {
                    self.act(Act::Files(Of::Item(0), "System - Temporary Files".into()));
                }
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
                self.act(Act::Files(Of::Clean(newest), words::moment(at)));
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

    /// It may start a clean. Asked again by the order itself, not only by the button.
    pub(super) fn can_clean(&self) -> bool {
        self.cleaner.is_some() && (crate::abilities::CLEAN || self.pretend)
    }

    /// The files are read that the open question is about: the question waits meanwhile.
    fn reading(&self) -> bool {
        self.question.is_some() && self.files.is_some()
    }

    /// What is ticked stays as it is: an order is under way, or a question is open.
    pub(super) fn holds_ticks(&self) -> bool {
        self.at_work() || self.question.is_some() || self.confirm.is_some()
    }

    /// Nothing is under way and nothing is asked: an order can be given.
    fn idle(&self) -> bool {
        !self.at_work() && self.look_asked == 0 && self.question.is_none() && self.confirm.is_none()
    }

    /// Why nothing can be ordered now; `busy`: Analyze runs.
    fn why_off(&self, busy: bool) -> Option<&'static str> {
        Some(match self.view {
            View::Finding { .. } | View::Checking => "Off while it checks.",
            View::Cleaning { .. } => "Off while it cleans.",
            View::PuttingBack { .. } => "Off while files are put back.",
            View::Deleting { .. } => "Off while files are deleted.",
            _ if self.reading() => "Go back to answer the question.",
            _ if busy => "Off while Analyze runs.",
            _ => return None,
        })
    }

    /// An order is under way.
    pub(crate) fn at_work(&self) -> bool {
        matches!(
            self.view,
            View::Finding { .. }
                | View::Checking
                | View::Cleaning { .. }
                | View::PuttingBack { .. }
                | View::Deleting { .. }
        )
    }

    /// Run Cleaner: looks at what is ticked on both tabs, once the applications are found
    /// ([`Clean::find_first`]).
    pub(super) fn start_look(&mut self) {
        if self.can_clean() && self.idle() {
            self.files = None;
            self.view = View::Finding { asked: false };
        }
    }

    /// Goes on with the look that waits for the applications: starts the search, and orders the
    /// look of all that is ticked when they are there. Without them nobody knows what is ticked, so
    /// nothing is looked at, and the page says so.
    pub(super) fn find_first(&mut self, list: &mut Custom, wake: &Wake) {
        let View::Finding { asked } = &mut self.view else {
            return;
        };
        if list.apps_found() {
            self.view = View::Analyze;
            self.look(list.selected());
        } else if !*asked {
            *asked = true;
            list.find_apps(wake);
        } else if list.apps_failed() {
            self.view = View::Failed {
                said: vec![words::APPS_UNKNOWN.into()],
                again: true,
            };
        }
    }

    /// Looks at what cleaning `items` would do; the question comes when that is known.
    pub(super) fn look(&mut self, items: Vec<Selected>) {
        if !self.can_clean() || !self.idle() {
            return;
        }
        self.files = None;
        self.view = View::Checking;
        self.looked_at.clone_from(&items);
        self.look_asked = self.order(|c, n| c.look(n, items));
    }

    /// Ends the look under way: whatever is still told of it is dropped.
    fn stop_look(&mut self) {
        let look = std::mem::take(&mut self.look_asked);
        if let Some(cleaner) = self.cleaner.as_mut().filter(|_| look > 0) {
            cleaner.stop(look);
        }
    }

    /// Asks the order under way to end where it is, once. Its answer is waited for as always.
    fn stop_work(&mut self) {
        match &mut self.view {
            View::Cleaning { stopping }
            | View::PuttingBack { stopping }
            | View::Deleting { stopping }
                if !*stopping =>
            {
                *stopping = true;
            }
            _ => return,
        }
        if let Some(cleaner) = &mut self.cleaner {
            cleaner.stop(self.work);
        }
    }

    /// Cleans what `look` told: the one the person said yes to.
    fn clean(&mut self, look: u64, how: How) {
        self.question = None;
        self.files = None;
        if !self.can_clean() || (how == How::DeleteNow && !self.deletes) {
            return;
        }
        self.view = View::Cleaning { stopping: false };
        self.work = self.order(|c, n| c.clean(n, look, how));
    }

    /// Takes in what the cleaner tells: only the answers that are waited for.
    pub(crate) fn hear(&mut self) {
        while let Some((order, news)) = self.cleaner.as_mut().and_then(|c| c.news()) {
            let listed = self.files.as_ref().is_some_and(|f| f.order == order);
            match news {
                News::Looked(l) if order == self.look_asked => {
                    self.look_asked = 0;
                    self.looked(order, l);
                }
                // A look changes nothing, however it ends.
                News::Failed(why) | News::Unfinished(why) if order == self.look_asked => {
                    self.look_asked = 0;
                    self.not_cleaned(&why);
                }
                News::Cleaned(c) if order == self.work => {
                    self.work = 0;
                    self.result_table = table::State::default();
                    self.last = Some(c);
                    self.view = View::Done;
                    self.ask_past();
                }
                News::PutBack(b) if order == self.work => {
                    let said = self.of.put_back(&b);
                    self.after(said, b.cut);
                }
                News::Deleted(d) if order == self.work => {
                    self.after(words::deleted(&d), Vec::new());
                }
                News::Failed(why) if order == self.work => {
                    // Nothing was changed: the list is still true, and it can be tried again.
                    self.work = 0;
                    if matches!(self.view, View::Cleaning { .. }) {
                        self.not_cleaned(&why);
                    } else {
                        self.view = View::Past {
                            said: vec![words::failed(&why)],
                            cut: Vec::new(),
                        };
                    }
                }
                News::Unfinished(why) if order == self.work => {
                    // A clean too: what it kept is in the list, to be seen before a second try.
                    self.after(words::unfinished(&why), Vec::new());
                }
                News::Past(p) if order == self.past_asked => {
                    self.past_asked = 0;
                    self.unread = None;
                    self.past = p;
                    self.past_table.changed();
                    // What is asked is asked of the list as it is.
                    self.confirm = self.confirm.take().and_then(|c| c.renewed(&self.past));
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
                News::Files(all) if listed => {
                    if let Some(f) = &mut self.files {
                        f.all = Some(all);
                    }
                }
                News::Failed(why) | News::Unfinished(why) if listed => {
                    if let Some(f) = &mut self.files
                        && !matches!(f.of, Of::Clean(_))
                    {
                        // The result or the question is under it, and stays true.
                        f.unread = Some(why);
                        continue;
                    }
                    self.files = None;
                    self.view = View::Past {
                        said: self.of.files_unread(&why),
                        cut: Vec::new(),
                    };
                }
                News::Cleaned(_) | News::PutBack(_) | News::Deleted(_) | News::Unfinished(_) => {
                    // Something was changed all the same: the list tells it.
                    tracing::warn!("cleaning: an answer to order {order}, which nobody waits for");
                    self.ask_past();
                }
                _ => tracing::debug!("cleaning: a late answer to order {order} is dropped"),
            }
        }
    }

    /// What the look `look` told: the question about it, or why there is none.
    pub(super) fn looked(&mut self, look: u64, l: Looked) {
        let (full, all) = (l.full(), &l.all);
        if full || !all.any() {
            self.question = None;
            let said = if full {
                words::full(l.held, self.deletes)
            } else if l.partial {
                words::NOTHING_YET.into()
            } else {
                words::nothing(all)
            };
            let mut said = vec![said];
            said.extend(l.open.iter().map(words::open));
            said.extend(words::databases(l.databases));
            if !full && !l.partial && !l.open.is_empty() && l.empty > 0 {
                said.push(words::others_empty(l.empty));
            }
            self.view = View::Nothing {
                said,
                full,
                again: !l.open.is_empty() || l.partial,
            };
        } else if let Some(q) = &mut self.question {
            q.looked_again(look, l);
        } else {
            self.view = View::Analyze;
            self.question = Some(question::Question::new(look, l, self.deletes));
        }
    }

    /// The look or the clean never started.
    fn not_cleaned(&mut self, why: &Failed) {
        self.question = None;
        self.view = View::Failed {
            said: vec![words::failed(why)],
            again: words::again(why),
        };
    }

    /// After an undo, a deletion or a clean that ended early: what was done, above the list, which is asked for anew. Until
    /// it is there the old one takes no orders, and the last result isn't true any more.
    fn after(&mut self, said: Vec<String>, cut: Vec<CutFile>) {
        self.work = 0;
        self.last = None;
        self.view = View::Past { said, cut };
        self.ask_past();
    }

    pub(super) fn act(&mut self, act: Act) {
        if self.cleaner.is_none() {
            return;
        }
        // One order at a time, and none without a list that is true.
        let free = self.idle() && self.past_asked == 0 && self.unread.is_none();
        match act {
            Act::Back if self.files.is_some() => self.files = None,
            Act::Back if self.idle() => {
                self.view = if self.last.is_some() {
                    View::Done
                } else {
                    View::Analyze
                };
            }
            Act::Past if self.idle() => {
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
            Act::Undo(mut cleans) if free => {
                // The newest first, however the list is sorted ([`Cleaner::undo`]).
                cleans.sort_unstable_by(|a, b| b.cmp(a));
                self.files = None;
                self.view = View::PuttingBack { stopping: false };
                self.work = self.order(|c, n| c.undo(n, cleans));
            }
            Act::UndoSome(clean, which) if free => {
                self.files = None;
                self.view = View::PuttingBack { stopping: false };
                self.work = self.order(|c, n| c.undo_some(n, clean, which));
            }
            Act::AskAnyway(files) if free && self.over => {
                self.confirm = Some(Confirm::anyway(files))
            }
            Act::AskDelete(cleans) if free && self.deletes => {
                self.confirm = Confirm::delete(self.of, &self.past, &cleans);
            }
            Act::Back | Act::Past => {}
            // The page knows what is ticked: [`Clean::panel`] looks again.
            Act::Again
            | Act::Undo(_)
            | Act::UndoSome(..)
            | Act::AskAnyway(_)
            | Act::AskDelete(_) => {}
            Act::Files(of, title) => {
                let order = self.order(|c, n| c.ask_files(n, of));
                self.files = Some(Files {
                    order,
                    of,
                    title,
                    all: None,
                    unread: None,
                    table: table::State::default(),
                });
            }
        }
    }

    /// The person said yes to it.
    fn delete(&mut self, cleans: Vec<u64>) {
        if !self.deletes {
            return;
        }
        self.view = View::Deleting { stopping: false };
        self.work = self.order(|c, n| c.delete_for_good(n, cleans));
    }

    /// Asks the question, if there is one, over the whole window.
    pub(crate) fn ask(&mut self, ui: &Ui) {
        if let Some(c) = &mut self.confirm {
            let Some(yes) = past::confirm(ui, c) else {
                return;
            };
            // Not one pass longer: the keys are the page's again.
            let asked = self.confirm.take();
            if let Some(c) = asked.filter(|_| yes) {
                self.files = None;
                match c.doing {
                    Doing::DeleteForGood(cleans) => self.delete(cleans),
                    Doing::PutBackAnyway(files) => {
                        self.view = View::PuttingBack { stopping: false };
                        self.work = self.order(|c, n| c.put_back_anyway(n, files));
                    }
                }
            }
            ui.ctx().request_repaint();
            return;
        }
        if self.reading() {
            return;
        }
        let Some(q) = &mut self.question else {
            return;
        };
        match question::show(ui, q) {
            Some(question::Answer::LookAgain) => {
                let items = self.looked_at.clone();
                self.look_asked = self.order(|c, n| c.look(n, items));
            }
            Some(question::Answer::Files) => {
                let look = q.look;
                self.act(Act::Files(Of::Look(look), "All that goes".into()));
            }
            Some(question::Answer::Cancel) => {
                if q.looking() {
                    self.stop_look();
                }
                self.question = None;
            }
            Some(question::Answer::Clean(how)) => {
                let look = q.look;
                self.clean(look, how);
            }
            None => return,
        }
        ui.ctx().request_repaint();
    }

    /// Draws what the panel has to show of cleaning; whether there was something.
    /// `list`: what a result's items are, on the page that cleans.
    pub(crate) fn panel(&mut self, ui: &mut Ui, p: Place, list: Option<&Custom>) -> bool {
        let progress = self.cleaner.as_ref().and_then(|c| c.progress());
        let progress = progress.unwrap_or_default();
        if self.waits() {
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        }
        // Back, with the keys too, wherever its button is; not from under a question.
        let asked = (self.question.is_some() && !self.reading()) || self.confirm.is_some();
        let goes_back = self.files.is_some() || matches!(self.view, View::Past { .. });
        let back = goes_back
            && !asked
            && !ui.ctx().text_edit_focused()
            && ui.input_mut(|i| {
                i.consume_key(Modifiers::NONE, Key::Backspace)
                    || i.consume_key(Modifiers::ALT, Key::ArrowLeft)
            });
        let listed = match &self.unread {
            _ if self.past_asked > 0 => Listed::Old(&self.past),
            Some(why) => Listed::Unread(why),
            None => Listed::True(&self.past),
        };
        let act = if let Some(f) = &mut self.files {
            // One by one only what is still kept, and from a list that is true.
            let free = self.past_asked == 0 && self.unread.is_none();
            files(ui, p, f, self.of, free)
        } else {
            match &self.view {
                View::Analyze => return false,
                View::Finding { .. } => {
                    at_work(ui, p, "Looking for installed applications...", &progress)
                }
                View::Checking => at_work(ui, p, "Checking what can be cleaned...", &progress),
                View::Cleaning { stopping: true }
                | View::PuttingBack { stopping: true }
                | View::Deleting { stopping: true } => at_work(ui, p, "Stopping...", &progress),
                View::Cleaning { .. } => at_work(ui, p, "Cleaning...", &progress),
                View::PuttingBack { .. } => at_work(ui, p, self.of.putting_back(), &progress),
                View::Deleting { .. } => at_work(ui, p, "Deleting for good...", &progress),
                View::Nothing { said, full, again } => {
                    let n = all_said(ui, p, said);
                    let mut b = Vec::new();
                    if *full {
                        b.push(("Past cleans", Some(Act::Past)));
                    }
                    if *again {
                        b.push(("Look again", Some(Act::Again)));
                    }
                    under(ui, p, n, &b)
                }
                View::Failed { said, again } => {
                    let n = all_said(ui, p, said);
                    let again = again.then_some(("Try again", Some(Act::Again)));
                    under(ui, p, n, again.as_slice())
                }
                View::Done => match (&self.last, list) {
                    (Some(c), Some(list)) => {
                        let rows = ItemRows { of: c, list };
                        result(ui, p, &rows, &listed, self.deletes, &mut self.result_table)
                    }
                    _ => None,
                },
                View::Past { said, cut } => past::list(
                    ui,
                    p,
                    said,
                    if self.over { cut } else { &[] },
                    &listed,
                    (self.of, self.deletes),
                    &mut self.past_table,
                ),
            }
        };
        if let Some(act) = act.or(back.then_some(Act::Back)) {
            if act == Act::Again {
                // What is ticked now, not what was when it was looked at before.
                self.start_look();
            } else {
                self.act(act);
            }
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
        let now = ui.input(|i| i.time);
        if self.at_work() {
            self.stop_shown = Some(now);
        }
        match self.view {
            View::Finding { .. } | View::Checking => {
                if button(ui, first, "Cancel") {
                    self.view = View::Analyze;
                    self.stop_look();
                }
            }
            View::Cleaning { stopping: true }
            | View::PuttingBack { stopping: true }
            | View::Deleting { stopping: true } => button_off(ui, first, "Stop"),
            View::Cleaning { .. } | View::PuttingBack { .. } | View::Deleting { .. } => {
                if button(ui, first, "Stop") {
                    self.stop_work();
                }
            }
            _ if self.reading() => button_off(ui, first, analyze),
            _ => {
                // Where Stop was a moment ago: a press that was meant for it starts nothing.
                let since = self.stop_shown.map_or(f64::MAX, |at| now - at);
                if button(ui, first, analyze) && since >= AFTER_STOP && self.idle() {
                    self.view = View::Analyze;
                    self.files = None;
                    self.last = None;
                    pressed = Some(Button::Analyze);
                }
            }
        }
        let off = self.why_off(busy);
        self.past_button(ui, p, busy);
        let run = Rect::from_min_max(
            pos2(p.right(877.0), p.bottom(582.0)),
            pos2(p.right(998.0), p.bottom(614.0)),
        );
        // Cleaning needs the change engine, which isn't wired to the system yet.
        let off = if self.can_clean() {
            off
        } else {
            Some("Run Cleaner isn't available yet.")
        };
        if let Some(why) = off {
            button_off(ui, run, "Run Cleaner");
            let at = pos2(p.right(867.0), p.bottom(591.0));
            text::draw_right(ui, at.x, at.y, why, UI, t.panel_dim, t.content_bg);
            let w = text::width(ui, why, UI);
            let place = Rect::from_min_size(at - vec2(w, 0.0), vec2(w, 14.0));
            ui.interact(place, Id::unique("clean-off"), Sense::hover())
                .widget_info(|| egui::WidgetInfo::labeled(Role::Label, true, why));
        } else if button(ui, run, "Run Cleaner") {
            pressed = Some(Button::Clean);
        }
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
            if self.why_off(busy).is_some() {
                button_off(ui, second, self.of.title());
            } else if button(ui, second, self.of.title()) {
                self.files = None;
                self.act(Act::Past);
            }
        }
        there
    }
}

/// Writes these in the panel from the top, the first one bold; the line after them.
fn all_said(ui: &Ui, p: Place, said: &[String]) -> usize {
    let mut n = 0;
    for (i, line) in said.iter().enumerate() {
        n = say(ui, p, n, line, i == 0);
    }
    n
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

/// The one of them that takes something away for ever: it stands apart, behind a line, in a colour of
/// its own.
pub(super) const DELETE: &str = "Delete for good now";
const APART: f32 = 32.0;

/// The buttons under line `n`, side by side; which was pressed. One without an [`Act`] is off.
pub(super) fn under(ui: &Ui, p: Place, n: usize, all: &[(&str, Option<Act>)]) -> Option<Act> {
    let (mut x, y) = (p.x(PANEL_TEXT_X), p.y(LINE_Y + LINE_H * n as f32 + 4.0));
    let mut pressed = None;
    for (label, act) in all {
        if *label == DELETE {
            x += APART;
            let line = Rect::from_min_size(pos2(x - APART / 2.0 - 4.0, y), vec2(1.0, SMALL_H));
            fill_px(ui, line, theme::get().panel_border);
        }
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
        (true, true) if label == DELETE => (t.button_hover_bg, t.delete, t.delete),
        (true, false) if label == DELETE => (t.button_bg, t.delete, t.delete),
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
        say(ui, p, n, &words::progress(g), false);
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

const RESULT_COLS: [Col; 5] = [
    Col {
        fill: true,
        icon: true,
        ..Col::new("Item", 600.0)
    },
    number("Size"),
    count("Files"),
    count("Folders"),
    count("Registry"),
];

/// Narrower than [`number`]: the item's name needs the room.
const fn count(title: &'static str) -> Col {
    Col {
        right: true,
        ..Col::new(title, 70.0)
    }
}

pub(super) const fn number(title: &'static str) -> Col {
    Col {
        right: true,
        ..Col::new(title, 90.0)
    }
}

/// The items of a clean, with the icons they have in the list on the left.
struct ItemRows<'a> {
    of: &'a Cleaned,
    list: &'a Custom,
}

impl Rows for ItemRows<'_> {
    fn icon(&self, id: usize) -> Option<&Known> {
        self.list.icon(&self.of.items[id].label)
    }

    fn cell(&self, id: usize, col: usize) -> String {
        let i = &self.of.items[id];
        match col {
            0 => words::item(i),
            1 => super::size_text(i.counts.bytes),
            2 => super::count_text(i.counts.files),
            3 => super::count_text(i.counts.folders),
            _ => super::count_text(i.counts.registry),
        }
    }

    /// Nothing of it went, and why takes more room than four zeros.
    fn whole_row(&self, id: usize) -> bool {
        let i = &self.of.items[id];
        !i.counts.held().any() && words::item(i) != i.label
    }

    fn key(&self, id: usize, col: usize) -> SortKey {
        let i = &self.of.items[id];
        match col {
            0 => SortKey::text(&i.label),
            1 => SortKey::Num(i.counts.bytes as f64),
            2 => SortKey::Num(i.counts.files as f64),
            3 => SortKey::Num(i.counts.folders as f64),
            _ => SortKey::Num(i.counts.registry as f64),
        }
    }

    fn name(&self, id: usize) -> String {
        let c = |col| self.cell(id, col);
        format!(
            "{}, {}, {} files, {} empty folders, {} registry entries",
            c(0),
            c(1),
            c(2),
            c(3),
            c(4)
        )
    }
}

/// What the last clean did. It can be undone once the list of the earlier cleans has it.
fn result(
    ui: &mut Ui,
    p: Place,
    rows: &ItemRows,
    listed: &Listed,
    deletes: bool,
    st: &mut table::State,
) -> Option<Act> {
    let c = rows.of;
    if c.end == End::Whole {
        progress_bar(ui, p, 1.0);
    }
    let mut n = say(ui, p, 0, &words::cleaned(c), true);
    for line in words::cleaned_then(c) {
        n = say(ui, p, n, &line, false);
    }
    let mut act = None;
    if let Some(clean) = c.clean {
        let on = |act: Act| matches!(listed, Listed::True(_)).then_some(act);
        // Of one that couldn't delete all of it, what is left is in the list, and whether it can be
        // undone.
        let past = match listed {
            Listed::True(past) => past.iter().find(|p| p.clean == clean),
            _ => None,
        };
        let undo = on(Act::Undo(vec![clean])).filter(|_| past.is_none_or(|p| p.state.held()));
        let mut all = vec![("Undo", undo)];
        let stuck = past.map(words::stuck).unwrap_or_default();
        let held = past.map(words::deletable).unwrap_or(Held {
            folders: 0,
            ..c.all.held()
        });
        // Registry entries alone take no room: nothing to delete.
        let delete = deletes && held.files > 0;
        if delete {
            all.push(("Delete for good now", on(Act::AskDelete(vec![clean]))));
        }
        let note = match listed {
            Listed::Unread(why) => Some(words::list_unread(why)),
            Listed::Old(_) => Some(Whose::Cleans.reading().into()),
            Listed::True(_) if delete && stuck.any() => Some(format!(
                "{} {}",
                words::deleting_frees(held),
                words::only_deletable(stuck)
            )),
            Listed::True(_) if delete => Some(words::deleting_frees(held)),
            Listed::True(_) => None,
        };
        if let Some(note) = note {
            n = say(ui, p, n, &note, false);
        }
        act = under(ui, p, n, &all);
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
    let out = table(ui, p, &shown, rows, st);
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

/// The files of an item or of an earlier clean, or the entries of a fix with their own undo;
/// `free`: it can be given an order.
fn files(ui: &mut Ui, p: Place, f: &mut Files, of: Whose, free: bool) -> Option<Act> {
    let mut n = say(ui, p, 0, &f.title, true);
    for line in f.unread.iter().flat_map(|why| of.files_unread(why)) {
        n = say(ui, p, n, &line, false);
    }
    let all = f.all.as_deref().unwrap_or_default();
    let ids: Vec<usize> = (0..all.len()).collect();
    let undo = |ids: &[usize]| {
        let Of::Clean(clean) = f.of else {
            return None;
        };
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
            None if f.unread.is_some() => None,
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
