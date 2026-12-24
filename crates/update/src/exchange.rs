//! The files of a zip copy exchanged for an update's, with the old ones kept until the new
//! version has shown that it starts (#17).
//!
//! 1. [`prepare`], while the old version still runs: the checked zip is unpacked beside the program,
//!    in a folder of its own ([`WORK`]), written out, and a list of its files made. A full disk or
//!    a folder this copy may not write in ends the update here, with nothing changed.
//! 2. [`exchange`], once the old version has ended: each new file takes its place in one step, the
//!    program last. The old ones go to `old` in [`WORK`]. A step that fails undoes the others.
//! 3. The new version starts. Once its window is there it calls [`confirm`], and the old files go.
//!    When it ends before that, [`roll_back`] puts them back, the program first.
//!
//! The computer can stop between any two steps. [`settle`], at the next start of whichever program
//! is in place, tells from the folder how far it came, so that one whole version is left: the
//! program is the last file put in place and the first put back, so the version that starts is
//! always the one the rest of the files are being brought to.
//!
//! Ported from Mister Download Manager's `crates/tools/src/update.rs` (`replace_files`,
//! `clear_replaced`) (ATTRIBUTION.md); the wait for the new version's window, and the way back
//! after a finished exchange, are Mister Cleaner's.

use std::fs::File;
use std::path::{Component, Path, PathBuf};

use crate::Error;

/// The folder an update works in, inside the program's own. Only Mister Cleaner makes it:
///
/// - `in`: the zip as it is unpacked;
/// - `new`: the new files not in their place yet;
/// - `old`: the files they replaced, by their path;
/// - `list`: every file of the update by its path, `=` before one that replaces a file and `+`
///   before one only the new version has. Nothing in the program's folder changes before it is
///   written, and without it nothing in here means anything;
/// - `undo`: there once putting a finished exchange back has begun;
/// - `out`: files taken out of the way that still run.
pub const WORK: &str = ".mcl-update";

/// Mister Cleaner's program, in every zip and beside every copy.
pub const PROGRAM: &str = "mistercleaner.exe";

/// What a release has at the top of its zip. Whatever else is beside the program is somebody's own,
/// and an update that would replace it isn't put in place ([`Error::NameTaken`]). A release that brings
/// a new name there is one that this version refuses only where that name is taken.
pub const OURS: [&str; 7] = [
    PROGRAM,
    mcl_ipc::PORTABLE_MARKER,
    "README.txt",
    "LICENSE.txt",
    "ATTRIBUTION.txt",
    "THIRD-PARTY.txt",
    "licences",
];

/// What is the person's in a portable copy's folder: an update never brings or changes it.
const PERSONS: &str = "data";

/// What the folder says about an update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Nothing is under way.
    None,
    /// The new files wait; none, some or all but the program are in place.
    Waiting,
    /// All new files are in place, and the new version hasn't confirmed yet.
    Placed,
    /// A finished exchange is being put back, the program already.
    GoingBack,
}

/// What [`settle`] did at a start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Settled {
    /// There was nothing to do.
    Nothing,
    /// An update that was cut short is undone: this is the version from before.
    Undone,
    /// One that waited, and of which no file was put in place, is taken away: the helper never had
    /// its turn, or something took the waiting files.
    NeverBegan,
    /// This is the new version: it is to [`confirm`] once its window is there.
    Confirm,
    /// Something of a stopped update is still in use: the next start tries again.
    Later,
}

/// The file operations of an exchange and its repair: each is one step, before which the tests stop
/// it or make it fail.
pub(crate) mod disk {
    use std::io::Result;
    use std::path::Path;

    #[cfg(test)]
    type Before = Box<dyn FnMut(&'static str, &Path) -> Result<()>>;
    #[cfg(test)]
    thread_local! {
        pub static BEFORE: std::cell::RefCell<Option<Before>> =
            const { std::cell::RefCell::new(None) };
    }

    #[cfg_attr(not(test), allow(unused_variables, clippy::unnecessary_wraps))]
    pub fn before(step: &'static str, at: &Path) -> Result<()> {
        #[cfg(test)]
        if let Some(said) = BEFORE.with_borrow_mut(|b| b.as_mut().map(|b| b(step, at))) {
            return said;
        }
        Ok(())
    }

    pub fn rename(from: &Path, to: &Path) -> Result<()> {
        before("rename", to)?;
        std::fs::rename(from, to)
    }

    pub fn copy(from: &Path, to: &Path) -> Result<()> {
        before("copy", to)?;
        #[cfg(test)]
        {
            let whole = std::fs::read(from)?;
            std::fs::write(to, &whole[..whole.len() / 2])?;
            before("copy, half written", to)?;
        }
        std::fs::copy(from, to)?;
        flush(to)
    }

    pub fn hard_link(from: &Path, to: &Path) -> Result<()> {
        before("hard link", to)?;
        std::fs::hard_link(from, to)
    }

    pub fn write(path: &Path, text: &str) -> Result<()> {
        before("write", path)?;
        std::fs::write(path, text)?;
        flush(path)
    }

    /// The file's content on the disk, not only in memory: after a power cut a name can be there
    /// without it. One that can't be opened for it (an antivirus reads it) is left to Windows.
    pub fn flush(path: &Path) -> Result<()> {
        before("flush", path)?;
        // Windows flushes only what is open for writing.
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
        {
            Ok(file) => file.sync_all(),
            Err(e) => {
                tracing::debug!("update: {} isn't flushed ({e})", path.display());
                Ok(())
            }
        }
    }

    pub fn remove_file(path: &Path) -> Result<()> {
        before("remove", path)?;
        std::fs::remove_file(path)
    }

    pub fn create_dir_all(path: &Path) -> Result<()> {
        before("create folder", path)?;
        std::fs::create_dir_all(path)
    }

    pub fn remove_dir_all(path: &Path) -> Result<()> {
        before("remove folder", path)?;
        std::fs::remove_dir_all(path)
    }
}

/// Something is at `path`; a link isn't followed.
fn is_there(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// A folder, and not a link to one, is at `path`.
fn is_folder(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

/// A file of an update: its path from the program's folder, and whether only the new version has it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Item {
    path: PathBuf,
    added: bool,
}

/// An update of the program in the folder `dir`.
struct Update<'a> {
    dir: &'a Path,
    work: PathBuf,
}

impl Update<'_> {
    fn of(dir: &Path) -> Update<'_> {
        Update {
            dir,
            work: dir.join(WORK),
        }
    }

    fn list(&self) -> PathBuf {
        self.work.join("list")
    }

    fn undo_mark(&self) -> PathBuf {
        self.work.join("undo")
    }

    /// Where the new `file` waits.
    fn waiting(&self, file: &Path) -> PathBuf {
        self.work.join("new").join(file)
    }

    /// Where the file that was at `file` is kept.
    fn old(&self, file: &Path) -> PathBuf {
        self.work.join("old").join(file)
    }

    /// A name for a file to be taken out of the way.
    fn out(&self) -> std::io::Result<PathBuf> {
        let out = self.work.join("out");
        disk::create_dir_all(&out)?;
        let mut names = (0u32..).map(|n| out.join(n.to_string()));
        names
            .find(|p| !is_there(p))
            .ok_or_else(|| std::io::Error::other("no free name"))
    }

    /// The files of the update, in the order they are put in place; `None` without a list.
    fn items(&self) -> std::io::Result<Option<Vec<Item>>> {
        if !is_folder(&self.work) {
            return Ok(None);
        }
        let text = match std::fs::read_to_string(self.list()) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let item = |line: &str| {
            let (added, file) = match line.split_at_checked(1)? {
                ("+", file) => (true, file),
                ("=", file) => (false, file),
                _ => return None,
            };
            let path = PathBuf::from(file);
            is_inside(&path).then_some(Item { path, added })
        };
        // A line that isn't one of ours: the whole list is nobody's.
        let items: Option<Vec<Item>> = text.lines().map(item).collect();
        items
            .map(Some)
            .ok_or_else(|| std::io::Error::other("its list isn't one of Mister Cleaner's"))
    }

    fn state(&self, items: &[Item]) -> State {
        if items.iter().any(|i| is_there(&self.waiting(&i.path))) {
            State::Waiting
        } else if !self.began() {
            // Nobody put them in place: something else took the waiting files.
            State::Waiting
        } else if !is_there(&self.old(Path::new(PROGRAM))) {
            // The program is put back first, and replaced last: without its old one it is the old
            // version that is in place.
            State::GoingBack
        } else {
            State::Placed
        }
    }

    /// Unpack `zip` into the folder and write the list.
    fn bring(&self, zip: &File) -> Result<(), Error> {
        disk::create_dir_all(&self.work)?;
        if !is_folder(&self.work) {
            return Err(Error::Io(std::io::Error::other(
                "the update's folder is a link",
            )));
        }
        // The exchange starts from it: a copy whose program has another name can't be updated.
        if !is_there(&self.dir.join(PROGRAM)) {
            return Err(Error::Io(std::io::Error::other(format!(
                "there is no {PROGRAM} to update"
            ))));
        }
        let into = self.work.join("in");
        crate::unpack::unpack(zip, &into)?;
        let from = crate::unpack::single_folder(&into);
        let mut files = Vec::new();
        files_in(&from, Path::new(""), &mut files)?;
        if !files.iter().any(|f| f == Path::new(PROGRAM)) {
            return Err(Error::BadRelease(format!("the zip has no {PROGRAM}")));
        }
        // The program last.
        files.sort_by_key(|f| (f == Path::new(PROGRAM), f.clone()));
        let mut list = String::new();
        for file in files {
            let path: Option<Vec<&str>> = file.iter().map(|part| part.to_str()).collect();
            let path = path
                .map(|p| p.join("/"))
                .filter(|p| !p.contains(['\n', '\r']))
                .ok_or(std::io::ErrorKind::InvalidFilename)
                .map_err(std::io::Error::from)?;
            let to = self.waiting(&file);
            disk::create_dir_all(to.parent().unwrap_or(&self.work))?;
            disk::rename(&from.join(&file), &to)?;
            disk::flush(&to)?;
            let mark = if is_there(&self.dir.join(&file)) {
                let top = file.iter().next().unwrap_or_default();
                if !OURS.iter().any(|ours| top.eq_ignore_ascii_case(ours)) {
                    return Err(Error::NameTaken(path));
                }
                '='
            } else {
                '+'
            };
            list += &format!("{mark}{path}\n");
        }
        let part = self.work.join("list.part");
        disk::write(&part, &list)?;
        disk::rename(&part, &self.list())?;
        Ok(())
    }

    /// Put the waiting `item` in its place. Its name always has a file, the old one or the new: the
    /// old one gets a second name in `old` first, then the new one takes the first name in one
    /// step. Windows refuses that step for a running program (the crash monitor and the helper that
    /// does this run from it), except when the program has such a second name.
    ///
    /// Where a file has one name only (FAT32, exFAT), its copy is kept instead, and a program that
    /// runs has to be moved away before the new one is moved in: the one moment with nothing at the
    /// name, between two renames.
    fn put(&self, item: &Item) -> std::io::Result<()> {
        let (from, to) = (self.waiting(&item.path), self.dir.join(&item.path));
        disk::create_dir_all(to.parent().unwrap_or(self.dir))?;
        if item.added {
            // Not there when the list was made: it is somebody else's.
            if is_there(&to) {
                return Err(std::io::ErrorKind::AlreadyExists.into());
            }
            return disk::rename(&from, &to);
        }
        let old = self.old(&item.path);
        disk::create_dir_all(old.parent().unwrap_or(&self.work))?;
        // Left by an earlier update (`prepare`): it may even be a second name of this very file.
        if is_there(&old) {
            disk::remove_file(&old)?;
        }
        let kept = disk::hard_link(&to, &old).is_ok()
            || match disk::copy(&to, &old) {
                Ok(()) => true,
                Err(_) => {
                    // The part of it that fitted.
                    let _ = disk::remove_file(&old);
                    false
                }
            };
        if kept && disk::rename(&from, &to).is_ok() {
            return Ok(());
        }
        let away = if kept { self.out()? } else { old };
        disk::rename(&to, &away)?;
        disk::rename(&from, &to).inspect_err(|_| {
            let _ = disk::rename(&away, &to);
        })
    }

    /// Put back what was at `item`'s place before the update. Done twice, it changes nothing more.
    fn put_back(&self, item: &Item) -> std::io::Result<()> {
        let (to, old) = (self.dir.join(&item.path), self.old(&item.path));
        let placed = !is_there(&self.waiting(&item.path));
        if item.added {
            if placed && is_there(&to) && disk::remove_file(&to).is_err() {
                disk::rename(&to, &self.out()?)?;
            }
            return Ok(());
        }
        // Not kept, or put back already.
        if !is_there(&old) {
            return Ok(());
        }
        if !placed && is_there(&to) {
            // Still in its place: this is only its second name, or its copy.
            let _ = disk::remove_file(&old);
            return Ok(());
        }
        if disk::rename(&old, &to).is_err() {
            // The new one still runs.
            disk::rename(&to, &self.out()?)?;
            disk::rename(&old, &to)?;
        }
        Ok(())
    }

    /// There from the exchange's first moment on.
    fn began_mark(&self) -> PathBuf {
        self.work.join("began")
    }

    /// Whether the exchange itself began. The folder `old` doesn't tell it: an earlier update may have
    /// left one ([`prepare`]).
    fn began(&self) -> bool {
        is_there(&self.began_mark())
    }

    /// Put every file back, the program first, then forget the update. False when one can't be yet.
    fn undo(&self, items: &[Item]) -> bool {
        // Not one file was moved: a new file's name may have been taken by somebody's own since.
        if !self.began() {
            return self.forget();
        }
        for item in items.iter().rev() {
            if let Err(e) = self.put_back(item) {
                tracing::warn!("update: {} isn't put back ({e})", item.path.display());
                return false;
            }
        }
        self.forget()
    }

    /// Remove the list, then what is left. False when the list stays: then all of it still counts.
    fn forget(&self) -> bool {
        // First: without it, what is left in the folder means nothing.
        match disk::remove_file(&self.list()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!("update: its list isn't removed ({e})");
                return false;
            }
            _ => {}
        }
        // Before the rest, of which some may be in use.
        let _ = disk::remove_file(&self.began_mark());
        self.sweep();
        true
    }

    /// Remove what is left of an update that is over. A program in it that still runs waits for the
    /// next start.
    fn sweep(&self) {
        if is_folder(&self.work)
            && let Err(e) = disk::remove_dir_all(&self.work)
        {
            tracing::info!("update: some of its files go at the next start ({e})");
        }
    }
}

/// A path that stays inside the folder it is joined to.
fn is_inside(path: &Path) -> bool {
    path.components().next().is_some()
        && path.components().all(|c| matches!(c, Component::Normal(_)))
}

/// Every file under `dir`/`sub`, by its path from `dir`, without what is the person's.
fn files_in(dir: &Path, sub: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir.join(sub))? {
        let entry = entry?;
        let name = entry.file_name();
        let top = sub.as_os_str().is_empty();
        if top && [PERSONS, WORK].iter().any(|k| name.eq_ignore_ascii_case(k)) {
            continue;
        }
        let file = sub.join(name);
        if entry.file_type()?.is_dir() {
            files_in(dir, &file, files)?;
        } else {
            files.push(file);
        }
    }
    Ok(())
}

/// Unpack the checked `zip` beside the program in `dir`, ready for [`exchange`]. Nothing of the
/// program changes; when it fails, nothing is left of it.
pub fn prepare(zip: &File, dir: &Path) -> Result<(), Error> {
    let update = Update::of(dir);
    match update.items()? {
        // An update that waits and never began: this one takes its place.
        Some(items) if update.state(&items) == State::Waiting => {
            if !update.undo(&items) {
                return Err(in_use());
            }
        }
        Some(_) => return Err(in_use()),
        None => {}
    }
    update.sweep();
    // What an earlier one replaced may stay a while: a program that still runs, or a second name of
    // the one that runs now, which holds it. Anything else would be taken for this update's.
    let ours = [
        update.list(),
        update.undo_mark(),
        update.began_mark(),
        update.work.join("new"),
        update.work.join("in"),
    ];
    if ours.iter().any(|p| is_there(p)) {
        return Err(in_use());
    }
    update.bring(zip).inspect_err(|_| {
        update.forget();
    })
}

fn in_use() -> Error {
    Error::Io(std::io::Error::new(
        std::io::ErrorKind::ResourceBusy,
        "the files of an earlier update are still in use",
    ))
}

/// Put every waiting file in its place, once the program in `dir` has ended. When one can't be, the
/// folder is left as it was.
pub fn exchange(dir: &Path) -> Result<(), Error> {
    let update = Update::of(dir);
    let items = update
        .items()?
        .filter(|items| update.state(items) == State::Waiting)
        .ok_or_else(|| Error::Missing("update waiting beside the program".into()))?;
    if !items.iter().all(|i| is_there(&update.waiting(&i.path))) {
        update.undo(&items);
        return Err(Error::Missing("whole update beside the program".into()));
    }
    let done = disk::write(&update.began_mark(), "")
        .and_then(|()| items.iter().try_for_each(|item| update.put(item)));
    if let Err(e) = done {
        update.undo(&items);
        return Err(e.into());
    }
    Ok(())
}

/// Take away what [`prepare`] made in `dir`, as the person changed their mind.
pub fn abandon(dir: &Path) {
    let update = Update::of(dir);
    if let Ok(Some(items)) = update.items()
        && update.state(&items) == State::Waiting
    {
        update.undo(&items);
    }
}

/// How far an update of the program in `dir` is.
pub fn state(dir: &Path) -> State {
    let update = Update::of(dir);
    match update.items() {
        Ok(Some(items)) => update.state(&items),
        _ => State::None,
    }
}

/// The new version runs: the old files go. False when that has to wait for the next start.
pub fn confirm(dir: &Path) -> bool {
    match state(dir) {
        State::Placed => Update::of(dir).forget(),
        State::None => true,
        State::Waiting | State::GoingBack => false,
    }
}

/// Put a finished exchange back, as the new version ended before it confirmed. False when something
/// is in use: the next start goes on.
pub fn roll_back(dir: &Path) -> bool {
    let update = Update::of(dir);
    let Ok(Some(items)) = update.items() else {
        return false;
    };
    if update.state(&items) == State::Placed
        && let Err(e) = disk::write(&update.undo_mark(), "")
    {
        tracing::warn!("update: it can't be put back ({e})");
        return false;
    }
    update.undo(&items)
}

/// At a start of the program in `dir`, by the one copy that runs: what an update left is finished or
/// undone.
pub fn settle(dir: &Path) -> Settled {
    let update = Update::of(dir);
    let items = match update.items() {
        Ok(Some(items)) => items,
        // Stopped before it changed anything, or over.
        Ok(None) => {
            update.sweep();
            return Settled::Nothing;
        }
        Err(e) => {
            tracing::warn!("update: its list can't be used ({e})");
            return Settled::Later;
        }
    };
    match update.state(&items) {
        // Put back only as far as its mark: the new version is whole, and runs.
        State::Placed => {
            let _ = disk::remove_file(&update.undo_mark());
            Settled::Confirm
        }
        State::None | State::Waiting | State::GoingBack => {
            let began = update.began();
            if update.undo(&items) {
                if began {
                    Settled::Undone
                } else {
                    Settled::NeverBegan
                }
            } else {
                Settled::Later
            }
        }
    }
}

#[cfg(test)]
mod tests;
