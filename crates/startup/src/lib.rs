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
            icon: None,
            package: None,
            publisher: None,
            rule,
        }
    }

    /// Whether `other` starts the same: what is known of its files holds for it.
    pub fn same_files(&self, other: &Row) -> bool {
        (&self.runs, &self.icon, &self.package, self.rule)
            == (&other.runs, &other.icon, &other.package, other.rule)
    }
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
