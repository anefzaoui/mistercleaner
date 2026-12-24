//! The walk: several threads take folders from one list until it is empty. A folder is listed by a
//! [`Source`] (this PC's in the app, a made-up tree in tests), which never follows a link.
//!
//! - Links and mount points are counted and left alone.
//! - A file with several names (hard links) is counted at the first one found; which one that is
//!   may differ from one walk to the next.
//! - What is kept online only takes no space here: it is counted apart, and a folder like that isn't
//!   opened, as its list may have to be fetched.
//! - A folder that can't be read is counted, and the walk goes on.

use std::collections::{BinaryHeap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

use crate::kinds::{Kind, Kinds};
use crate::report::{FileRow, Folder, LeftOut, MOST_FILES, Report};

/// What an entry of a folder is, as far as the walk cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    File,
    Folder,
    /// Leads somewhere else: a symbolic link, a junction, a mounted volume.
    Link,
    /// Its content isn't on this PC.
    OnlineFile,
    /// Its list isn't on this PC, or not whole.
    OnlineFolder,
}

/// One entry of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: OsString,
    pub what: What,
    /// How long the file is.
    pub size: u64,
    /// What it takes on the disk: less when compressed or sparse, more by the last cluster's rest.
    pub on_disk: u64,
    /// When it was last written, in 100-nanosecond steps since 1601 (UTC); 0: not known.
    pub modified: u64,
    /// The file's number on its volume, the same under each of its names; none where the file
    /// system's numbers can't be trusted for that.
    pub id: Option<u64>,
}

/// Lists folders.
pub trait Source: Sync {
    /// Gives each entry of `dir` to `each`, until that says `false`. An error may come after some
    /// entries were given: they count.
    fn list(&self, dir: &Path, each: &mut dyn FnMut(Entry) -> bool) -> Result<(), String>;
}

/// What to look through.
#[derive(Clone, Debug)]
pub struct Ask {
    /// The folder, with every link on the way resolved: paths are compared as text with
    /// [`Ask::left_out`], and both come from such a folder.
    pub root: PathBuf,
    /// Only files of these kinds count.
    pub kinds: Kinds,
    /// Files and folders passed over.
    pub left_out: Vec<LeftOut>,
    pub threads: usize,
}

/// How far a walk is, for the page to read while it goes on; and the way to end it.
#[derive(Debug, Default)]
pub struct Progress {
    files: AtomicU64,
    folders: AtomicU64,
    on_disk: AtomicU64,
    stop: AtomicBool,
}

impl Progress {
    /// Files counted, folders listed, and the space the files take.
    pub fn now(&self) -> (u64, u64, u64) {
        let of = |n: &AtomicU64| n.load(Ordering::Relaxed);
        (of(&self.files), of(&self.folders), of(&self.on_disk))
    }

    /// Ends the walk: each thread sees it at its next entry.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

/// How a walk ended.
#[derive(Debug)]
pub enum Outcome {
    Done(Box<Report>),
    Stopped,
    /// The folder itself couldn't be listed, and why.
    Unread(String),
}

/// What the threads share.
struct Shared {
    /// Folders to list: the place in `folders`, and the path.
    todo: Vec<(u32, PathBuf)>,
    /// How many are being listed: they may still add to `todo`.
    busy: usize,
    folders: Vec<Folder>,
    /// The first folder's error, if it had one.
    first: Option<String>,
    /// A thread ended by a panic: the others stop too.
    broken: bool,
}

struct Team<'a> {
    source: &'a dyn Source,
    ask: &'a Ask,
    left_out: HashSet<&'a Path>,
    /// The numbers of the files left out on this volume.
    left_ids: HashSet<u64>,
    progress: &'a Progress,
    shared: Mutex<Shared>,
    more: Condvar,
    /// The files counted that may have further names, in parts so the threads seldom wait.
    seen: [Mutex<HashSet<u64>>; 64],
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A folder in hand: given back when it is done, by a panic too, so no other thread waits for it.
struct Hold<'a, 'b>(&'a Team<'b>);

impl Drop for Hold<'_, '_> {
    fn drop(&mut self) {
        let mut s = lock(&self.0.shared);
        s.busy -= 1;
        s.broken |= std::thread::panicking();
        drop(s);
        self.0.more.notify_all();
    }
}

/// The largest files of each kind one thread has met, the smallest of them on top.
type Top = [BinaryHeap<std::cmp::Reverse<FileRow>>; Kind::COUNT];

impl Team<'_> {
    /// The next folder to list; none when all are done, or the walk is to end.
    fn next(&self) -> Option<(u32, PathBuf)> {
        let mut s = lock(&self.shared);
        loop {
            if self.progress.stopped() || s.broken {
                return None;
            }
            if let Some(folder) = s.todo.pop() {
                s.busy += 1;
                return Some(folder);
            }
            if s.busy == 0 {
                return None;
            }
            s = self.more.wait(s).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn work(&self) -> Top {
        let mut top = Top::default();
        while let Some((at, dir)) = self.next() {
            let _hold = Hold(self);
            self.folder(at, &dir, &mut top);
        }
        top
    }

    fn folder(&self, at: u32, dir: &Path, top: &mut Top) {
        let mut own = Folder::default();
        let mut inside: Vec<OsString> = Vec::new();
        let listed = self.source.list(dir, &mut |e| {
            if self.progress.stopped() {
                return false;
            }
            if e.name == "." || e.name == ".." {
                return true;
            }
            if !self.left_out.is_empty() && self.left_out.contains(dir.join(&e.name).as_path()) {
                own.left_out += 1;
                return true;
            }
            match e.what {
                What::Folder => inside.push(e.name),
                What::Link => own.links += 1,
                What::OnlineFolder => own.online_folders += 1,
                What::File | What::OnlineFile => self.file(at, e, &mut own, top),
            }
            true
        });
        self.progress.folders.fetch_add(1, Ordering::Relaxed);
        let mut s = lock(&self.shared);
        if let Err(why) = listed {
            own.unread = true;
            if at == 0 {
                s.first = Some(why);
            }
        }
        for name in inside {
            let id = s.folders.len() as u32;
            s.todo.push((id, dir.join(&name)));
            s.folders.push(Folder {
                name,
                parent: Some(at),
                ..Folder::default()
            });
        }
        let folder = &mut s.folders[at as usize];
        let (name, parent) = (std::mem::take(&mut folder.name), folder.parent);
        *folder = Folder {
            name,
            parent,
            ..own
        };
    }

    fn file(&self, at: u32, e: Entry, own: &mut Folder, top: &mut Top) {
        let kind = Kind::of(&e.name);
        if !self.ask.kinds.has(kind) {
            return;
        }
        if e.what == What::OnlineFile {
            // What part of it is here isn't told apart: none of it counts as space used.
            own.online.add(e.size, 0);
            return;
        }
        if e.id.is_some_and(|id| self.left_ids.contains(&id)) {
            own.left_out += 1;
            return;
        }
        if let Some(id) = e.id
            && !lock(&self.seen[(id % self.seen.len() as u64) as usize]).insert(id)
        {
            own.more_names += 1;
            return;
        }
        own.add(kind, e.size, e.on_disk);
        self.progress.files.fetch_add(1, Ordering::Relaxed);
        self.progress
            .on_disk
            .fetch_add(e.on_disk, Ordering::Relaxed);
        let row = FileRow {
            on_disk: e.on_disk,
            size: e.size,
            modified: e.modified,
            kind,
            folder: at,
            name: e.name,
            id: e.id,
        };
        let heap = &mut top[kind as usize];
        if heap.len() < MOST_FILES {
            heap.push(std::cmp::Reverse(row));
        } else if heap.peek().is_some_and(|least| row > least.0) {
            heap.pop();
            heap.push(std::cmp::Reverse(row));
        }
    }
}

/// Looks through `ask.root` and everything under it.
pub fn walk(source: &dyn Source, ask: &Ask, progress: &Progress) -> Outcome {
    let team = Team {
        source,
        ask,
        left_out: ask.left_out.iter().map(|l| l.path.as_path()).collect(),
        // Another drive has files of its own with the same numbers.
        left_ids: ask
            .left_out
            .iter()
            .filter(|l| l.path.components().next() == ask.root.components().next())
            .filter_map(|l| l.id)
            .collect(),
        progress,
        shared: Mutex::new(Shared {
            todo: vec![(0, ask.root.clone())],
            busy: 0,
            folders: vec![Folder::default()],
            first: None,
            broken: false,
        }),
        more: Condvar::new(),
        seen: std::array::from_fn(|_| Mutex::default()),
    };
    // A panic in a thread comes out here, once the others have ended.
    let tops: Vec<Top> = std::thread::scope(|s| {
        let team = &team;
        let threads: Vec<_> = (0..ask.threads.max(1))
            .filter_map(|_| {
                std::thread::Builder::new()
                    .name("mcl-disk".into())
                    .spawn_scoped(s, move || team.work())
                    .ok()
            })
            .collect();
        // With no thread to be had, this one does it.
        let mut tops = Vec::new();
        if threads.is_empty() {
            tops.push(team.work());
        }
        for t in threads {
            tops.push(t.join().unwrap_or_else(|p| std::panic::resume_unwind(p)));
        }
        tops
    });
    if progress.stopped() {
        return Outcome::Stopped;
    }
    let shared = team
        .shared
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    let nothing = shared.folders.len() == 1 && shared.folders[0].is_empty();
    if let Some(why) = shared.first.filter(|_| nothing) {
        return Outcome::Unread(why);
    }
    let files = tops.into_iter().flatten().flatten().map(|r| r.0).collect();
    Outcome::Done(Box::new(Report::new(
        ask.root.clone(),
        shared.folders,
        files,
    )))
}
