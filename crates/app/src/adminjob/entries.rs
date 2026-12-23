//! Which entries a job means: those of the whole computer that start with Windows and are, this
//! moment, exactly what the person saw (`adminjob.rs`'s fingerprints). Both sides use this: the app
//! for what it asks, the helper for what it finds.

use super::{Fingerprint, Place as Numbered, Starts, fingerprint};
use crate::tools::Stored;
use crate::tools::startup::Place;
use crate::tools::startup::exact::{
    Contents, Exact, Holds, Reader, contents, record, whole_computers,
};

/// The place as a fingerprint has it; none for a place no job is for.
fn numbered(place: Place) -> Option<Numbered> {
    match place {
        Place::MachineRun => Some(Numbered::Run),
        Place::MachineRun32 => Some(Numbered::Run32),
        Place::EveryonesFolder => Some(Numbered::Folder),
        Place::AccountRun
        | Place::AccountRunOnce
        | Place::AccountFolder
        | Place::MachineRunOnce
        | Place::MachineRunOnce32 => None,
    }
}

/// The entry, or its record, couldn't be read: it may be any of those asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unread;

/// What `entry` is known by. None when it can't be told whole from every other: its name is no
/// valid text, another's too or one Windows takes for another file's, it is no plain file, or it, or
/// its record, is too long. No job can be asked for it then. [`Unread`] is never the same as none.
pub fn known_by(pc: &dyn Reader, entry: &Exact) -> Result<Option<Fingerprint>, Unread> {
    let Some(place) = numbered(entry.place) else {
        return Ok(None);
    };
    if !entry.alone || entry.misread() || entry.text().is_none() {
        return Ok(None);
    }
    let bytes;
    let starts = match &entry.holds {
        Holds::Value(Stored::Whole { kind, data }) => Starts::Value { kind: *kind, data },
        Holds::Value(Stored::TooLong) => return Ok(None),
        Holds::File(_) => match contents(pc, entry) {
            Contents::Whole(read) => {
                bytes = read;
                Starts::File(&bytes)
            }
            Contents::TooLong | Contents::NoFile => return Ok(None),
            Contents::Unread => return Err(Unread),
        },
    };
    let record = match record(pc, entry).map_err(|_| Unread)? {
        Some(Stored::Whole { kind, data }) => Some((kind, data)),
        Some(Stored::TooLong) => return Ok(None),
        None => None,
    };
    let record = record.as_ref().map(|(kind, data)| (*kind, data.as_slice()));
    Ok(Some(fingerprint(place, &entry.name, starts, record)))
}

/// The entries a job means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meant {
    /// Those that fit, in the order they were asked for.
    pub entries: Vec<Exact>,
    /// How many asked for fit nothing.
    pub missing: usize,
    /// A place or an entry couldn't be read, or a place not whole: a missing one may be there.
    pub unsure: bool,
}

/// The entries of `asked` as they are now.
pub fn meant(pc: &dyn Reader, asked: &[Fingerprint]) -> Meant {
    let found = whole_computers(pc);
    let mut unsure = !found.unread.is_empty() || !found.cut.is_empty();
    let mut known: Vec<(Fingerprint, Exact)> = Vec::new();
    for entry in found.entries {
        match known_by(pc, &entry) {
            Ok(Some(by)) => known.push((by, entry)),
            Ok(None) => {}
            Err(Unread) => unsure = true,
        }
    }
    let entries: Vec<Exact> = asked
        .iter()
        .filter_map(|a| known.iter().find(|(k, _)| k == a))
        .map(|(_, e)| e.clone())
        .collect();
    Meant {
        missing: asked.len() - entries.len(),
        entries,
        unsure,
    }
}

#[cfg(test)]
mod tests;
