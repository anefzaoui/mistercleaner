//! Which drives and volumes the Storage page may still ask (storage.rs, "Hands off"): what the
//! program remembers of each drive for as long as it runs, and the one gate every question to a
//! drive or volume goes through.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::storage::{Ask, Fact, LIMIT, StorageProbe, Why, bus};
use crate::storage_decode::{self as decode, Descriptor};

/// What isn't one drive's to answer, and may hang all the same: the lists, and the counters.
pub(crate) const LISTS: &str = "lists";
pub(crate) const COUNTERS: &str = "counters";
/// The question for every volume's BitLocker state, which Windows takes to every drive.
pub(crate) const BITLOCKER: &str = "bitlocker";
/// The look at the lists right before that question: no drive is to blame when it hangs.
pub(crate) const LOOK: &str = "look";

/// Its first build.
const WINDOWS_8: u32 = 9200;

/// By key: a drive's path, a volume's name, [`LISTS`], [`COUNTERS`] or [`BITLOCKER`].
#[derive(Debug, Default)]
struct Record {
    /// Failed to answer once.
    failed: BTreeSet<String>,
    /// Those of them whose only failure was to say that the device is gone.
    gone: BTreeSet<String>,
    /// Every drive that was ever listed, and whether the last list had it.
    listed: BTreeMap<String, bool>,
    /// The volumes last listed.
    volumes_listed: BTreeSet<String>,
    /// Volumes that may be on a drive that said it is gone: listed beside it while their own
    /// drives weren't known.
    unsure: BTreeSet<String>,
    /// Being asked: since when, and by which reader. Written before the drive is opened.
    out: BTreeMap<String, (Instant, u64)>,
    readers: u64,
    /// The drives each volume is on, by path; none for one that is on no drive Windows names.
    places: BTreeMap<String, BTreeSet<String>>,
    /// For the log: which drive and volume is which, Windows' numbers for the drives, and the
    /// questions that are out.
    drives: BTreeMap<String, usize>,
    volumes: BTreeMap<String, usize>,
    numbers: BTreeMap<String, u32>,
    asking: BTreeMap<u64, Asking>,
    asked: u64,
}

/// A question that is out, as the log names it.
#[derive(Debug)]
struct Asking {
    /// "drive 1 (disk 2), its size".
    what: String,
    since: Instant,
    /// The log says already that it takes too long.
    said: bool,
}

/// Who a question goes to.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Whom<'a> {
    /// By its path.
    Drive(&'a str),
    /// By its name.
    Volume(&'a str),
    Lists,
    /// All of them at once: the counters, BitLocker.
    Every,
}

impl Record {
    fn fail(&mut self, key: String) {
        self.gone.remove(&key);
        self.failed.insert(key);
    }

    /// Whether a drive that failed was only unplugged: it said that it is gone, and it is missing
    /// from the last list. While it is, the other drives are read. It stays failed, so neither it
    /// nor its volumes are asked again, and when it comes back under the same path it counts
    /// again.
    fn unplugged(&self, key: &str) -> bool {
        self.gone.contains(key) && self.listed.get(key) == Some(&false)
    }

    /// The volumes listed now whose drives aren't known may be on the one that said it is gone.
    fn doubt(&mut self) {
        let unknown = self
            .volumes_listed
            .iter()
            .filter(|v| !self.places.contains_key(*v));
        self.unsure.extend(unknown.cloned());
    }

    /// Its name in the log: numbers only, since paths and names can hold serial numbers. Windows'
    /// own number for a drive, once known, is the one in the System log's disk events.
    fn name(&mut self, whom: Whom<'_>) -> String {
        fn nth(of: &mut BTreeMap<String, usize>, key: &str) -> usize {
            let next = of.len() + 1;
            *of.entry(key.into()).or_insert(next)
        }
        let (kind, n, disks) = match whom {
            Whom::Lists => return "the drives and volumes".into(),
            Whom::Every => return "every drive".into(),
            Whom::Drive(path) => {
                let disk = self.numbers.get(path).copied();
                ("drive", nth(&mut self.drives, path), Vec::from_iter(disk))
            }
            Whom::Volume(id) => {
                let on = self.places.get(id).into_iter().flatten();
                let disks = on.filter_map(|p| self.numbers.get(p).copied()).collect();
                ("volume", nth(&mut self.volumes, id), disks)
            }
        };
        let list: Vec<String> = disks.iter().map(|d| format!("disk {d}")).collect();
        match &list[..] {
            [] => format!("{kind} {n}"),
            _ => format!("{kind} {n} ({})", list.join(", ")),
        }
    }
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

    /// The same record, with another limit.
    #[cfg(test)]
    pub(crate) fn with(&self, limit: Duration) -> Distrust {
        Distrust {
            limit,
            ..self.clone()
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
        let mut r = self.record();
        keys.iter().for_each(|k| r.fail(k.clone()));
    }

    /// They failed by saying that the device is gone: the next list tells whether it is.
    pub(crate) fn add_gone(&self, keys: &[String]) {
        let mut r = self.record();
        for k in keys {
            if r.failed.insert(k.clone()) {
                r.gone.insert(k.clone());
            }
        }
        r.doubt();
    }

    /// The drives and volumes Windows lists now.
    pub(crate) fn listed(&self, paths: &BTreeSet<String>, volumes: &BTreeSet<String>) {
        let mut r = self.record();
        r.listed.values_mut().for_each(|there| *there = false);
        r.listed.extend(paths.iter().map(|p| (p.clone(), true)));
        r.volumes_listed.clone_from(volumes);
        if r.gone.iter().any(|p| paths.contains(p)) {
            r.doubt();
        }
    }

    /// Whether any drive ever said that it is gone. It may be back before a list tells.
    pub(crate) fn any_gone(&self) -> bool {
        !self.record().gone.is_empty()
    }

    /// Whether the volume may be on a drive that said it is gone.
    pub(crate) fn unsure(&self, volume: &str) -> bool {
        self.record().unsure.contains(volume)
    }

    /// Whether it failed, or has kept a question for longer than [`LIMIT`].
    pub(crate) fn failed(&self, key: &str) -> bool {
        let r = self.record();
        r.failed.contains(key) || r.out.get(key).is_some_and(|o| o.0.elapsed() >= self.limit)
    }

    /// Whether any drive, volume or the counters failed: then what isn't known to be on another
    /// drive is left alone too. (A slow list is no drive's failure, nor is a drive that was
    /// unplugged: see [`Record::unplugged`].)
    pub(crate) fn any_failed(&self) -> bool {
        let r = self.record();
        let list = |k: &String| k == LISTS || k == LOOK;
        let late = |(k, o): (&String, &(Instant, u64))| !list(k) && o.0.elapsed() >= self.limit;
        r.failed.iter().any(|k| k != LISTS && !r.unplugged(k)) || r.out.iter().any(late)
    }

    /// Whether a drive or volume has a question out, any reader's.
    pub(crate) fn any_out(&self) -> bool {
        let r = self.record();
        r.out
            .keys()
            .any(|k| ![LISTS, COUNTERS, BITLOCKER, LOOK].contains(&k.as_str()))
    }

    /// Whether a question to every drive is out, and not late: the counters or BitLocker (or the
    /// look at the lists right before it).
    pub(crate) fn asking_all(&self) -> bool {
        let r = self.record();
        let out = |k| r.out.get(k).is_some_and(|o| o.0.elapsed() < self.limit);
        out(COUNTERS) || out(BITLOCKER) || out(LOOK)
    }

    /// Whether BitLocker's question itself is out, not just the look before it.
    pub(crate) fn asking_bitlocker(&self) -> bool {
        self.record().out.contains_key(BITLOCKER)
    }

    /// The look before BitLocker's question is over, and the question itself is out from now on,
    /// under the same [`Out`]. Not when that one (`since` then) isn't waited for any more, nor
    /// when a drive failed since or is being asked something, as when the look took too long.
    pub(crate) fn look_is_over(&self, since: Instant, me: u64) -> bool {
        let mut r = self.record();
        let mine = r.out.get(LOOK) == Some(&(since, me));
        if !mine || r.out.keys().any(|k| k != LISTS && k != LOOK) {
            return false;
        }
        let failed = r.failed.iter().any(|k| k != LISTS && !r.unplugged(k));
        if !failed {
            r.out.remove(LOOK);
            r.out.insert(BITLOCKER.into(), (Instant::now(), me));
        }
        !failed
    }

    /// How long the look may take: what a slower one says may be from before. Half a second.
    pub(crate) fn soon(&self) -> Duration {
        self.limit / 20
    }

    /// Whether Windows says the drive at `path` is awake.
    pub(crate) fn awake<P: StorageProbe>(&self, probe: &P, path: &str) -> Option<bool> {
        let said = |a: &Option<bool>| match a {
            Some(true) => "yes".into(),
            Some(false) => "no".into(),
            None => "not told".into(),
        };
        self.question(
            probe,
            Whom::Drive(path),
            "awake",
            || probe.awake(path),
            said,
        )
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

    /// Why reader `me` may not ask it: it was unplugged, it failed, or an earlier reader's
    /// question is still out.
    pub(crate) fn why_not(&self, key: &str, me: u64) -> Option<Why> {
        if self.record().unplugged(key) {
            return Some(Why::Unplugged);
        }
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
            me,
        })
    }

    /// Asks one question, and gives the log a line about it: whom, what, what came (as `said`
    /// puts it), and how long it took.
    pub(crate) fn question<P: StorageProbe, T>(
        &self,
        probe: &P,
        whom: Whom<'_>,
        what: &str,
        ask: impl FnOnce() -> T,
        said: impl FnOnce(&T) -> String,
    ) -> T {
        let mut r = self.record();
        r.asked += 1;
        let id = r.asked;
        let asking = Asking {
            what: format!("{}, {what}", r.name(whom)),
            since: Instant::now(),
            said: false,
        };
        r.asking.insert(id, asking);
        drop(r);
        let mut line = Line {
            distrust: self,
            probe,
            id,
            said: "broke down".into(),
        };
        let answer = ask();
        line.said = said(&answer);
        answer
    }

    /// Lines for the questions that are out for longer than the limit: one for each, once.
    pub(crate) fn overdue(&self) -> Vec<String> {
        let mut r = self.record();
        let late = r.asking.values_mut().filter(|a| !a.said);
        late.filter(|a| a.since.elapsed() >= self.limit)
            .map(|a| {
                a.said = true;
                a.line("no answer yet")
            })
            .collect()
    }

    /// Windows' number for a drive, for the log.
    pub(crate) fn numbered(&self, path: &str, number: u32) {
        self.record().numbers.insert(path.into(), number);
    }

    /// The drives the volume is on, when that is known.
    pub(crate) fn drives_of(&self, volume: &str) -> Option<BTreeSet<String>> {
        self.record().places.get(volume).cloned()
    }

    /// The volumes on a drive that isn't `listed` any more.
    pub(crate) fn left_behind(&self, listed: &BTreeSet<String>) -> Vec<String> {
        let r = self.record();
        let gone = r.places.iter().filter(|(_, on)| !on.is_subset(listed));
        gone.map(|(volume, _)| volume.clone()).collect()
    }

    /// Forgets which drives the volumes `moved` are on, so that they are looked for again. Not
    /// one whose drives are all `listed` again, nor one with a drive that failed, which is left
    /// alone with it. One of whose drives has a question out, which may be to the volume, stays
    /// in `moved` for the next time. Gives the forgotten ones.
    pub(crate) fn forget(
        &self,
        moved: &mut BTreeSet<String>,
        listed: &BTreeSet<String>,
    ) -> Vec<String> {
        let mut r = self.record();
        let mut forgotten = Vec::new();
        moved.retain(|volume| {
            let Some(on) = r.places.get(volume) else {
                return false;
            };
            if on.is_subset(listed) || on.iter().any(|p| r.failed.contains(p)) {
                return false;
            }
            if on.iter().any(|p| r.out.contains_key(p)) {
                return true;
            }
            r.places.remove(volume);
            forgotten.push(volume.clone());
            false
        });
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

impl Asking {
    fn line(&self, said: &str) -> String {
        let ms = self.since.elapsed().as_millis();
        format!("{}: {said}, {ms} ms", self.what)
    }
}

/// Writes a question's line when it is over, also when its reader broke down.
struct Line<'a, P: StorageProbe> {
    distrust: &'a Distrust,
    probe: &'a P,
    id: u64,
    said: String,
}

impl<P: StorageProbe> Drop for Line<'_, P> {
    fn drop(&mut self) {
        let asking = self.distrust.record().asking.remove(&self.id);
        if let Some(a) = asking {
            self.probe.log(&a.line(&self.said));
        }
    }
}

/// "ok", or Windows' error number.
fn outcome<T>(r: &Result<T, u32>) -> String {
    match r {
        Ok(_) => "ok".into(),
        Err(code) => format!("error {code}"),
    }
}

/// Questions that are out. Dropped once the answers are back, on whichever thread that happens;
/// when they never come back it stays, and so does the mark. A reader that broke down, or
/// answers that took longer than the limit, count as a failure; a list that came late doesn't,
/// and may be asked for again, nor does the look before BitLocker's question, however it ended.
pub(crate) struct Out {
    distrust: Distrust,
    keys: Vec<String>,
    pub since: Instant,
    /// The reader that asks.
    me: u64,
}

impl Drop for Out {
    fn drop(&mut self) {
        let broke = std::thread::panicking();
        let mut r = self.distrust.record();
        for mut k in std::mem::take(&mut self.keys) {
            let mut since = self.since;
            if k == LOOK {
                if r.out.get(LOOK) == Some(&(since, self.me)) {
                    r.out.remove(LOOK);
                    continue;
                }
                // It became the question, whose time is its own. Another reader may look by now.
                k = BITLOCKER.into();
                match r.out.get(&k) {
                    Some(o) if o.1 == self.me => since = o.0,
                    _ => continue,
                }
            }
            r.out.remove(&k);
            let late = since.elapsed() >= self.distrust.limit;
            if broke || (late && k != LISTS) {
                r.fail(k);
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
    /// It asks which drives a volume is on, so `keys` are all the drives there are: that the
    /// volume is gone says nothing about them.
    pub placing: bool,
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
            return Err(self.untrusted());
        }
        let answer = self.distrust.question(
            self.probe,
            Whom::Drive(path),
            ask.name(),
            || self.probe.ask(path, ask),
            outcome,
        );
        read(&answer.map_err(|e| self.error(e, true))?).ok_or(Why::Damaged)
    }

    /// Windows' number for the drive at `path`.
    pub fn number(&self, path: &str) -> Fact<u32> {
        let n = self.get(path, Ask::Number, decode::number);
        if let Ok(n) = n {
            self.distrust.numbered(path, n);
        }
        n
    }

    /// Asks the volume `id` for `what`: its drive's own errors are failures, a file system's
    /// aren't.
    pub fn volume<T>(
        &self,
        id: &str,
        what: &str,
        ask: impl FnOnce(&P) -> Result<T, u32>,
    ) -> Fact<T> {
        if self.stopped() {
            return Err(self.why());
        }
        self.distrust
            .question(
                self.probe,
                Whom::Volume(id),
                what,
                || ask(self.probe),
                outcome,
            )
            .map_err(|e| self.error(e, false))
    }

    /// Whether Windows says the drive at `path` is asleep.
    pub fn asleep(&self, path: &str) -> bool {
        !self.stopped() && self.distrust.awake(self.probe, path) == Some(false)
    }

    /// Why a drive that isn't trusted gives no more than the basics: before Windows 8, which
    /// first says what is inside the PC, none can be.
    pub fn untrusted(&self) -> Why {
        untrusted(self.probe)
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
            match why {
                Why::Gone if self.placing => {}
                Why::Gone => self.distrust.add_gone(self.keys),
                _ => self.distrust.add(self.keys),
            }
            self.ended.set(Some(why));
        }
        why
    }
}

pub(crate) fn untrusted<P: StorageProbe>(probe: &P) -> Why {
    if probe.build() < WINDOWS_8 {
        Why::Older("Windows 8")
    } else {
        Why::NotAsked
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
