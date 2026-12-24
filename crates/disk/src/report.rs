//! What a walk found. Every total is worked out from the folders' own numbers in one place
//! ([`Report::sum`]), so leaving something out can't make two numbers disagree.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::kinds::{Kind, Kinds};

/// How many files are listed, the largest: of each kind, and of any choice of kinds.
pub const MOST_FILES: usize = 1000;

/// Some files together.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub files: u64,
    pub size: u64,
    pub on_disk: u64,
}

impl Tally {
    /// One more file. (A damaged disk can claim any size: the sums stop at the largest number.)
    pub fn add(&mut self, size: u64, on_disk: u64) {
        self.join(Tally {
            files: 1,
            size,
            on_disk,
        });
    }

    pub fn join(&mut self, other: Tally) {
        self.files = self.files.saturating_add(other.files);
        self.size = self.size.saturating_add(other.size);
        self.on_disk = self.on_disk.saturating_add(other.on_disk);
    }

    fn less(&mut self, other: Tally) {
        self.files = self.files.saturating_sub(other.files);
        self.size = self.size.saturating_sub(other.size);
        self.on_disk = self.on_disk.saturating_sub(other.on_disk);
    }

    /// The part `self` is of `whole` by space on disk, from 0 to 1.
    pub fn share(&self, whole: &Tally) -> f32 {
        if whole.on_disk == 0 {
            return 0.0;
        }
        (self.on_disk as f64 / whole.on_disk as f64).min(1.0) as f32
    }
}

/// A folder of the walk. Its place in [`Report::folders`] is its number.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folder {
    pub name: OsString,
    /// The folder it is in; none for the one looked through. Always a smaller number.
    pub parent: Option<u32>,
    /// The files directly in it, by kind; only the kinds it has.
    kinds: Vec<(Kind, Tally)>,
    /// Files kept online only, directly in it: their size, no space on disk.
    pub(crate) online: Tally,
    pub(crate) online_folders: u64,
    pub(crate) links: u64,
    /// Further names of files counted elsewhere.
    pub(crate) more_names: u64,
    /// Passed over because the person left them out.
    pub(crate) left_out: u64,
    pub unread: bool,
    /// Left out after the walk.
    gone: bool,
    /// With everything under it.
    pub total: Tally,
    pub children: Vec<u32>,
}

impl Folder {
    pub(crate) fn add(&mut self, kind: Kind, size: u64, on_disk: u64) {
        match self.kinds.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, t)) => t.add(size, on_disk),
            None => {
                let mut t = Tally::default();
                t.add(size, on_disk);
                self.kinds.push((kind, t));
            }
        }
    }

    /// The files directly in it.
    pub fn own(&self) -> Tally {
        let mut all = Tally::default();
        for (_, t) in &self.kinds {
            all.join(*t);
        }
        all
    }

    /// Whether nothing at all was found in it.
    pub(crate) fn is_empty(&self) -> bool {
        let met = self.online.files + self.online_folders + self.links + self.more_names;
        self.kinds.is_empty() && met + self.left_out == 0
    }
}

/// A file of the list. Ordered by what it takes on the disk, then by its size.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FileRow {
    pub on_disk: u64,
    pub size: u64,
    /// As [`crate::Entry::modified`].
    pub modified: u64,
    pub kind: Kind,
    /// The folder it is in, by its number.
    pub folder: u32,
    pub name: OsString,
}

/// What wasn't counted, and why.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Aside {
    /// Folders that couldn't be read, or not to their end.
    pub unread: u64,
    pub online: Tally,
    pub online_folders: u64,
    pub links: u64,
    pub more_names: u64,
    pub left_out: u64,
}

/// What a walk found.
#[derive(Clone, Debug)]
pub struct Report {
    pub root: PathBuf,
    pub folders: Vec<Folder>,
    /// The largest files of each kind, at most [`MOST_FILES`] of one, largest first.
    pub files: Vec<FileRow>,
    pub kinds: [Tally; Kind::COUNT],
    pub total: Tally,
    pub aside: Aside,
}

impl Report {
    /// `folders` as the walk found them (the first is the one looked through), and the largest
    /// `files` of each of its threads.
    pub(crate) fn new(root: PathBuf, folders: Vec<Folder>, files: Vec<FileRow>) -> Report {
        let mut r = Report {
            root,
            folders,
            files,
            kinds: Default::default(),
            total: Tally::default(),
            aside: Aside::default(),
        };
        r.files.sort_by(|a, b| b.cmp(a));
        let mut kept = [0; Kind::COUNT];
        r.files.retain(|f| {
            let n = &mut kept[f.kind as usize];
            *n += 1;
            *n <= MOST_FILES
        });
        r.sum();
        r
    }

    /// Works out every total from the folders' own numbers.
    fn sum(&mut self) {
        self.kinds = Default::default();
        self.aside = Aside::default();
        for f in &mut self.folders {
            f.children.clear();
            f.total = f.own();
        }
        for i in 0..self.folders.len() {
            // A folder comes after the one it is in, which already knows whether it is left out.
            let parent = self.folders[i].parent;
            if parent.is_some_and(|p| self.folders[p as usize].gone) {
                self.folders[i].gone = true;
            }
            let f = &self.folders[i];
            if f.gone {
                continue;
            }
            for (k, t) in &f.kinds {
                self.kinds[*k as usize].join(*t);
            }
            let a = &mut self.aside;
            a.unread += u64::from(f.unread);
            a.online.join(f.online);
            a.online_folders += f.online_folders;
            a.links += f.links;
            a.more_names += f.more_names;
            a.left_out += f.left_out;
            if let Some(p) = parent {
                self.folders[p as usize].children.push(i as u32);
            }
        }
        for i in (1..self.folders.len()).rev() {
            let (total, parent) = (self.folders[i].total, self.folders[i].parent);
            if let (false, Some(p)) = (self.folders[i].gone, parent) {
                self.folders[p as usize].total.join(total);
            }
        }
        self.total = self.folders[0].total;
        let folders = &self.folders;
        self.files.retain(|f| !folders[f.folder as usize].gone);
    }

    /// Folder `i`'s path.
    pub fn folder_path(&self, i: u32) -> PathBuf {
        let mut names = Vec::new();
        let mut at = i;
        while let Some(p) = self.folders[at as usize].parent {
            names.push(&self.folders[at as usize].name);
            at = p;
        }
        let mut path = self.root.clone();
        path.extend(names.into_iter().rev());
        path
    }

    pub fn file_path(&self, f: &FileRow) -> PathBuf {
        self.folder_path(f.folder).join(&f.name)
    }

    /// The largest files of `kinds`, by their places in [`Report::files`], largest first.
    pub fn largest(&self, kinds: Kinds) -> Vec<usize> {
        (0..self.files.len())
            .filter(|i| kinds.has(self.files[*i].kind))
            .take(MOST_FILES)
            .collect()
    }

    /// Takes the listed file at `path` out of the numbers; false when it isn't listed.
    pub fn leave_file_out(&mut self, path: &Path) -> bool {
        let Some(i) = self.files.iter().position(|f| self.file_path(f) == path) else {
            return false;
        };
        let f = self.files.remove(i);
        let folder = &mut self.folders[f.folder as usize];
        if let Some((_, t)) = folder.kinds.iter_mut().find(|(k, _)| *k == f.kind) {
            t.less(Tally {
                files: 1,
                size: f.size,
                on_disk: f.on_disk,
            });
        }
        folder.left_out += 1;
        self.sum();
        true
    }

    /// Takes folder `i` and everything under it out of the numbers; false for the folder looked
    /// through, and for one that is out already.
    pub fn leave_folder_out(&mut self, i: u32) -> bool {
        let Some(f) = self.folders.get_mut(i as usize).filter(|f| !f.gone) else {
            return false;
        };
        let Some(parent) = f.parent else {
            return false;
        };
        f.gone = true;
        self.folders[parent as usize].left_out += 1;
        self.sum();
        true
    }
}
