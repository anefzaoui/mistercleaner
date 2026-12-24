//! The files of one set moved together, by handles held from before the first one moves until all have
//! (Run Cleaner, #19): the Windows side of [`System::take_set`] and [`System::put_back_set`], whose
//! contract is the trait's documentation. Windows has no move of several files in one step: what a
//! power cut leaves in between is settled by the engine at the next start.

use super::take::{exposed, open_checked, open_held};
use super::*;
use crate::cleaning::contents::hold_lock;
use mcl_changes::in_the_way;
use mcl_cleaners::sets::Lock;

/// A file of the set, open alone.
struct Open {
    h: OwnedHandle,
    /// Its extra streams, held with it.
    _streams: Vec<OwnedHandle>,
    /// The folder it is in, and its name there.
    home: OwnedHandle,
    name: OsString,
    /// Its own rights, when they are to be changed.
    rights: Option<String>,
}

#[cfg(test)]
thread_local! {
    /// Called with how many files of the set have moved: before each move, and after the last. For the
    /// tests, which do then what another program could.
    pub(super) static MOVED: std::cell::RefCell<Option<Box<dyn FnMut(usize)>>> =
        const { std::cell::RefCell::new(None) };
}

fn moved(_count: usize) {
    #[cfg(test)]
    MOVED.with_borrow_mut(|hook| {
        if let Some(hook) = hook {
            hook(_count);
        }
    });
}

/// The folders a set goes into, each opened once, and what was made on the way.
#[derive(Default)]
struct Folders {
    open: Vec<(PathBuf, OwnedHandle)>,
    made: Vec<Made>,
}

impl Folders {
    /// The folder `to` goes into, by its place in `open`; `into` as for [`destination`], or a folder made
    /// here for a file before it.
    fn of(&mut self, to: &Parts, into: FileId) -> SysResult<usize> {
        let folder = to
            .parent()
            .ok_or_else(|| invalid("a drive's own folder"))?
            .verbatim();
        if let Some(i) = self.open.iter().position(|(path, _)| *path == folder) {
            return Ok(i);
        }
        let ours = self.made.iter().flat_map(|m| &m.0).filter_map(|m| m.id);
        let mut found = destination(to, Some(into));
        for id in ours {
            if found.as_ref().is_err_and(|e| e.kind == ErrorKind::Changed) {
                found = destination(to, Some(id));
            }
        }
        let (h, made) = found?;
        self.made.push(made);
        self.open.push((folder, h));
        Ok(self.open.len() - 1)
    }

    /// What was made removed again, the last first.
    fn undo(self) {
        drop(self.open);
        for made in self.made.into_iter().rev() {
            made.undo();
        }
    }
}

/// Nothing that belongs to the set by its name is there but `own`.
fn nothing_else(sys: &Win32System, names: &[Names], own: &[&Path]) -> Result<(), SetError> {
    match in_the_way(names, own, |folder, below| entries(sys, folder, below)) {
        Ok(None) => Ok(()),
        Ok(Some(found)) => Err(SetError::other(found)),
        Err(e) => Err(SetError::at(0, e)),
    }
}

fn same_volume(from: &Parts, to: &Parts) -> SysResult<()> {
    if fold(&from.root) == fold(&to.root) {
        return Ok(());
    }
    let why = "a move to another volume";
    Err(SysError::new(ErrorKind::Unsupported, why))
}

/// Each file moved in turn with `step`, and when one can't be, the ones before it (and it, when it had
/// moved: the `true` of `step`'s error) brought back with `back`, the last first.
fn all_or_none(
    count: usize,
    mut step: impl FnMut(usize) -> Result<(), (SysError, bool)>,
    mut back: impl FnMut(usize) -> SysResult<()>,
) -> Result<(), SetError> {
    for at in 0..count {
        moved(at);
        let Err((error, it_moved)) = step(at) else {
            continue;
        };
        let mut failed = SetError::at(at, error);
        for i in (0..at + usize::from(it_moved)).rev() {
            if let Err(e) = back(i) {
                tracing::error!(file = i, error = %e.log_form(), "a file of a set couldn't go back");
                failed.apart.insert(0, i);
            }
        }
        return Err(failed);
    }
    moved(count);
    Ok(())
}

/// [`System::take_set`].
pub(super) fn take_set(
    sys: &Win32System,
    set: &[Going<'_>],
    into: FileId,
    names: &[Names],
) -> Result<(), SetError> {
    let _exposed = exposed();
    let mut open = Vec::with_capacity(set.len());
    for (at, g) in set.iter().enumerate() {
        let one = || -> SysResult<Open> {
            let (from, to) = (Parts::of(g.from)?, Parts::of(g.to)?);
            same_volume(&from, &to)?;
            let last = from.names.len().checked_sub(1);
            let home = through(&from, last.ok_or_else(|| invalid("a drive's own folder"))?)?;
            let locks = g.lock.is_some();
            let (h, streams) = open_checked((&home, &from), g.seen, g.security, locks, g.database)?;
            let rights = locks.then(|| file_sddl(&h)).transpose()?;
            let name = from.name().unwrap_or_default().to_owned();
            Ok(Open {
                h,
                _streams: streams,
                home,
                name,
                rights,
            })
        };
        open.push(one().map_err(|e| SetError::at(at, e))?);
    }
    let own: Vec<&Path> = set.iter().map(|g| g.from).collect();
    nothing_else(sys, names, &own)?;
    let mut folders = Folders::default();
    let step = |at: usize| {
        let (g, f) = (&set[at], &open[at]);
        let stays = |e| (e, false);
        let to = Parts::of(g.to).map_err(stays)?;
        let i = folders.of(&to, into).map_err(stays)?;
        let name = to.name().unwrap_or_default();
        rename_into(&f.h, &folders.open[i].1, name).map_err(stays)?;
        let lock = || -> SysResult<()> {
            let Some(lock) = g.lock else { return Ok(()) };
            set_file_sddl(&f.h, lock)?;
            // Another name made since it was compared: the rights are that one's too.
            if let Some(own) = &f.rights
                && by_handle(&f.h)?.nNumberOfLinks > 1
            {
                set_file_sddl(&f.h, own)?;
            }
            Ok(())
        };
        lock().map_err(|e| (e, true))
    };
    let back = |i: usize| {
        let f = &open[i];
        if let Some(own) = &f.rights {
            // As it was, or it stays held: at its place its program couldn't open it.
            set_file_sddl(&f.h, own)?;
        }
        rename_into(&f.h, &f.home, &f.name)
    };
    let done = all_or_none(set.len(), step, back);
    if done.as_ref().is_err_and(|e| e.apart.is_empty()) {
        drop(open);
        folders.undo();
    }
    done
}

/// [`System::put_back_set`].
pub(super) fn put_back_set(
    sys: &Win32System,
    set: &[Coming<'_>],
    names: &[Names],
    own: &[Staying<'_>],
) -> Result<(), SetError> {
    let _exposed = exposed();
    // Those at their places already, before anything is put beside them.
    let mut _staying = Vec::with_capacity(own.len());
    for s in own {
        let one = || -> SysResult<_> {
            let at = Parts::of(s.path)?;
            let last = at.names.len().checked_sub(1);
            let home = through(&at, last.ok_or_else(|| invalid("a drive's own folder"))?)?;
            let held = open_held(&home, at.name().unwrap_or_default(), false)?;
            verify(&held.0, &at, s.id, false)?;
            Ok(held)
        };
        _staying.push(one().map_err(|e| SetError::at(0, e))?);
    }
    let mut open = Vec::with_capacity(set.len());
    for (at, c) in set.iter().enumerate() {
        let one = || -> SysResult<Open> {
            let (from, to) = (Parts::of(c.from)?, Parts::of(c.to)?);
            same_volume(&from, &to)?;
            let last = from.names.len().checked_sub(1);
            let home = through(&from, last.ok_or_else(|| invalid("a drive's own folder"))?)?;
            let name = from.name().unwrap_or_default().to_owned();
            let locks = c.security.is_some() || c.lock.is_some();
            let (h, streams) = open_held(&home, &name, locks)?;
            verify(&h, &from, c.id, false)?;
            if sys.path_info(c.to)?.is_some() {
                let why = "its place is taken";
                return Err(SysError::new(ErrorKind::AlreadyExists, why));
            }
            Ok(Open {
                h,
                _streams: streams,
                home,
                name,
                rights: c.lock.map(str::to_owned),
            })
        };
        open.push(one().map_err(|e| SetError::at(at, e))?);
    }
    let own: Vec<&Path> = own
        .iter()
        .map(|s| s.path)
        .chain(set.iter().map(|c| c.to))
        .collect();
    nothing_else(sys, names, &own)?;
    let mut folders = Folders::default();
    let lock_again = |f: &Open| {
        if let Some(lock) = &f.rights
            && let Err(e) = set_file_sddl(&f.h, lock)
        {
            // Tried again at the next start.
            tracing::warn!(error = %e.log_form(), "held unlocked");
        }
    };
    let step = |at: usize| {
        let (c, f) = (&set[at], &open[at]);
        let one = || -> SysResult<()> {
            let to = Parts::of(c.to)?;
            let i = folders.of(&to, c.into)?;
            if let Some(own) = c.security {
                set_file_sddl(&f.h, own)?;
            }
            rename_into(&f.h, &folders.open[i].1, to.name().unwrap_or_default())
        };
        let mut one = one;
        one().map_err(|e| {
            lock_again(f);
            (e, false)
        })
    };
    let back = |i: usize| {
        let f = &open[i];
        rename_into(&f.h, &f.home, &f.name)?;
        lock_again(f);
        Ok(())
    };
    let done = all_or_none(set.len(), step, back);
    if done.as_ref().is_err_and(|e| e.apart.is_empty()) {
        drop(open);
        folders.undo();
    }
    done
}

/// [`System::closed`].
pub(super) fn closed(locks: &[PathBuf]) -> SysResult<Box<dyn std::any::Any>> {
    let mut held = Vec::with_capacity(locks.len());
    for lock in locks {
        let failed = |kind, why: &str| Err(SysError::new(kind, why.to_owned()));
        match hold_lock(lock) {
            Ok(file) => held.push(file),
            Err(Lock::Free | Lock::NotThere) => {}
            Err(Lock::Held) => return failed(ErrorKind::InUse, "its program is open"),
            Err(Lock::Unknown) => {
                // Its folder went with the program's files: nobody can have it open.
                let gone = lock.parent().is_some_and(|dir| {
                    std::fs::symlink_metadata(dir)
                        .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
                });
                if !gone {
                    return failed(
                        ErrorKind::Other,
                        "whether its program is open can't be told",
                    );
                }
            }
        }
    }
    Ok(Box::new(held))
}

/// [`System::entries`].
pub(super) fn entries(sys: &Win32System, folder: &Path, below: bool) -> SysResult<Vec<Entry>> {
    if sys.link_on_path(folder)?.is_some() {
        return Err(changed("a link is on the way to a folder of the set"));
    }
    let mut found = Vec::new();
    // Each folder, as Windows opens it and as it is spelled in the answer.
    let mut todo = vec![(Parts::of(folder)?.verbatim(), folder.to_owned())];
    while let Some((real, shown)) = todo.pop() {
        let failed = |e: std::io::Error| io_error(&e, "a folder of the set couldn't be listed");
        let list = match std::fs::read_dir(&real) {
            Ok(list) => list,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(failed(e)),
        };
        for entry in list {
            let entry = entry.map_err(failed)?;
            let name = entry.file_name();
            // A link counts as what it is, no folder: it isn't entered.
            let is_folder = entry.file_type().map_err(failed)?.is_dir();
            if is_folder && below {
                todo.push((real.join(&name), shown.join(&name)));
            }
            found.push(Entry {
                path: shown.join(&name),
                folder: is_folder,
            });
        }
    }
    Ok(found)
}
