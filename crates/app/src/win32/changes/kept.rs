//! Folders kept open while the files in them are worked on, so that a path is walked once for a
//! group of files and not once for each question about each of them (Run Cleaner, #19).
//!
//! What makes that as safe as walking again:
//!
//! - The folder and each one above it are open to be listed, **not shared for deletion**: Windows
//!   lets nobody rename, delete or swap one of them meanwhile (`tests/kept.rs` tries every way).
//!   One that can't be opened so isn't kept, and its files go the way they always went.
//! - One thing can still change under an open handle: a folder can be made a link, or marked as the
//!   cloud's. So each is asked again, by its handle, every time a file is reached through them;
//!   one that isn't a plain folder any more is [`ErrorKind::Changed`], and all are closed.
//! - What is remembered is a folder's own (its identity, its real path) and goes with its handle.
//!   Nothing is remembered of a file.
//! - All are closed when the engine's group ends, however it ends ([`System::keep_folders`]), and
//!   those that are in the way before a folder itself is moved or deleted ([`let_go`]).

use std::cell::RefCell;
use std::rc::{Rc, Weak};

use windows_sys::Win32::Storage::FileSystem::{
    FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE,
};

use super::take::Exposed;
use super::*;

/// How a folder is kept: listed, since Windows counts the sharing only of a handle that can do
/// something, and not shared for deletion.
pub(super) const KEPT: Relative<'static> = Relative {
    access: FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES,
    share: FILE_SHARE_READ | FILE_SHARE_WRITE,
    options: windows_sys::Wdk::Storage::FileSystem::FILE_DIRECTORY_FILE,
    ..STEP
};

/// How many are kept at once: the folder a file comes from and the one it goes to.
const MOST: usize = 2;

/// A folder and all those above it, the volume's root first.
struct Chain {
    parts: Parts,
    folders: Vec<(OwnedHandle, FileId)>,
    /// The folder's real path, as [`at_place`] compares it.
    place: String,
}

/// The folders kept for one group of changes, open as long as this lives.
#[derive(Default)]
pub(super) struct Group {
    chains: RefCell<Vec<Chain>>,
    /// Those that couldn't be kept: not tried again for each of their files.
    refused: RefCell<Vec<Parts>>,
}

thread_local! {
    /// This thread's group. It is the engine's: gone when the engine drops it.
    static GROUP: RefCell<Weak<Group>> = const { RefCell::new(Weak::new()) };
}

/// From now until what it returns is dropped, this thread keeps the folders it works in open.
pub(super) fn keep() -> Rc<Group> {
    let group = Rc::new(Group::default());
    GROUP.with(|g| *g.borrow_mut() = Rc::downgrade(&group));
    group
}

fn group() -> Option<Rc<Group>> {
    GROUP.with(|g| g.borrow().upgrade())
}

/// Whether it is a folder and nothing else by now. Asked under [`Exposed`], else a folder of the
/// cloud's looks like any other.
fn plain_folder(h: &OwnedHandle) -> bool {
    #[cfg(test)]
    ASKED.with(|a| a.borrow_mut().extend(mode_now()));
    super::super::entry_kind(h).ok() == Some(Kind::Folder)
}

impl Chain {
    fn open(parts: Parts) -> Option<Chain> {
        // A folder of the cloud's isn't kept: it has to look like one.
        let _exposed = Exposed::now();
        let root = super::super::open_path(&parts.root, KEPT.access, KEPT.share, true).ok()?;
        let mut folders: Vec<(OwnedHandle, FileId)> = Vec::with_capacity(parts.names.len() + 1);
        let id = identity(&root).ok()??;
        folders.push((root, id));
        for name in &parts.names {
            let next = open_in(&folders.last()?.0, name, &KEPT).ok()?;
            if !plain_folder(&next) {
                return None;
            }
            let id = identity(&next).ok()??;
            folders.push((next, id));
        }
        // Read once all are held: none of the names in it can change any more.
        let last = &folders.last()?.0;
        if !at_place(last, &parts) {
            return None;
        }
        let place = fold(&super::super::final_path(last).ok()?);
        Some(Chain {
            parts,
            folders,
            place,
        })
    }

    /// Whether the folder of the first `n` names of `parts`, written the same way, is in it.
    fn has(&self, parts: &Parts, n: usize) -> bool {
        self.parts.root == parts.root && self.parts.names.get(..n) == Some(&parts.names[..n])
    }
}

/// The folder of the first `n` names of `parts`, kept open from now on; none where it isn't kept.
/// [`ErrorKind::Changed`] when it or one above it isn't a plain folder any more.
pub(super) fn folder(parts: &Parts, n: usize) -> Option<SysResult<OwnedHandle>> {
    let group = group()?;
    if !group.chains.borrow().iter().any(|c| c.has(parts, n)) {
        let wanted = Parts {
            names: parts.names[..n].to_vec(),
            ..parts.clone()
        };
        if group.refused.borrow().contains(&wanted) {
            return None;
        }
        let Some(chain) = Chain::open(wanted.clone()) else {
            group.refused.borrow_mut().push(wanted);
            return None;
        };
        let mut chains = group.chains.borrow_mut();
        if chains.len() == MOST {
            chains.remove(0);
        }
        chains.push(chain);
    }
    let mut chains = group.chains.borrow_mut();
    // The one used last stays longest.
    let at = chains.iter().position(|c| c.has(parts, n))?;
    chains[at..].rotate_left(1);
    let chain = chains.last()?;
    let still = {
        let _exposed = Exposed::now();
        chain.folders[..=n].iter().all(|(h, _)| plain_folder(h))
    };
    if !still {
        chains.clear();
        return Some(Err(changed(
            "a folder on its way was made a link while it was worked in",
        )));
    }
    let h = chain.folders[n].0.try_clone();
    Some(h.map_err(|e| io_error(&e, "its folder's handle couldn't be copied")))
}

/// The identity of the folder at `parts`, when it is kept and still a plain folder.
pub(super) fn id_of(parts: &Parts) -> Option<FileId> {
    let group = group()?;
    let _exposed = Exposed::now();
    let chains = group.chains.borrow();
    let n = parts.names.len();
    let (h, id) = &chains.iter().find(|c| c.has(parts, n))?.folders[n];
    plain_folder(h).then_some(*id)
}

/// The entry at `parts`, opened as `how` says in its folder, when that is kept already.
pub(super) fn open_file(parts: &Parts, how: &Relative<'_>) -> Option<SysResult<OwnedHandle>> {
    let name = parts.name()?;
    let n = parts.names.len() - 1;
    let kept = group()?.chains.borrow().iter().any(|c| c.has(parts, n));
    if !kept {
        return None;
    }
    Some(folder(parts, n)?.and_then(|h| open_in(&h, name, how)))
}

/// The real path of what is at `parts`, when it or its folder is kept and its name is its long one.
pub(super) fn place_of(parts: &Parts) -> Option<String> {
    let group = group()?;
    let chains = group.chains.borrow();
    let n = parts.names.len();
    chains.iter().find_map(|c| match c.parts.names.len() {
        all if all == n && c.has(parts, n) => Some(c.place.clone()),
        all if all + 1 == n && c.has(parts, all) => {
            let name = fold(Path::new(parts.name()?));
            Some(format!("{}\\{name}", c.place.trim_end_matches('\\')))
        }
        _ => None,
    })
}

/// Closes what is kept of the folder with this identity, which is to be moved or deleted.
pub(super) fn let_go(of: FileId) {
    if let Some(group) = group() {
        let holds = |c: &Chain| c.folders.iter().any(|(_, id)| id.same(&of));
        group.chains.borrow_mut().retain(|c| !holds(c));
    }
}

/// Closes all of them: before what can take long (a big file copied), so that nobody waits for a
/// folder meanwhile. The next question opens them again.
pub(super) fn let_go_of_all() {
    if let Some(group) = group() {
        group.chains.borrow_mut().clear();
    }
}

#[cfg(test)]
thread_local! {
    /// Tests: how this thread saw the cloud's folders each time one was asked ([`mode_now`]).
    pub(super) static ASKED: RefCell<Vec<i8>> = const { RefCell::new(Vec::new()) };
}

/// Tests: how this thread sees the cloud's files and folders now.
#[cfg(test)]
fn mode_now() -> Option<i8> {
    let now = super::take::swap_mode(2)?;
    super::take::swap_mode(now);
    Some(now)
}

/// Tests: how many handles this thread keeps now.
#[cfg(test)]
pub(super) fn open_now() -> usize {
    let count = |g: Rc<Group>| g.chains.borrow().iter().map(|c| c.folders.len()).sum();
    group().map_or(0, count)
}
