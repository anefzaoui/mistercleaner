//! A made-up drive with little room, and made-up notes. The drive knows of each place on it what
//! it held before, who has it now and how often it was really written over, so a test can ask what
//! a wipe reached. It can be full, fail, be pulled out, and be cut in the middle of anything.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use crate::{Disk, Entry, Fault, FolderName, Note, Notes, file_name, file_number};

/// Who has a place on the drive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Owner {
    Nobody,
    /// The person's files, and other programs'.
    Person,
    /// File `n` of our folder.
    Ours(u32),
}

#[derive(Clone, Copy, Debug)]
struct Place {
    owner: Owner,
    /// Times it was written over by us, on the drive itself.
    wiped: u32,
    /// Written, and not on the drive yet.
    waiting: bool,
}

/// The drive, as it is with or without anybody using it.
#[derive(Debug)]
pub struct Drive {
    unit: u64,
    places: Vec<Place>,
    /// Our folder's files; none: no such folder.
    folder: Option<BTreeMap<String, bool>>,
    folder_is_link: bool,
    calls: usize,
    /// From this call on the drive is gone, as after a cut or when it is pulled out.
    pub gone_at: Option<usize>,
    /// This one call fails so.
    pub fails_at: Option<(usize, Fault)>,
    /// Before this call another program takes so many places.
    pub taken_at: Option<(usize, usize)>,
    /// What the account may use at most, in places, whatever Windows says is free.
    pub limit: Option<usize>,
    /// Free room is always told as at the start: a drive that makes everything smaller.
    pub never_less: Option<u64>,
    /// Our files can't be removed.
    pub held: bool,
    /// The least that was free after a write, in bytes.
    pub least_free: u64,
}

/// The drive as shared by the test and whoever uses it.
#[derive(Clone, Debug)]
pub struct FakeDisk(pub Rc<RefCell<Drive>>);

impl FakeDisk {
    /// A drive of `places` places of `unit` bytes, the first `used` of them the person's.
    pub fn new(unit: u64, places: usize, used: usize) -> FakeDisk {
        let place = |i| Place {
            owner: if i < used {
                Owner::Person
            } else {
                Owner::Nobody
            },
            wiped: 0,
            waiting: false,
        };
        FakeDisk(Rc::new(RefCell::new(Drive {
            unit,
            places: (0..places).map(place).collect(),
            folder: None,
            folder_is_link: false,
            calls: 0,
            gone_at: None,
            fails_at: None,
            taken_at: None,
            limit: None,
            never_less: None,
            held: false,
            least_free: u64::MAX,
        })))
    }

    /// Connected again after a cut: what wasn't on the drive itself is lost, the files stay.
    pub fn plug_in(&self) {
        let mut d = self.0.borrow_mut();
        (d.gone_at, d.fails_at, d.taken_at) = (None, None, None);
        d.held = false;
        for p in &mut d.places {
            p.waiting = false;
        }
    }

    /// The calls made so far.
    pub fn calls(&self) -> usize {
        self.0.borrow().calls
    }

    /// Whether our folder is there.
    pub fn has_folder(&self) -> bool {
        self.0.borrow().folder.is_some()
    }

    pub fn free_places(&self) -> usize {
        let d = self.0.borrow();
        d.places.iter().filter(|p| p.owner == Owner::Nobody).count()
    }

    pub fn persons_places(&self) -> usize {
        let d = self.0.borrow();
        d.places.iter().filter(|p| p.owner == Owner::Person).count()
    }

    /// How many places were written over exactly `times` times.
    pub fn wiped(&self, times: u32) -> usize {
        let d = self.0.borrow();
        d.places.iter().filter(|p| p.wiped == times).count()
    }

    /// Puts something into our folder: a file, or with `plain` false a folder or link.
    pub fn put(&self, name: &str, plain: bool) {
        let mut d = self.0.borrow_mut();
        d.folder
            .get_or_insert_default()
            .insert(name.to_owned(), plain);
    }

    /// The names in our folder.
    pub fn names(&self) -> Vec<String> {
        let d = self.0.borrow();
        d.folder.iter().flatten().map(|f| f.0.clone()).collect()
    }

    /// Our folder's name leads somewhere else.
    pub fn make_link(&self) {
        let mut d = self.0.borrow_mut();
        d.folder = Some(BTreeMap::new());
        d.folder_is_link = true;
    }
}

impl Drive {
    /// Counts a call, and fails it when it has to.
    fn call(&mut self) -> Result<(), Fault> {
        self.calls += 1;
        let now = self.calls;
        if let Some((_, n)) = self.taken_at.filter(|t| t.0 == now) {
            let free = self.places.iter_mut().filter(|p| p.owner == Owner::Nobody);
            free.take(n).for_each(|p| p.owner = Owner::Person);
        }
        if self.gone_at.is_some_and(|at| now >= at) {
            return Err(Fault::Gone);
        }
        match self.fails_at.filter(|f| f.0 == now) {
            Some((_, fault)) => Err(fault),
            None => Ok(()),
        }
    }

    fn free(&self) -> u64 {
        let free = self.places.iter().filter(|p| p.owner == Owner::Nobody);
        free.count() as u64 * self.unit
    }

    fn files(&mut self) -> Result<&mut BTreeMap<String, bool>, Fault> {
        if self.folder_is_link {
            return Err(Fault::Link);
        }
        self.folder.as_mut().ok_or(Fault::Other(3))
    }
}

impl Disk for FakeDisk {
    fn free(&mut self) -> Result<u64, Fault> {
        let mut d = self.0.borrow_mut();
        d.call()?;
        Ok(d.never_less.unwrap_or_else(|| d.free()))
    }

    fn make_folder(&mut self) -> Result<(), Fault> {
        let mut d = self.0.borrow_mut();
        d.call()?;
        if d.folder.is_some() {
            return Err(Fault::Exists);
        }
        d.folder = Some(BTreeMap::new());
        Ok(())
    }

    fn create(&mut self, n: u32) -> Result<(), Fault> {
        let mut d = self.0.borrow_mut();
        d.call()?;
        match d.files()?.insert(file_name(n), true) {
            None => Ok(()),
            Some(_) => Err(Fault::Exists),
        }
    }

    fn write(&mut self, n: u32, at: u64, bytes: &[u8]) -> Result<(), Fault> {
        let mut d = self.0.borrow_mut();
        d.call()?;
        assert_eq!(bytes.len() as u64, d.unit, "a block is a place");
        assert!(
            d.files()?.contains_key(&file_name(n)),
            "written before made"
        );
        let own: Vec<usize> = (0..d.places.len())
            .filter(|i| d.places[*i].owner == Owner::Ours(n))
            .collect();
        let k = (at / d.unit) as usize;
        let ours = d
            .places
            .iter()
            .filter(|p| matches!(p.owner, Owner::Ours(_)))
            .count();
        let place = match own.get(k) {
            Some(i) => *i,
            None if d.limit.is_some_and(|most| ours >= most) => return Err(Fault::Full),
            None => {
                assert_eq!(k, own.len(), "no holes");
                let free = d.places.iter().position(|p| p.owner == Owner::Nobody);
                free.ok_or(Fault::Full)?
            }
        };
        d.places[place].owner = Owner::Ours(n);
        d.places[place].waiting = true;
        d.least_free = d.least_free.min(d.free());
        Ok(())
    }

    fn flush(&mut self, n: u32) -> Result<(), Fault> {
        let mut d = self.0.borrow_mut();
        d.call()?;
        for p in &mut d.places {
            if p.owner == Owner::Ours(n) && std::mem::take(&mut p.waiting) {
                p.wiped += 1;
            }
        }
        Ok(())
    }

    fn remove(&mut self, n: u32) -> Result<(), Fault> {
        let mut d = self.0.borrow_mut();
        d.call()?;
        if d.held {
            return Err(Fault::InUse);
        }
        d.files()?.remove(&file_name(n)).ok_or(Fault::Other(2))?;
        for p in &mut d.places {
            if p.owner == Owner::Ours(n) {
                (p.owner, p.waiting) = (Owner::Nobody, false);
            }
        }
        Ok(())
    }

    fn list(&mut self) -> Result<Option<Vec<Entry>>, Fault> {
        let mut d = self.0.borrow_mut();
        d.call()?;
        if d.folder.is_none() {
            return Ok(None);
        }
        let files = d.files()?.iter().map(|(name, plain)| Entry {
            name: name.clone(),
            plain: *plain,
        });
        Ok(Some(files.collect()))
    }

    fn remove_folder(&mut self) -> Result<(), Fault> {
        let mut d = self.0.borrow_mut();
        d.call()?;
        if !d.files()?.is_empty() {
            return Err(Fault::Other(145));
        }
        d.folder = None;
        Ok(())
    }
}

/// Notes in memory.
#[derive(Clone, Debug, Default)]
pub struct FakeNotes {
    pub notes: Vec<Note>,
    pub refuses: bool,
}

impl Notes for FakeNotes {
    fn keep(&mut self, note: &Note) -> std::io::Result<()> {
        if self.refuses {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        self.notes.push(note.clone());
        Ok(())
    }

    fn forget(&mut self, note: &Note) -> std::io::Result<()> {
        self.notes.retain(|n| n != note);
        Ok(())
    }

    fn all(&mut self) -> std::io::Result<(Vec<Note>, usize)> {
        Ok((self.notes.clone(), 0))
    }
}

/// A note of a folder on a made-up volume.
pub fn note(n: u8) -> Note {
    Note {
        volume: format!(r"\\?\Volume{{00000000-0000-0000-0000-0000000000{n:02x}}}\"),
        folder: FolderName::from_bytes([n; 16]),
    }
}

/// Whether every name in the folder is one of ours.
pub fn only_ours(names: &[String]) -> bool {
    names.iter().all(|n| file_number(n).is_some())
}
