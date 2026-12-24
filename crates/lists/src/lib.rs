//! The lists of Options, and what they mean for a clean:
//!
//! - [`exclude`]: files, folders, kinds of files and registry entries that no clean touches;
//! - [`include`]: the person's own files and folders to clean, judged by [`places`] first;
//! - [`cookies`]: the sites whose cookies stay, and which sites a browser's files have cookies of
//!   ([`sqlite`] reads them);
//! - [`schedule`]: when Windows would start a clean, and the task that would do it.
//!
//! Nothing here changes anything, and nothing calls Windows: [`Lists::ready`] turns the lists into
//! what Analyze takes (`mcl_cleaners`).
//!
//! **What can't be read never makes a clean do more.** An entry a newer version wrote, or another
//! program broke, stays in the list as it came ([`Entry::Unknown`]). While one is among the
//! exclusions nothing is analyzed; among the kept cookies, every cookie stays; among the included
//! files, it adds nothing.

pub mod cookies;
pub mod exclude;
pub mod include;
pub mod paths;
pub mod places;
pub mod schedule;
pub mod sqlite;

use std::sync::Arc;

use mcl_cleaners::{Env, Item, KeepsFile, NotProtected, Person};
use serde_json::Value;

pub use cookies::Site;
pub use exclude::Exclusion;
pub use include::Inclusion;
pub use places::{Disk, Folders, Look, Places, Refused};

/// The most entries a list may have. A longer one isn't one Mister Cleaner wrote.
pub const MOST_ENTRIES: usize = 5_000;

/// An entry of a list as the settings have it.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry<T> {
    Known(T),
    /// Not understood: kept, and written back as it came.
    Unknown(Value),
    /// In place of a list: something else, or one that is too long. Written back as it came, and
    /// nothing is added beside it.
    NoList(Value),
}

/// What a list's entries can be read from and written to.
pub trait Kept: Sized + PartialEq {
    /// The entry in `value`; none when any part of it isn't understood.
    fn read(value: &Value) -> Option<Self>;
    fn write(&self) -> Value;
}

/// One list.
#[derive(Clone, Debug, PartialEq)]
pub struct List<T>(pub Vec<Entry<T>>);

impl<T> Default for List<T> {
    fn default() -> List<T> {
        List(Vec::new())
    }
}

impl<T: Kept> List<T> {
    /// As the settings have it. Something else than a list, or one that is too long, is one entry
    /// that isn't understood.
    pub fn read(value: &Value) -> List<T> {
        match value {
            Value::Null => List::default(),
            Value::Array(all) if all.len() <= MOST_ENTRIES => List(
                all.iter()
                    .map(|v| T::read(v).map_or_else(|| Entry::Unknown(v.clone()), Entry::Known))
                    .collect(),
            ),
            other => List(vec![Entry::NoList(other.clone())]),
        }
    }

    pub fn write(&self) -> Value {
        if let [Entry::NoList(v)] = &self.0[..] {
            return v.clone();
        }
        let all = self.0.iter().map(|e| match e {
            Entry::Known(t) => t.write(),
            Entry::Unknown(v) | Entry::NoList(v) => v.clone(),
        });
        Value::Array(all.collect())
    }

    /// The entries that are understood.
    pub fn known(&self) -> impl Iterator<Item = &T> {
        self.0.iter().filter_map(|e| match e {
            Entry::Known(t) => Some(t),
            Entry::Unknown(_) | Entry::NoList(_) => None,
        })
    }

    pub fn has_unknown(&self) -> bool {
        self.0.iter().any(|e| !matches!(e, Entry::Known(_)))
    }

    /// Adds `entry`, or says why not.
    pub fn add(&mut self, entry: T) -> Result<(), &'static str> {
        if self.0.iter().any(|e| matches!(e, Entry::NoList(_))) {
            return Err(
                "This list couldn't be read. Remove the line that says so to start a new one.",
            );
        }
        if self.known().any(|e| *e == entry) {
            return Err("This is on the list already.");
        }
        if self.0.len() >= MOST_ENTRIES {
            return Err("The list is full.");
        }
        self.0.push(Entry::Known(entry));
        Ok(())
    }

    /// Takes the entries at `places` out.
    pub fn remove(&mut self, places: &[usize]) {
        let mut n = 0;
        self.0.retain(|_| {
            n += 1;
            !places.contains(&(n - 1))
        });
    }
}

/// The three lists a clean goes by.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lists {
    pub exclude: List<Exclusion>,
    pub include: List<Inclusion>,
    pub cookies: List<Site>,
    /// The settings couldn't be read, or are an earlier copy's: something the person put on a list may
    /// be missing. Nothing is analyzed until they looked at the lists.
    pub unsure: bool,
}

/// The lists as Analyze takes them.
#[derive(Clone, Debug)]
pub struct Ready {
    /// The account's variables, with the ones that name the lists' paths.
    pub env: Env,
    /// What no item may touch.
    pub person: Person,
    /// An item for each file or folder to clean besides.
    pub include: Vec<Item>,
    /// The ones left out, each with its path and the reason.
    pub refused: Vec<(String, Refused)>,
    /// How many entries of Include aren't understood: they add nothing.
    pub include_unread: usize,
}

/// Why nothing is analyzed while an exclusion isn't understood.
pub const UNREAD_EXCLUSION: &str = "Options > Exclude has an entry this version can't read, so it \
    can't leave alone what the entry names. Look at the entry there, and remove it if you don't \
    need it.";

/// Why nothing is analyzed while the lists themselves may not be the person's newest.
pub const UNSURE: &str = "Your saved settings couldn't be read in full, so what you put on Options > \
    Exclude and Options > Cookies may be missing. Look at both lists, then press \"They are right\" \
    there.";

impl Lists {
    /// Whether they can be gone by: all that has to stay is known.
    pub fn check(&self) -> Result<(), NotProtected> {
        match (self.unsure, self.exclude.has_unknown()) {
            (true, _) => Err(NotProtected(UNSURE.to_owned())),
            (_, true) => Err(NotProtected(UNREAD_EXCLUSION.to_owned())),
            _ => Ok(()),
        }
    }

    /// The lists for the account of `env`, its folders in `places`. The included files and folders
    /// are looked at on the disk (`look`), each time: a folder can have become a link since it was
    /// put on the list.
    pub fn ready(
        &self,
        env: &Env,
        places: &Places,
        look: &dyn Look,
    ) -> Result<Ready, NotProtected> {
        self.check()?;
        let mut vars = Vars {
            env: env.clone(),
            next: 0,
        };
        let excludes = exclude::for_analyze(self.exclude.known(), &mut vars, look);
        let (mut include, mut refused) = (Vec::new(), Vec::new());
        for (n, entry) in self.include.known().enumerate() {
            match entry.judge(places, look) {
                Ok(()) => include.push(entry.item(n, &mut vars)),
                Err(why) => refused.push((entry.path().to_owned(), why)),
            }
        }
        let jar = cookies::Jar::new(&self.cookies);
        Ok(Ready {
            env: vars.env,
            person: Person {
                excludes,
                files: (!jar.is_empty()).then(|| Arc::new(jar) as Arc<dyn KeepsFile>),
            },
            include,
            refused,
            include_unread: self.include.0.len() - self.include.known().count(),
        })
    }
}

/// Variables that each stand for one path. A path of the person's never goes into a definition's
/// text, where `%` and `*` mean something: a variable's value is taken as it is.
pub(crate) struct Vars {
    env: Env,
    next: usize,
}

impl Vars {
    /// A new variable for `path`, as a definition names it.
    pub(crate) fn of(&mut self, path: &str) -> String {
        let name = format!("MclOwn{}", self.next);
        self.next += 1;
        self.env.set(&name, [path.to_owned()]);
        format!("%{name}%")
    }
}

#[cfg(test)]
mod tests;
