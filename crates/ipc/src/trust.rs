//! Whether a folder can be trusted as Mister Cleaner's own (#13). Mister Cleaner always runs as
//! administrator, while the places its data goes (`%APPDATA%`, a portable copy's folder) can be
//! changed by any program of the user, unelevated. Such a program could put a link (a junction,
//! a symbolic link, a mount point) where Mister Cleaner's folder goes, and the elevated app would
//! then write its files wherever the link points. A folder that is, or passes through, a link is
//! refused.
//!
//! What this can't stop alone: a link put in place after the check. The folder is checked when
//! the data folder is chosen and again each time it is made or used ([`crate::private_dir`]);
//! what closes the gap is the access rule the elevated app gives the folders it makes (win32.rs):
//! the user's unelevated programs may read in them, not change, empty or replace them.

use std::path::{Path, PathBuf};

/// `Ok` when neither `dir` nor any folder above it is a link; else why not, in words for the log.
/// The parts not made yet can't be links (they are checked again once made).
pub fn trusted(dir: &Path) -> Result<(), String> {
    let full = std::path::absolute(dir).unwrap_or_else(|_| dir.to_owned());
    match link_on_the_way(&full) {
        Ok(None) => Ok(()),
        Ok(Some(at)) if at == full => Err(format!(
            "{} is a link (a junction, symbolic link or mount point): not used",
            full.display()
        )),
        Ok(Some(at)) => Err(format!(
            "{} passes through a link at {} (a junction, symbolic link or mount point): not used",
            full.display(),
            at.display()
        )),
        Err(e) => Err(format!(
            "{} can't be checked for links ({e}): not used",
            full.display()
        )),
    }
}

/// The first of `dir` and the folders above it (itself first) that is a link, if any. A part
/// that isn't there is skipped; a part that can't be looked at is an error.
pub fn link_on_the_way(dir: &Path) -> std::io::Result<Option<PathBuf>> {
    for part in dir.ancestors() {
        match std::fs::symlink_metadata(part) {
            Ok(meta) if is_link(&meta) => return Ok(Some(part.to_owned())),
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Ok(None)
}

/// Windows: any reparse point (junctions and mount points as well as symbolic links; also a
/// cloud folder's placeholders, such as OneDrive's, which are refused too: their content isn't
/// on the disk). Elsewhere: a symbolic link.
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
mod tests {
    use super::*;
    #[cfg(windows)]
    use crate::tests::junction;

    #[test]
    fn a_plain_folder_and_one_not_made_yet_are_trusted() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(trusted(tmp.path()), Ok(()));
        assert_eq!(trusted(&tmp.path().join("not").join("yet")), Ok(()));
        assert_eq!(link_on_the_way(tmp.path()).unwrap(), None);
    }

    /// A junction planted where the folder goes, or above it: refused, and the log says where.
    #[cfg(windows)]
    #[test]
    fn a_junction_or_a_folder_under_one_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let elsewhere = tmp.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        let link = tmp.path().join("MisterCleaner");
        junction(&link, &elsewhere);
        assert_eq!(link_on_the_way(&link).unwrap(), Some(link.clone()));
        let why = trusted(&link).unwrap_err();
        assert!(why.contains("is a link"), "{why}");
        let under = link.join("logs");
        assert_eq!(link_on_the_way(&under).unwrap(), Some(link.clone()));
        let why = trusted(&under).unwrap_err();
        assert!(why.contains("passes through a link at"), "{why}");
        // The folder it points to is a plain folder.
        assert_eq!(trusted(&elsewhere), Ok(()));
        // `..` is worked out first: a path that leaves the junction again is a plain one.
        assert_eq!(trusted(&link.join("..").join("elsewhere")), Ok(()));
    }
}
