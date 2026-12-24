//! Several programs, one after another (#21): the order of the steps, nothing else. It starts
//! nothing: it says what to ask, and is told what happened.
//!
//! - Each program has its own question, right before its own uninstaller. An answer is good for the
//!   question it was given to ([`Ticket`]) and for no other.
//! - One uninstaller is open at a time. The next question comes once it has ended.
//! - Stop ends the row and never an uninstaller that is open.
//! - A restart is waited for: nothing goes on by itself behind it, or after it.

/// What the end of an uninstaller says of a restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Restart {
    No,
    /// It can't finish without one.
    Needed,
    /// Windows is restarting now.
    Begins,
}

/// What Windows' own installer says as it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Nothing,
    Cancelled,
    /// Another installation is running.
    Busy,
    Restart(Restart),
}

/// The meaning of an exit code. Only Windows' own installer keeps to these; another uninstaller's
/// number says nothing.
pub fn said(code: Option<u32>, windows_installer: bool) -> Said {
    match code {
        Some(1602) if windows_installer => Said::Cancelled,
        Some(1618) if windows_installer => Said::Busy,
        Some(1641) if windows_installer => Said::Restart(Restart::Begins),
        Some(3010) if windows_installer => Said::Restart(Restart::Needed),
        _ => Said::Nothing,
    }
}

/// Whether an uninstaller left files for Windows to take away at the next start: more of
/// `PendingFileRenameOperations` than there was before it. How a program says so that has no code for
/// it.
pub fn left_for_restart(before: &[String], after: &[String]) -> bool {
    after.iter().any(|a| !a.is_empty() && !before.contains(a))
}

/// What became of one program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Not asked about yet.
    Waiting,
    /// Its uninstaller is open, or was closed and may still be at work.
    Running,
    /// It is gone from Windows' list.
    Gone { restart: bool },
    /// It is still in the list: cancelled, or it failed.
    Still { restart: bool },
    /// Whether it is still in the list couldn't be read.
    NotKnown,
    /// The person passed it over.
    Skipped,
    /// Nothing was started, and why.
    NotStarted(String),
    /// The row ended before it.
    NotReached,
}

impl Outcome {
    pub fn words(&self) -> String {
        let restart = " Windows has to restart to finish.";
        match self {
            Outcome::Waiting => "Waiting".into(),
            Outcome::Running => "Its uninstaller is open".into(),
            Outcome::Gone { restart: false } => "No longer in the list".into(),
            Outcome::Gone { restart: true } => format!("No longer in the list.{restart}"),
            Outcome::Still { restart: false } => "Still in the list".into(),
            Outcome::Still { restart: true } => format!("Still in the list.{restart}"),
            Outcome::NotKnown => "Whether it is still installed isn't known".into(),
            Outcome::Skipped => "Skipped".into(),
            Outcome::NotStarted(why) => format!("Not started. {why}"),
            Outcome::NotReached => "Not reached".into(),
        }
    }
}

/// One question's own number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket(usize);

/// What the page does next.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Ask about this program.
    Ask(Ticket),
    /// An uninstaller is open.
    Wait,
    /// The program before wants a restart: ask whether to go on without one, or to end here.
    AskRestart,
    Done,
}

/// The programs in the order they are asked about, by the ids the list has for them.
#[derive(Clone, Debug)]
pub struct Queue {
    rows: Vec<(String, Outcome)>,
    at: usize,
    stopped: bool,
    restart_asked: bool,
}

impl Queue {
    /// Each program once, in the order given.
    pub fn new(ids: impl IntoIterator<Item = String>) -> Queue {
        let mut rows: Vec<(String, Outcome)> = Vec::new();
        for id in ids {
            if !rows.iter().any(|(known, _)| *known == id) {
                rows.push((id, Outcome::Waiting));
            }
        }
        Queue {
            rows,
            at: 0,
            stopped: false,
            restart_asked: false,
        }
    }

    pub fn rows(&self) -> &[(String, Outcome)] {
        &self.rows
    }

    pub fn step(&self) -> Step {
        match self.rows.get(self.at) {
            Some((_, Outcome::Running)) => Step::Wait,
            _ if self.restart_asked => Step::AskRestart,
            Some(_) if !self.stopped => Step::Ask(Ticket(self.at)),
            _ => Step::Done,
        }
    }

    /// The program of a question that is open; none for an old one.
    fn asked(&self, ticket: Ticket) -> bool {
        self.step() == Step::Ask(ticket)
    }

    /// The person's yes: the program whose uninstaller may be started, once. None when this
    /// question is over.
    pub fn yes(&mut self, ticket: Ticket) -> Option<&str> {
        if !self.asked(ticket) {
            return None;
        }
        self.rows[self.at].1 = Outcome::Running;
        Some(&self.rows[self.at].0)
    }

    /// The person passes this program over.
    pub fn skip(&mut self, ticket: Ticket) {
        if self.asked(ticket) {
            self.over(Outcome::Skipped);
        }
    }

    /// Nothing was started after the yes.
    pub fn not_started(&mut self, why: &str) {
        if self.step() == Step::Wait {
            self.over(Outcome::NotStarted(why.to_owned()));
        }
    }

    /// The open uninstaller has ended and was looked after long enough. `listed`: whether the
    /// program is still in Windows' list; none when that couldn't be read.
    pub fn ended(&mut self, listed: Option<bool>, restart: Restart) {
        if self.step() != Step::Wait {
            return;
        }
        let needed = restart != Restart::No;
        self.over(match listed {
            Some(false) => Outcome::Gone { restart: needed },
            Some(true) => Outcome::Still { restart: needed },
            None => Outcome::NotKnown,
        });
        match restart {
            Restart::Begins => self.stop(),
            // With nothing behind it there is nothing to ask.
            Restart::Needed => self.restart_asked = !self.stopped && self.at < self.rows.len(),
            Restart::No => {}
        }
    }

    /// The person goes on without the restart.
    pub fn go_on(&mut self) {
        self.restart_asked = false;
    }

    /// No more questions. An uninstaller that is open stays open, and its end is still told.
    pub fn stop(&mut self) {
        self.stopped = true;
        self.restart_asked = false;
        for (_, outcome) in &mut self.rows {
            if *outcome == Outcome::Waiting {
                *outcome = Outcome::NotReached;
            }
        }
    }

    fn over(&mut self, outcome: Outcome) {
        self.rows[self.at].1 = outcome;
        self.at += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn three() -> Queue {
        Queue::new(["a", "b", "a", "c"].map(String::from))
    }

    fn ask(q: &Queue) -> Ticket {
        match q.step() {
            Step::Ask(ticket) => ticket,
            step => panic!("{step:?}"),
        }
    }

    fn outcomes(q: &Queue) -> Vec<Outcome> {
        q.rows().iter().map(|(_, o)| o.clone()).collect()
    }

    #[test]
    fn a_question_before_each_and_one_at_a_time() {
        let mut q = three();
        assert_eq!(q.rows().len(), 3, "a program is in it once");
        let first = ask(&q);
        assert_eq!(q.yes(first), Some("a"));
        assert_eq!(q.step(), Step::Wait);
        assert_eq!(q.yes(first), None, "a yes starts one thing, once");
        q.ended(Some(false), Restart::No);
        let second = ask(&q);
        assert_eq!(q.yes(first), None, "an old yes is none for the next");
        assert_eq!(ask(&q), second);
        q.skip(second);
        let third = ask(&q);
        assert_eq!(q.yes(third), Some("c"));
        q.ended(Some(true), Restart::No);
        assert_eq!(q.step(), Step::Done);
        let gone = Outcome::Gone { restart: false };
        let still = Outcome::Still { restart: false };
        assert_eq!(outcomes(&q), [gone, Outcome::Skipped, still]);
    }

    #[test]
    fn stop_asks_nothing_more_and_ends_no_uninstaller() {
        let mut q = three();
        let first = ask(&q);
        q.yes(first);
        q.stop();
        assert_eq!(q.step(), Step::Wait, "the open one stays");
        q.ended(None, Restart::Needed);
        assert_eq!(q.step(), Step::Done);
        let not = Outcome::NotReached;
        assert_eq!(outcomes(&q), [Outcome::NotKnown, not.clone(), not.clone()]);
        // While a question is open: its answer comes too late.
        let mut q = three();
        let first = ask(&q);
        q.stop();
        assert_eq!(q.yes(first), None);
        assert_eq!(outcomes(&q), [not.clone(), not.clone(), not]);
    }

    #[test]
    fn a_restart_is_asked_about_before_the_next() {
        let mut q = three();
        let first = ask(&q);
        q.yes(first);
        q.ended(Some(false), Restart::Needed);
        assert_eq!(q.step(), Step::AskRestart);
        q.go_on();
        let second = ask(&q);
        q.yes(second);
        q.ended(Some(false), Restart::Begins);
        assert_eq!(q.step(), Step::Done, "Windows is going down");
        let gone = Outcome::Gone { restart: true };
        assert_eq!(outcomes(&q), [gone.clone(), gone, Outcome::NotReached]);
        // After the last one there is nothing to go on with.
        let mut q = Queue::new(["a".to_owned()]);
        let only = ask(&q);
        q.yes(only);
        q.ended(Some(false), Restart::Needed);
        assert_eq!(q.step(), Step::Done);
    }

    #[test]
    fn what_didnt_start_is_told_and_the_next_is_asked() {
        let mut q = three();
        q.not_started("too early");
        q.ended(Some(false), Restart::No);
        assert_eq!(
            outcomes(&q),
            [Outcome::Waiting, Outcome::Waiting, Outcome::Waiting]
        );
        let first = ask(&q);
        q.yes(first);
        q.not_started("Its uninstaller is gone.");
        assert_eq!(
            q.rows()[0].1.words(),
            "Not started. Its uninstaller is gone."
        );
        assert_ne!(ask(&q), first);
        assert_eq!(Queue::new([]).step(), Step::Done);
    }

    #[test]
    fn only_windows_installers_numbers_mean_something() {
        assert_eq!(said(Some(3010), true), Said::Restart(Restart::Needed));
        assert_eq!(said(Some(1641), true), Said::Restart(Restart::Begins));
        assert_eq!(said(Some(1602), true), Said::Cancelled);
        assert_eq!(said(Some(1618), true), Said::Busy);
        assert_eq!(said(Some(0), true), Said::Nothing);
        assert_eq!(said(Some(3010), false), Said::Nothing);
        assert_eq!(said(None, true), Said::Nothing);
        let s = |l: &[&str]| l.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert!(!left_for_restart(&s(&["a", ""]), &s(&["a", "", ""])));
        assert!(!left_for_restart(&s(&["a"]), &[]));
        assert!(left_for_restart(&s(&["a"]), &s(&["a", "b"])));
    }
}
