//! From the question to the end of an uninstaller (#21): the order of the steps, over a made-up PC
//! in tests. Only [`Question::yes`] gives what [`go`] takes, and that is the program and the
//! command the question showed: nothing starts without it, and nothing else than that.
//!
//! An uninstaller that has closed says nothing certain: many copy themselves elsewhere, start the
//! copy and close at once. So the program's entry alone decides what is said, and one that is
//! still there is looked at for a while longer.

use std::time::Duration;

use super::super::Pc;
use super::Program;
use super::start::{Cant, Here, Start, again, is_listed};

/// How often, and how long, an entry is looked at after its uninstaller has closed: ten minutes.
const PAUSE: Duration = Duration::from_secs(2);
const LOOKS: usize = 300;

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

/// An uninstaller that was started.
pub trait Open {
    /// Waits until it has closed, and gives its code; none when Windows can't follow it.
    fn closed(&mut self) -> Option<u32>;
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
    let code = open.closed();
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
