//! Whether a folder can be trusted as Mister Cleaner's own (#13). Mister Cleaner always runs as
//! administrator, while the places its data goes (the profile's application data, a portable
//! copy's folder) can be changed by any program of the user, unelevated. Such a program could put
//! a link (a junction, a symbolic link, a mount point) where Mister Cleaner's folder goes, and the
//! elevated app would then write its files wherever the link points. A folder that is, or passes
//! through, such a link is refused.
//!
//! A link an administrator made and keeps is not such a link: a profile moved to another disk by a
//! junction (`C:\Users\<name>`, or `C:\Users`, made elevated) and Windows' own links are owned
//! by the Administrators, the system or TrustedInstaller (an owner an unelevated program can't
//! give what it makes), give the user's programs no right to change or remove them, and sit in a
//! folder that doesn't let them remove what it holds, so they can't be retargeted, or moved away
//! for another to take their place. Where the account has no unelevated programs (the built-in
//! Administrator, or UAC turned off: every program it runs is an administrator's), what an
//! administrator makes may be owned by the account itself, and such a link is one too, judged
//! then for programs that aren't administrators'. Who made a link isn't enough: one an
//! administrator made in a folder of the user's could be moved where Mister Cleaner's folder goes.
//! The app tells (win32.rs, through [`set_link_check`]); without it (tests, tools) every link is
//! refused.
//!
//! What the check can't stop alone: a link put in place after it. The folder is checked when the
//! data folder is chosen and again each time it is made or used ([`crate::private_dir`]); what
//! closes the gap is the app's hold ([`crate::take_dir`]): the folder is reached from its drive
//! through held handles, each name opened relative to the folder held before it and judged through
//! its own handle (a link is followed only when an administrator keeps it, whenever it was put
//! there, by walking its target the same way, #83), then held open so that it can't be renamed or
//! removed, nor a folder above it moved, until the app ends, and is checked through that handle. Inside it, the access rule the elevated app gives the folders it makes
//! (win32.rs) lets the user's unelevated programs read, not add, change or remove anything; the
//! rule alone doesn't keep the folder itself in place, as the folder above it is theirs.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::{Cause, Refused};

/// Says whether a link is an administrator's, made and kept from the user's programs (see the
/// module's words): such a link is not refused ([`set_link_check`]).
pub type LinkCheck = fn(&Path) -> bool;

static KEPT: OnceLock<LinkCheck> = OnceLock::new();

/// How a link on the way is told to be an administrator's from now on: set once, by the app at
/// its start (Windows). Unset (tests, tools): every link is refused. False when one was set
/// already.
pub fn set_link_check(check: LinkCheck) -> bool {
    KEPT.set(check).is_ok()
}

/// `Ok` when neither `dir` nor any folder above it is a link an administrator doesn't keep; else
/// why not, in words for the log. The parts not made yet can't be links (they are checked again
/// once made).
pub fn trusted(dir: &Path) -> Result<(), Refused> {
    trusted_with(dir, |part| KEPT.get().is_some_and(|made| made(part)))
}

/// [`trusted`], with `admin_made` telling an administrator's link.
fn trusted_with(dir: &Path, admin_made: impl Fn(&Path) -> bool) -> Result<(), Refused> {
    let full = std::path::absolute(dir).unwrap_or_else(|_| dir.to_owned());
    match link_on_the_way(&full, admin_made) {
        Ok(None) => Ok(()),
        Ok(Some(at)) if at == full => Err(Refused::new(
            Cause::Link,
            format!(
                "{} is a link (a junction, symbolic link or mount point) an administrator doesn't \
             keep: not used",
                full.display()
            ),
        )),
        Ok(Some(at)) => Err(Refused::new(
            Cause::Link,
            format!(
                "{} passes through a link at {} (a junction, symbolic link or mount point) an \
             administrator doesn't keep: not used",
                full.display(),
                at.display()
            ),
        )),
        Err(e) => Err(Refused::new(
            Cause::NotChecked,
            format!(
                "{} can't be checked for links ({e}): not used",
                full.display()
            ),
        )),
    }
}

/// The first of `dir` and the folders above it (itself first) that is a link `admin_made` doesn't
/// accept, if any. A part that isn't there is skipped; a part that can't be looked at is an
/// error.
pub fn link_on_the_way(
    dir: &Path,
    admin_made: impl Fn(&Path) -> bool,
) -> std::io::Result<Option<PathBuf>> {
    for part in dir.ancestors() {
        match std::fs::symlink_metadata(part) {
            Ok(meta) if is_link(&meta) && !admin_made(part) => return Ok(Some(part.to_owned())),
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
        assert_eq!(link_on_the_way(tmp.path(), |_| false).unwrap(), None);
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
        assert_eq!(
            link_on_the_way(&link, |_| false).unwrap(),
            Some(link.clone())
        );
        let refused = trusted(&link).unwrap_err();
        assert!(refused.why.contains("is a link"), "{refused}");
        assert_eq!(refused.cause, Cause::Link);
        let under = link.join("logs");
        assert_eq!(
            link_on_the_way(&under, |_| false).unwrap(),
            Some(link.clone())
        );
        let refused = trusted(&under).unwrap_err();
        assert!(
            refused.why.contains("passes through a link at"),
            "{refused}"
        );
        assert_eq!(refused.cause, Cause::Link);
        // The folder it points to is a plain folder.
        assert_eq!(trusted(&elsewhere), Ok(()));
        // `..` is worked out first: a path that leaves the junction again is a plain one.
        assert_eq!(trusted(&link.join("..").join("elsewhere")), Ok(()));
    }

    /// A link an administrator made (a moved profile) is passed; one it didn't make, on the
    /// same way, is still refused, wherever it is.
    #[cfg(windows)]
    #[test]
    fn a_link_an_administrator_made_is_passed() {
        let tmp = tempfile::tempdir().unwrap();
        let disk = tmp.path().join("other disk");
        std::fs::create_dir(&disk).unwrap();
        let profile = tmp.path().join("profile");
        junction(&profile, &disk);
        let data = profile.join("AppData").join("MisterCleaner");
        let admins = |p: &Path| p == profile;
        assert_eq!(trusted_with(&data, admins), Ok(()));
        assert_eq!(trusted_with(&profile, admins), Ok(()));
        assert!(trusted_with(&data, |_| false).is_err());
        // A link of the user's under the administrator's one.
        let user_place = disk.join("AppData");
        std::fs::create_dir(&user_place).unwrap();
        let elsewhere = tmp.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        junction(&user_place.join("MisterCleaner"), &elsewhere);
        let why = trusted_with(&data.join("logs"), admins).unwrap_err().why;
        assert!(why.contains("passes through a link at"), "{why}");
        assert!(why.contains("MisterCleaner"), "{why}");
        // Without the app's check (tests, tools), the profile's link is refused too.
        assert!(trusted(&profile).is_err());
    }
}
