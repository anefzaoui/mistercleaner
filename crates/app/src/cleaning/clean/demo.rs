//! The stand-in for the engine: made-up files, nothing of this PC is read, changed or asked. For
//! tests and debug builds only; `MCL_CLEAN_DEMO=<state>` picks what it answers.

// Whoever takes this module into a release build gets no build.
#[cfg(not(any(test, debug_assertions)))]
compile_error!("the stand-in for the clean engine must not be in a release build");

use std::collections::VecDeque;

use super::{
    Cleaner, CutFile, Day, Deleted, Failed, Fate, File, Held, Kept, Moment, News, NotDeleted, Past,
    PastState, Progress, PutBack,
};

/// The states it can be asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// The earlier cleans.
    #[default]
    Past,
    /// One of them selected, with what can be done with it.
    Selected,
    /// The files of one.
    Files,
    /// The question before kept files are deleted for good.
    DeleteKept,
    /// Files being put back.
    PuttingBack,
    /// An undo that left files kept.
    PutBack,
    /// An undo that finds a file that an earlier one was cut off in.
    Cut,
    /// The same, with seven of them.
    CutMany,
    /// An undo that can't be started.
    Failed,
    /// An undo that ends early.
    Unfinished,
    /// After an undo or a deletion the list can't be read, until it is asked for again.
    Unread,
    /// A deletion for good that leaves two files.
    DeletePartly,
    /// A clean of registry entries only, selected.
    PastRegistry,
    /// An undo that meets each thing that stands in its way for longer: a kept copy that is gone, one
    /// nobody knows about, one Windows doesn't allow, and another account's.
    UndoRefused,
    /// A deletion of files and registry entries, with a file nobody knows about.
    DeleteUnsure,
}

impl State {
    pub const ALL: [(&'static str, State); 15] = [
        ("past", State::Past),
        ("past-selected", State::Selected),
        ("files", State::Files),
        ("delete-kept", State::DeleteKept),
        ("delete-partly", State::DeletePartly),
        ("putting-back", State::PuttingBack),
        ("put-back", State::PutBack),
        ("cut", State::Cut),
        ("cut-many", State::CutMany),
        ("undo-failed", State::Failed),
        ("undo-unfinished", State::Unfinished),
        ("list-unread", State::Unread),
        ("past-registry", State::PastRegistry),
        ("undo-refused", State::UndoRefused),
        ("delete-unsure", State::DeleteUnsure),
    ];

    fn named(name: &str) -> Option<State> {
        let found = State::ALL.iter().find(|(n, _)| *n == name.trim());
        found.map(|(_, s)| *s)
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
    Undo(Vec<u64>),
    /// These files, by their own numbers.
    Anyway(Vec<u64>),
    Delete(Vec<u64>),
    Past,
    Files(u64),
}

pub struct Demo {
    pub state: State,
    news: VecDeque<(u64, News)>,
    /// Answers wait until a test lets them through, in the order it likes.
    pub late: bool,
    pub waiting: Vec<(u64, News)>,
    pub orders: Vec<Order>,
    progress: Option<Progress>,
    past: Vec<Past>,
}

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
        Demo {
            state,
            news: VecDeque::new(),
            late: false,
            waiting: Vec::new(),
            orders: Vec::new(),
            progress: None,
            past,
        }
    }

    fn tell(&mut self, order: u64, news: News) {
        if self.late {
            self.waiting.push((order, news));
        } else {
            self.news.push_back((order, news));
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
    fn undo(&mut self, order: u64, cleans: Vec<u64>) {
        self.orders.push(Order::Undo(cleans.clone()));
        if self.state == State::PuttingBack {
            // The engine counts each clean from 0: the first is through, the second under way.
            let of = |p: &Past| {
                let h = super::words::held(p);
                h.files + h.folders + h.registry
            };
            let past = self.past.iter();
            let sizes: Vec<u64> = past.filter(|p| cleans.contains(&p.clean)).map(of).collect();
            let (before, done, of) = match sizes[..] {
                [] => (0, 0, 0),
                [one] => (0, 127, one),
                [first, second, ..] => (first, 40, second),
            };
            let now = Progress { done, of };
            self.progress = Some(now.within(before, sizes.iter().sum()));
            return;
        }
        if self.state == State::Failed {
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
            back.registry += held.registry;
            back.folders += held.folders;
            back.cut.extend(cut(p.clean, half));
            let kept = if stay == 0 { 0 } else { 7 << 20 };
            p.state = after_undo(p, files(stay, kept));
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
            if after && self.state == State::Unread {
                News::Failed(Failed::InUse)
            } else {
                News::Past(self.past.clone())
            },
        );
    }

    fn ask_files(&mut self, order: u64, clean: u64) {
        self.orders.push(Order::Files(clean));
        let went = match self.past.iter().find(|p| p.clean == clean).map(|p| p.state) {
            Some(PastState::Deleted) => Fate::Deleted,
            Some(PastState::Undone) => Fate::Back,
            Some(PastState::PartlyDeleted { stuck, .. }) if stuck.any() => Fate::Stuck,
            _ => Fate::Kept,
        };
        let temp = r"C:\Users\someone\AppData\Local\Temp";
        let file = |name: &str, bytes| File {
            path: format!(r"{temp}\clean-{clean}\{name}"),
            registry: false,
            bytes,
            fate: went,
        };
        let key = |name: &str| File {
            path: format!(r"HKEY_CURRENT_USER\Software\Example\{name}"),
            registry: true,
            bytes: 0,
            fate: went,
        };
        let of = self.past.iter().find(|p| p.clean == clean);
        let all = match of {
            Some(p) if p.files == 0 => vec![key("Recent"), key("Last search")],
            _ => vec![
                file("setup-7f31.tmp", 61 << 20),
                file("report draft.docx.tmp", 34 << 20),
                file(r"viewer\page-1.png", 214_016),
            ],
        };
        self.tell(order, News::Files(all));
    }

    fn progress(&self) -> Option<Progress> {
        self.progress.clone()
    }

    fn news(&mut self) -> Option<(u64, News)> {
        self.news.pop_front()
    }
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
}
