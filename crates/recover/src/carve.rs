//! The deep scan: files found by their content, where no record is left. Only the start of a cluster
//! in free space is looked at, because that is where file systems start a file, and only a file whose
//! own structure leads to its end is listed: its size is then known. How sure the rest is depends on
//! the kind ([`kinds::followed`]).

use std::collections::HashSet;
use std::io::{Read, Seek};

use crate::disk::{Disk, Piece, Place, Stream};
use crate::finish::View;
use crate::judge::{Content, Facts, State, rate};
use crate::kinds::{self, Kind, Proof};
use crate::map::{Account, Space};
use crate::{Found, MAX_FILES, Origin, Scan, Step, Watch};

/// Following structures may read this much more than what was looked through, and this many times it:
/// a disk full of false starts costs no more. Past that each start gets only the least.
const EXTRA: u64 = 256 << 20;
const TIMES: u64 = 4;
const LEAST: u64 = 64 << 10;

/// The step where there is no file system: a sector.
const SECTOR: u64 = 512;

pub fn carve<R: Read + Seek>(disk: &mut Disk<R>, scan: &mut Scan, watch: Watch) {
    let mut space = scan
        .space
        .take()
        .unwrap_or_else(|| Space::new(0, SECTOR, disk.len() / SECTOR, Account::AllFree));
    look(disk, &mut space, scan, watch);
    if scan.fs.is_some() {
        scan.space = Some(space);
    }
}

fn look<R: Read + Seek>(disk: &mut Disk<R>, space: &mut Space, scan: &mut Scan, watch: Watch) {
    // What the records led to already.
    let mut listed: HashSet<u64> = HashSet::new();
    for f in &scan.files {
        if let Place::Pieces { pieces, .. } = &f.place
            && f.state != State::Lost
        {
            listed.extend(pieces.first().and_then(|p| p.at));
        }
    }
    let often = ((4 << 20) / space.cluster).max(1);
    let (mut c, mut told, mut spent, mut free_to, mut number) = (0, 0, 0, 0, 0u64);
    while c < space.total {
        if c >= told {
            told = c + often;
            if !watch(Step::FreeSpace, c, space.total) {
                scan.stopped = true;
                return;
            }
        }
        if space.is_used(disk, c) {
            c += 1;
            continue;
        }
        let Some(at) = space.at(c) else { return };
        let mut start = [0; kinds::START];
        let kind = disk
            .read(at, &mut start)
            .ok()
            .and_then(|()| Kind::at_start(&start));
        let Some(kind) = kind.filter(|_| !listed.contains(&at)) else {
            c += 1;
            continue;
        };
        if scan.files.len() >= MAX_FILES {
            scan.full = true;
            return;
        }
        // It ends before the next cluster in use. Each cluster is asked about once, however many
        // starts there are.
        let most = space.clusters(kind.largest());
        let from = free_to.max(c);
        let ask = (c + most).saturating_sub(from);
        free_to = space.free_until(disk, from, ask);
        let len = (free_to.min(c + most) - c) * space.cluster;
        let whole = [Piece { at: Some(at), len }];
        let allowed = (c * space.cluster).saturating_mul(TIMES) + EXTRA;
        let left = allowed.saturating_sub(spent).max(LEAST);
        let mut view = View {
            disk,
            stream: Stream::new(&whole, len),
            len,
            left,
            short: false,
        };
        let end = kinds::end(kind, &mut view);
        spent += left - view.left;
        let Some(size) = end else {
            c += 1;
            continue;
        };
        view.len = size;
        view.left = LEAST;
        let ending = kinds::ending(kind, &mut view);
        let count = space.clusters(size);
        let Some(piece) = space.piece(c, count) else {
            return;
        };
        let content = match kinds::followed(kind) {
            Proof::Checksums => Content::Proven,
            Proof::Fits => Content::Fits,
            Proof::Start | Proof::Broken => Content::Start,
        };
        let (state, why) = rate(&Facts {
            size,
            placed: true,
            // That its clusters follow each other is an assumption.
            sure: false,
            clusters: count,
            content,
            ..Facts::default()
        });
        number += 1;
        scan.files.push(Found {
            name: format!("found-{number:06}.{ending}"),
            first_letter_gone: false,
            folder: "".into(),
            folder_known: false,
            size,
            created: None,
            changed: None,
            deleted: None,
            place: Place::Pieces {
                pieces: vec![piece],
                valid: size,
            },
            packed: None,
            origin: Origin::Content,
            content,
            state,
            why,
        });
        c += count;
    }
}
