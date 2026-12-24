//! Drive Wiper's work behind its page (#28): a plan carried out on a thread of its own, and the
//! folders a cut left behind removed at the next start. Both ask
//! [`crate::abilities::WIPE_FREE_SPACE`] themselves, whoever calls them: while it is `false`
//! nothing is written to any drive and nothing is removed from one.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use mcl_wiper::drives::{Drive, GIB, Kind, Medium, Uses};
use mcl_wiper::fill::{End, Go, Report, Sizes, Step, Work, wipe};
use mcl_wiper::plan::Plan;
use mcl_wiper::tidy::{Tidied, tidy};
use mcl_wiper::{Disk, Fault, Note, NoteFolder, Notes, fresh};

/// Where the notes are, in the data folder.
const NOTES: &str = "wipes";

/// One at a time: a wipe, or the tidying up after an earlier one.
static WORK: Mutex<()> = Mutex::new(());

/// What the tidying up at this start did, for the page.
static TIDIED: Mutex<Option<Tidied>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Why a wipe didn't start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoStart {
    /// It isn't there for people yet.
    Off,
    /// There is no data folder for the note the next start needs.
    NoPlace,
    NoThread,
}

/// How a wipe stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    /// The drive it is at, by its place in the plan, and how far it is there.
    pub part: usize,
    pub step: Step,
    /// What was done on the drives before, in the plan's order; none for one that wasn't begun.
    pub done: Vec<Option<Report>>,
    /// The person asked it to stop.
    pub stopping: bool,
    pub ended: bool,
}

/// What a running wipe and the page share.
#[derive(Default)]
struct Shared {
    stop: AtomicBool,
    now: Mutex<Now>,
}

/// A wipe on its thread. Let go of, it stops and removes its files.
pub struct Job {
    pub plan: Plan,
    shared: Arc<Shared>,
}

impl Job {
    pub fn now(&self) -> Now {
        Now {
            stopping: self.shared.stop.load(Ordering::SeqCst),
            ..lock(&self.shared.now).clone()
        }
    }

    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::SeqCst);
    }

    /// A made-up one that stands at `now` and does nothing.
    pub fn made_up(plan: Plan, now: Now) -> Job {
        Job {
            plan,
            shared: Arc::new(Shared {
                stop: AtomicBool::new(now.stopping),
                now: Mutex::new(now),
            }),
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop();
    }
}

/// A note's folder on its drive; none when the drive isn't connected.
type Open<'a> = &'a mut dyn FnMut(&Note) -> Option<Box<dyn Disk>>;

#[cfg(windows)]
fn on_this_pc(note: &Note) -> Option<Box<dyn Disk>> {
    crate::win32::wiper::Folder::of(note).map(|f| Box::new(f) as Box<dyn Disk>)
}

// Only Windows has these drives.
#[cfg(not(windows))]
fn on_this_pc(_: &Note) -> Option<Box<dyn Disk>> {
    None
}

/// Starts wiping what `plan` says. `wake` is called when there is something new to show.
pub fn start(plan: Plan, wake: impl Fn() + Send + 'static) -> Result<Job, NoStart> {
    if !crate::abilities::WIPE_FREE_SPACE {
        return Err(NoStart::Off);
    }
    let data = mcl_ipc::data_dir().ok_or(NoStart::NoPlace)?;
    let shared = Arc::new(Shared::default());
    let (theirs, parts) = (shared.clone(), plan.clone());
    std::thread::Builder::new()
        .name("mcl-wipe".into())
        .spawn(move || {
            #[cfg(windows)]
            crate::win32::quiet_thread_errors();
            let _one = lock(&WORK);
            let mut notes = NoteFolder(data.join(NOTES));
            let sizes = Sizes::default();
            let done = crate::caught::catch(|| {
                carry_out(&parts, sizes, &mut notes, &mut on_this_pc, &theirs, &wake);
            });
            if done.is_err() {
                // Its files went as they were closed; its folder goes at the next start.
                tracing::error!("Drive Wiper: a wipe failed: a panic");
            }
            lock(&theirs.now).ended = true;
            wake();
        })
        .map_err(|e| {
            tracing::error!("Drive Wiper: no thread for a wipe: {e}");
            NoStart::NoThread
        })?;
    Ok(Job { plan, shared })
}

/// One drive after the other. A drive that fails doesn't keep the next from being wiped; a stop
/// ends it all.
fn carry_out(
    plan: &Plan,
    sizes: Sizes,
    notes: &mut dyn Notes,
    open: Open,
    shared: &Shared,
    wake: &dyn Fn(),
) {
    lock(&shared.now).done = vec![None; plan.parts.len()];
    for (i, part) in plan.parts.iter().enumerate() {
        if shared.stop.load(Ordering::SeqCst) {
            break;
        }
        {
            let mut now = lock(&shared.now);
            (now.part, now.step) = (i, Step::default());
        }
        let nothing = |end| Report {
            end,
            reached: 0,
            finished: 0,
            left: None,
        };
        let report = match fresh() {
            None => nothing(End::Failed(Fault::Other(0))),
            Some((folder, seed)) => {
                let note = Note {
                    volume: part.drive.volume.clone(),
                    folder,
                };
                let work = Work {
                    reserve: part.reserve,
                    times: part.times,
                    seed,
                    sizes,
                };
                let mut told = |step: Step| {
                    lock(&shared.now).step = step;
                    wake();
                    if shared.stop.load(Ordering::SeqCst) {
                        Go::Stop
                    } else {
                        Go::On
                    }
                };
                match open(&note) {
                    None => nothing(End::Failed(Fault::Gone)),
                    Some(mut disk) => wipe(disk.as_mut(), notes, &note, work, &mut told),
                }
            }
        };
        tracing::info!(
            "Drive Wiper: drive {} of {}: {:?}, left behind: {:?}",
            i + 1,
            plan.parts.len(),
            report.end,
            report.left
        );
        lock(&shared.now).done[i] = Some(report);
        wake();
    }
}

/// Removes, on a thread of its own, the folders of wipes that were cut. Only by the copy that
/// keeps the data folder for itself: a wipe of another one may be running.
pub fn tidy_at_start(data: Option<&Path>, only_copy: bool) {
    if !crate::abilities::WIPE_FREE_SPACE {
        return;
    }
    let Some(folder) = data.filter(|_| only_copy).map(|d| d.join(NOTES)) else {
        return;
    };
    let spawned = std::thread::Builder::new()
        .name("mcl-wipe-tidy".into())
        .spawn(move || {
            #[cfg(windows)]
            crate::win32::quiet_thread_errors();
            let _one = lock(&WORK);
            match tidy(&mut NoteFolder(folder), &mut on_this_pc) {
                Ok(done) if done == Tidied::default() => {}
                Ok(done) => {
                    tracing::info!(
                        "Drive Wiper: after an earlier wipe: {} folders removed, {} on drives \
                         that aren't connected, {} still there, {} notes not read",
                        done.removed,
                        done.waiting,
                        done.left.len(),
                        done.unread
                    );
                    *lock(&TIDIED) = Some(done);
                }
                Err(e) => tracing::warn!("Drive Wiper: its notes can't be read: {}", e.kind()),
            }
        });
    if let Err(e) = spawned {
        tracing::warn!("Drive Wiper: no thread to tidy up: {e}");
    }
}

/// What this start's tidying up couldn't remove, in words; none when nothing is left.
pub fn still_there() -> Option<String> {
    said_of(lock(&TIDIED).as_ref()?)
}

fn said_of(done: &Tidied) -> Option<String> {
    let n = done.waiting + done.left.len();
    (n > 0).then(|| {
        format!(
            "An earlier wipe was cut off. {} of its files is still there, on a drive that isn't \
             connected or that is in use. Mister Cleaner removes it at its next start; if that drive is gone for good, there is \
             nothing to do.",
            if n == 1 {
                "A folder".to_owned()
            } else {
                format!("In {n} places a folder")
            }
        )
    })
}

/// Drives that don't exist, for tests and published pictures.
pub fn made_up_drives() -> Vec<Drive> {
    let drive = |n: u8, root: &str, label: &str, total: u64, free: u64, kind| Drive {
        volume: format!(r"\\?\Volume{{00000000-0000-0000-0000-0000000000{n:02x}}}\"),
        root: root.into(),
        label: label.into(),
        file_system: "NTFS".into(),
        total: total * GIB,
        free: free * GIB,
        kind,
        medium: Medium::Own,
        uses: Uses::NOTHING,
        ..Drive::default()
    };
    let windows = Drive {
        uses: Uses {
            windows: Some(true),
            page_file: Some(true),
            app: Some(true),
            data: Some(true),
            profile: Some(true),
            starts: Some(false),
        },
        ..drive(1, r"C:\", "", 476, 118, Kind::Ssd)
    };
    let paging = Drive {
        uses: Uses {
            page_file: Some(true),
            ..Uses::NOTHING
        },
        ..drive(3, r"E:\", "Games", 931, 120, Kind::Ssd)
    };
    let stick = Drive {
        file_system: "FAT32".into(),
        removable: true,
        ..drive(5, r"G:\", "HOLIDAY", 29, 21, Kind::Stick)
    };
    let locked = Drive {
        file_system: String::new(),
        total: 0,
        free: 0,
        uses: Uses {
            starts: None,
            ..Uses::NOTHING
        },
        ..drive(6, r"H:\", "", 0, 0, Kind::Usb)
    };
    vec![
        windows,
        drive(2, r"D:\", "Photos", 1863, 742, Kind::HardDisk),
        paging,
        drive(4, r"F:\", "Backup", 3726, 0, Kind::Usb),
        stick,
        locked,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcl_wiper::fake::{FakeDisk, FakeNotes};
    use mcl_wiper::plan::Part;
    use mcl_wiper::tidy::Left;

    const UNIT: u64 = 1024;

    fn plan(drives: usize, times: u32) -> Plan {
        let part = |i| Part {
            drive: made_up_drives().swap_remove(i),
            times,
            once: None,
            reserve: 2 * UNIT,
            fill: 0,
        };
        Plan {
            parts: (0..drives).map(part).collect(),
            left_out: Vec::new(),
        }
    }

    const SIZES: Sizes = Sizes {
        block: UNIT,
        file: 4 * UNIT,
        flush: 2 * UNIT,
    };

    /// The whole point of the switch: whoever calls, nothing starts.
    #[test]
    fn while_it_is_off_nothing_starts() {
        let r = start(plan(1, 1), || panic!("something ran"));
        assert_eq!(r.err(), Some(NoStart::Off));
        // A note in the data folder isn't even read.
        let dir = tempfile::tempdir().unwrap();
        let note = Note {
            volume: made_up_drives().swap_remove(0).volume,
            folder: fresh().unwrap().0,
        };
        let mut notes = NoteFolder(dir.path().join(NOTES));
        notes.keep(&note).unwrap();
        tidy_at_start(Some(dir.path()), true);
        assert_eq!(notes.all().unwrap(), (vec![note], 0));
        assert_eq!(still_there(), None);
    }

    #[test]
    fn a_drive_that_fails_doesnt_keep_the_next() {
        let good = FakeDisk::new(UNIT, 10, 2);
        let (shared, mut notes) = (Shared::default(), FakeNotes::default());
        let p = plan(2, 3);
        let first = p.parts[0].drive.volume.clone();
        let mut open =
            |n: &Note| (n.volume != first).then(|| Box::new(good.clone()) as Box<dyn Disk>);
        carry_out(&p, SIZES, &mut notes, &mut open, &shared, &|| {});
        let now = lock(&shared.now).clone();
        assert_eq!(now.done[0].unwrap().end, End::Failed(Fault::Gone));
        let second = now.done[1].unwrap();
        assert_eq!((second.end, second.reached), (End::Done, 6 * UNIT));
        assert_eq!(good.wiped(3), 6);
        assert!(!good.has_folder() && notes.notes.is_empty());
    }

    #[test]
    fn a_stop_ends_it_for_every_drive() {
        let disk = FakeDisk::new(UNIT, 10, 2);
        let (shared, mut notes) = (Shared::default(), FakeNotes::default());
        let mut open = |_: &Note| Some(Box::new(disk.clone()) as Box<dyn Disk>);
        // The first news stops it.
        let stop = || shared.stop.store(true, Ordering::SeqCst);
        carry_out(&plan(2, 1), SIZES, &mut notes, &mut open, &shared, &stop);
        let now = lock(&shared.now).clone();
        assert_eq!(now.done[0].unwrap().end, End::Stopped);
        assert_eq!(now.done[1], None);
        assert!(!disk.has_folder());
    }

    #[test]
    fn what_a_cut_left_is_said_until_it_is_gone() {
        assert_eq!(
            said_of(&Tidied {
                removed: 3,
                ..Tidied::default()
            }),
            None
        );
        let waiting = Tidied {
            waiting: 1,
            ..Tidied::default()
        };
        assert!(said_of(&waiting).unwrap().contains("A folder of its files"));
        let note = Note {
            volume: String::new(),
            folder: fresh().unwrap().0,
        };
        let two = Tidied {
            left: vec![(note, Left::Others(1))],
            ..waiting
        };
        assert!(said_of(&two).unwrap().contains("In 2 places"));
    }
}
