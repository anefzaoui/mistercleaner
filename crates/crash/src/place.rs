//! The monitor's folders in the data folder, `crashes` and `logs`: taken as the data folder itself
//! is ([`mcl_ipc::take`]), so there is one rule for all of them. The monitor may run as
//! administrator beside programs that don't: in the app each folder is reached through held
//! handles, never through a link an administrator doesn't keep, checked through its own handle,
//! and held until the process ends (win32.rs `hold_dir`). A path in a folder held so leads to the
//! same place each time it is used.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use mcl_ipc::{Cause, Refused};

/// The folders taken so far, by the path asked for: each is taken once, and held from then on.
static TAKEN: Mutex<BTreeMap<PathBuf, PathBuf>> = Mutex::new(BTreeMap::new());

/// The folder `dir` taken for the rest of the run: the path to use for it (links resolved), or why
/// not. (Without the app's hold, in tests and tools, `dir` itself, not made.)
pub(crate) fn taken(dir: &Path) -> io::Result<PathBuf> {
    let mut taken = TAKEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(held) = taken.get(dir) {
        mcl_ipc::trust::trusted(held).map_err(refused)?;
        return Ok(held.clone());
    }
    let held = mcl_ipc::take(dir).map_err(refused)?;
    taken.insert(held.clone(), held.clone());
    taken.insert(dir.to_owned(), held.clone());
    Ok(held)
}

/// `why` as an error, kept whole in it ([`refusal`]).
fn refused(why: Refused) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, why)
}

/// [`taken`], the folder made when it isn't there.
pub(crate) fn made(dir: &Path) -> io::Result<PathBuf> {
    let held = taken(dir)?;
    mcl_ipc::private_dir(&held).map_err(|e| {
        if refusal(&e).is_some() {
            return e;
        }
        // Windows' error on making it: kept, with its number, in the words for the log.
        let why = format!("{} can't be made ({e})", held.display());
        io::Error::new(e.kind(), Refused::new(Cause::NotMade, why))
    })?;
    Ok(held)
}

/// Why the folder was refused, when that is what `e`, of [`taken`] or [`made`], says.
pub(crate) fn refusal(e: &io::Error) -> Option<&Refused> {
    e.get_ref()?.downcast_ref()
}

/// The crashes folder refused for `cause`, as a report says it: what happened and what it means,
/// in plain words, one sentence for each reason.
pub(crate) fn words(cause: Cause) -> String {
    let what = match cause {
        Cause::Link => {
            "the folder for crash reports is a link, or is reached through one, that an \
             administrator didn't make or doesn't protect"
        }
        Cause::LinkNotFollowed => {
            "the folder for crash reports is reached through a link that can't be followed"
        }
        Cause::Changed => {
            "a folder above the folder for crash reports was changed while it was being opened"
        }
        Cause::NotAFolder => {
            "there is a file where the folder for crash reports, or a folder above it, should be"
        }
        Cause::Owner => {
            "the folder for crash reports doesn't belong to the administrators: a program without \
             administrator rights may have made it"
        }
        Cause::Rights => {
            "programs without administrator rights can change the folder for crash reports"
        }
        Cause::Busy => {
            "another program has the folder for crash reports, or a folder above it, open and \
             doesn't share it"
        }
        Cause::NotReached => "the folder for crash reports can't be opened",
        Cause::NotChecked => {
            "Mister Cleaner couldn't check whether the folder for crash reports is safe to use"
        }
        Cause::NotMade => "the folder for crash reports can't be made",
        Cause::Path => "the path of the folder for crash reports can't be used",
        Cause::Other => "the folder for crash reports can't be used",
    };
    format!("{what}, so no snapshot was kept")
}

/// The whole of the file at `path`, in a folder [`taken`] gave: opened once, a link at `path`
/// itself not followed, and read only when what was opened is a plain file.
pub(crate) fn read(path: &Path) -> io::Result<Vec<u8>> {
    use std::io::Read;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(OPEN_REPARSE_POINT);
    }
    let mut file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || is_link(&meta) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a plain file", path.display()),
        ));
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// `FILE_FLAG_OPEN_REPARSE_POINT`: a link is opened itself, never what it leads to.
#[cfg(windows)]
pub(crate) const OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// A junction, a symbolic link, a mount point or any other reparse point, by its attributes.
fn is_link(meta: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}

#[cfg(test)]
mod tests;
