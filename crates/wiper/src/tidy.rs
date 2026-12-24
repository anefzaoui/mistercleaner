//! Removing a wipe's folder: at its end, and at the next start after a cut.

use crate::{Disk, Fault, Note, Notes, file_number};

/// Why a wipe's folder is still there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Left {
    Fault(Fault),
    /// Something that isn't ours is in it, this many: it stays, and so does the folder.
    Others(usize),
}

impl From<Fault> for Left {
    fn from(f: Fault) -> Left {
        Left::Fault(f)
    }
}

/// Removes the files with our names and then the folder, when nothing else is in it. A file that
/// can't go doesn't keep the others. `Ok` only when the folder was seen to be gone.
pub fn clear(disk: &mut dyn Disk) -> Result<(), Left> {
    let Some(entries) = disk.list()? else {
        return Ok(());
    };
    let (mut others, mut fault) = (0, None);
    for entry in entries {
        match file_number(&entry.name).filter(|_| entry.plain) {
            Some(n) => {
                if let Err(f) = disk.remove(n) {
                    fault = fault.or(Some(f));
                }
            }
            None => others += 1,
        }
    }
    if let Some(f) = fault {
        return Err(f.into());
    }
    if others > 0 {
        return Err(Left::Others(others));
    }
    disk.remove_folder()?;
    match disk.list()? {
        None => Ok(()),
        // Windows removes it once whoever has it open lets go.
        Some(_) => Err(Fault::InUse.into()),
    }
}

/// What the tidying up after a cut did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tidied {
    /// Folders that are gone now.
    pub removed: usize,
    /// Folders on drives that aren't connected: their notes stay for the next start.
    pub waiting: usize,
    /// Folders that are still there, and why: tried again at the next start.
    pub left: Vec<(Note, Left)>,
    /// Notes that can't be read: nothing is done about them.
    pub unread: usize,
}

/// Removes every folder there is a note of. `open` gives the folder of a note on its drive, or
/// none when that drive isn't connected.
pub fn tidy(
    notes: &mut dyn Notes,
    open: &mut dyn FnMut(&Note) -> Option<Box<dyn Disk>>,
) -> std::io::Result<Tidied> {
    let (all, unread) = notes.all()?;
    let mut done = Tidied {
        unread,
        ..Tidied::default()
    };
    for note in all {
        let Some(mut disk) = open(&note) else {
            done.waiting += 1;
            continue;
        };
        match clear(disk.as_mut()) {
            Ok(()) => {
                done.removed += 1;
                // One that stays finds no folder the next time, and goes then.
                let _ = notes.forget(&note);
            }
            Err(Left::Fault(Fault::Gone)) => done.waiting += 1,
            Err(why) => done.left.push((note, why)),
        }
    }
    Ok(done)
}
