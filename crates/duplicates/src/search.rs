//! The search: the folders are gone through first, then the files that could be the same are
//! compared, the ones that take the most room first.

use std::collections::HashMap;
use std::ffi::OsString;
use std::hash::{BuildHasher, Hasher, RandomState};
use std::io::{Read, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::disk::{Content, Disk, Entry, Facts, Fail, Identity, Kind};
use crate::rules::{Fence, Fences, Problem, Settings, normal};

/// The part of a file that is read first: files that differ mostly differ here.
pub const HEAD: u64 = 64 * 1024;

/// Read at a time. After each, the caller hears how far it is and may stop the search.
const CHUNK: usize = 1024 * 1024;

/// The most files a search keeps in mind. Past it, the folders left aren't gone through, and the
/// result says so: a 32-bit Windows has little memory.
pub const MOST_FILES: usize = if cfg!(target_pointer_width = "32") {
    500_000
} else {
    2_000_000
};

/// What the search is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Folders,
    Comparing,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub step: Step,
    /// The files looked at.
    pub files: u64,
    /// The share of the comparing that is done: `done` of `total`.
    pub done: u64,
    pub total: u64,
}

impl Progress {
    /// From 0 to 1; none while the folders are gone through, whose end nobody knows.
    pub fn share(&self) -> Option<f32> {
        (self.step == Step::Comparing && self.total > 0)
            .then(|| (self.done.min(self.total) as f64 / self.total as f64) as f32)
    }
}

/// Why a search found nothing out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stop {
    Problem(Problem),
    /// A folder to leave out can't be opened, so it couldn't be told from the others.
    Excluded(PathBuf),
}

/// One of the files that are the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Twin {
    pub path: PathBuf,
    /// The folder searched that it was found in.
    pub root: Arc<PathBuf>,
    /// The file as it was when it was compared.
    pub facts: Facts,
}

/// Files that are the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    files: Vec<Twin>,
    compared: bool,
}

impl Group {
    /// At least two, by path.
    pub fn files(&self) -> &[Twin] {
        &self.files
    }

    /// Whether their bytes were compared: only then are they called equal, and only then can one
    /// be ticked.
    pub fn compared(&self) -> bool {
        self.compared
    }

    /// Whether every file has an identity that lasts. Without one (FAT, exFAT) the change engine
    /// takes no file, so none can be ticked.
    pub fn removable(&self) -> bool {
        self.files.iter().all(|t| t.facts.identity.is_some())
    }

    /// The room that would be free with one of them left. A file with another name elsewhere
    /// frees nothing, and neither do files that were never compared: they may all differ.
    pub fn extra(&self) -> u64 {
        if !self.compared {
            return 0;
        }
        let frees = |t: &&Twin| t.facts.links <= 1;
        let mut sizes: Vec<u64> = self
            .files
            .iter()
            .filter(frees)
            .map(|t| t.facts.size)
            .collect();
        if sizes.len() == self.files.len() {
            // One stays; they are all of one size.
            sizes.pop();
        }
        sizes.iter().sum()
    }
}

/// What was left out, and how often.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LeftOut {
    pub links: u64,
    /// Files and folders kept online only.
    pub online: u64,
    /// Windows', programs' and browsers' own folders.
    pub own: u64,
    /// Files and folders that couldn't be opened, or not told apart.
    pub unread: u64,
    /// Files that changed while they were looked at, or that aren't as their folder's listing says:
    /// Windows may list an old size.
    pub changed: u64,
    /// Cloud folders, when the files that are online only can't be told from the others.
    pub cloud: u64,
    /// Folders that Windows gives the number of another one that was searched: the same folder by
    /// another path, or one on a copy of a drive.
    pub twice: u64,
    /// Folders to leave out that aren't there.
    pub not_there: u64,
    /// Further names of a file that was found already.
    pub names: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub groups: Vec<Group>,
    pub left_out: LeftOut,
    /// The files looked at.
    pub files: u64,
    /// Stopped by the person: what is here was compared to its end.
    pub cancelled: bool,
    /// There were more files than [`MOST_FILES`].
    pub cut: bool,
}

impl Found {
    /// Whether all that was asked for was looked at: only then "no duplicates" is true.
    pub fn whole(&self) -> bool {
        let l = &self.left_out;
        let missed = l.unread + l.changed + l.cloud + l.twice;
        !self.cancelled && !self.cut && missed == 0
    }
}

/// What the listing says of a file, as far as files have to share it: size, name, second.
type Key = (Option<u64>, Option<String>, Option<u64>);

/// A file on the list to compare.
struct Listed {
    folder: usize,
    name: OsString,
    size: u64,
    modified: u64,
}

struct Folder {
    path: PathBuf,
    root: Arc<PathBuf>,
}

/// The person stopped it.
struct Cancelled;

struct Search<'a> {
    disk: &'a dyn Disk,
    settings: &'a Settings,
    tell: &'a mut dyn FnMut(Progress) -> bool,
    now: Progress,
    left_out: LeftOut,
    folders: Vec<Folder>,
    files: Vec<Listed>,
    most: usize,
    cut: bool,
    hashes: RandomState,
}

/// Searches. `own` are the folders of Windows and programs the caller knows of, beside those the
/// rules know by name. `tell` hears how far it is, often, and stops the search with `false`.
pub fn search(
    disk: &dyn Disk,
    settings: &Settings,
    own: &[PathBuf],
    tell: &mut dyn FnMut(Progress) -> bool,
) -> Result<Found, Stop> {
    search_within(disk, settings, own, tell, MOST_FILES)
}

pub(crate) fn search_within(
    disk: &dyn Disk,
    settings: &Settings,
    own: &[PathBuf],
    tell: &mut dyn FnMut(Progress) -> bool,
    most: usize,
) -> Result<Found, Stop> {
    if let Some(p) = settings.problem() {
        return Err(Stop::Problem(p));
    }
    let fences = Fences::new(disk, own, &settings.exclude).map_err(Stop::Excluded)?;
    let mut s = Search {
        disk,
        settings,
        tell,
        now: Progress::default(),
        left_out: LeftOut {
            not_there: fences.not_there,
            ..LeftOut::default()
        },
        folders: Vec::new(),
        files: Vec::new(),
        most,
        cut: false,
        hashes: RandomState::new(),
    };
    let mut groups = Vec::new();
    let mut cancelled = s.walk(&fences).is_err();
    if !cancelled {
        cancelled = s.compare(&mut groups).is_err();
    }
    groups.sort_by(|a: &Group, b| {
        let first = |g: &Group| g.files[0].path.clone();
        b.extra()
            .cmp(&a.extra())
            .then_with(|| first(a).cmp(&first(b)))
    });
    Ok(Found {
        groups,
        left_out: s.left_out,
        files: s.now.files,
        cancelled,
        cut: s.cut,
    })
}

impl Search<'_> {
    fn say(&mut self) -> Result<(), Cancelled> {
        if (self.tell)(self.now) {
            Ok(())
        } else {
            Err(Cancelled)
        }
    }

    /// Goes through the folders. Each is opened as itself, never through a link, and once only.
    fn walk(&mut self, fences: &Fences) -> Result<(), Cancelled> {
        let mut seen_ids: std::collections::HashSet<Identity> = Default::default();
        let mut seen_paths: std::collections::HashSet<String> = Default::default();
        for root in &self.settings.include {
            let start = match self.disk.resolve(root) {
                Ok(place) => place.real,
                Err(why) => {
                    self.closed(why);
                    continue;
                }
            };
            match fences.above(self.disk, &start) {
                Fence::Open => {}
                Fence::Own => {
                    self.left_out.own += 1;
                    continue;
                }
                Fence::Excluded => continue,
            }
            let root = Arc::new(start.clone());
            let inside = normal(&start);
            let mut todo = vec![start];
            while let Some(path) = todo.pop() {
                self.say()?;
                let place = match self.disk.folder(&path) {
                    Ok(place) => place,
                    Err(Fail::Gone) => continue,
                    Err(why) => {
                        self.closed(why);
                        continue;
                    }
                };
                // Another program may put a link in place of a folder at any time: what was opened
                // counts, not what the path said.
                let real = normal(&place.real);
                if real != inside && !real.starts_with(&format!("{inside}\\")) {
                    self.left_out.links += 1;
                    continue;
                }
                match fences.judge(&place) {
                    Fence::Open => {}
                    Fence::Own => {
                        self.left_out.own += 1;
                        continue;
                    }
                    Fence::Excluded => continue,
                }
                // Folders asked for twice, or one inside another.
                let by_path = seen_paths.insert(real);
                let by_id = place.identity.is_none_or(|i| seen_ids.insert(i));
                if !by_path {
                    continue;
                }
                if !by_id {
                    self.left_out.twice += 1;
                    continue;
                }
                self.list(path, &root, &mut todo)?;
                if self.cut {
                    return Ok(());
                }
            }
        }
        Ok(())
    }

    /// A folder that can't be gone through.
    fn closed(&mut self, why: Fail) {
        match why {
            Fail::Cloud => self.left_out.cloud += 1,
            _ => self.left_out.unread += 1,
        }
    }

    fn list(
        &mut self,
        path: PathBuf,
        root: &Arc<PathBuf>,
        todo: &mut Vec<PathBuf>,
    ) -> Result<(), Cancelled> {
        let folder = self.folders.len();
        let mut stopped = false;
        let disk = self.disk;
        let listed = disk.list(&path, &mut |e: Entry| {
            match e.kind {
                Kind::Folder => todo.push(path.join(&e.name)),
                Kind::Link => self.left_out.links += 1,
                Kind::Online => self.left_out.online += 1,
                Kind::File => {
                    self.now.files += 1;
                    if !self.settings.ignore.leaves_out(&e) {
                        if self.files.len() >= self.most {
                            self.cut = true;
                            return false;
                        }
                        self.files.push(Listed {
                            folder,
                            name: e.name,
                            size: e.size,
                            modified: e.modified,
                        });
                    }
                    // A folder may hold a hundred thousand files.
                    if self.now.files.is_multiple_of(1000) && self.say().is_err() {
                        stopped = true;
                        return false;
                    }
                }
            }
            true
        });
        if listed.is_err() {
            self.left_out.unread += 1;
        }
        self.folders.push(Folder {
            path,
            root: root.clone(),
        });
        if stopped { Err(Cancelled) } else { Ok(()) }
    }

    fn key(&self, i: u32) -> Key {
        let by = self.settings.by;
        let f = &self.files[i as usize];
        (
            (by.size || by.content).then_some(f.size),
            by.name.then(|| f.name.to_string_lossy().to_lowercase()),
            by.date.then_some(f.modified / 10_000_000),
        )
    }

    /// Puts together the files that could be the same by what the listing says, then opens those.
    /// With millions of files a table of their names would take too much memory: they are sorted
    /// by a hash of 8 bytes, and the names are looked at where hashes are the same.
    fn compare(&mut self, out: &mut Vec<Group>) -> Result<(), Cancelled> {
        let count = u32::try_from(self.files.len()).unwrap_or(u32::MAX);
        let mut hashed: Vec<(u64, u32)> = (0..count)
            .map(|i| (self.hashes.hash_one(self.key(i)), i))
            .collect();
        hashed.sort_unstable();
        // Each file is read twice at most: for its hash, then byte for byte. One more for each, so
        // that empty files count too.
        let mut maybe: Vec<(u64, &[(u64, u32)])> = hashed
            .chunk_by(|a, b| a.0 == b.0)
            .filter(|run| run.len() > 1)
            .map(|run| {
                let bytes: u64 = run.iter().map(|(_, i)| self.files[*i as usize].size).sum();
                (bytes * 2 + run.len() as u64, run)
            })
            .collect();
        // What takes the most room first: a search stopped early has the most useful part.
        maybe.sort_unstable_by_key(|(work, _)| std::cmp::Reverse(*work));
        self.now.step = Step::Comparing;
        self.now.total = maybe.iter().map(|(work, _)| work).sum();
        let mut before = 0;
        for (work, run) in maybe {
            let until = before + work;
            self.now.done = before;
            self.say()?;
            let mut same: HashMap<Key, Vec<usize>> = HashMap::new();
            for (_, i) in run {
                same.entry(self.key(*i)).or_default().push(*i as usize);
            }
            for files in same.into_values().filter(|f| f.len() > 1) {
                self.group(files, until, out)?;
            }
            before = until;
        }
        self.now.done = before;
        self.say()
    }

    /// Compares files that could be the same; adds the groups that are.
    fn group(
        &mut self,
        files: Vec<usize>,
        until: u64,
        out: &mut Vec<Group>,
    ) -> Result<(), Cancelled> {
        let content = self.settings.by.content;
        let mut twins: Vec<Twin> = Vec::new();
        let mut heads: HashMap<u64, Vec<Twin>> = HashMap::new();
        let mut seen: std::collections::HashSet<Identity> = Default::default();
        let mut files: Vec<(PathBuf, usize)> = files
            .into_iter()
            .map(|i| {
                let f = &self.files[i];
                (self.folders[f.folder].path.join(&f.name), i)
            })
            .collect();
        files.sort();
        for (path, i) in files {
            let (listed, root) = {
                let f = &self.files[i];
                ((f.size, f.modified), self.folders[f.folder].root.clone())
            };
            let disk = self.disk;
            let mut open = match disk.open(&path) {
                Ok(open) => open,
                Err(why) => {
                    self.fail(why);
                    continue;
                }
            };
            let facts = match open.facts() {
                Ok(facts) => facts,
                Err(why) => {
                    self.fail(why);
                    continue;
                }
            };
            if (facts.size, facts.modified) != listed {
                self.left_out.changed += 1;
                continue;
            }
            match facts.identity {
                // Another name of a file that is here already.
                Some(id) if !seen.insert(id) => {
                    self.left_out.names += 1;
                    continue;
                }
                // More names, and no way to tell whose: it could be one of the others.
                None if facts.links > 1 => {
                    self.left_out.unread += 1;
                    continue;
                }
                _ => {}
            }
            let twin = Twin { path, root, facts };
            if !content {
                twins.push(twin);
                continue;
            }
            match self.hash(open.as_mut(), &facts, HEAD, until)? {
                Ok(head) => heads.entry(head).or_default().push(twin),
                Err(why) => self.fail(why),
            }
        }
        if !content {
            self.add(twins, false, out);
            return Ok(());
        }
        for alike in heads.into_values().filter(|v| v.len() > 1) {
            if alike[0].facts.size <= HEAD {
                self.bytes(alike, until, out)?;
                continue;
            }
            let mut wholes: HashMap<u64, Vec<Twin>> = HashMap::new();
            for twin in alike {
                let disk = self.disk;
                let hashed = match reopen(disk, &twin) {
                    Ok(mut open) => self.hash(open.as_mut(), &twin.facts, u64::MAX, until)?,
                    Err(why) => Err(why),
                };
                match hashed {
                    Ok(whole) => wholes.entry(whole).or_default().push(twin),
                    Err(why) => self.fail(why),
                }
            }
            for same in wholes.into_values().filter(|v| v.len() > 1) {
                self.bytes(same, until, out)?;
            }
        }
        Ok(())
    }

    fn fail(&mut self, why: Fail) {
        match why {
            // What was a file a moment ago is gone, or something else now.
            Fail::Gone | Fail::Other => self.left_out.changed += 1,
            Fail::InUse | Fail::Unread => self.left_out.unread += 1,
            Fail::Cloud => self.left_out.cloud += 1,
        }
    }

    fn read_some(&mut self, bytes: u64, until: u64) -> Result<(), Cancelled> {
        self.now.done = (self.now.done + bytes).min(until);
        self.say()
    }

    /// The hash of the first `most` bytes, and that the file is still as `facts` say after.
    fn hash(
        &mut self,
        open: &mut dyn Content,
        facts: &Facts,
        most: u64,
        until: u64,
    ) -> Result<Result<u64, Fail>, Cancelled> {
        let mut hash = self.hashes.build_hasher();
        let mut buf = vec![0; CHUNK.min(facts.size.min(most) as usize).max(1)];
        let mut left = facts.size.min(most);
        while left > 0 {
            let part = buf.len().min(left as usize);
            match fill(open, &mut buf[..part]) {
                Ok(n) if n == part => hash.write(&buf[..n]),
                // Shorter than it said.
                Ok(_) => return Ok(Err(Fail::Gone)),
                Err(_) => return Ok(Err(Fail::Unread)),
            }
            left -= part as u64;
            self.read_some(part as u64, until)?;
        }
        Ok(match open.facts() {
            Ok(now) if now == *facts => Ok(hash.finish()),
            Ok(_) => Err(Fail::Gone),
            Err(why) => Err(why),
        })
    }

    /// Compares files of one hash byte for byte, and adds those that are equal: two files with one
    /// hash and other bytes come out in groups of their own.
    fn bytes(
        &mut self,
        same: Vec<Twin>,
        until: u64,
        out: &mut Vec<Group>,
    ) -> Result<(), Cancelled> {
        let mut classes: Vec<Vec<Twin>> = Vec::new();
        'files: for twin in same {
            for class in &mut classes {
                // The first of the class stands for all of it, unless it can't be read any more:
                // then the next one does.
                while let Some(first) = class.first() {
                    let disk = self.disk;
                    let mut say = |n: u64| self.read_some(n, until);
                    match equal(disk, first, &twin, &mut say)? {
                        Equal::Yes => {
                            class.push(twin);
                            continue 'files;
                        }
                        Equal::No => break,
                        Equal::First(why) => {
                            class.remove(0);
                            self.fail(why);
                        }
                        Equal::Second(why) => {
                            self.fail(why);
                            continue 'files;
                        }
                    }
                }
            }
            classes.push(vec![twin]);
        }
        for class in classes {
            self.add(class, true, out);
        }
        Ok(())
    }

    fn add(&mut self, mut files: Vec<Twin>, compared: bool, out: &mut Vec<Group>) {
        if files.len() > 1 {
            files.sort_by(|a, b| a.path.cmp(&b.path));
            out.push(Group { files, compared });
        }
    }
}

/// Opens a file again: it has to be the one that was looked at, as it was.
fn reopen<'d>(disk: &'d dyn Disk, twin: &Twin) -> Result<Box<dyn Content + 'd>, Fail> {
    let open = disk.open(&twin.path)?;
    if open.facts()? == twin.facts {
        Ok(open)
    } else {
        Err(Fail::Gone)
    }
}

/// How two files compare.
enum Equal {
    Yes,
    No,
    /// The first, or the second, couldn't be read or is another now.
    First(Fail),
    Second(Fail),
}

fn equal<E>(
    disk: &dyn Disk,
    a: &Twin,
    b: &Twin,
    say: &mut dyn FnMut(u64) -> Result<(), E>,
) -> Result<Equal, E> {
    let mut x = match reopen(disk, a) {
        Ok(x) => x,
        Err(why) => return Ok(Equal::First(why)),
    };
    let mut y = match reopen(disk, b) {
        Ok(y) => y,
        Err(why) => return Ok(Equal::Second(why)),
    };
    let same = same_bytes(x.as_mut(), y.as_mut(), say)?;
    // Both still as they were, after the last byte.
    for (open, twin, which) in [
        (&x, a, Equal::First as fn(Fail) -> Equal),
        (&y, b, Equal::Second as fn(Fail) -> Equal),
    ] {
        match open.facts() {
            Ok(now) if now == twin.facts => {}
            Ok(_) => return Ok(which(Fail::Gone)),
            Err(why) => return Ok(which(why)),
        }
    }
    Ok(match same {
        Same::Yes => Equal::Yes,
        Same::No => Equal::No,
        Same::First => Equal::First(Fail::Unread),
        Same::Second => Equal::Second(Fail::Unread),
    })
}

/// How the bytes of two open files compare.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Same {
    Yes,
    No,
    /// The first, or the second, couldn't be read.
    First,
    Second,
}

/// Compares two open files from their start to their end.
pub(crate) fn same_bytes<E>(
    a: &mut dyn Content,
    b: &mut dyn Content,
    say: &mut dyn FnMut(u64) -> Result<(), E>,
) -> Result<Same, E> {
    if a.seek(SeekFrom::Start(0)).is_err() {
        return Ok(Same::First);
    }
    if b.seek(SeekFrom::Start(0)).is_err() {
        return Ok(Same::Second);
    }
    let mut x = vec![0; CHUNK];
    let mut y = vec![0; CHUNK];
    loop {
        let Ok(n) = fill(a, &mut x) else {
            return Ok(Same::First);
        };
        let Ok(m) = fill(b, &mut y) else {
            return Ok(Same::Second);
        };
        if x[..n] != y[..m] {
            return Ok(Same::No);
        }
        if n == 0 {
            return Ok(Same::Yes);
        }
        say(n as u64)?;
    }
}

/// Fills `buf`, or as much of it as the file still has.
fn fill(from: &mut dyn Content, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match from.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(m) => n += m,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// The folder a file is in, as text for a column.
pub fn folder_of(path: &Path) -> String {
    path.parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}
