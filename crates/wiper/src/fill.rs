//! Wiping free space: files written into our folder until only the room Windows needs is left,
//! written over as often as asked, and removed.

use crate::{Disk, Fault, Note, Notes, tidy};

/// What is written at once: the room left is looked at, and a stop heard, before each.
pub const BLOCK: u64 = 4 << 20;
/// The longest file: FAT32 takes no 4 GB, and room is given back a file at a time.
pub const FILE: u64 = 1 << 30;
/// What is written before it is waited for until it is on the drive itself. Short: nobody hears a
/// stop or looks at the room meanwhile.
pub const FLUSH: u64 = 64 << 20;

/// The sizes; smaller ones for a made-up drive.
#[derive(Clone, Copy, Debug)]
pub struct Sizes {
    pub block: u64,
    /// A whole number of blocks, both.
    pub file: u64,
    pub flush: u64,
}

impl Default for Sizes {
    fn default() -> Self {
        Sizes {
            block: BLOCK,
            file: FILE,
            flush: FLUSH,
        }
    }
}

/// What to do on one drive.
#[derive(Clone, Copy, Debug)]
pub struct Work {
    /// The bytes that stay free.
    pub reserve: u64,
    pub times: u32,
    /// What the data starts from.
    pub seed: u64,
    pub sizes: Sizes,
}

/// How far it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Step {
    /// The time it is being written over now, from 1.
    pub time: u32,
    pub times: u32,
    /// Bytes written, and all that will be, every time counted.
    pub done: u64,
    pub all: u64,
}

/// Whether to go on; asked before each block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Go {
    On,
    Stop,
}

/// How a wipe ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Done,
    Stopped,
    /// There was no room to write over: nothing was wiped.
    NoRoom,
    /// The note for the next start couldn't be kept: nothing was made on the drive.
    NoNote,
    Failed(Fault),
}

/// What a wipe did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Report {
    pub end: End,
    /// The bytes that were written over at least once, on the drive itself: what was still in
    /// Windows' memory when it ended isn't counted.
    pub reached: u64,
    /// The bytes written over as often as asked.
    pub finished: u64,
    /// Why our folder is still there; its note stays then, for the next start.
    pub left: Option<tidy::Left>,
}

impl Report {
    fn nothing(end: End) -> Report {
        Report {
            end,
            reached: 0,
            finished: 0,
            left: None,
        }
    }
}

/// Data no drive or file system can make smaller, and no two blocks alike: compressed, zeros would
/// take no room and reach nothing. Not for keeping secrets: nobody gains by guessing it.
pub struct Filler {
    state: u64,
    block: Vec<u8>,
}

impl Filler {
    pub fn new(seed: u64, block: u64) -> Filler {
        Filler {
            state: seed,
            block: vec![0; block as usize],
        }
    }

    /// The next block. (SplitMix64, by Sebastiano Vigna's public description.)
    pub fn next_block(&mut self) -> &[u8] {
        for eight in self.block.chunks_mut(8) {
            self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = self.state;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^= z >> 31;
            eight.copy_from_slice(&z.to_le_bytes()[..eight.len()]);
        }
        &self.block
    }
}

/// Why the writing ended before it was done.
enum Halt {
    Stop,
    Fault(Fault),
}

impl From<Fault> for Halt {
    fn from(f: Fault) -> Halt {
        Halt::Fault(f)
    }
}

/// The files that are there.
struct Files<'a> {
    disk: &'a mut dyn Disk,
    work: Work,
    data: Filler,
    /// Each file's length: file 1 first.
    lens: Vec<u64>,
    /// Bytes written the first time, wherever they are.
    written: u64,
    /// Of the last file, the bytes that may not be on the drive itself yet.
    waiting: u64,
    /// The bytes that got there ([`Report::reached`]).
    reached: u64,
}

impl Files<'_> {
    /// Another program took so much of the room for Windows that half of it is gone: our last
    /// files go until it is back, or none of ours is left. The free room there is then.
    fn give_back(&mut self) -> Result<u64, Fault> {
        let mut free = self.disk.free()?;
        if free < self.work.reserve / 2 {
            while free < self.work.reserve && !self.lens.is_empty() {
                self.disk.remove(self.lens.len() as u32)?;
                self.lens.pop();
                // What of it wasn't on the drive yet may never have got there.
                self.waiting = 0;
                free = self.disk.free()?;
            }
        }
        Ok(free)
    }

    /// Waits until the last file is on the drive itself; only then does it count.
    fn settle(&mut self) -> Result<(), Fault> {
        if self.waiting > 0 {
            self.disk.flush(self.lens.len() as u32)?;
            self.reached += std::mem::take(&mut self.waiting);
        }
        Ok(())
    }

    /// The first time: new files until only the reserve is left, `most` bytes at most. The limit
    /// ends it also on a drive whose free room doesn't get less.
    fn fill(&mut self, most: u64, told: &mut dyn FnMut(Step) -> Go) -> Result<(), Halt> {
        let Sizes { block, file, flush } = self.work.sizes;
        let times = self.work.times;
        while self.written + block <= most {
            let step = Step {
                time: 1,
                times,
                done: self.written,
                all: most.saturating_mul(times.into()),
            };
            if told(step) == Go::Stop {
                return Err(Halt::Stop);
            }
            if self.give_back()? < self.work.reserve.saturating_add(block) {
                break;
            }
            if self.lens.last().is_none_or(|len| len + block > file) {
                self.settle()?;
                match self.disk.create(self.lens.len() as u32 + 1) {
                    Err(Fault::Full) => break,
                    other => other?,
                }
                self.lens.push(0);
            }
            let n = self.lens.len() as u32;
            let Some(len) = self.lens.last_mut() else {
                break;
            };
            match self.disk.write(n, *len, self.data.next_block()) {
                // Less room than Windows said, such as a limit for this account.
                Err(Fault::Full) => break,
                other => other?,
            }
            *len += block;
            self.written += block;
            self.waiting += block;
            if self.waiting >= flush {
                self.settle()?;
            }
        }
        Ok(self.settle()?)
    }

    /// Writes over every file once more. Each time is on the drive itself before the next begins:
    /// left in Windows' memory, only the last would ever get there.
    fn again(&mut self, time: u32, told: &mut dyn FnMut(Step) -> Go) -> Result<(), Halt> {
        let Sizes { block, flush, .. } = self.work.sizes;
        let mut here = 0;
        let mut i = 0;
        while i < self.lens.len() {
            let (mut at, mut waiting) = (0, 0);
            while self.lens.get(i).is_some_and(|len| at < *len) {
                let once: u64 = self.lens.iter().sum();
                let step = Step {
                    time,
                    times: self.work.times,
                    done: once * u64::from(time - 1) + here,
                    all: once * u64::from(self.work.times),
                };
                if told(step) == Go::Stop {
                    return Err(Halt::Stop);
                }
                self.give_back()?;
                if i >= self.lens.len() {
                    return Ok(());
                }
                self.disk.write(i as u32 + 1, at, self.data.next_block())?;
                at += block;
                here += block;
                waiting += block;
                if waiting >= flush {
                    self.disk.flush(i as u32 + 1)?;
                    waiting = 0;
                }
            }
            if waiting > 0 && i < self.lens.len() {
                self.disk.flush(i as u32 + 1)?;
            }
            i += 1;
        }
        Ok(())
    }
}

/// Wipes the free space of the drive `disk` is on. Whatever happens, our files are removed before
/// it returns, or [`Report::left`] says why not and `note` stays for the next start.
pub fn wipe(
    disk: &mut dyn Disk,
    notes: &mut dyn Notes,
    note: &Note,
    work: Work,
    told: &mut dyn FnMut(Step) -> Go,
) -> Report {
    let block = work.sizes.block;
    let free = match disk.free() {
        Ok(free) => free,
        Err(f) => return Report::nothing(End::Failed(f)),
    };
    let most = free.saturating_sub(work.reserve) / block * block;
    if most == 0 || work.times == 0 {
        return Report::nothing(End::NoRoom);
    }
    // The note first: a cut right after the folder is made has to leave one.
    if notes.keep(note).is_err() {
        let _ = notes.forget(note);
        return Report::nothing(End::NoNote);
    }
    if let Err(f) = disk.make_folder() {
        let left = if f == Fault::Exists {
            // Not ours, whatever it is.
            None
        } else {
            tidy::clear(disk).err()
        };
        if left.is_none() {
            let _ = notes.forget(note);
        }
        return Report {
            left,
            ..Report::nothing(End::Failed(f))
        };
    }

    let mut files = Files {
        disk,
        work,
        data: Filler::new(work.seed, block),
        lens: Vec::new(),
        written: 0,
        waiting: 0,
        reached: 0,
    };
    let mut ended = files.fill(most, told);
    for time in 2..=work.times {
        if ended.is_ok() {
            ended = files.again(time, told);
        }
    }
    let (reached, whole) = (files.reached, files.lens.iter().sum());
    let end = match ended {
        Ok(()) if reached == 0 => End::NoRoom,
        Ok(()) => End::Done,
        Err(Halt::Stop) => End::Stopped,
        Err(Halt::Fault(f)) => End::Failed(f),
    };
    let left = tidy::clear(disk).err();
    if left.is_none() {
        // A note that stays finds no folder at the next start, and goes then.
        let _ = notes.forget(note);
    }
    Report {
        end,
        reached,
        finished: match (end, work.times) {
            (End::Done, 1) => reached,
            (End::Done, _) => whole,
            _ => 0,
        },
        left,
    }
}
