//! A made-up tree of folders, which notes every folder it is asked for.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use crate::walk::{Entry, Source, What};

#[derive(Default)]
pub struct Tree {
    folders: HashMap<PathBuf, Vec<Entry>>,
    /// Folders that give an error after their entries.
    unread: Vec<PathBuf>,
    pub asked: Mutex<Vec<PathBuf>>,
    /// Called for each folder asked for.
    pub hook: Option<Box<dyn Fn(&Path) + Sync>>,
}

impl Tree {
    /// A tree with the empty folder `R:\`.
    pub fn new() -> Tree {
        let mut t = Tree::default();
        t.folders.insert(PathBuf::from("R:/"), Vec::new());
        t
    }

    /// Puts `e` at `path`; the folders on the way are made.
    fn put(&mut self, path: &str, what: What, size: u64, on_disk: u64, id: Option<u64>) {
        let path = Path::new(path);
        let dir = path.parent().unwrap();
        if !self.folders.contains_key(dir) {
            self.put(dir.to_str().unwrap(), What::Folder, 0, 0, None);
        }
        if what == What::Folder {
            self.folders.insert(path.to_path_buf(), Vec::new());
        }
        let entry = Entry {
            name: path.file_name().unwrap().to_owned(),
            what,
            size,
            on_disk,
            modified: 1,
            id,
        };
        self.folders.get_mut(dir).unwrap().push(entry);
    }

    /// A file of `size` bytes, taking as much on the disk.
    pub fn file(mut self, path: &str, size: u64) -> Tree {
        self.put(path, What::File, size, size, None);
        self
    }

    pub fn file_on_disk(mut self, path: &str, size: u64, on_disk: u64) -> Tree {
        self.put(path, What::File, size, on_disk, None);
        self
    }

    /// One of the names of file number `id`.
    pub fn name_of(mut self, path: &str, id: u64, size: u64) -> Tree {
        self.put(path, What::File, size, size, Some(id));
        self
    }

    pub fn folder(mut self, path: &str) -> Tree {
        self.put(path, What::Folder, 0, 0, None);
        self
    }

    /// Anything else; a folder kept online or a link has something behind it that must not be
    /// asked for.
    pub fn entry(mut self, path: &str, what: What, size: u64) -> Tree {
        self.put(path, what, size, 0, None);
        self
    }

    /// The folder `dir` lists itself, or the one it is in, as `name`.
    pub fn dot(mut self, dir: &str, name: &str) -> Tree {
        let e = Entry {
            name: name.into(),
            what: What::Folder,
            size: 0,
            on_disk: 0,
            modified: 0,
            id: None,
        };
        self.folders.get_mut(Path::new(dir)).unwrap().push(e);
        self
    }

    pub fn unread(mut self, path: &str) -> Tree {
        self.unread.push(path.into());
        self
    }
}

impl Source for Tree {
    fn list(&self, dir: &Path, each: &mut dyn FnMut(Entry) -> bool) -> Result<(), String> {
        self.asked.lock().unwrap().push(dir.to_path_buf());
        if let Some(hook) = &self.hook {
            hook(dir);
        }
        let entries = self.folders.get(dir).ok_or("nothing there")?;
        for e in entries {
            if !each(e.clone()) {
                return Ok(());
            }
        }
        if self.unread.iter().any(|u| u == dir) {
            return Err("access denied".into());
        }
        Ok(())
    }
}
