//! One job with administrator rights, in a process of its own (`mistercleaner --admin-job <job>
//! ...`), for an app that has none: started through Windows' prompt, it does its one job from a
//! closed list and ends. This file says what can be asked, and how it is written.
//!
//! **It can't know who asks.** Any program of the account can start it with any words. So what is asked
//! is harmless whoever asks: a job of the list, and *which* of the entries that are there are meant,
//! each by its [`Fingerprint`]. Never a name, a path, a key or a value: the helper reads the entries
//! itself and takes those that fit. One that changed since the person saw it fits no more.

use std::ffi::{OsStr, OsString};

use sha2::{Digest, Sha256};

pub mod entries;

/// Whether this build has what is for tests only: debug and `dev` builds, never a plain release.
pub const FOR_TESTS: bool = cfg!(any(debug_assertions, feature = "dev"));

/// The first word of its command line. With it the program is never the app, whatever follows.
pub const SWITCH: &str = "--admin-job";

/// The jobs' names on the command line.
const ON: &str = "startup-on";
const OFF: &str = "startup-off";
const UNDO: &str = "startup-undo";
const LOOK: &str = "look";

/// The most entries one job takes: a line Windows' prompt passes on whole (about 2,000 characters).
pub const MOST_ENTRIES: usize = 25;

/// The number the app gives a job, 128 random bits: what the job is known by afterwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Number([u8; 16]);

impl Number {
    /// A number of these bits (random ones, for a job).
    pub fn of(bits: [u8; 16]) -> Number {
        Number(bits)
    }
}

/// What one entry is known by: everything it is made of, hashed ([`fingerprint`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fingerprint([u8; 32]);

/// A job of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    /// Switch entries of the whole computer that start with Windows on or off.
    Startup { on: bool, entries: Vec<Fingerprint> },
    /// Undo such a switch, by its number.
    StartupUndo { of: Number },
    /// Count the entries that fit, and change nothing (debug and `dev` builds only).
    Look { entries: Vec<Fingerprint> },
}

/// What is asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub number: Number,
    pub job: Job,
}

/// Why the words are no job. The whole line is refused then, never a part of it done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not one of the list (or one this build doesn't have).
    Job,
    /// The job's number, or the one to undo.
    Number,
    /// Not the number of entries said before them (a line cut on its way), none, or too many.
    Count,
    /// An entry that is no fingerprint.
    Entry,
    /// An entry named twice.
    Twice,
    /// Words after the job's last one.
    More,
}

/// How it ends, for the app that waits. Away from what Windows, Rust or a program that is ended may give:
/// 0, 1, 101, 259 and the 0xC… codes. Whoever ends the process chooses its code, so none of them is
/// proof of anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Code {
    /// The job ran to its end.
    Done = 40,
    /// The words are no job ([`Refused`]).
    Refused = 41,
    /// The process has no administrator rights.
    NoRights = 42,
    /// The job is of the list, but not possible here (this Windows, this version of the program).
    NotHere = 43,
    /// None of the entries fits any more.
    NothingFits = 44,
    /// What is there couldn't be read.
    Unread = 45,
    /// The helper itself failed.
    Failed = 46,
    /// Some of the entries fit, not all of them (the counting job).
    SomeFit = 47,
}

impl Code {
    const ALL: [Code; 8] = [
        Code::Done,
        Code::Refused,
        Code::NoRights,
        Code::NotHere,
        Code::NothingFits,
        Code::Unread,
        Code::Failed,
        Code::SomeFit,
    ];

    /// The code of a process that ended; None when it isn't one of ours.
    pub fn of(exit: u32) -> Option<Code> {
        Code::ALL.into_iter().find(|c| *c as u32 == exit)
    }
}

/// `words`, as they follow [`SWITCH`]: exactly a job, or nothing.
pub fn read(words: impl IntoIterator<Item = OsString>) -> Result<Asked, Refused> {
    read_as(words, FOR_TESTS)
}

/// [`read`], by a build that has the counting job (`for_tests`) or one that hasn't.
fn read_as(words: impl IntoIterator<Item = OsString>, for_tests: bool) -> Result<Asked, Refused> {
    let mut words = words.into_iter();
    let mut next = || words.next();
    let name = next().ok_or(Refused::Job)?;
    let name = name.to_str().ok_or(Refused::Job)?;
    let of_entries: fn(Vec<Fingerprint>) -> Job = match name {
        ON => |entries| Job::Startup { on: true, entries },
        OFF => |entries| Job::Startup { on: false, entries },
        LOOK if for_tests => |entries| Job::Look { entries },
        UNDO => {
            let number = read_number(next())?;
            let of = read_number(next())?;
            if of == number {
                return Err(Refused::Number);
            }
            return match next() {
                Some(_) => Err(Refused::More),
                None => Ok(Asked {
                    number,
                    job: Job::StartupUndo { of },
                }),
            };
        }
        _ => return Err(Refused::Job),
    };
    let number = read_number(next())?;
    let count = next().ok_or(Refused::Count)?;
    // As it is written, and no other way: "+1" and "01" are no numbers of ours.
    let count = (1..=MOST_ENTRIES)
        .find(|n| count == n.to_string().as_str())
        .ok_or(Refused::Count)?;
    let mut entries = Vec::with_capacity(count);
    for _ in 0..count {
        let word = next().ok_or(Refused::Count)?;
        let entry = Fingerprint(hex(&word).ok_or(Refused::Entry)?);
        if entries.contains(&entry) {
            return Err(Refused::Twice);
        }
        entries.push(entry);
    }
    if next().is_some() {
        return Err(Refused::More);
    }
    Ok(Asked {
        number,
        job: of_entries(entries),
    })
}

fn read_number(word: Option<OsString>) -> Result<Number, Refused> {
    word.and_then(|w| hex(&w))
        .map(Number)
        .ok_or(Refused::Number)
}

impl Asked {
    /// The words after [`SWITCH`] that [`read`] reads as this.
    pub fn words(&self) -> Vec<String> {
        let (name, entries) = match &self.job {
            Job::Startup { on: true, entries } => (ON, entries),
            Job::Startup { on: false, entries } => (OFF, entries),
            Job::Look { entries } => (LOOK, entries),
            Job::StartupUndo { of } => {
                return vec![UNDO.to_owned(), digits(&self.number.0), digits(&of.0)];
            }
        };
        let mut words = vec![
            name.to_owned(),
            digits(&self.number.0),
            entries.len().to_string(),
        ];
        words.extend(entries.iter().map(|e| digits(&e.0)));
        words
    }
}

/// Where an entry of the whole computer is. Its number is in the fingerprint: never changed, and
/// never given to another place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Place {
    /// The Run key.
    Run = 0,
    /// The Run key for 32-bit programs.
    Run32 = 1,
    /// The Startup folder for everyone.
    Folder = 2,
}

/// What an entry starts.
#[derive(Clone, Copy, Debug)]
pub enum Starts<'a> {
    /// A registry value: its type and every byte.
    Value { kind: u32, data: &'a [u8] },
    /// A file in a Startup folder: its content.
    File(&'a [u8]),
}

/// An entry of `place`, its `name` as Windows stores it, what it `starts`, and its on/off `record`
/// (type and bytes), if it has one.
pub fn fingerprint(
    place: Place,
    name: &[u16],
    starts: Starts<'_>,
    record: Option<(u32, &[u8])>,
) -> Fingerprint {
    let mut all = Sha256::new();
    // Each part with its length before it: none can run into the next. The first is this way of
    // hashing itself, so a later one never gives the same.
    let mut part = |bytes: &[u8]| {
        all.update((bytes.len() as u64).to_le_bytes());
        all.update(bytes);
    };
    part(b"Mister Cleaner startup entry 1");
    part(&[place as u8]);
    let name: Vec<u8> = name.iter().flat_map(|u| u.to_le_bytes()).collect();
    part(&name);
    match starts {
        Starts::Value { kind, data } => {
            part(b"value");
            part(&kind.to_le_bytes());
            part(data);
        }
        Starts::File(content) => {
            part(b"file");
            part(content);
        }
    }
    match record {
        Some((kind, data)) => {
            part(b"record");
            part(&kind.to_le_bytes());
            part(data);
        }
        None => part(b"no record"),
    }
    Fingerprint(all.finalize().into())
}

/// `bytes` as lower-case hex digits.
fn digits(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `N` bytes from their [`digits`], exactly as those are written.
fn hex<const N: usize>(word: &OsStr) -> Option<[u8; N]> {
    let word = word.to_str()?.as_bytes();
    if word.len() != 2 * N {
        return None;
    }
    let digit = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    let mut bytes = [0; N];
    for (byte, [high, low]) in bytes.iter_mut().zip(word.as_chunks().0) {
        *byte = digit(*high)? << 4 | digit(*low)?;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests;
