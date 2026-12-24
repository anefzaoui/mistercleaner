//! The folders of a volume, and the way from its root to a file.

use std::collections::HashMap;
use std::sync::Arc;

/// The most folders kept; the files under the others have no known folder.
const MAX_FOLDERS: usize = 2_000_000;
/// The deepest folder followed: also what ends a chain of parents that goes in a circle.
const DEEPEST: usize = 256;
/// The longest path built, in bytes.
const LONGEST: usize = 32 << 10;

/// A folder as a file names its parent: its number, and which use of that number it was (NTFS counts
/// them; 0 where the file system doesn't).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Link {
    pub no: u64,
    pub use_no: u16,
}

pub struct Folder {
    pub name: String,
    pub parent: Link,
    pub use_no: u16,
    /// Not deleted.
    pub live: bool,
}

pub struct Tree {
    folders: HashMap<u64, Folder>,
    root: u64,
    /// Folders in the Recycle Bin, by number: the path each had before.
    pub moved: HashMap<u64, String>,
    known: HashMap<Link, (Arc<str>, bool)>,
}

impl Tree {
    pub fn new(root: u64) -> Tree {
        Tree {
            folders: HashMap::new(),
            root,
            moved: HashMap::new(),
            known: HashMap::new(),
        }
    }

    pub fn add(&mut self, no: u64, f: Folder) -> bool {
        let room = self.folders.len() < MAX_FOLDERS || self.folders.contains_key(&no);
        if room && no != self.root {
            self.folders.insert(no, f);
        }
        room
    }

    /// Folder `link`, when it is still the one meant: NTFS counts a record's number of uses up when
    /// it is deleted, so a deleted folder's is one higher than its files say.
    fn get(&self, link: Link) -> Option<&Folder> {
        let f = self.folders.get(&link.no)?;
        let next = if link.use_no == u16::MAX {
            1
        } else {
            link.use_no + 1
        };
        (f.use_no == link.use_no || (!f.live && f.use_no == next)).then_some(f)
    }

    /// The folders `path` gives another path for, asked with each one's parent and name.
    pub fn renamed(&self, path: impl Fn(Link, &str) -> Option<String>) -> Vec<(u64, String)> {
        let each = self.folders.iter();
        each.filter_map(|(no, f)| Some((*no, path(f.parent, &f.name)?)))
            .collect()
    }

    /// The path of folder `link` from the root, and whether it is whole.
    pub fn path(&mut self, link: Link) -> (Arc<str>, bool) {
        if let Some((path, whole)) = self.known.get(&link) {
            return (path.clone(), *whole);
        }
        let mut names: Vec<&str> = Vec::new();
        let (mut at, mut whole, mut long) = (link, true, 0);
        while at.no != self.root {
            if let Some(path) = self.moved.get(&at.no) {
                names.push(path.trim_start_matches('\\'));
                break;
            }
            let Some(f) = self.get(at) else {
                whole = false;
                break;
            };
            long += f.name.len() + 1;
            if names.len() == DEEPEST || long > LONGEST {
                whole = false;
                break;
            }
            names.push(&f.name);
            at = f.parent;
        }
        let mut path = String::new();
        for name in names.iter().rev() {
            path.push('\\');
            path.push_str(name);
        }
        if path.is_empty() && whole {
            path.push('\\');
        }
        let path: Arc<str> = path.into();
        if self.known.len() < MAX_FOLDERS {
            self.known.insert(link, (path.clone(), whole));
        }
        (path, whole)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(no: u64, use_no: u16) -> Link {
        Link { no, use_no }
    }

    fn tree() -> Tree {
        let mut t = Tree::new(5);
        for (no, name, parent, use_no, live) in [
            (10, "Photos", link(5, 5), 1, true),
            (11, "2026", link(10, 1), 4, false),
            // Two that name each other.
            (20, "a", link(21, 1), 1, true),
            (21, "b", link(20, 1), 1, true),
        ] {
            let name = name.to_owned();
            t.add(
                no,
                Folder {
                    name,
                    parent,
                    use_no,
                    live,
                },
            );
        }
        t
    }

    #[test]
    fn a_path_goes_up_to_the_root() {
        let mut t = tree();
        assert_eq!(t.path(link(5, 5)), ("\\".into(), true));
        // The deleted folder was in its third use when the file was in it.
        assert_eq!(t.path(link(11, 3)), ("\\Photos\\2026".into(), true));
        assert_eq!(t.path(link(11, 3)), ("\\Photos\\2026".into(), true));
    }

    #[test]
    fn a_folder_used_again_isnt_taken_for_the_old_one() {
        let mut t = tree();
        assert_eq!(t.path(link(11, 1)), ("".into(), false));
        assert_eq!(t.path(link(10, 7)), ("".into(), false));
        assert_eq!(t.path(link(99, 1)), ("".into(), false));
    }

    #[test]
    fn a_circle_ends() {
        let (path, whole) = tree().path(link(20, 1));
        assert!(!whole);
        assert_eq!(path.matches('\\').count(), DEEPEST);
    }

    #[test]
    fn a_folder_from_the_bin_has_its_old_path() {
        let mut t = tree();
        t.moved.insert(11, "\\Old\\Place".into());
        assert_eq!(t.path(link(11, 3)), ("\\Old\\Place".into(), true));
    }
}
