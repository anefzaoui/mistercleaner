//! The stand-in for the engine: made-up files, nothing of this PC is read, changed or asked. For
//! tests and debug builds only; `MCL_CLEAN_DEMO=<state>` picks what it answers.

// Whoever takes this module into a release build gets no build.
#[cfg(not(any(test, debug_assertions)))]
compile_error!("the stand-in for the clean engine must not be in a release build");

use std::collections::VecDeque;

use super::{
    Cleaned, Cleaner, Counts, CutFile, Cutoff, Day, Deleted, End, Failed, Fate, File, Found, Held,
    How, ItemCleaned, Kept, Looked, Moment, News, NotDeleted, Of, OpenProgram, Past, PastState,
    Planned, Progress, PutBack, Why,
};
use crate::cleaning::state::Wake;
use crate::cleaning::task::Selected;

/// The states it can be asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// Files, history, an open browser, files that stay, registry entries.
    #[default]
    Question,
    /// The engine can delete at once too.
    DeleteNow,
    /// One small file and nothing else.
    One,
    /// Registry entries only.
    Registry,
    /// Nothing to clean, with reasons.
    Nothing,
    /// More files than can be kept at once.
    TooMany,
    /// Not one more can be kept.
    Full,
    /// Long names, every reason, 200,000 files.
    Long,
    /// The installed applications are looked for first.
    Finding,
    /// Being looked at.
    Checking,
    /// Being cleaned.
    Cleaning,
    /// Stopped by the person.
    Stopped,
    /// Ended by itself, on a full drive.
    Broke,
    /// The look can't be started.
    Failed,
    /// A clean that ends, and nobody knows how far it came.
    CleanUnfinished,
    /// Cleaned: the result.
    Result,
    /// Deleted at once: the result.
    Deleted,
    /// The files of an item.
    Files,
    /// The earlier cleans.
    Past,
    /// One of them selected, with what can be done with it.
    Selected,
    /// The question before kept files are deleted for good.
    DeleteKept,
    /// Files being put back.
    PuttingBack,
    /// The same, stopped by the person.
    UndoStopped,
    /// Kept files being deleted for good.
    Deleting,
    /// The same, stopped by the person.
    DeleteStopped,
    /// An undo that left files kept.
    PutBack,
    /// An undo that finds a file that an earlier one was cut off in.
    Cut,
    /// The same, with seven of them.
    CutMany,
    /// An undo that can't be started.
    UndoFailed,
    /// An undo that ends early.
    Unfinished,
    /// After an undo or a deletion the list can't be read, until it is asked for again.
    Unread,
    /// A deletion for good that leaves two files.
    DeletePartly,
    /// A clean of registry entries only, selected.
    PastRegistry,
    /// A clean with "Delete them now" that couldn't delete two files.
    DeletedPartly,
    /// Edge runs without a window; the rest can be cleaned.
    Background,
    /// The same, cleaned.
    BackgroundResult,
    /// Every file the question is about.
    QuestionFiles,
    /// "Delete them now", stopped while it deleted.
    DeleteNowStopped,
    /// A clean that went to its end and skipped everything.
    AllSkipped,
    /// A clean that doesn't know of all it did.
    Unsettled,
    /// Edge runs without a window, and nothing else is ticked.
    OnlyBackground,
    /// Found at the start: a clean that was cut off.
    StartClean,
    /// An undo that was.
    StartUndo,
    /// A deletion that was, and is finished now.
    StartDeletion,
    /// A deletion that was, with most of it still kept.
    StartDeletionCut,
    /// A deletion that was, and that the start couldn't finish.
    StartDeletionStuck,
    /// A clean that was, in the middle of a registry key.
    StartHalf,
    /// An undo cut off between two steps: the record can't tell, so nothing is said.
    StartUntold,
    /// The list of kept files is damaged.
    StartDamage,
    /// A newer Mister Cleaner wrote it.
    StartNewer,
    /// An undo that meets each thing that stands in its way for longer: a kept copy that is gone, one
    /// nobody knows about, one Windows doesn't allow, and another account's.
    UndoRefused,
    /// A deletion of files and registry entries, with a file nobody knows about.
    DeleteUnsure,
}

impl State {
    pub const ALL: [(&'static str, State); 52] = [
        ("question", State::Question),
        ("delete-now", State::DeleteNow),
        ("one", State::One),
        ("registry", State::Registry),
        ("nothing", State::Nothing),
        ("too-many", State::TooMany),
        ("full", State::Full),
        ("long", State::Long),
        ("finding", State::Finding),
        ("checking", State::Checking),
        ("cleaning", State::Cleaning),
        ("stopped", State::Stopped),
        ("broke", State::Broke),
        ("failed", State::Failed),
        ("clean-unfinished", State::CleanUnfinished),
        ("result", State::Result),
        ("deleted", State::Deleted),
        ("deleted-partly", State::DeletedPartly),
        ("files", State::Files),
        ("past", State::Past),
        ("past-selected", State::Selected),
        ("delete-kept", State::DeleteKept),
        ("delete-partly", State::DeletePartly),
        ("putting-back", State::PuttingBack),
        ("undo-stopped", State::UndoStopped),
        ("deleting", State::Deleting),
        ("delete-stopped", State::DeleteStopped),
        ("put-back", State::PutBack),
        ("cut", State::Cut),
        ("cut-many", State::CutMany),
        ("undo-failed", State::UndoFailed),
        ("undo-unfinished", State::Unfinished),
        ("list-unread", State::Unread),
        ("past-registry", State::PastRegistry),
        ("background", State::Background),
        ("background-result", State::BackgroundResult),
        ("only-background", State::OnlyBackground),
        ("start-clean", State::StartClean),
        ("start-undo", State::StartUndo),
        ("start-deletion", State::StartDeletion),
        ("start-deletion-cut", State::StartDeletionCut),
        ("start-damage", State::StartDamage),
        ("start-deletion-stuck", State::StartDeletionStuck),
        ("start-half", State::StartHalf),
        ("start-untold", State::StartUntold),
        ("start-newer", State::StartNewer),
        ("undo-refused", State::UndoRefused),
        ("delete-unsure", State::DeleteUnsure),
        ("question-files", State::QuestionFiles),
        ("delete-now-stopped", State::DeleteNowStopped),
        ("all-skipped", State::AllSkipped),
        ("clean-unsettled", State::Unsettled),
    ];

    fn named(name: &str) -> Option<State> {
        let found = State::ALL.iter().find(|(n, _)| *n == name.trim());
        found.map(|(_, s)| *s)
    }

    /// What the start found, in the states that are about it.
    pub fn found(self) -> Option<Found> {
        let (what, unsure) = match self {
            State::StartClean => (
                Cutoff::Clean {
                    clean: 5,
                    files: 212,
                    registry: 18,
                },
                0,
            ),
            State::StartUndo => (
                Cutoff::Undo {
                    clean: 4,
                    back: files(1_108, 633 << 20),
                    of: files(1_120, 640 << 20),
                },
                3,
            ),
            State::StartDeletion => (
                Cutoff::Deletion {
                    clean: 2,
                    gone: Held {
                        files: 40,
                        bytes: 9 << 20,
                        registry: 18,
                        folders: 0,
                    },
                    rest: Held::default(),
                    stuck: Held::default(),
                },
                0,
            ),
            State::StartDeletionCut => (
                Cutoff::Deletion {
                    clean: 2,
                    gone: files(768, 2_040 << 20),
                    rest: files(1_236, 3_290 << 20),
                    stuck: Held::default(),
                },
                0,
            ),
            State::StartDeletionStuck => (
                Cutoff::Deletion {
                    clean: 2,
                    gone: files(2_002, 5_300 << 20),
                    rest: Held::default(),
                    stuck: files(2, 30 << 20),
                },
                0,
            ),
            State::StartHalf => (
                Cutoff::Clean {
                    clean: 5,
                    files: 212,
                    registry: 17,
                },
                0,
            ),
            State::StartDamage => (Cutoff::Damage, 0),
            State::StartNewer => (Cutoff::Newer, 0),
            _ => return None,
        };
        Some(Found {
            what,
            unsure,
            half: u64::from(self == State::StartHalf),
        })
    }

    /// The page with deleting for good, before builds have it: `MCL_CLEAN_DELETES=1`.
    pub fn deletes() -> bool {
        std::env::var("MCL_CLEAN_DELETES").is_ok_and(|v| v == "1")
    }

    /// The state `MCL_CLEAN_DEMO` asks for, if any.
    pub fn asked_for() -> Option<State> {
        State::named(&std::env::var("MCL_CLEAN_DEMO").ok()?)
    }
}

/// What the page ordered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    Look,
    /// What this look told.
    Clean(u64, How),
    Stop,
    Undo(Vec<u64>),
    /// These files, by their own numbers.
    Anyway(Vec<u64>),
    Delete(Vec<u64>),
    Past,
    Files(Of),
    DamageSeen,
}

#[derive(Clone, Debug)]
enum Running {
    Clean,
    Undo(Vec<u64>),
    Delete(Vec<u64>),
}

pub struct Demo {
    pub state: State,
    news: VecDeque<(u64, News)>,
    /// Answers wait until a test lets them through, in the order it likes.
    pub late: bool,
    pub waiting: Vec<(u64, News)>,
    pub settling: bool,
    pub orders: Vec<Order>,
    wake: Option<Wake>,
    /// The items of each look, by their names.
    pub looked: Vec<Vec<String>>,
    progress: Option<Progress>,
    /// The order that goes on until it is stopped.
    running: Option<Running>,
    past: Vec<Past>,
}

/// The number of the clean the stand-in does.
const NEW: u64 = 9;

impl Demo {
    /// With what the engine would have: a clean that is undone or deleted as a whole isn't in its
    /// list ([`Demo::forget`]).
    pub fn new(state: State) -> Demo {
        let at = |month, day, hour, minute| Moment {
            year: 2026,
            day: Day { month, day },
            hour,
            minute,
            today: false,
            this_year: true,
        };
        let past = |clean, at, files, bytes, state| Past {
            clean,
            at,
            files,
            bytes,
            state,
            ..Past::default()
        };
        let kept = PastState::Kept;
        let mut past = vec![
            past(5, at(12, 21, 21, 40), 212, 96 << 20, kept),
            past(
                4,
                at(12, 20, 18, 3),
                1_120,
                640 << 20,
                PastState::PartlyUndone(files(12, 7 << 20)),
            ),
            Past {
                folders: 4,
                ..past(3, at(12, 15, 9, 10), 88, 14 << 20, kept)
            },
            // All that can come back is back.
            Past {
                gone: files(1, 2 << 20),
                ..past(2, at(12, 12, 11, 30), 2_004, 5_330 << 20, PastState::Undone)
            },
        ];
        if matches!(state, State::PastRegistry | State::DeleteUnsure) {
            past[0].registry = 7;
        }
        // With the others, 12,000 of the 50,000 places are taken, or all.
        match state {
            State::TooMany => past[0].files = 8_788,
            State::Full => past[0].files = 46_788,
            _ => {}
        }
        if state == State::PastRegistry {
            let newest = Past {
                clean: 6,
                at: at(12, 22, 8, 5),
                registry: 18,
                state: kept,
                ..Past::default()
            };
            past.insert(0, newest);
        }
        if matches!(state, State::StartClean | State::StartHalf) {
            past[0].registry = 18;
        }
        if state == State::StartUntold {
            past[0].state = PastState::PartlyUndone(files(84, 38 << 20));
        }
        if state == State::StartDeletionStuck {
            past[3].gone = Held::default();
            past[3].state = PastState::PartlyDeleted {
                kept: Held::default(),
                stuck: files(2, 30 << 20),
            };
        }
        if state == State::StartDeletionCut {
            past[3].gone = Held::default();
            past[3].state = PastState::PartlyDeleted {
                kept: files(1_236, 3_290 << 20),
                stuck: Held::default(),
            };
        }
        Demo {
            state,
            news: (state.found().into_iter())
                .map(|f| (0, News::Found(f)))
                .collect(),
            late: false,
            waiting: Vec::new(),
            settling: false,
            orders: Vec::new(),
            wake: None,
            looked: Vec::new(),
            progress: None,
            running: None,
            past,
        }
    }

    fn cleaned(&self, how: How, end: End) -> Cleaned {
        let row = |label: &str, files, bytes, registry, left, open| ItemCleaned {
            label: label.into(),
            counts: Counts {
                files,
                bytes,
                registry,
                left,
                ..Counts::default()
            },
            open,
            missing: Vec::new(),
        };
        let edge = matches!(self.state, State::Background | State::BackgroundResult);
        let (cache, program) = if edge {
            ("Microsoft Edge - Internet Cache", edge_unseen())
        } else {
            let firefox = OpenProgram {
                files: 23,
                bytes: 90 << 20,
                ..OpenProgram::new("Firefox", false)
            };
            ("Firefox - Internet Cache", firefox)
        };
        let mut items = vec![
            row(
                "System - Temporary Files",
                391,
                1_950 << 20,
                0,
                vec![(Why::InUse, 6), (Why::Recent, 3)],
                None,
            ),
            row(cache, 0, 0, 0, vec![], Some(program)),
            row("Google Chrome - Session", 2, 18 << 20, 0, vec![], None),
            row(
                "Windows Explorer - Run (in Start Menu)",
                0,
                0,
                18,
                vec![],
                None,
            ),
            row(
                "Windows Explorer - Thumbnail Cache",
                10,
                212 << 20,
                0,
                vec![],
                None,
            ),
        ];
        // It cleans what the question was about.
        match self.state {
            State::Registry => items.retain(|i| i.counts.registry > 0),
            State::One => {
                items.truncate(1);
                items[0].counts = Counts {
                    files: 1,
                    bytes: 4096,
                    ..Counts::default()
                };
            }
            _ => {}
        }
        if let Some(i) = items
            .iter_mut()
            .find(|i| i.label.ends_with("Temporary Files"))
        {
            i.counts.folders = 4;
        }
        let mut skipped = 0;
        if self.state == State::AllSkipped {
            for i in &mut items {
                skipped += i.counts.registry;
                let left = vec![(Why::Changed, i.counts.files)];
                i.counts = Counts {
                    left,
                    ..Counts::default()
                };
                i.open = None;
            }
        }
        let unsettled = self.state == State::Unsettled;
        let all = Counts::of(&items);
        // It deletes file by file, and the registry's backup last.
        let kept = match (self.state, how) {
            (State::DeleteNowStopped, How::DeleteNow) => all.held().without(Held {
                folders: all.folders,
                ..files(200, 1_100 << 20)
            }),
            _ => Held::default(),
        };
        let listed =
            all.any() && (how == How::Keep || self.state == State::DeletedPartly || kept.any());
        Cleaned {
            skipped,
            half: u64::from(unsettled),
            unknown: files(2 * u64::from(unsettled), 0),
            databases: match self.state {
                State::Result | State::Deleted => DATABASES,
                _ => (0, 0),
            },
            kept,
            clean: listed.then_some(NEW),
            how,
            end,
            all,
            items,
            seconds: 12.4,
            rest: 0,
        }
    }

    /// Tells how a clean ended, and puts it into the list.
    fn end_clean(&mut self, order: u64, how: How, end: End) {
        let done = self.cleaned(how, end);
        // What was skipped isn't in the list: the engine takes such a batch out of its record.
        if done.all.any() {
            let newest = Past {
                clean: NEW,
                at: Moment {
                    year: 2026,
                    day: Day { month: 12, day: 23 },
                    hour: 10,
                    minute: 42,
                    today: true,
                    this_year: true,
                },
                files: done.all.files + done.unknown.files,
                bytes: done.all.bytes,
                registry: done.all.registry + done.half,
                folders: done.all.folders,
                gone: Held::default(),
                unsure: done.unknown,
                state: match how {
                    How::Keep => PastState::Kept,
                    How::DeleteNow if done.kept.any() => PastState::PartlyDeleted {
                        kept: done.kept,
                        stuck: Held::default(),
                    },
                    How::DeleteNow if self.state == State::DeletedPartly => {
                        PastState::PartlyDeleted {
                            kept: Held::default(),
                            stuck: files(2, 1 << 20),
                        }
                    }
                    How::DeleteNow => PastState::Deleted,
                },
            };
            self.past.insert(0, newest);
        }
        let news = match self.state {
            // What it had kept until then is in the list all the same.
            State::CleanUnfinished => News::Unfinished(Failed::Inside),
            _ => News::Cleaned(done),
        };
        self.tell(order, news);
    }

    /// Ends the running undo or deletion of these cleans, after `done` files of each: what it did,
    /// and what it didn't begin. The list has that as still kept.
    fn part(&mut self, cleans: &[u64], done: u64, left: fn(Held) -> PastState) -> (Held, Held) {
        let (mut did, mut rest) = (Held::default(), Held::default());
        for p in self.past.iter_mut().filter(|p| cleans.contains(&p.clean)) {
            let held = super::words::held(p);
            let part = files(done.min(held.files), held.bytes / 2);
            let still = Held {
                files: held.files - part.files,
                bytes: held.bytes - part.bytes,
                registry: held.registry,
                folders: held.folders,
            };
            p.state = left(still);
            (did, rest) = (did.and(part), rest.and(still));
        }
        (did, rest)
    }

    fn tell(&mut self, order: u64, news: News) {
        if self.late {
            self.waiting.push((order, news));
        } else {
            self.news.push_back((order, news));
            self.call();
        }
    }

    fn call(&self) {
        if let Some(wake) = &self.wake {
            wake();
        }
    }

    /// Takes the cleans out of its list of which nothing is left, as the engine does after each order:
    /// they can't be asked for any more.
    fn forget(&mut self) {
        self.past
            .retain(|p| p.state.held() || p.state.deletable() || p.gone.any() || p.unsure.any());
    }

    /// Its earlier cleans are these.
    #[cfg(test)]
    pub fn set_past(&mut self, past: Vec<Past>) {
        self.past = past;
    }

    /// Lets waiting answer `n` through.
    #[cfg(test)]
    pub fn answer(&mut self, n: usize) {
        let news = self.waiting.remove(n);
        self.news.push_back(news);
        self.call();
    }
}

/// So many files, and no registry entries.
fn files(files: u64, bytes: u64) -> Held {
    Held {
        files,
        bytes,
        ..Held::default()
    }
}

/// What an undo leaves of a clean of which it didn't put `kept` back. What a deletion failed at isn't
/// undone, as the engine refuses it.
fn after_undo(p: &Past, kept: Held) -> PastState {
    let stuck = super::words::stuck(p);
    if stuck.any() {
        PastState::PartlyDeleted { kept, stuck }
    } else if kept.any() {
        PastState::PartlyUndone(kept)
    } else {
        PastState::Undone
    }
}

/// The files an undo of `clean` was cut off in.
fn cut(clean: u64, n: u64) -> Vec<CutFile> {
    let file = |id| CutFile {
        clean,
        id,
        path: format!(r"C:\Users\someone\AppData\Local\Example Browser\Profile\state-{id}.db"),
        registry: false,
    };
    (1..=n).map(file).collect()
}

impl Cleaner for Demo {
    fn wake_with(&mut self, wake: Wake) {
        self.wake = Some(wake);
    }

    fn look(&mut self, order: u64, items: Vec<Selected>) {
        self.orders.push(Order::Look);
        self.looked
            .push(items.into_iter().map(|i| i.label).collect());
        if self.state == State::Checking {
            self.progress = Some(Progress {
                done: 740,
                of: 2_000,
                item: Some("System - Temporary Files".into()),
            });
            return;
        }
        if self.state == State::Failed {
            self.tell(order, News::Failed(Failed::InUse));
            return;
        }
        // Looked at again, the programs have been closed meanwhile, by the person.
        let looks = self.orders.iter().filter(|o| **o == Order::Look).count();
        // As the engine counts: every file its record tells of, put back or not, until the whole
        // clean is out of it.
        self.forget();
        let told: u64 = self.past.iter().map(|p| p.files).sum();
        self.tell(order, News::Looked(looked(self.state, looks > 1, told)));
    }

    fn clean(&mut self, order: u64, look: u64, how: How) {
        self.orders.push(Order::Clean(look, how));
        let end = match self.state {
            State::Cleaning => {
                self.progress = Some(Progress {
                    done: 1_204,
                    of: 2_000,
                    item: Some("Google Chrome - Internet Cache".into()),
                });
                self.running = Some(Running::Clean);
                return;
            }
            State::Stopped => End::Stopped(files(796, 0)),
            State::DeleteNowStopped => End::Stopped(Held::default()),
            State::Broke => End::Broke {
                why: Failed::NoRoom("C:".into()),
                rest: files(312, 0),
            },
            State::CleanUnfinished => End::Broke {
                why: Failed::Inside,
                rest: Held::default(),
            },
            _ => End::Whole,
        };
        self.end_clean(order, how, end);
    }

    fn stop(&mut self, order: u64) {
        self.orders.push(Order::Stop);
        self.progress = None;
        match self.running.take() {
            // Stopped before it deletes, it deletes nothing.
            Some(Running::Clean) => {
                self.end_clean(order, How::Keep, End::Stopped(files(796, 0)));
            }
            Some(Running::Undo(cleans)) => {
                let (did, rest) = self.part(&cleans, 127, PastState::PartlyUndone);
                let back = PutBack {
                    files: did.files,
                    rest,
                    ..PutBack::default()
                };
                self.tell(order, News::PutBack(back));
            }
            Some(Running::Delete(cleans)) => {
                let (did, rest) = self.part(&cleans, 90, |kept| PastState::PartlyDeleted {
                    kept,
                    stuck: Held::default(),
                });
                let gone = Deleted {
                    files: did.files,
                    bytes: did.bytes,
                    rest,
                    ..Deleted::default()
                };
                self.tell(order, News::Deleted(gone));
            }
            // A look: nothing is told of it.
            None => (self.news).retain(|(n, news)| *n != order || !matches!(news, News::Looked(_))),
        }
    }

    fn undo(&mut self, order: u64, cleans: Vec<u64>) {
        self.orders.push(Order::Undo(cleans.clone()));
        if matches!(self.state, State::PuttingBack | State::UndoStopped) {
            // The engine counts each clean from 0: the first is through, the second under way.
            let of = |p: &Past| {
                let h = super::words::held(p);
                h.files + h.folders + h.registry
            };
            let past = self.past.iter().filter(|p| cleans.contains(&p.clean));
            let sizes: Vec<u64> = past.map(of).collect();
            let (before, done, of) = match sizes[..] {
                [] => (0, 0, 0),
                [one] => (0, 127, one),
                [first, second, ..] => (first, 40, second),
            };
            let now = Progress {
                done,
                of,
                item: None,
            };
            self.progress = Some(now.within(before, sizes.iter().sum()));
            self.running = Some(Running::Undo(cleans));
            return;
        }
        if self.state == State::UndoFailed {
            self.tell(order, News::Failed(Failed::InUse));
            return;
        }
        if self.state == State::Unfinished {
            for p in self.past.iter_mut().filter(|p| cleans.contains(&p.clean)) {
                let held = super::words::held(p);
                let half = Held {
                    files: held.files.div_ceil(2),
                    bytes: held.bytes / 2,
                    registry: held.registry.div_ceil(2),
                    folders: held.folders,
                };
                p.state = after_undo(p, half);
            }
            self.tell(order, News::Unfinished(Failed::NoRoom("C:".into())));
            return;
        }
        let half = match self.state {
            State::Cut => 1,
            State::CutMany => 7,
            _ => 0,
        };
        let mut back = PutBack::default();
        for p in self.past.iter_mut().filter(|p| cleans.contains(&p.clean)) {
            let held = super::words::held(p);
            let left = match self.state {
                State::PutBack => vec![(Kept::Newer, 11), (Kept::Later, 1)],
                State::Cut | State::CutMany => vec![(Kept::Newer, 11), (Kept::Cut, half)],
                State::UndoRefused => vec![
                    (Kept::Denied, 3),
                    (Kept::OtherAccount, 4),
                    (Kept::Unknown, 2),
                    (Kept::Missing, 1),
                ],
                _ => vec![],
            };
            let of = |what: fn(Kept) -> bool| -> u64 {
                left.iter().filter(|(w, _)| what(*w)).map(|(_, n)| n).sum()
            };
            let (gone, unsure) = (of(|w| w == Kept::Missing), of(|w| w == Kept::Unknown));
            p.gone = p.gone.and(files(gone, 0));
            p.unsure = p.unsure.and(files(unsure, 0));
            let stay = of(|_| true) - gone - unsure;
            back.files += held.files - stay - gone - unsure;
            // The half done key: a plain undo leaves it.
            let half = u64::from(self.state == State::StartHalf && held.registry > 0);
            if half > 0 {
                back.left_registry = vec![(Kept::Half, half)];
            }
            back.registry += held.registry - half;
            back.folders += held.folders;
            back.cut.extend(cut(p.clean, half));
            let kept = if stay == 0 { 0 } else { 7 << 20 };
            let kept = Held {
                registry: half,
                ..files(stay, kept)
            };
            p.state = after_undo(p, kept);
            back.left = left;
        }
        self.tell(order, News::PutBack(back));
    }

    /// These and no others: what has a newer file in its place stays.
    fn put_back_anyway(&mut self, order: u64, cut: Vec<CutFile>) {
        self.orders
            .push(Order::Anyway(cut.iter().map(|f| f.id).collect()));
        let mut back = PutBack::default();
        for f in &cut {
            let mut past = self.past.iter_mut();
            if let Some(p) = past.find(|p| p.clean == f.clean)
                && let held = super::words::held(p)
                && held.files > 0
            {
                back.files += 1;
                let n = held.files - 1;
                p.state = after_undo(p, files(n, if n == 0 { 0 } else { held.bytes }));
            }
        }
        self.tell(order, News::PutBack(back));
    }

    fn delete_for_good(&mut self, order: u64, cleans: Vec<u64>) {
        if matches!(self.state, State::Deleting | State::DeleteStopped) {
            self.orders.push(Order::Delete(cleans.clone()));
            self.running = Some(Running::Delete(cleans));
            self.progress = Some(Progress {
                done: 90,
                of: 212,
                ..Progress::default()
            });
            return;
        }
        let mut gone = Deleted::default();
        for p in self.past.iter_mut().filter(|p| cleans.contains(&p.clean)) {
            let mut held = super::words::deletable(p);
            let again = super::words::stuck(p).any();
            p.state = PastState::Deleted;
            // The program has closed them when it is tried again.
            if self.state == State::DeletePartly && !again {
                held.files -= 2;
                gone.left = vec![(NotDeleted::InUse, 2)];
                p.state = PastState::PartlyDeleted {
                    kept: Held::default(),
                    stuck: files(2, 1 << 20),
                };
            }
            if self.state == State::DeleteUnsure {
                held.files -= 1;
                p.unsure = files(1, 0);
                gone.left = vec![(NotDeleted::Unsettled, 1)];
                gone.still_told = held.registry > 0;
            }
            gone.files += held.files;
            gone.bytes += held.bytes;
            gone.registry += held.registry;
        }
        self.orders.push(Order::Delete(cleans));
        self.tell(order, News::Deleted(gone));
    }

    fn ask_past(&mut self, order: u64) {
        let after = matches!(self.orders.last(), Some(Order::Undo(_) | Order::Delete(_)));
        self.orders.push(Order::Past);
        self.forget();
        self.tell(
            order,
            if self.state == State::StartNewer {
                News::Failed(Failed::NewerRecord)
            } else if after && self.state == State::Unread {
                News::Failed(Failed::InUse)
            } else {
                News::Past(self.past.clone())
            },
        );
    }

    fn ask_files(&mut self, order: u64, of: Of) {
        self.orders.push(Order::Files(of));
        let clean = match of {
            Of::Item(_) | Of::Look(_) => NEW,
            Of::Clean(n) => n,
        };
        let went = match self.past.iter().find(|p| p.clean == clean).map(|p| p.state) {
            _ if matches!(of, Of::Look(_)) => Fate::Goes,
            Some(PastState::Deleted) => Fate::Deleted,
            Some(PastState::Undone) => Fate::Back,
            Some(PastState::PartlyDeleted { stuck, .. }) if stuck.any() => Fate::Stuck,
            _ => Fate::Kept,
        };
        let temp = r"C:\Users\someone\AppData\Local\Temp";
        let file = |name: &str, bytes, fate| File {
            path: format!(r"{temp}\clean-{clean}\{name}"),
            registry: false,
            bytes,
            fate,
        };
        let key = |name: &str| File {
            path: format!(r"HKEY_CURRENT_USER\Software\Example\{name}"),
            registry: true,
            bytes: 0,
            fate: went,
        };
        let of_clean = self.past.iter().find(|p| p.clean == clean);
        let mut all = match of_clean {
            Some(p) if p.files == 0 => vec![key("Recent"), key("Last search")],
            _ => vec![
                file("setup-7f31.tmp", 61 << 20, went),
                file("report draft.docx.tmp", 34 << 20, went),
                file(r"viewer\page-1.png", 214_016, went),
            ],
        };
        if matches!(of, Of::Look(_)) {
            all.push(key("Recent"));
        }
        // Only an item of the last clean tells what stayed too.
        if matches!(of, Of::Item(_)) {
            all.push(file("player.lock", 0, Fate::Stayed(Why::InUse)));
            all.push(file("download.part", 88 << 20, Fate::Stayed(Why::Recent)));
        }
        self.tell(order, News::Files(all));
    }

    fn settling(&self) -> bool {
        self.settling
    }

    fn damage_seen(&mut self) {
        self.orders.push(Order::DamageSeen);
    }

    fn progress(&self) -> Option<Progress> {
        self.progress.clone()
    }

    fn news(&mut self) -> Option<(u64, News)> {
        self.news.pop_front()
    }
}

/// Shared with the test that looks at what it was ordered.
#[cfg(test)]
impl Cleaner for std::rc::Rc<std::cell::RefCell<Demo>> {
    fn wake_with(&mut self, wake: Wake) {
        (**self).borrow_mut().wake_with(wake);
    }
    fn look(&mut self, order: u64, items: Vec<Selected>) {
        (**self).borrow_mut().look(order, items);
    }
    fn clean(&mut self, order: u64, look: u64, how: How) {
        (**self).borrow_mut().clean(order, look, how);
    }
    fn stop(&mut self, order: u64) {
        (**self).borrow_mut().stop(order);
    }
    fn undo(&mut self, order: u64, cleans: Vec<u64>) {
        (**self).borrow_mut().undo(order, cleans);
    }
    fn put_back_anyway(&mut self, order: u64, files: Vec<CutFile>) {
        (**self).borrow_mut().put_back_anyway(order, files);
    }
    fn delete_for_good(&mut self, order: u64, cleans: Vec<u64>) {
        (**self).borrow_mut().delete_for_good(order, cleans);
    }
    fn ask_past(&mut self, order: u64) {
        (**self).borrow_mut().ask_past(order);
    }
    fn ask_files(&mut self, order: u64, of: Of) {
        (**self).borrow_mut().ask_files(order, of);
    }
    fn settling(&self) -> bool {
        (**self).borrow().settling()
    }
    fn damage_seen(&mut self) {
        (**self).borrow_mut().damage_seen();
    }
    fn progress(&self) -> Option<Progress> {
        (**self).borrow().progress()
    }
    fn news(&mut self) -> Option<(u64, News)> {
        (**self).borrow_mut().news()
    }
}

/// An item: its name, the program it is of, what is lost with it, and its files.
fn item(label: &str, program: &str, loses: &str, files: u64, bytes: u64) -> Planned {
    let named = |s: &str| (!s.is_empty()).then(|| s.to_string());
    Planned {
        label: label.into(),
        missing: Vec::new(),
        program: named(program),
        loses: named(loses),
        counts: Counts {
            files,
            bytes,
            ..Counts::default()
        },
        added: 0,
    }
}

/// An item of registry entries.
fn entries(label: &str, loses: &str, registry: u64) -> Planned {
    let mut p = item(label, "", loses, 0, 0);
    p.counts.registry = registry;
    p
}

/// Browsers' databases, which stay whole.
const DATABASES: (u64, u64) = (24, 90 << 20);
const TEMP: &str = "System - Temporary Files";
const RUN: &str = "Windows Explorer - Run (in Start Menu)";
/// The engine's own limit, all cleans together.
const MOST_FILES: u64 = 50_000;

/// Files that stay.
fn stay(left: Vec<(Why, u64)>) -> Planned {
    let mut p = item("", "", "", 0, 0);
    p.counts.left = left;
    p
}

/// Edge without a window, with what stays for it.
fn edge_unseen() -> OpenProgram {
    OpenProgram {
        files: 812,
        bytes: 340 << 20,
        ..OpenProgram::new("Microsoft Edge", true)
    }
}

fn looked(state: State, closed: bool, told: u64) -> Looked {
    let program = OpenProgram::new;
    let mut temp = item(TEMP, "", "", 356, 2_139 << 20);
    temp.counts.folders = 4;
    let of = |items, mut open: Vec<OpenProgram>| {
        if closed {
            open.clear();
        }
        Looked::of(items, open)
    };
    match state {
        State::Long => long(closed),
        State::One => of(vec![item(TEMP, "", "", 1, 4096)], vec![]),
        State::Registry => of(vec![entries(RUN, "Run dialog history", 18)], vec![]),
        State::Nothing => of(
            vec![stay(vec![(Why::Recent, 6), (Why::ReadOnly, 3)])],
            vec![],
        ),
        State::Background | State::BackgroundResult | State::OnlyBackground => {
            let mut items = vec![
                item(
                    "Microsoft Edge - Internet Cache",
                    "Microsoft Edge",
                    "",
                    800,
                    330 << 20,
                ),
                item(
                    "Microsoft Edge - Session",
                    "Microsoft Edge",
                    "Edge session",
                    12,
                    10 << 20,
                ),
            ];
            if state == State::OnlyBackground {
                // Two more are ticked, and have nothing.
                items.extend([stay(vec![]), stay(vec![])]);
            } else {
                items.push(item(
                    "Google Chrome - Session",
                    "Google Chrome",
                    "Chrome session",
                    4,
                    20 << 20,
                ));
                items.push(item(TEMP, "", "", 399, 2_160 << 20));
            }
            of(items, vec![program("Microsoft Edge", true)])
        }
        State::TooMany | State::Full => {
            const ALL: u64 = 63_120;
            let now = MOST_FILES.saturating_sub(told).min(ALL);
            let items = match now {
                0 => vec![],
                n => vec![item(TEMP, "", "", n, n * 173_800)],
            };
            Looked {
                rest: ALL - now,
                held: told,
                ..of(items, vec![])
            }
        }
        _ => Looked {
            databases: DATABASES,
            ..of(
                vec![
                    item(
                        "Firefox - Saved Passwords",
                        "Firefox",
                        "Firefox saved passwords",
                        1,
                        2 << 20,
                    ),
                    item(
                        "Firefox - Session",
                        "Firefox",
                        "Firefox session",
                        2,
                        8 << 20,
                    ),
                    item("Firefox - Internet Cache", "Firefox", "", 20, 80 << 20),
                    item(
                        "Google Chrome - Session",
                        "Google Chrome",
                        "Chrome session",
                        4,
                        20 << 20,
                    ),
                    item(
                        "Utilities - Sample Editor Recent Files",
                        "Sample Editor",
                        "Sample Editor recent files",
                        2,
                        4 << 20,
                    ),
                    item(
                        "Microsoft Edge - Session",
                        "Microsoft Edge",
                        "Edge session",
                        3,
                        12 << 20,
                    ),
                    item(
                        "Multimedia - Sample Player History",
                        "Sample Player",
                        "Sample Player history",
                        2,
                        4 << 20,
                    ),
                    item(
                        "Windows Explorer - Recent Documents",
                        "",
                        "Recent documents",
                        45,
                        1 << 20,
                    ),
                    entries(RUN, "Run dialog history", 18),
                    temp,
                    stay(vec![(Why::Rights, 34)]),
                ],
                vec![program("Firefox", false)],
            )
        },
    }
}

/// Long names and every reason.
fn long(closed: bool) -> Looked {
    const LONG: &str = "Another Browser Extended Support Release - ";
    let program = OpenProgram::new;
    let open = if closed {
        vec![]
    } else {
        vec![
            program("Sample Browser Enterprise Long-Term Support", false),
            program("Sample Mail", true),
            program("Sample Player", false),
        ]
    };
    Looked::of(
        vec![
            item(
                "Sample Browser Enterprise Long-Term Support - Session",
                "Sample Browser Enterprise Long-Term Support",
                "Sample Browser Enterprise Long-Term Support session",
                5,
                1 << 20,
            ),
            item(
                &format!("{LONG}Saved Form Information"),
                "Another Browser Extended Support Release",
                "Another Browser Extended Support Release saved form entries",
                12,
                1 << 20,
            ),
            item(
                &format!("{LONG}Download History"),
                "Another Browser Extended Support Release",
                "Another Browser Extended Support Release download history",
                4,
                1 << 20,
            ),
            item(
                "Windows Explorer - Recent Documents",
                "",
                "Recent documents",
                90,
                1 << 20,
            ),
            item(TEMP, "", "", 199_894, (512 << 30) - (3 << 20)),
            entries("Windows - MUI Cache", "", 1_204),
            stay(vec![
                (Why::Unread, 12_000),
                (Why::Rights, 3_400),
                (Why::Cloud, 1_250),
                (Why::Recent, 640),
                (Why::ReadOnly, 12),
                (Why::OtherDrive, 1),
            ]),
        ],
        open,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stand-in isn't in a release build: its module is declared for tests and debug builds
    /// only, and refuses to be built in any other.
    #[test]
    fn the_stand_in_is_never_in_a_release_build() {
        const GATE: &str = "#[cfg(any(test, debug_assertions))]";
        let parent = include_str!("../clean.rs");
        let lines: Vec<&str> = parent.lines().map(str::trim).collect();
        let places: Vec<usize> = (0..lines.len())
            .filter(|&i| lines[i].ends_with("mod demo;"))
            .collect();
        assert_eq!(places.len(), 1, "declared once");
        assert_eq!(lines[places[0] - 1], GATE);
        // In two pieces, or this test would find itself.
        let guard = concat!(
            "#[cfg(not(any(test, debug_assertions)))]\n",
            "compile_error!("
        );
        assert!(
            include_str!("demo.rs").replace('\r', "").contains(guard),
            "the module builds in a release"
        );
    }

    #[test]
    fn every_state_has_its_own_name() {
        for (name, state) in State::ALL {
            assert_eq!(State::named(name), Some(state));
        }
        assert_eq!(State::named("another"), None);
    }

    /// Looking again is an order of its own and nothing else is ordered with it.
    #[test]
    fn looking_again_only_looks() {
        let mut d = Demo::new(State::Question);
        d.look(1, vec![]);
        let Some((1, News::Looked(first))) = d.news() else {
            panic!("no answer")
        };
        d.look(2, vec![]);
        let Some((2, News::Looked(second))) = d.news() else {
            panic!("no answer")
        };
        assert_ne!(first.all, second.all);
        assert_eq!(d.orders, [Order::Look, Order::Look]);
        assert!(d.news().is_none());
    }
}
