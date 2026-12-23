//! The entries that start with Windows exactly as Windows has them (#22): the name in its own
//! UTF-16, the value's type and every byte of it, and Windows' own record of whether the entry is
//! on. The list on the page is made from this, its names and commands made fit to read there; what
//! an entry *is* comes from here and never from the text on the screen.
//!
//! **Letter case is Windows' business.** Its rule isn't Rust's `to_lowercase()`: the Kelvin sign
//! and `k`, `ẞ` and `ß` are two names to Windows and one to Rust. So a record is asked of Windows
//! by the entry's name, and two files' names are compared by Windows.
//!
//! [`whole_computers`] is for a job with an administrator's rights: it asks for the three places
//! whose entries start for everyone and are switched by a record, and for nothing the account can
//! change (its registry, its name, a variable).

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use super::super::{Hive, MOST_ITEMS, Raw, Stored, is_misread, lnk};
use super::{APPROVED, Place, RUN, RUN_ONCE};

/// What the exact reading asks of a PC (`win32/programs.rs` answers it).
pub trait Reader {
    /// Whether Windows is 64-bit, and so keeps a second view for 32-bit programs.
    fn has_32_bit_view(&self) -> bool;
    /// A key's values, [`MOST_ITEMS`] at most; `Err` when the key is there but can't be read. A key
    /// that isn't there has none.
    fn raw_values(&self, hive: Hive, key: &str) -> Result<Vec<Raw>, String>;
    /// The value Windows finds by `name`, which holds no NUL; none when there is none.
    fn raw_value(&self, hive: Hive, key: &str, name: &[u16]) -> Result<Option<Stored>, String>;
    /// The Startup folder for everyone, when it is on this PC: where the computer's registry says,
    /// no variable of the account used.
    fn everyones_folder(&self) -> Option<PathBuf>;
    /// The names of what is in a folder of this PC, [`MOST_ITEMS`] at most.
    fn raw_names(&self, dir: &Path) -> Result<Vec<Vec<u16>>, String>;
    /// The path of `name` in `dir`.
    fn at(&self, dir: &Path, name: &[u16]) -> PathBuf;
    /// A plain file's bytes, `cap` at most. A link isn't followed, and a file kept online isn't
    /// read. One with a name that Windows would take for another ([`is_misread`]) isn't opened:
    /// it is there, and [`Contents::Unread`].
    fn raw_file(&self, path: &Path, cap: u64) -> Contents;
    /// How Windows orders two names when it takes no notice of letter case; `Equal`: one name.
    fn order(&self, a: &[u16], b: &[u16]) -> Ordering;
}

/// A file's bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Contents {
    Whole(Vec<u8>),
    /// More than is read.
    TooLong,
    /// Surely no plain file is there: nothing, a folder or a link.
    NoFile,
    /// It is there or may be, and what it holds isn't known.
    Unread,
}

/// One entry as Windows has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exact {
    pub place: Place,
    /// Its name in UTF-16: a file's whole name, a value's name. It may be no valid text.
    pub name: Vec<u16>,
    pub holds: Holds,
    /// Its record is its own. Two files whose names differ in letter case only share one, and in a
    /// folder with more than is read that can't be told: both `false`.
    pub alone: bool,
}

/// What an entry is made of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Holds {
    /// A value of a Run or RunOnce key.
    Value(Stored),
    /// A file in this Startup folder; [`contents`] reads it.
    File(PathBuf),
}

/// What one place holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub entries: Vec<Exact>,
    /// It holds more than is read.
    pub cut: bool,
}

/// The places [`whole_computers`] read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub entries: Vec<Exact>,
    pub unread: Vec<Place>,
    pub cut: Vec<Place>,
}

/// The entries that start for everyone and that a record switches: the computer's Run key, the one
/// for 32-bit programs, and everyone's Startup folder.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "for the process that switches the computer's entries (#22)"
    )
)]
pub fn whole_computers(pc: &dyn Reader) -> Found {
    let mut out = Found::default();
    for place in [
        Place::MachineRun,
        Place::MachineRun32,
        Place::EveryonesFolder,
    ] {
        let held = match place {
            Place::EveryonesFolder => pc
                .everyones_folder()
                .ok_or_else(|| "it isn't on this PC".to_string())
                .and_then(|dir| in_folder(pc, place, &dir)),
            _ => in_key(pc, place),
        };
        match held {
            Ok(held) => {
                if held.cut {
                    out.cut.push(place);
                }
                out.entries.extend(held.entries);
            }
            Err(_) => out.unread.push(place),
        }
    }
    out
}

/// The key a place is; none for a folder.
fn key(place: Place) -> Option<(Hive, &'static str)> {
    Some(match place {
        Place::AccountRun => (Hive::Account, RUN),
        Place::AccountRunOnce => (Hive::Account, RUN_ONCE),
        Place::MachineRun => (Hive::Machine, RUN),
        Place::MachineRunOnce => (Hive::Machine, RUN_ONCE),
        Place::MachineRun32 => (Hive::Machine32, RUN),
        Place::MachineRunOnce32 => (Hive::Machine32, RUN_ONCE),
        Place::AccountFolder | Place::EveryonesFolder => return None,
    })
}

/// The values of a Run or RunOnce key, those that start nothing too. 32-bit Windows has no second
/// view, and so nothing in it.
pub fn in_key(pc: &dyn Reader, place: Place) -> Result<Held, String> {
    let Some((hive, key)) = key(place) else {
        return Err("it is a folder".into());
    };
    if hive == Hive::Machine32 && !pc.has_32_bit_view() {
        return Ok(Held::default());
    }
    let values = pc.raw_values(hive, key)?;
    Ok(Held {
        cut: values.len() >= MOST_ITEMS,
        entries: values
            .into_iter()
            .map(|v| Exact {
                place,
                name: v.name,
                holds: Holds::Value(v.data),
                alone: true,
            })
            .collect(),
    })
}

/// What is in `dir`, the Startup folder that `place` is. Windows' own `desktop.ini` isn't an entry.
pub fn in_folder(pc: &dyn Reader, place: Place, dir: &Path) -> Result<Held, String> {
    let mut names = pc.raw_names(dir)?;
    let cut = names.len() >= MOST_ITEMS;
    let own: Vec<u16> = "desktop.ini".encode_utf16().collect();
    names.retain(|n| pc.order(n, &own) != Ordering::Equal);
    // Names that are one name to Windows stand side by side then.
    names.sort_by(|a, b| pc.order(a, b));
    let same = |a: Option<&Vec<u16>>, b: &[u16]| a.is_some_and(|a| pc.order(a, b).is_eq());
    let alone: Vec<bool> = (0..names.len())
        .map(|i| {
            let before = i.checked_sub(1).and_then(|i| names.get(i));
            !cut && !same(before, &names[i]) && !same(names.get(i + 1), &names[i])
        })
        .collect();
    Ok(Held {
        cut,
        entries: names
            .into_iter()
            .zip(alone)
            .map(|(name, alone)| Exact {
                place,
                name,
                holds: Holds::File(dir.to_path_buf()),
                alone,
            })
            .collect(),
    })
}

/// The key that holds a place's records; none for RunOnce, whose entries have none. The records of
/// 32-bit entries are kept with the 64-bit ones.
pub fn records(place: Place) -> Option<(Hive, &'static str)> {
    Some(match place {
        Place::AccountRun => (Hive::Account, "Run"),
        Place::AccountFolder => (Hive::Account, "StartupFolder"),
        Place::MachineRun => (Hive::Machine, "Run"),
        Place::MachineRun32 => (Hive::Machine, "Run32"),
        Place::EveryonesFolder => (Hive::Machine, "StartupFolder"),
        Place::AccountRunOnce | Place::MachineRunOnce | Place::MachineRunOnce32 => return None,
    })
}

/// Windows' record of an entry as it is, whatever its type; `Ok(None)` when it has none. `Err`: it
/// isn't known, which is never the same as none.
pub fn record(pc: &dyn Reader, e: &Exact) -> Result<Option<Stored>, String> {
    let Some((hive, key)) = records(e.place) else {
        return Ok(None);
    };
    // Windows would take the name to end there, and answer with another entry's record.
    if e.name.contains(&0) {
        return Err("its name holds a NUL".into());
    }
    pc.raw_value(hive, &format!(r"{APPROVED}\{key}"), &e.name)
}

/// The bytes of the file an entry is; [`Contents::NoFile`] for an entry that is a value.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "for the process that switches the computer's entries (#22)"
    )
)]
pub fn contents(pc: &dyn Reader, e: &Exact) -> Contents {
    match &e.holds {
        Holds::File(dir) => pc.raw_file(&pc.at(dir, &e.name), lnk::MOST_BYTES),
        Holds::Value(_) => Contents::NoFile,
    }
}

impl Exact {
    /// Whether it is a file that Windows' ordinary paths take for another ([`is_misread`]). It is
    /// listed; nothing opens it or does anything to it.
    pub fn misread(&self) -> bool {
        matches!(self.holds, Holds::File(_))
            && is_misread(String::from_utf16_lossy(&self.name).as_ref())
    }

    /// The name as text, when that is the whole of it; none for one with broken UTF-16 or a NUL,
    /// which can't be handed back to Windows as text.
    #[cfg_attr(not(test), expect(dead_code, reason = "for switching an entry (#22)"))]
    pub fn text(&self) -> Option<String> {
        String::from_utf16(&self.name)
            .ok()
            .filter(|n| !n.contains('\0'))
    }

    /// An id no other name of the place has, broken UTF-16 or not.
    pub(super) fn id(&self) -> String {
        let mut id = format!("{}\n", self.place.label());
        for c in char::decode_utf16(self.name.iter().copied()) {
            match c {
                Ok('\0') => id.push_str("\0\0"),
                Ok(c) => id.push(c),
                Err(e) => id.push_str(&format!("\0{:04x}", e.unpaired_surrogate())),
            }
        }
        id
    }
}

#[cfg(test)]
mod tests;
