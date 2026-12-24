//! From what a file system's records say to the files a search lists: names and folders from before
//! the Recycle Bin, the clusters in use again, the content compared, and the rating.

use std::collections::HashMap;
use std::io::{Read, Seek};

use crate::disk::{Disk, Piece, Place, Stream};
use crate::judge::{Content, Facts, rate};
use crate::kinds::{self, Kind};
use crate::map::Space;
use crate::recycle::{self, Original};
use crate::time::When;
use crate::tree::{Link, Tree};
use crate::{Found, MAX_FILES, Origin, Packed, Scan, Step, Watch};

/// A file as its record tells of it.
pub struct Raw {
    pub name: String,
    pub first_letter_gone: bool,
    pub parent: Link,
    pub size: u64,
    pub created: Option<When>,
    pub changed: Option<When>,
    pub place: Place,
    pub packed: Option<Packed>,
    /// The record is damaged, or doesn't say all of the file's place.
    pub damaged: bool,
    /// The order of the clusters was recorded, not assumed.
    pub sure: bool,
    /// The place itself may be wrong: only content that fits speaks for it.
    pub doubtful: bool,
    /// Not deleted: kept only for the Recycle Bin.
    pub live: bool,
}

/// All that a file system's records gave.
pub struct Raws {
    pub files: Vec<Raw>,
    pub tree: Tree,
    pub damaged: u64,
    pub full: bool,
    pub stopped: bool,
    /// How many clusters may still be followed from one to the next, in all chains together.
    pub steps: u64,
    /// How many pieces all the files have.
    pieces: usize,
}

/// The most pieces kept, 24 bytes each, and the most steps along chains.
const MOST_PIECES: usize = 16 << 20;
const MOST_STEPS: u64 = 16 << 20;

impl Default for Raws {
    fn default() -> Raws {
        Raws {
            files: Vec::new(),
            tree: Tree::new(0),
            damaged: 0,
            full: false,
            stopped: false,
            steps: 0,
            pieces: 0,
        }
    }
}

impl Raws {
    /// Starts on a volume of `total` clusters. The chains of a sound one have each cluster once; a
    /// damaged one can lead every file through all of them, or in a circle.
    pub fn start(&mut self, root: u64, total: u64) {
        self.tree = Tree::new(root);
        self.steps = (total.saturating_mul(2) + 65_536).min(MOST_STEPS);
    }

    pub fn add(&mut self, f: Raw) {
        let pieces = match &f.place {
            Place::Pieces { pieces, .. } => pieces.len(),
            _ => 0,
        };
        if self.files.len() < MAX_FILES && self.pieces + pieces <= MOST_PIECES {
            self.pieces += pieces;
            self.files.push(f);
        } else {
            self.full = true;
        }
    }

    pub fn folder(&mut self, no: u64, f: crate::tree::Folder) {
        self.full |= !self.tree.add(no, f);
    }
}

/// A file's bytes for [`kinds`], `left` bytes of reading at most.
pub struct View<'a, R> {
    pub disk: &'a mut Disk<R>,
    pub stream: Stream<'a>,
    pub len: u64,
    pub left: u64,
}

impl<R: Read + Seek> kinds::Bytes for View<'_, R> {
    fn read(&mut self, at: u64, buf: &mut [u8]) -> bool {
        let n = buf.len() as u64;
        let there = at.checked_add(n).is_some_and(|end| end <= self.len);
        if !there || self.left < n {
            return false;
        }
        self.left -= n;
        self.stream.read(self.disk, at, buf).is_ok()
    }

    fn len(&self) -> u64 {
        self.len
    }
}

/// The largest `$I` record read, and how many: each is 544 bytes or less in practice.
const MOST_RECORDS: usize = 200_000;
/// How much of a file is read to follow its structure.
const MOST_READ: u64 = 64 << 20;
/// How much is looked at for zeros.
const SAMPLE: u64 = 4096;

/// Rates every file of `raw` and adds it to `scan`.
pub fn finish<R: Read + Seek>(
    disk: &mut Disk<R>,
    space: &mut Space,
    raw: Raws,
    scan: &mut Scan,
    watch: Watch,
) {
    let Raws {
        mut files,
        mut tree,
        ..
    } = raw;
    let bin = bin_records(disk, &files, &mut tree);
    for (no, path) in tree.renamed(|parent, name| {
        let (rest, record) = recycle::pair(name)?;
        let original = bin.get(&(parent.no, rest.to_owned()))?;
        (!record).then(|| original.path())
    }) {
        tree.moved.insert(no, path);
    }
    // In the bin only its own files count: not a live `$Report.txt` elsewhere, nor the records.
    files.retain(|f| {
        let Some((rest, record)) = recycle::pair(&f.name) else {
            return !f.live;
        };
        let known = bin.contains_key(&(f.parent.no, rest.to_owned()));
        if record { !known && !f.live } else { known || !f.live }
    });

    let mut facts: Vec<Facts> = files.iter().map(|f| facts(disk, space, f)).collect();
    share(&files, &mut facts);
    compare(disk, &files, &mut facts, scan, watch);

    for (f, mut facts) in files.into_iter().zip(facts) {
        let fits = matches!(facts.content, Content::Start | Content::Whole);
        facts.damaged |= f.doubtful && !fits;
        let (state, why) = rate(&facts);
        let original = recycle::pair(&f.name)
            .and_then(|(rest, _)| bin.get(&(f.parent.no, rest.to_owned())))
            .cloned();
        let (folder, folder_known) = match &original {
            Some(o) => (o.folder.as_str().into(), true),
            None => tree.path(f.parent),
        };
        scan.files.push(Found {
            first_letter_gone: f.first_letter_gone && original.is_none(),
            deleted: original.as_ref().and_then(|o| o.deleted),
            name: original.map_or(f.name, |o| o.name),
            folder,
            folder_known,
            size: f.size,
            created: f.created,
            changed: f.changed,
            place: f.place,
            packed: f.packed,
            origin: if f.live { Origin::Bin } else { Origin::Deleted },
            content: facts.content,
            state,
            why,
        });
    }
}

/// What the Recycle Bin's records say, by their folder and the name they share with their file.
fn bin_records<R: Read + Seek>(
    disk: &mut Disk<R>,
    files: &[Raw],
    tree: &mut Tree,
) -> HashMap<(u64, String), Original> {
    let mut known: HashMap<(u64, String), Original> = HashMap::new();
    let mut read = 0;
    for f in files {
        let Some((rest, true)) = recycle::pair(&f.name) else {
            continue;
        };
        let path = tree.path(f.parent).0;
        let top = path.split('\\').nth(1).unwrap_or_default();
        let small = (recycle::SMALLEST..=recycle::LARGEST).contains(&f.size);
        if !small || !top.eq_ignore_ascii_case(recycle::FOLDER) {
            continue;
        }
        read += 1;
        if read > MOST_RECORDS {
            break;
        }
        let mut b = vec![0; f.size as usize];
        let Some(o) = read_all(disk, f, &mut b).then(|| recycle::read(&b)).flatten() else {
            continue;
        };
        let key = (f.parent.no, rest.to_owned());
        // A record in use says more than a deleted one of the same name.
        if f.live || !known.contains_key(&key) {
            known.insert(key, o);
        }
    }
    known
}

fn read_all<R: Read + Seek>(disk: &mut Disk<R>, f: &Raw, b: &mut [u8]) -> bool {
    match &f.place {
        Place::Unknown => false,
        Place::Record {
            at,
            size,
            from,
            len,
        } => crate::ntfs::record_at(disk, *at, *size).is_ok_and(|r| {
            let from = *from as usize;
            let content = r.get(from..from + *len as usize);
            let content = content.filter(|c| c.len() == b.len());
            content.map(|c| b.copy_from_slice(c)).is_some()
        }),
        Place::Pieces { pieces, valid } => Stream::new(pieces, *valid).read(disk, 0, b).is_ok(),
    }
}

/// What the records and the file system's account of its clusters say of a file.
fn facts<R: Read + Seek>(disk: &mut Disk<R>, space: &mut Space, f: &Raw) -> Facts {
    let mut facts = Facts {
        in_bin: f.live,
        size: f.size,
        placed: f.place != Place::Unknown,
        in_record: matches!(f.place, Place::Record { .. }),
        packed: f.packed.is_some(),
        damaged: f.damaged,
        sure: f.sure,
        ..Facts::default()
    };
    if let Place::Pieces { pieces, .. } = &f.place {
        for (at, len) in pieces.iter().filter_map(|p| Some((p.at?, p.len))) {
            let (first, count) = ((at - space.heap) / space.cluster, len / space.cluster);
            facts.clusters = facts.clusters.saturating_add(count);
            if !f.live {
                facts.used = facts.used.saturating_add(space.used(disk, first, count));
            }
        }
    }
    facts
}

/// Marks the files whose place, or a part of it, another deleted file claims too. Two records of one
/// file (it was renamed or moved, then deleted) have the very same place and size: that is one claim.
fn share(files: &[Raw], facts: &mut [Facts]) {
    let mut claims: HashMap<(&[Piece], u64), usize> = HashMap::new();
    let mut of = vec![usize::MAX; files.len()];
    let mut parts: Vec<(u64, u64, usize)> = Vec::new();
    for (i, f) in files.iter().enumerate() {
        let Place::Pieces { pieces, .. } = &f.place else {
            continue;
        };
        if f.live || facts[i].used >= facts[i].clusters {
            continue;
        }
        let next = claims.len();
        let claim = *claims.entry((pieces, f.size)).or_insert(next);
        of[i] = claim;
        if claim == next {
            let there = pieces.iter().filter_map(|p| Some((p.at?, p.len)));
            parts.extend(there.map(|(at, len)| (at, at.saturating_add(len), claim)));
        }
    }
    parts.sort_unstable();
    let mut shared = vec![false; claims.len()];
    // The part that reaches furthest so far: whatever starts before its end lies over it.
    let mut last: Option<(u64, usize)> = None;
    for (from, to, claim) in parts {
        if let Some((end, other)) = last
            && from < end
            && other != claim
        {
            shared[claim] = true;
            shared[other] = true;
        }
        if last.is_none_or(|(end, _)| to > end) {
            last = Some((to, claim));
        }
    }
    for (facts, claim) in facts.iter_mut().zip(of) {
        facts.shared = shared.get(claim).copied().unwrap_or(false);
    }
}

/// Compares what is left of each file with its kind, in the order of their places: a hard disk's
/// head goes over it once.
fn compare<R: Read + Seek>(
    disk: &mut Disk<R>,
    files: &[Raw],
    facts: &mut [Facts],
    scan: &mut Scan,
    watch: Watch,
) {
    let mut order: Vec<(u64, usize)> = Vec::new();
    for (i, (f, facts)) in files.iter().zip(facts.iter()).enumerate() {
        let gone = !facts.in_record && facts.used >= facts.clusters;
        if f.live || f.size == 0 || !facts.placed || facts.packed || gone {
            continue;
        }
        let at = match &f.place {
            Place::Record { at, .. } => *at,
            Place::Pieces { pieces, .. } => pieces.iter().find_map(|p| p.at).unwrap_or(0),
            Place::Unknown => continue,
        };
        order.push((at, i));
    }
    order.sort_unstable();
    let all = order.len() as u64;
    for (done, (_, i)) in order.into_iter().enumerate() {
        if scan.stopped {
            return;
        }
        if done % 64 == 0 && !watch(Step::Contents, done as u64, all) {
            scan.stopped = true;
            return;
        }
        facts[i].content = content(disk, &files[i], &facts[i]);
    }
}

fn content<R: Read + Seek>(disk: &mut Disk<R>, f: &Raw, facts: &Facts) -> Content {
    let ext = kinds::extension(&f.name);
    let (pieces, valid) = match &f.place {
        Place::Pieces { pieces, valid } => (pieces, *valid),
        _ => {
            let mut b = vec![0; f.size.min(64 << 10) as usize];
            if !read_all(disk, f, &mut b) {
                return Content::Unreadable;
            }
            return match kinds::fits(&ext, &b) {
                None => Content::NoKnownKind,
                Some(true) => Content::Start,
                Some(false) => Content::Other,
            };
        }
    };
    let mut stream = Stream::new(pieces, valid);
    let mut b = vec![0; f.size.min(SAMPLE) as usize];
    if stream.read(disk, 0, &mut b).is_err() {
        return Content::Unreadable;
    }
    let fits = kinds::fits(&ext, &b);
    if b.iter().all(|b| *b == 0) {
        // A file may start with zeros (a disc image does): only without a known start is it asked
        // for more, in the middle and at the end. A file that never held anything else is as lost
        // with them as without.
        let n = b.len() as u64;
        let zeros = fits.is_some()
            || [f.size / 2, f.size - n].into_iter().all(|at| {
                let at = at.min(f.size - n);
                stream.read(disk, at, &mut b).is_ok() && b.iter().all(|b| *b == 0)
            });
        if zeros {
            return Content::Zeros;
        }
    }
    match fits {
        None => Content::NoKnownKind,
        Some(false) => Content::Other,
        // Only where the answer changes the rating is more than the start read.
        Some(true) if facts.sure || facts.clusters < 2 => Content::Start,
        Some(true) => {
            let mut view = View {
                disk,
                stream,
                len: f.size,
                left: f.size.min(MOST_READ) + (1 << 20),
            };
            let kind = Kind::at_start(&b);
            if kind.is_some_and(|k| kinds::whole(k, &mut view)) {
                Content::Whole
            } else {
                Content::Start
            }
        }
    }
}
