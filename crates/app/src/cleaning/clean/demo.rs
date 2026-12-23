//! The stand-in for the engine: made-up files, nothing of this PC is read, changed or asked. For
//! tests and debug builds only; `MCL_CLEAN_DEMO=<state>` picks what it answers.

// Whoever takes this module into a release build gets no build.
#[cfg(not(any(test, debug_assertions)))]
compile_error!("the stand-in for the clean engine must not be in a release build");

use std::collections::VecDeque;

use super::{
    Cleaner, Day, Deleted, Fate, File, Kept, Moment, News, Past, PastState, Progress, PutBack,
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
    /// An undo that finds what an earlier one left half done.
    Cut,
}

impl State {
    pub const ALL: [(&'static str, State); 7] = [
        ("past", State::Past),
        ("past-selected", State::Selected),
        ("files", State::Files),
        ("delete-kept", State::DeleteKept),
        ("putting-back", State::PuttingBack),
        ("put-back", State::PutBack),
        ("cut", State::Cut),
    ];

    fn named(name: &str) -> Option<State> {
        let found = State::ALL.iter().find(|(n, _)| *n == name.trim());
        found.map(|(_, s)| *s)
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
    Anyway(Vec<u64>),
    Delete(Vec<u64>),
    Past,
    Files(u64),
}

pub struct Demo {
    pub state: State,
    news: VecDeque<News>,
    pub orders: Vec<Order>,
    progress: Option<Progress>,
    past: Vec<Past>,
}

impl Demo {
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
        };
        let kept = PastState::Kept(Day { month: 12, day: 28 });
        let past = vec![
            past(5, at(12, 21, 21, 40), 212, 96 << 20, kept),
            past(
                4,
                at(12, 20, 18, 3),
                1_120,
                640 << 20,
                PastState::PartlyUndone {
                    files: 12,
                    bytes: 7 << 20,
                },
            ),
            past(3, at(12, 15, 9, 10), 88, 14 << 20, PastState::Over),
            past(
                2,
                at(12, 12, 11, 30),
                2_004,
                5_330 << 20,
                PastState::Deleted,
            ),
            past(1, at(12, 2, 8, 15), 37, 3 << 20, PastState::Undone),
        ];
        Demo {
            state,
            news: VecDeque::new(),
            orders: Vec::new(),
            progress: None,
            past,
        }
    }
}

impl Cleaner for Demo {
    fn undo(&mut self, cleans: Vec<u64>) {
        if self.state == State::PuttingBack {
            self.progress = Some(Progress { done: 127, of: 212 });
            self.orders.push(Order::Undo(cleans));
            return;
        }
        let mut back = PutBack::default();
        for p in self.past.iter_mut().filter(|p| cleans.contains(&p.clean)) {
            let (held, _) = super::words::held(p);
            if self.state == State::PutBack {
                back.files += held - 12;
                back.left = vec![(Kept::Newer, 11), (Kept::Later, 1)];
                p.state = PastState::PartlyUndone {
                    files: 12,
                    bytes: 7 << 20,
                };
            } else if self.state == State::Cut {
                back.files += held - 1;
                back.left = vec![(Kept::Cut, 1)];
                back.cut.push(p.clean);
                p.state = PastState::PartlyUndone {
                    files: 1,
                    bytes: 2 << 20,
                };
            } else {
                back.files += held;
                p.state = PastState::Undone;
            }
        }
        self.orders.push(Order::Undo(cleans));
        self.news.push_back(News::PutBack(back));
    }

    fn put_back_anyway(&mut self, cleans: Vec<u64>) {
        let mut back = PutBack::default();
        for p in self.past.iter_mut().filter(|p| cleans.contains(&p.clean)) {
            back.files += super::words::held(p).0;
            p.state = PastState::Undone;
        }
        self.orders.push(Order::Anyway(cleans));
        self.news.push_back(News::PutBack(back));
    }

    fn delete_for_good(&mut self, cleans: Vec<u64>) {
        let mut gone = Deleted::default();
        for p in self.past.iter_mut().filter(|p| cleans.contains(&p.clean)) {
            let (files, bytes) = super::words::held(p);
            gone.files += files;
            gone.bytes += bytes;
            p.state = PastState::Deleted;
        }
        self.orders.push(Order::Delete(cleans));
        self.news.push_back(News::Deleted(gone));
    }

    fn ask_past(&mut self) {
        self.orders.push(Order::Past);
        self.news.push_back(News::Past(self.past.clone()));
    }

    fn ask_files(&mut self, clean: u64) {
        self.orders.push(Order::Files(clean));
        let went = match self.past.iter().find(|p| p.clean == clean).map(|p| p.state) {
            Some(PastState::Deleted) => Fate::Deleted,
            Some(PastState::Undone) => Fate::Back,
            _ => Fate::Kept,
        };
        let temp = r"C:\Users\someone\AppData\Local\Temp";
        let file = |name: &str, bytes| File {
            path: format!(r"{temp}\{name}"),
            bytes,
            fate: went,
        };
        self.news.push_back(News::Files(vec![
            file("setup-7f31.tmp", 61 << 20),
            file("report draft.docx.tmp", 34 << 20),
            file(r"viewer\page-1.png", 214_016),
        ]));
    }

    fn progress(&self) -> Option<Progress> {
        self.progress.clone()
    }

    fn news(&mut self) -> Option<News> {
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
