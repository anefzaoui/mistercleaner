//! A made-up disk: folders, files with their bytes, links, hard links, files kept online, and other
//! programs that change something in the middle. It opens nothing real.

use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::disk::{Content, Disk, Entry, Facts, Fail, Identity, Kind, Place};
use crate::rules::normal;

/// The time the made-up files were written, unless a test says otherwise: 17 December 2026.
pub const WRITTEN: u64 = 134_419_392_000_000_000;

#[derive(Clone, Debug, Default)]
struct Body {
    bytes: Arc<Vec<u8>>,
    modified: u64,
    /// How many hold it: nobody may change it then.
    held: usize,
    /// Can't be opened, and why.
    fails: Option<Fail>,
}

#[derive(Clone, Debug)]
enum What {
    Folder(u128),
    File(u128),
    /// A link to another place.
    Link(PathBuf),
    Online(u64),
}

#[derive(Clone, Debug)]
struct Node {
    path: PathBuf,
    what: What,
    read_only: bool,
    hidden: bool,
    system: bool,
}

type Hook = Box<dyn FnOnce(&FakeDisk) + Send>;

#[derive(Default)]
struct State {
    nodes: BTreeMap<String, Node>,
    bodies: BTreeMap<u128, Body>,
    next: u128,
    /// Every path that was opened for its bytes, in order.
    opened: Vec<PathBuf>,
    listed: Vec<PathBuf>,
    /// Run when this file has been opened that many times more.
    hooks: Vec<(String, usize, Hook)>,
    /// Drives (`e:`) that keep no lasting ids.
    without_ids: Vec<String>,
    /// Folders that can't be opened, or can't be told apart.
    closed: Vec<(String, Fail)>,
    /// Folders with the number of another one.
    same_ids: Vec<(String, Identity)>,
}

/// The disk. Clones are the same one.
#[derive(Clone, Default)]
pub struct FakeDisk(Arc<Mutex<State>>);

impl FakeDisk {
    pub fn new() -> FakeDisk {
        FakeDisk::default()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn put(&self, path: &str, what: What) {
        let path = PathBuf::from(path);
        for above in path.ancestors().skip(1) {
            let mut st = self.state();
            if !st.nodes.contains_key(&normal(above)) {
                st.next += 1;
                let what = What::Folder(st.next);
                st.nodes.insert(normal(above), node(above, what));
            }
        }
        self.state().nodes.insert(normal(&path), node(&path, what));
    }

    pub fn folder(self, path: &str) -> FakeDisk {
        let id = self.id();
        self.put(path, What::Folder(id));
        self
    }

    fn id(&self) -> u128 {
        let mut st = self.state();
        st.next += 1;
        st.next
    }

    pub fn file(self, path: &str, bytes: impl AsRef<[u8]>) -> FakeDisk {
        self.write(path, bytes);
        self
    }

    /// Writes a new file, or another content into the file that is there. Whether it could: not
    /// while somebody holds it.
    pub fn write(&self, path: &str, bytes: impl AsRef<[u8]>) -> bool {
        let there = self.body_of(path);
        let id = there.unwrap_or_else(|| self.id());
        {
            let mut st = self.state();
            let body = st.bodies.entry(id).or_default();
            if body.held > 0 {
                return false;
            }
            body.bytes = Arc::new(bytes.as_ref().to_vec());
            body.modified = if there.is_some() {
                body.modified + 10_000_000
            } else {
                WRITTEN
            };
        }
        if there.is_none() {
            self.put(path, What::File(id));
        }
        true
    }

    /// Another content of the same length, and the old time put back: only the bytes tell.
    pub fn write_unseen(&self, path: &str, bytes: impl AsRef<[u8]>) {
        let id = self.body_of(path).expect("a file");
        self.state().bodies.get_mut(&id).unwrap().bytes = Arc::new(bytes.as_ref().to_vec());
    }

    fn body_of(&self, path: &str) -> Option<u128> {
        match self.state().nodes.get(&normal(Path::new(path)))?.what {
            What::File(id) => Some(id),
            _ => None,
        }
    }

    /// When the file was written.
    pub fn written(self, path: &str, modified: u64) -> FakeDisk {
        let id = self.body_of(path).expect("a file");
        self.state().bodies.get_mut(&id).unwrap().modified = modified;
        self
    }

    /// A second name of one file.
    pub fn hard_link(self, file: &str, new: &str) -> FakeDisk {
        let id = self.body_of(file).expect("a file");
        self.put(new, What::File(id));
        self
    }

    /// A junction or symbolic link.
    pub fn link(self, path: &str, to: &str) -> FakeDisk {
        self.put(path, What::Link(to.into()));
        self
    }

    pub fn online(self, path: &str, size: u64) -> FakeDisk {
        self.put(path, What::Online(size));
        self
    }

    /// The file or folder with these marks: read-only, hidden, system.
    pub fn marked(self, path: &str, read_only: bool, hidden: bool, system: bool) -> FakeDisk {
        if let Some(n) = self.state().nodes.get_mut(&normal(Path::new(path))) {
            (n.read_only, n.hidden, n.system) = (read_only, hidden, system);
        }
        self
    }

    /// The drive (`E:`) keeps no lasting ids.
    pub fn without_ids(self, drive: &str) -> FakeDisk {
        self.state().without_ids.push(drive.to_lowercase());
        self
    }

    /// Folder `other` has the number of `folder`, drive and all: as on a copy of a drive.
    pub fn same_ids(self, folder: &str, other: &str) -> FakeDisk {
        let place = self.folder_id(folder).expect("a folder with a number");
        let other = normal(Path::new(other));
        self.state().same_ids.push((other, place));
        self
    }

    fn folder_id(&self, path: &str) -> Option<Identity> {
        let st = self.state();
        match st.nodes.get(&normal(Path::new(path)))?.what {
            What::Folder(id) => FakeDisk::identity(&st, Path::new(path), id),
            _ => None,
        }
    }

    /// The file or folder can't be opened.
    pub fn closed(self, path: &str, fail: Fail) -> FakeDisk {
        match self.body_of(path) {
            Some(id) => self.state().bodies.get_mut(&id).unwrap().fails = Some(fail),
            None => self.state().closed.push((normal(Path::new(path)), fail)),
        }
        self
    }

    /// Takes a file away. Whether it could: not while somebody holds it.
    pub fn delete(&self, path: &str) -> bool {
        if let Some(id) = self.body_of(path)
            && self.state().bodies.get(&id).is_some_and(|b| b.held > 0)
        {
            return false;
        }
        self.state()
            .nodes
            .remove(&normal(Path::new(path)))
            .is_some()
    }

    /// Runs `f` right before the file is opened, after `passes` more openings.
    pub fn before_open(
        &self,
        path: &str,
        passes: usize,
        f: impl FnOnce(&FakeDisk) + Send + 'static,
    ) {
        let key = normal(Path::new(path));
        self.state().hooks.push((key, passes, Box::new(f)));
    }

    pub fn is_held(&self, path: &str) -> bool {
        let id = self.body_of(path);
        id.is_some_and(|id| self.state().bodies[&id].held > 0)
    }

    /// The files opened for their bytes, in order.
    pub fn opened(&self) -> Vec<PathBuf> {
        self.state().opened.clone()
    }

    pub fn listed(&self) -> Vec<PathBuf> {
        self.state().listed.clone()
    }

    fn identity(st: &State, path: &Path, id: u128) -> Option<Identity> {
        let key = normal(path);
        if let Some((_, same)) = st.same_ids.iter().find(|(p, _)| *p == key) {
            return Some(*same);
        }
        let drive = key.get(..2)?;
        let volume = u64::from(drive.as_bytes()[0]);
        (!st.without_ids.iter().any(|d| d == drive)).then_some(Identity { volume, id })
    }

    /// `path` with the links on its way followed, its last part's too with `last`.
    fn follow(st: &State, path: &Path, last: bool) -> PathBuf {
        let mut path = path.to_path_buf();
        for _ in 0..8 {
            let link = path.ancestors().skip(usize::from(!last)).find_map(|a| {
                match &st.nodes.get(&normal(a))?.what {
                    What::Link(to) => Some((a.to_path_buf(), to.clone())),
                    _ => None,
                }
            });
            let Some((at, to)) = link else { break };
            let rest = path
                .strip_prefix(&at)
                .unwrap_or(Path::new(""))
                .to_path_buf();
            path = if rest.as_os_str().is_empty() {
                to
            } else {
                to.join(rest)
            };
        }
        path
    }

    fn place(&self, path: &Path, last: bool) -> Result<Place, Fail> {
        let st = self.state();
        let real = FakeDisk::follow(&st, path, last);
        let key = normal(&real);
        if let Some((_, fail)) = st.closed.iter().find(|(p, _)| *p == key) {
            return Err(*fail);
        }
        let node = st.nodes.get(&key).ok_or(Fail::Gone)?;
        let What::Folder(id) = node.what else {
            return Err(Fail::Other);
        };
        Ok(Place {
            real: node.path.clone(),
            identity: FakeDisk::identity(&st, &real, id),
        })
    }

    fn content(&self, path: &Path, hold: bool) -> Result<Box<dyn Content + '_>, Fail> {
        let key = normal(path);
        let due = {
            let mut st = self.state();
            st.opened.push(path.to_path_buf());
            let mut due = Vec::new();
            for (_, passes, _) in st.hooks.iter_mut().filter(|h| h.0 == key) {
                *passes = passes.wrapping_sub(1);
            }
            while let Some(i) = st.hooks.iter().position(|h| h.1 == usize::MAX) {
                due.push(st.hooks.remove(i).2);
            }
            due
        };
        for f in due {
            f(self);
        }
        let mut st = self.state();
        let real = FakeDisk::follow(&st, path, false);
        let node = st.nodes.get(&normal(&real)).ok_or(Fail::Gone)?;
        let What::File(id) = node.what else {
            return Err(Fail::Other);
        };
        let body = st.bodies.get_mut(&id).ok_or(Fail::Gone)?;
        if let Some(fail) = body.fails {
            return Err(fail);
        }
        body.held += usize::from(hold);
        Ok(Box::new(Open {
            bytes: body.bytes.clone(),
            at: 0,
            id,
            path: real,
            hold,
            disk: self.clone(),
        }))
    }
}

fn node(path: &Path, what: What) -> Node {
    Node {
        path: path.to_path_buf(),
        what,
        read_only: false,
        hidden: false,
        system: false,
    }
}

struct Open {
    bytes: Arc<Vec<u8>>,
    at: usize,
    id: u128,
    path: PathBuf,
    hold: bool,
    disk: FakeDisk,
}

impl Read for Open {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let rest = &self.bytes[self.at.min(self.bytes.len())..];
        let n = rest.len().min(buf.len());
        buf[..n].copy_from_slice(&rest[..n]);
        self.at += n;
        Ok(n)
    }
}

impl Seek for Open {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let len = self.bytes.len() as i64;
        let at = match to {
            SeekFrom::Start(n) => n as i64,
            SeekFrom::End(n) => len + n,
            SeekFrom::Current(n) => self.at as i64 + n,
        };
        self.at = at.max(0) as usize;
        Ok(self.at as u64)
    }
}

impl Content for Open {
    fn facts(&self) -> Result<Facts, Fail> {
        let st = self.disk.state();
        let body = &st.bodies[&self.id];
        let names = |n: &&Node| matches!(n.what, What::File(id) if id == self.id);
        Ok(Facts {
            identity: FakeDisk::identity(&st, &self.path, self.id),
            links: st.nodes.values().filter(names).count() as u32,
            size: body.bytes.len() as u64,
            modified: body.modified,
        })
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        if self.hold
            && let Some(b) = self.disk.state().bodies.get_mut(&self.id)
        {
            b.held -= 1;
        }
    }
}

impl Disk for FakeDisk {
    fn resolve(&self, path: &Path) -> Result<Place, Fail> {
        self.place(path, true)
    }

    fn folder(&self, path: &Path) -> Result<Place, Fail> {
        self.place(path, false)
    }

    fn list(&self, path: &Path, each: &mut dyn FnMut(Entry) -> bool) -> Result<(), Fail> {
        let real = self.place(path, false)?.real;
        let entries: Vec<Entry> = {
            let mut st = self.state();
            st.listed.push(path.to_path_buf());
            let inside = |n: &&Node| n.path.parent() == Some(&real);
            st.nodes
                .values()
                .filter(inside)
                .map(|n| {
                    let (kind, size, modified) = match n.what {
                        What::Folder(_) => (Kind::Folder, 0, WRITTEN),
                        What::Link(_) => (Kind::Link, 0, WRITTEN),
                        What::Online(size) => (Kind::Online, size, WRITTEN),
                        What::File(id) => {
                            let b = &st.bodies[&id];
                            (Kind::File, b.bytes.len() as u64, b.modified)
                        }
                    };
                    Entry {
                        name: n.path.file_name().unwrap_or_default().to_owned(),
                        kind,
                        size,
                        modified,
                        read_only: n.read_only,
                        hidden: n.hidden,
                        system: n.system,
                    }
                })
                .collect()
        };
        for e in entries {
            if !each(e) {
                break;
            }
        }
        Ok(())
    }

    fn open(&self, path: &Path) -> Result<Box<dyn Content + '_>, Fail> {
        self.content(path, false)
    }

    fn hold(&self, path: &Path) -> Result<Box<dyn Content + '_>, Fail> {
        self.content(path, true)
    }
}
