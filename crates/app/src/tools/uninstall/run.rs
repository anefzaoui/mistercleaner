//! From the question to the end of an uninstaller (#21): the order of the steps, over a made-up PC
//! in tests. Only [`Question::yes`] gives what [`go`] takes, and that is the program and the
//! command the question showed: nothing starts without it, and nothing else than that.
//!
//! An uninstaller that has closed says nothing certain: many copy themselves elsewhere, start the
//! copy and close at once. So the program's entry alone decides what is said, and one that is
//! still there is looked at for a while longer. It is looked at while the uninstaller is open too:
//! one that stays, without a window or hung, doesn't hide that its program is gone (#356).

use std::time::Duration;

use super::super::Pc;
use super::Program;
use super::start::{Cant, Here, Start, again, is_listed};

/// How often an entry is looked at, and how long after its uninstaller has closed: ten minutes.
const PAUSE: Duration = Duration::from_secs(2);
const LOOKS: usize = 300;
/// How many looks in a row an entry has to be away before it is told as gone while its uninstaller
/// is open: half a minute. One that is only written anew is back sooner.
const AWAY: usize = 15;

/// What the person is asked: a program, and what would be started for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Question {
    pub program: Program,
    pub start: Start,
}

impl Question {
    /// The person's yes to this question.
    pub fn yes(self) -> Yes {
        Yes(self)
    }
}

/// A question that was answered with yes, good for one start.
#[derive(Debug, PartialEq)]
pub struct Yes(Question);

impl Yes {
    /// Tests: whose uninstaller it starts.
    #[cfg(test)]
    pub fn program(&self) -> &Program {
        &self.0.program
    }
}

/// Why nothing was started after the yes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Not {
    /// This Mister Cleaner doesn't start uninstallers yet.
    Closed,
    /// Windows asked for permission and didn't get it: the answer was no, or there was none.
    Refused,
    Cant(Cant),
    /// Windows' error.
    Failed(u32),
}

/// What is told while it goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum News {
    Not(Not),
    /// It is open.
    Open,
    /// It is still open, and its program has been away from the list for a while.
    Gone,
    /// It has closed, or Windows can't follow it: which, says the code.
    Closed {
        /// Whether its program is still in the list; none when that couldn't be read.
        listed: Option<bool>,
        /// The code it closed with; none when it isn't known whether it has closed.
        code: Option<u32>,
    },
    /// Its program is still in the list.
    Looking,
}

/// How a started uninstaller stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    Open,
    /// It has closed, with this code.
    Closed(u32),
    /// Windows can't follow it.
    Unseen,
}

/// An uninstaller that was started.
pub trait Open {
    /// Waits until it has closed, but no longer than `most`.
    fn wait(&mut self, most: Duration) -> Stands;
}

/// Who starts uninstallers: Windows, or a stand-in.
pub trait Starter {
    fn start(&self, what: &Start) -> Result<Box<dyn Open>, Not>;
}

/// Starts what was answered with yes, once, and tells how it goes; `tell` says `false` once nobody
/// listens. `rest` waits between two looks at the entry.
pub fn go(
    yes: Yes,
    here: Here,
    pc: &dyn Pc,
    starter: &dyn Starter,
    rest: &dyn Fn(Duration),
    tell: &dyn Fn(News) -> bool,
) {
    let Question { program, start } = yes.0;
    let now = again(&program, &start, here, pc).map_err(Not::Cant);
    let mut open = match now.and_then(|now| starter.start(&now)) {
        Ok(open) => open,
        Err(why) => {
            tell(News::Not(why));
            return;
        }
    };
    tell(News::Open);
    let mut away = 0;
    let code = loop {
        match open.wait(PAUSE) {
            Stands::Open => {}
            Stands::Closed(code) => break Some(code),
            Stands::Unseen => break None,
        }
        let heard = match is_listed(&program, pc) {
            Some(false) => {
                away += 1;
                away != AWAY || tell(News::Gone)
            }
            // It is back: a new version, or the same one after all.
            Some(true) => {
                let told = away >= AWAY;
                away = 0;
                !told || tell(News::Open)
            }
            // Not known: what was told stays, and what wasn't yet is counted anew.
            None => {
                if away < AWAY {
                    away = 0;
                }
                true
            }
        };
        if !heard {
            return;
        }
    };
    let mut listed = is_listed(&program, pc);
    let mut heard = tell(News::Closed { listed, code });
    for _ in 0..LOOKS {
        if listed == Some(false) || !heard {
            return;
        }
        rest(PAUSE);
        let now = is_listed(&program, pc);
        heard = if now == listed {
            tell(News::Looking)
        } else {
            tell(News::Closed { listed: now, code })
        };
        listed = now;
    }
}

#[cfg(test)]
mod tests;
