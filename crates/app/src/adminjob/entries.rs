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

/// What `entry` is known by. None when it can't be told whole from every other: its name is no
/// valid text or another's too, or it, or its record, is too long or can't be read. No job can be
/// asked for it then.
pub fn known_by(pc: &dyn Reader, entry: &Exact) -> Option<Fingerprint> {
    let place = numbered(entry.place)?;
    if !entry.alone || entry.text().is_none() {
        return None;
    }
    let record = match record(pc, entry).ok()? {
        Some(Stored::Whole { kind, data }) => Some((kind, data)),
        Some(Stored::TooLong) => return None,
        None => None,
    };
    let record = record.as_ref().map(|(kind, data)| (*kind, data.as_slice()));
    let of = |starts| Some(fingerprint(place, &entry.name, starts, record));
    match &entry.holds {
        Holds::Value(Stored::Whole { kind, data }) => of(Starts::Value { kind: *kind, data }),
        Holds::Value(Stored::TooLong) => None,
        Holds::File(_) => match contents(pc, entry) {
            Contents::Whole(bytes) => of(Starts::File(&bytes)),
            Contents::TooLong | Contents::NoFile | Contents::Unread => None,
        },
    }
}

/// The entries a job means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Meant {
    /// Those that fit, in the order they were asked for.
    pub entries: Vec<Exact>,
    /// How many asked for fit nothing.
    pub missing: usize,
    /// A place couldn't be read, or not whole: a missing one may be there.
    pub unsure: bool,
}

/// The entries of `asked` as they are now.
pub fn meant(pc: &dyn Reader, asked: &[Fingerprint]) -> Meant {
    let found = whole_computers(pc);
    let unsure = !found.unread.is_empty() || !found.cut.is_empty();
    let known: Vec<(Fingerprint, Exact)> = found
        .entries
        .into_iter()
        .filter_map(|e| Some((known_by(pc, &e)?, e)))
        .collect();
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
