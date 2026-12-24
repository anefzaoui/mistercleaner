//! Switching a startup entry off and on as Windows' own Task Manager does it (#22): one record of
//! 12 bytes under `StartupApproved` is written, the entry itself isn't touched. This works out the
//! change and nothing else; the change engine previews it, makes it and undoes it. [`change`] is the
//! one place that says what a switch writes, for the account's entries and the computer's.
//!
//! Not here: Windows 7, which has no such record (System Configuration takes the entry out of its
//! place), and `RunOnce`, whose entries Windows removes once they ran.

use std::time::{Duration, SystemTime};

use mcl_changes::{Change, RegKey, RegRoot, RegValue};

use super::super::plain::plain;
use super::super::{Hive, Pc};
use super::exact::{self, Contents, Exact, Holds, records};
use super::{APPROVED, Entry, Place, held, is_off, listed};

/// Whose rights the change needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Whose {
    /// The account's own entry, with the account's own rights.
    Account,
    /// The whole computer's, with an administrator's.
    Computer,
}

/// Why an entry can't be switched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cant {
    /// Windows 7: there is no record to write.
    NoRecords,
    /// Which Windows this is couldn't be told: it may be Windows 7.
    Version,
    /// It runs once, and Windows removes it.
    RunsOnce,
    /// Its record couldn't be read: what it was before isn't known, so it couldn't be put back.
    Unknown,
    /// Its name can't be written back as Windows has it.
    Name,
    /// It is a file that Windows takes for another ([`Exact::misread`]).
    Misread,
    /// Another file's name differs from its own in letter case only: Windows has one record for both.
    Shared,
    /// What it starts couldn't be read whole: nobody could tell whether it is still the same.
    Unread,
    /// It is that way already.
    Already,
}

impl Cant {
    /// In plain words, for the page.
    pub fn why(self) -> &'static str {
        match self {
            Cant::NoRecords => {
                "Windows 7 keeps no record to switch an entry off. Use System Configuration."
            }
            Cant::Version => {
                "Mister Cleaner couldn't tell which Windows this is, so it switches nothing."
            }
            Cant::RunsOnce => "This entry runs once, then Windows removes it.",
            Cant::Unknown => "Windows' record of this entry couldn't be read, so it isn't changed.",
            Cant::Name => "This entry's name can't be written the way Windows has it.",
            Cant::Misread => {
                "Windows reads this file's name as another file's, so nothing is done to it."
            }
            Cant::Shared => {
                "Another file has this name in other letter case, and Windows switches both as one."
            }
            Cant::Unread => {
                "What it starts couldn't be read whole, so Mister Cleaner couldn't tell if it changed."
            }
            Cant::Already => "This entry is already switched that way.",
        }
    }
}

/// The change that switches the listed entry `e` on or off, and whose rights it needs; `windows`:
/// its version (6.1: Windows 7).
pub fn switch(
    e: &Entry,
    on: bool,
    now: SystemTime,
    windows: (u32, u32),
) -> Result<(Whose, Change), Cant> {
    // What System Configuration took out has nothing left in its place.
    let exact = e.exact.as_ref().ok_or(Cant::NoRecords)?;
    if windows < (6, 2) {
        return Err(Cant::NoRecords);
    }
    let change = change(exact, on, now)?;
    match e.on {
        None => return Err(Cant::Unknown),
        Some(is) if is == on => return Err(Cant::Already),
        Some(_) => {}
    }
    let whose = match records(exact.place) {
        Some((Hive::Account, _)) => Whose::Account,
        _ => Whose::Computer,
    };
    Ok((whose, change))
}

/// What switching `e` writes: its record, under the name Windows has. Whether the entry is that way
/// already, and what its record was, is for the caller to ask.
pub fn change(e: &Exact, on: bool, now: SystemTime) -> Result<Change, Cant> {
    let (hive, key) = records(e.place).ok_or(Cant::RunsOnce)?;
    if e.misread() {
        return Err(Cant::Misread);
    }
    let name = e.text().filter(|n| !n.is_empty()).ok_or(Cant::Name)?;
    if !e.alone {
        return Err(Cant::Shared);
    }
    let root = match hive {
        Hive::Account => RegRoot::CurrentUser,
        Hive::Machine | Hive::Machine32 => RegRoot::LocalMachine,
    };
    Ok(Change::SetValue {
        key: RegKey::new(root, &format!(r"{APPROVED}\{key}")),
        name,
        value: RegValue {
            kind: RegValue::BINARY,
            data: bytes(on, now).to_vec(),
        },
    })
}

/// A record as Task Manager writes it: `02` and eleven zeros for on; `03 00 00 00` and the time of
/// the switch (a FILETIME) for off.
fn bytes(on: bool, now: SystemTime) -> [u8; 12] {
    let mut b = [0; 12];
    if on {
        b[0] = 2;
        return b;
    }
    b[0] = 3;
    // A FILETIME counts tenths of a microsecond from the year 1601.
    const FROM_1601: Duration = Duration::from_secs(11_644_473_600);
    let since = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        + FROM_1601;
    let ticks = u64::try_from(since.as_nanos() / 100).unwrap_or(u64::MAX);
    b[4..].copy_from_slice(&ticks.to_le_bytes());
    b
}

/// An entry at one moment, to tell later whether it is still the one a person said yes to: its
/// place, its name, and every byte of its value or its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    exact: Exact,
    file: Option<Vec<u8>>,
    pub on: Option<bool>,
    /// Its name on the page.
    pub name: String,
    /// Where it starts from and what it starts.
    pub about: String,
}

/// What a record belongs to now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Now {
    /// Surely nothing that starts.
    Gone,
    /// It can't be told, or not whole: never taken for the same as anything.
    Unread,
    There(Box<Seen>),
}

impl Now {
    /// Whether it is surely the same entry as `other`, switched on or off alike.
    pub fn same(&self, other: &Now) -> bool {
        match (self, other) {
            (Now::Gone, Now::Gone) => true,
            (Now::There(a), Now::There(b)) => a.exact == b.exact && a.file == b.file,
            _ => false,
        }
    }

    /// Whether it is the entry of the list, whose file wasn't opened then.
    pub fn is(&self, e: &Entry) -> bool {
        matches!(self, Now::There(s) if e.exact.as_ref() == Some(&s.exact))
    }

    pub fn on(&self) -> Option<bool> {
        match self {
            Now::There(s) => s.on,
            _ => None,
        }
    }
}

/// Whether `change` switches an entry on or off; none for another kind of change.
pub fn wants(change: &Change) -> Option<bool> {
    match change {
        Change::SetValue { value, .. } => Some(!is_off(&value.data)),
        _ => None,
    }
}

/// The entry whose record `change` writes, as Windows has it now.
pub fn look(pc: &dyn Pc, change: &Change) -> Now {
    let Change::SetValue { key, name, .. } = change else {
        return Now::Unread;
    };
    let all = [
        Place::AccountRun,
        Place::AccountFolder,
        Place::MachineRun,
        Place::MachineRun32,
        Place::EveryonesFolder,
    ];
    let root = |hive| match hive {
        Hive::Account => RegRoot::CurrentUser,
        Hive::Machine | Hive::Machine32 => RegRoot::LocalMachine,
    };
    let of = |p: &Place| {
        records(*p).is_some_and(|(hive, sub)| {
            *key == RegKey::new(root(hive), &format!(r"{APPROVED}\{sub}"))
        })
    };
    let Some(Ok(held)) = all.into_iter().find(of).map(|p| held(pc, p)) else {
        return Now::Unread;
    };
    let name: Vec<u16> = name.encode_utf16().collect();
    let mut found = held
        .entries
        .iter()
        .filter(|e| pc.order(&e.name, &name).is_eq());
    let exact = match (found.next(), found.next()) {
        (Some(e), None) if e.alone && !e.misread() => e,
        (None, _) if !held.cut => return Now::Gone,
        _ => return Now::Unread,
    };
    let file = match (&exact.holds, exact::contents(pc, exact)) {
        (Holds::Value(super::Stored::TooLong), _) => return Now::Unread,
        (Holds::Value(_), _) => None,
        (Holds::File(_), Contents::Whole(bytes)) => Some(bytes),
        (Holds::File(_), _) => return Now::Unread,
    };
    // A value that starts nothing.
    let Some(e) = listed(pc, exact) else {
        return Now::Gone;
    };
    Now::There(Box::new(Seen {
        about: about(pc, &e, file.as_deref()),
        exact: exact.clone(),
        file,
        on: e.on,
        name: e.name,
    }))
}

/// Where an entry starts from and what it starts: two entries may have one name, and a name says
/// what its program wants it to.
fn about(pc: &dyn Pc, e: &Entry, file: Option<&[u8]>) -> String {
    let link = file
        .and_then(|b| super::lnk::parse(b, &|t| pc.ansi(t)))
        .and_then(|l| Some(format!("{} {}", l.target?, l.arguments)));
    let command = match link {
        Some(to) => format!("{}, which starts {}", e.command, plain(&to)),
        None => e.command.clone(),
    };
    said_about(e.place, &command)
}

/// The place and the command, short enough to leave the rest of the question in sight.
pub fn said_about(place: Place, command: &str) -> String {
    const MOST: usize = 500;
    let mut shown: String = command.chars().take(MOST).collect();
    if shown.len() < command.len() {
        shown.push('…');
    }
    format!("{} ({}): {shown}", place.means(), place.label())
}

#[cfg(test)]
mod tests;
