//! Tools > Startup's other lists (#22): scheduled tasks ([`tasks`]), Windows services
//! ([`services`]) and right-click entries ([`menus`]). No call to Windows, and nothing here changes
//! one: the app asks (`win32/startup_tabs.rs`) and hands the answers over as they came; what they
//! mean is worked out here, so a test gives made-up answers.
//!
//! - Nothing is left out in silence: what couldn't be read is a row that says so, or is named in
//!   [`Listed::unread`].
//! - Windows' own entries are hidden behind a tick, so an entry counts as Windows' own only when
//!   everything known of it says so ([`own`]). Any doubt shows it.
//!
//! The entries are written by any program: no text in them is trusted.

use std::collections::{HashMap, HashSet};

pub mod classes;
pub mod menus;
pub mod names;
pub mod own;
pub mod services;
pub mod tasks;

/// What an entry starts, as it is written there. Its file is looked for by the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Runs {
    /// A command line.
    Command(String),
    /// A program and what it is given, each apart.
    Program { path: String, arguments: String },
    /// A library that Windows loads.
    Library(String),
    /// A file inside a package's folder.
    InPackage { folder: String, file: String },
    /// No file is known, and why.
    Nothing(&'static str),
}

impl Runs {
    /// As the File column shows it before the file was looked for.
    pub fn text(&self) -> String {
        match self {
            Runs::Command(s) | Runs::Library(s) => s.clone(),
            Runs::Program { path, arguments } if arguments.trim().is_empty() => path.clone(),
            Runs::Program { path, arguments } => format!("{path} {arguments}"),
            Runs::InPackage { folder, file } => format!(r"{folder}\{file}"),
            Runs::Nothing(_) => String::new(),
        }
    }
}

/// What has to be so for an entry to be Windows' own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// A task: where it stands in Task Scheduler's library, and every file it starts.
    Task { in_windows_folder: bool },
    /// A service: Microsoft's, wherever its file is.
    Service,
    /// A right-click entry: Microsoft's, in the Windows folder.
    Menu,
}

/// One line of a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Stays with the entry from one reading to the next.
    pub id: String,
    pub name: String,
    /// Whether it is switched on; none when that isn't known.
    pub on: Option<bool>,
    /// What starts it, in words; for a right-click entry, what is right-clicked.
    pub starts: String,
    /// Whether it runs now (services).
    pub running: Option<bool>,
    /// What more there is to say of it, in whole sentences.
    pub notes: Vec<String>,
    /// All it starts, in order. Never empty.
    pub runs: Vec<Runs>,
    /// What it hands to what it starts, beside a command line's own arguments: a task's data and
    /// working folder, a service's parameters. None when that couldn't be read.
    pub given: Option<Vec<String>>,
    /// The icon it names itself (`file,index`).
    pub icon: Option<String>,
    /// The full name of the package it came with.
    pub package: Option<String>,
    /// Whose it is, when Windows says so without a file: a package's publisher.
    pub publisher: Option<String>,
    pub rule: Rule,
}

impl Row {
    fn new(id: String, name: String, rule: Rule) -> Row {
        Row {
            id,
            name,
            on: Some(true),
            starts: String::new(),
            running: None,
            notes: Vec::new(),
            runs: vec![Runs::Nothing("names no file")],
            given: Some(Vec::new()),
            icon: None,
            package: None,
            publisher: None,
            rule,
        }
    }

    /// Whether `other` starts the same: what is known of its files holds for it.
    pub fn same_files(&self, other: &Row) -> bool {
        (
            &self.runs,
            &self.given,
            &self.icon,
            &self.package,
            self.rule,
        ) == (
            &other.runs,
            &other.given,
            &other.icon,
            &other.package,
            other.rule,
        )
    }
}

/// The order in which a reading looks at the files of `rows`, by their places: first what isn't
/// `known` from an earlier reading. `stuck` holds how often a reading was left behind at an entry:
/// once may only have been a slow moment, so that one comes right after; more often, or for one
/// that is known, it comes last. So on a slow PC each reading goes on where the one before ended.
pub fn order(rows: &[Row], known: &HashSet<String>, stuck: &HashMap<String, u32>) -> Vec<usize> {
    let turn = |row: &Row| {
        let known = known.contains(&row.id);
        match stuck.get(&row.id).copied().unwrap_or(0) {
            0 if known => 2,
            n @ (0 | 1) if !known => n,
            n => n.saturating_add(2),
        }
    };
    let mut out: Vec<usize> = (0..rows.len()).collect();
    out.sort_by_key(|i| turn(&rows[*i]));
    out
}

/// A list, and what is missing from it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Listed {
    pub rows: Vec<Row>,
    /// The places that couldn't be read, by name.
    pub unread: Vec<String>,
    /// There are more than are read.
    pub cut: bool,
    /// What else is to be said of the whole list, in whole sentences.
    pub notes: Vec<String>,
}

impl Listed {
    /// In the order shown at first, and each id once: two entries may have the same name and place.
    fn finish(mut self) -> Listed {
        self.rows
            .sort_by_cached_key(|r| (r.name.to_lowercase(), r.id.clone()));
        let mut seen = std::collections::HashMap::<String, usize>::new();
        for row in &mut self.rows {
            let n = seen.entry(row.id.clone()).or_default();
            *n += 1;
            if *n > 1 {
                row.id = format!("{}\n{n}", row.id);
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each reading that is left behind at one file brings the next ones further.
    #[test]
    fn a_reading_goes_on_where_the_one_before_ended() {
        let rows: Vec<Row> = ["a", "b", "c", "d"]
            .iter()
            .map(|n| Row::new(n.to_string(), n.to_string(), Rule::Menu))
            .collect();
        let next = |known: &[&str], stuck: &[(&str, u32)]| {
            let known = known.iter().map(|s| s.to_string()).collect();
            let stuck = stuck.iter().map(|(s, n)| (s.to_string(), *n)).collect();
            order(&rows, &known, &stuck)
        };
        assert_eq!(next(&[], &[]), [0, 1, 2, 3]);
        assert_eq!(next(&["a"], &[("b", 1)]), [2, 3, 1, 0]);
        // One that is always in the way doesn't keep the others from being looked at again.
        assert_eq!(next(&["a"], &[("b", 2)]), [2, 3, 0, 1]);
        assert_eq!(next(&["a", "b", "c", "d"], &[("a", 1)]), [1, 2, 3, 0]);
    }
}
