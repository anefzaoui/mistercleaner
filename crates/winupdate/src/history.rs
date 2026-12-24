//! What Windows Update did on this PC before, from its own history.

use crate::codes;
use crate::update::Class;

/// What was done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Did {
    #[default]
    Install,
    Remove,
    Other,
}

impl Did {
    /// `UpdateOperation`'s number.
    pub fn from_number(n: i32) -> Did {
        match n {
            1 => Did::Install,
            2 => Did::Remove,
            _ => Did::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Did::Install => "Installed",
            Did::Remove => "Removed",
            Did::Other => "Other",
        }
    }
}

/// How it ended, as Windows wrote it down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ended {
    NotStarted,
    Going,
    Well,
    /// It is done, but something went wrong on the way.
    WithErrors,
    Failed,
    Stopped,
    #[default]
    Unknown,
}

impl Ended {
    /// `OperationResultCode`'s number.
    pub fn from_number(n: i32) -> Ended {
        match n {
            0 => Ended::NotStarted,
            1 => Ended::Going,
            2 => Ended::Well,
            3 => Ended::WithErrors,
            4 => Ended::Failed,
            5 => Ended::Stopped,
            _ => Ended::Unknown,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Ended::NotStarted => "Not started",
            Ended::Going => "Not finished",
            Ended::Well => "Done",
            Ended::WithErrors => "Done, with errors",
            Ended::Failed => "Failed",
            Ended::Stopped => "Stopped",
            Ended::Unknown => "Not known",
        }
    }
}

/// One line of the history.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub title: String,
    pub did: Did,
    pub ended: Ended,
    /// Windows' code; 0 when it gave none.
    pub code: i32,
    /// When: seconds since 1970, and the day and time as this PC's clock shows them.
    pub when: Option<(i64, String)>,
    pub class: Class,
}

impl Entry {
    /// Whether the list draws it as something that went wrong.
    pub fn went_wrong(&self) -> bool {
        matches!(
            self.ended,
            Ended::Failed | Ended::WithErrors | Ended::Stopped
        )
    }

    /// The result in the list: "Failed (0x80070070)".
    pub fn result(&self) -> String {
        if self.went_wrong() && self.code != 0 {
            format!("{} ({})", self.ended.label(), codes::hex(self.code))
        } else {
            self.ended.label().to_owned()
        }
    }

    /// Why it went wrong, in words.
    pub fn why(&self) -> Option<String> {
        self.went_wrong().then(|| match self.code {
            0 => "Windows gives no reason.".to_owned(),
            code => codes::words(code),
        })
    }
}

/// The history as the page shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct History {
    /// The newest first, as Windows gives them.
    pub entries: Vec<Entry>,
    /// Entries that couldn't be read, or more than are taken.
    pub unread: usize,
}

impl History {
    pub fn failed(&self) -> usize {
        let failed = |e: &&Entry| e.ended == Ended::Failed;
        self.entries.iter().filter(failed).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(ended: i32, code: u32) -> Entry {
        Entry {
            ended: Ended::from_number(ended),
            code: code as i32,
            ..Entry::default()
        }
    }

    #[test]
    fn a_failure_says_its_code_and_why() {
        let e = entry(4, 0x8007_0070);
        assert_eq!(e.result(), "Failed (0x80070070)");
        assert_eq!(
            e.why().unwrap(),
            "There isn't enough room on Windows' drive. (0x80070070)"
        );
        assert_eq!(entry(4, 0).result(), "Failed");
        assert_eq!(entry(4, 0).why().unwrap(), "Windows gives no reason.");
        assert_eq!(
            entry(5, 0x8024_000B).why().unwrap(),
            "It was stopped. (0x8024000B)"
        );
    }

    /// A code beside a success (a restart that was needed) isn't shown as an error.
    #[test]
    fn a_success_has_no_code_and_no_reason() {
        let e = entry(2, 0x0024_0005);
        assert_eq!((e.result(), e.why()), ("Done".to_owned(), None));
    }

    #[test]
    fn a_number_windows_adds_later_isnt_called_a_success() {
        for n in [-1, 6, 99] {
            assert_eq!(Ended::from_number(n), Ended::Unknown);
        }
        assert_eq!(Did::from_number(3), Did::Other);
    }

    #[test]
    fn only_failures_are_counted() {
        let h = History {
            entries: vec![entry(2, 0), entry(4, 1), entry(5, 1), entry(4, 0)],
            unread: 0,
        };
        assert_eq!(h.failed(), 2);
    }
}
