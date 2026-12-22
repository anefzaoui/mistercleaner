//! Which drives and volumes the Storage page may still ask (storage.rs, "Hands off"): what the
//! program remembers of each drive for as long as it runs, and the one gate every question to a
//! drive or volume goes through.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::storage::{Ask, Fact, LIMIT, StorageProbe, Why, bus};
use crate::storage_decode::Descriptor;

/// What isn't one drive's to answer, and may hang all the same: the lists, and the counters.
pub(crate) const LISTS: &str = "lists";
pub(crate) const COUNTERS: &str = "counters";

/// By key: a drive's path, a volume's name, [`LISTS`] or [`COUNTERS`].
#[derive(Debug, Default)]
struct Record {
    /// Failed to answer once.
    failed: BTreeSet<String>,
    /// Being asked: since when, and by which reader. Written before the drive is opened.
    out: BTreeMap<String, (Instant, u64)>,
    readers: u64,
    /// The drives each volume is on, by path; none for one that is on no drive Windows names.
    places: BTreeMap<String, BTreeSet<String>>,
}

/// The program's one record of the drives: the ones that failed to answer once, never asked
/// again; the ones a question is out to, not asked another before it is back; and which volumes
/// are on which, so that a drive's volumes are left alone with it. A page opened anew uses the
/// same record, so closing the page forgets nothing.
#[derive(Clone, Debug)]
pub struct Distrust {
    record: Arc<Mutex<Record>>,
    limit: Duration,
}

impl Default for Distrust {
    fn default() -> Self {
        Distrust {
            record: Arc::default(),
            limit: LIMIT,
        }
    }
}

impl Distrust {
    #[cfg(test)]
    pub(crate) fn with_limit(limit: Duration) -> Distrust {
        Distrust {
            limit,
            ..Distrust::default()
        }
    }

    fn record(&self) -> MutexGuard<'_, Record> {
        self.record.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A new reader's number.
    pub(crate) fn reader(&self) -> u64 {
        let mut r = self.record();
        r.readers += 1;
        r.readers
    }

    pub(crate) fn add(&self, keys: &[String]) {
        self.record().failed.extend(keys.iter().cloned());
    }

    /// Whether it failed, or has kept a question for longer than [`LIMIT`].
    pub(crate) fn failed(&self, key: &str) -> bool {
        let r = self.record();
        r.failed.contains(key) || r.out.get(key).is_some_and(|o| o.0.elapsed() >= self.limit)
    }

    /// Whether any drive, volume or the counters failed: then what isn't known to be on another
    /// drive is left alone too. (A slow list is no drive's failure.)
    pub(crate) fn any_failed(&self) -> bool {
        let r = self.record();
        let late = |(k, o): (&String, &(Instant, u64))| k != LISTS && o.0.elapsed() >= self.limit;
        r.failed.iter().any(|k| k != LISTS) || r.out.iter().any(late)
    }

    /// Whether a drive or volume has a question out, any reader's.
    pub(crate) fn any_out(&self) -> bool {
        let r = self.record();
        r.out.keys().any(|k| k != LISTS && k != COUNTERS)
    }

    /// Whether the counters are being read, and not late.
    pub(crate) fn counting(&self) -> bool {
        let r = self.record();
        r.out
            .get(COUNTERS)
            .is_some_and(|o| o.0.elapsed() < self.limit)
    }

    /// Why there are no lists: no drive is to blame for that.
    pub(crate) fn why_no_lists(&self) -> Why {
        let r = self.record();
        match r.out.get(LISTS) {
            _ if r.failed.contains(LISTS) => Why::Failed,
            Some(o) if o.0.elapsed() >= self.limit => Why::TimedOut,
            _ => Why::Reading,
        }
    }

    /// Why reader `me` may not ask it: it failed, or an earlier reader's question is still out.
    pub(crate) fn why_not(&self, key: &str, me: u64) -> Option<Why> {
        if self.failed(key) {
            return Some(Why::Distrusted);
        }
        let r = self.record();
        r.out
            .get(key)
            .is_some_and(|o| o.1 != me)
            .then_some(Why::StillOut)
    }

    /// Writes down that `keys` are being asked, all of them or, when one of them can't be, none.
    pub(crate) fn take(&self, keys: Vec<String>, me: u64) -> Option<Out> {
        let mut r = self.record();
        if keys
            .iter()
            .any(|k| r.failed.contains(k) || r.out.contains_key(k))
        {
            return None;
        }
        let since = Instant::now();
        r.out.extend(keys.iter().map(|k| (k.clone(), (since, me))));
        drop(r);
        Some(Out {
            distrust: self.clone(),
            keys,
            since,
        })
    }

    /// The drives the volume is on, when that is known.
    pub(crate) fn drives_of(&self, volume: &str) -> Option<BTreeSet<String>> {
        self.record().places.get(volume).cloned()
    }

    /// Forgets which drives a volume is on when one of them isn't `listed` any more: it may have
    /// come back under another path. Kept when one of them failed, so that the volume is left
    /// alone with it, or has a question out, which may be to the volume. Gives the forgotten ones.
    pub(crate) fn forget_moved(&self, listed: &BTreeSet<String>) -> Vec<String> {
        let mut r = self.record();
        let busy = |p: &String| r.failed.contains(p) || r.out.contains_key(p);
        let moved = |on: &BTreeSet<String>| !on.is_subset(listed) && !on.iter().any(busy);
        let all = r.places.iter().filter(|(_, on)| moved(on));
        let forgotten: Vec<String> = all.map(|(volume, _)| volume.clone()).collect();
        r.places.retain(|volume, _| !forgotten.contains(volume));
        forgotten
    }

    pub(crate) fn place(&self, volume: &str, on: Option<BTreeSet<String>>) {
        let mut r = self.record();
        match on {
            Some(on) => r.places.insert(volume.to_string(), on),
            None => r.places.remove(volume),
        };
    }
}

/// Questions that are out. Dropped once the answers are back, on whichever thread that happens;
/// when they never come back it stays, and so does the mark. A reader that broke down, or
/// answers that took longer than the limit, count as a failure; a list that came late doesn't,
/// and may be asked for again.
pub(crate) struct Out {
    distrust: Distrust,
    keys: Vec<String>,
    since: Instant,
}

impl Drop for Out {
    fn drop(&mut self) {
        let broke = std::thread::panicking();
        let late = self.since.elapsed() >= self.distrust.limit;
        let mut r = self.distrust.record();
        for k in std::mem::take(&mut self.keys) {
            r.out.remove(&k);
            if broke || (late && k != LISTS) {
                r.failed.insert(k);
            }
        }
    }
}

/// The one gate: asks one drive, or one volume on it, and stops for good once it fails to answer.
pub(crate) struct Asker<'a, P> {
    pub probe: &'a P,
    pub distrust: &'a Distrust,
    /// What fails when this does: the drive, or a volume's drives.
    pub keys: &'a [String],
    /// See [`trusted`]. Without it only the basics are asked.
    pub trusted: bool,
    /// Its card or disk comes out, so "not ready" is an answer.
    pub removable: bool,
    /// Why it stopped, when that was during this read.
    pub ended: Cell<Option<Why>>,
}

impl<P: StorageProbe> Asker<'_, P> {
    /// Asks the drive at `path`: every error that isn't an answer is a failure.
    pub fn get<T>(&self, path: &str, ask: Ask, read: impl FnOnce(&[u8]) -> Option<T>) -> Fact<T> {
        if self.stopped() {
            return Err(self.why());
        }
        if !self.trusted && !ask.basic() {
            return Err(Why::NotAsked);
        }
        let b = self.probe.ask(path, ask).map_err(|e| self.error(e, true))?;
        read(&b).ok_or(Why::Damaged)
    }

    /// Asks a volume: its drive's own errors are failures, a file system's aren't.
    pub fn volume<T>(&self, ask: impl FnOnce(&P) -> Result<T, u32>) -> Fact<T> {
        if self.stopped() {
            return Err(self.why());
        }
        ask(self.probe).map_err(|e| self.error(e, false))
    }

    /// Whether Windows says the drive at `path` is asleep.
    pub fn asleep(&self, path: &str) -> bool {
        !self.stopped() && self.probe.awake(path) == Some(false)
    }

    fn stopped(&self) -> bool {
        self.keys.iter().any(|k| self.distrust.failed(k))
    }

    fn why(&self) -> Why {
        self.ended.get().unwrap_or(Why::Distrusted)
    }

    fn error(&self, code: u32, drive: bool) -> Why {
        let why = Why::of(code, self.probe.elevated(), self.removable);
        let failure = match why {
            // "No such file or path" (2, 3): there was nothing there to ask.
            _ if matches!(code, 2 | 3) => false,
            Why::NotGiven | Why::NoMedia | Why::NeedsAdmin | Why::Refused | Why::TooLong => false,
            Why::Gone | Why::TimedOut => true,
            // Not ready, no media (from a drive that can't be without), data error, not working,
            // hardware error, I/O error.
            _ => drive || matches!(code, 21 | 1112 | 23 | 31 | 483 | 1117),
        };
        if failure {
            self.distrust.add(self.keys);
            self.ended.set(Some(why));
        }
        why
    }
}

/// The top of Windows' device tree.
const ROOT: &str = r"HTREE\ROOT\";

/// Whether the drive may be asked for its own records: positively an internal SATA or NVMe one.
/// Three things have to agree: the bus its driver names, Windows' "inside this PC", and the
/// device tree, read to its top: straight on a PCI controller, with no USB or FireWire above it.
pub(crate) fn trusted(device: &crate::storage::DiskDevice, d: &Fact<Descriptor>) -> bool {
    let starts = |id: &String, with: &str| {
        id.get(..with.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(with))
    };
    let up = &device.ancestors;
    device.internal == Some(true)
        && d.as_ref()
            .is_ok_and(|d| matches!(d.bus, bus::SATA | bus::NVME))
        && up.first().is_some_and(|id| starts(id, r"PCI\"))
        && up.last().is_some_and(|id| starts(id, ROOT))
        && !up.iter().any(|id| {
            [r"USB\", r"USBSTOR\", r"1394\"]
                .iter()
                .any(|bad| starts(id, bad))
        })
}
