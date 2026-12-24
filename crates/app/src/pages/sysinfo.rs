//! System Info (#77): the app's own sub-page list on the left (as Tools and Options), the
//! picked category on the right, drawn by the one facts view (facts.rs) from the page
//! mcl-sysinfo builds. Its colours and fonts are the rest of the app's; it is checked against
//! our own design, not against a reference screen.
//!
//! Facts are read when System Info first opens: the quick ones at once (registry, one call
//! each), the CPU's on a thread of its own (pinning a thread to each processor and sampling the
//! clocks take a few hundred milliseconds), so the window never waits.
//!
//! The Operating System, RAM and Motherboard pages' facts are read once per visit, each on a
//! thread of its own started the first time its page is drawn ([`Once`]): the registry and a
//! few calls, the firmware's tables, SetupAPI's PCI devices, and WMI (activation,
//! Device Guard, TPM, updates), which can take seconds. Until they arrive the page says
//! "reading..."; a reader that panics says the facts couldn't be read, one that takes too long
//! says so. Leaving System Info and coming back reads them again, and so does a window that was
//! minimised; the last values stay meanwhile, and the page says how old they are (#220).
//!
//! The Graphics, Optical Drives, Audio and Peripherals pages come from one list, read the same
//! way: the devices Windows says are present, the desktop's screens and the printers. No device
//! is asked anything for it.
//!
//! The Storage page's facts (drives, their health and partitions, volumes) and the Summary
//! page's drive letters come with the live values, each only while its page is the one on screen
//! ([`Showing`]), and both from one reader, which asks each drive on a thread of its own
//! (mcl-sysinfo's storage.rs): one that hangs holds nothing back, and one that failed is left
//! alone by both pages. No other page asks a drive or volume anything here.
//!
//! Each item's values (a drive's free space, memory in use, the cores' clocks and loads, an
//! adapter's load and memory, a connection's rates) are read again about once a second by a
//! thread of their own, only while System Info is on screen, and the pages are built again from
//! each sample.
//!
//! Every item the pages list (a drive, an adapter, the processor) shows its own icon as Windows
//! has it (#87), through the shared icon layer (appicons.rs), which reads it off the UI thread
//! at the display's pixel size and keeps it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Rect, Ui};
use mcl_sysinfo::Page;
use mcl_sysinfo::board::{self, BoardFacts};
use mcl_sysinfo::cpu::{self, CpuFacts};
use mcl_sysinfo::devices::Devices;
use mcl_sysinfo::devices_page;
use mcl_sysinfo::live::Live;
use mcl_sysinfo::network::Snapshot;
use mcl_sysinfo::network_page;
use mcl_sysinfo::os::{self, OsFacts, OsSlow, WmiError};
use mcl_sysinfo::os_more::UpdateTimes;
use mcl_sysinfo::ram::{self, RamFacts};
use mcl_sysinfo::storage::{self, Depth};
use mcl_sysinfo::storage_page;
use mcl_sysinfo::summary::{self, Basics, Cpu, Got};

use super::PageState;
use crate::appicons::{Known, Stock};
use crate::facts::{self, Asked};
use crate::nav::{SYSINFO, Section};

/// What System Info has read, its pages, and its view.
#[derive(Default)]
pub struct State {
    basics: Option<Basics>,
    cpu: Arc<Mutex<CpuRead>>,
    cpu_started: bool,
    /// Pages built from what has been read, by category id; built again when the CPU's facts
    /// arrive (or its reader fails).
    pages: HashMap<String, Arc<Page>>,
    cpu_in_pages: bool,
    live: Sampler,
    /// The live sample the pages were built from.
    live_in_pages: u64,
    /// The Operating System (quick facts, then WMI's), RAM and Motherboard pages' facts, read
    /// once per visit; the states the pages were built from; when System Info was last drawn.
    os: Once<OsFacts>,
    os_slow: Once<OsSlow>,
    /// Windows Update's times, on their own: its COM object can take long, and the rest of
    /// the slow facts don't wait for it.
    os_updates: Once<Result<UpdateTimes, WmiError>, 1>,
    ram: Once<RamFacts>,
    board: Once<BoardFacts>,
    /// Every device and printer: the Graphics, Optical Drives, Audio and Peripherals pages.
    devices: Once<Devices>,
    /// The Network page's first read, shown until the live samples bring newer ones.
    network: Once<Snapshot>,
    once_in_pages: [Mark; 7],
    drawn: Option<Instant>,
    /// The window's pass System Info was last drawn in: none passed since means that the window
    /// was minimised, not that something else was looked at.
    pass: Option<u64>,
    /// How old the pages say their values are.
    note_in_pages: Option<String>,
    pub view: facts::View,
}

/// How often the live values are read, and how long after System Info was last drawn their
/// thread stops.
const SAMPLE_EVERY: Duration = Duration::from_secs(1);
const STOP_AFTER: Duration = Duration::from_secs(2);

/// How long the window may go undrawn before its one-time facts are read again. System Info is
/// drawn every second while it shows, so a longer pause is a minimised window's.
const PAUSED: Duration = Duration::from_secs(8);

/// Live values older than this are shown with their age: a slow sample or two isn't worth it.
const LIVE_OLD: Duration = Duration::from_secs(5);

/// How many times the live values' reader may fail (a panic) before System Info stops starting
/// it again: a reader that fails every time would otherwise fill the log, once a second.
const MAX_FAILURES: u32 = 3;

/// What the live values' thread and the window share.
struct LiveShared {
    /// The latest sample, and its number (0: none yet).
    latest: Mutex<(u64, Option<Live>)>,
    /// When its values were read. Locked after `latest`, never before it.
    as_of: Mutex<Times>,
    /// When System Info was last drawn.
    seen: Mutex<Instant>,
    /// A thread is reading. Put back by the thread however it ends ([`Running`]), so a reader
    /// that panicked is started again.
    running: AtomicBool,
    /// How many times the reader panicked.
    failures: AtomicU32,
    /// The page on screen, which says what else is sampled.
    showing: Mutex<Showing>,
}

/// When a sample's values were read: they can come from different readings, as old ones stay until
/// there are new ones. None: there are none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Times {
    /// The loads, clocks, memory and the rest that is read every second.
    live: Option<Instant>,
    /// The Storage page's drives, or the Summary's letters.
    drives: Option<Instant>,
    network: Option<Instant>,
}

/// What is sampled beside the values every page may show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Showing {
    /// Nothing: no drive is asked anything.
    #[default]
    Other,
    /// The Summary page: the drive letters and their space.
    Letters,
    /// The Storage page: its facts.
    Storage,
    /// The Network page: its facts, and no drive.
    Network,
}

impl Showing {
    fn page(id: &str) -> Showing {
        match id {
            "summary" => Showing::Letters,
            "storage" => Showing::Storage,
            "network" => Showing::Network,
            _ => Showing::Other,
        }
    }

    /// How deep the drives are read for it.
    fn drives(self) -> Option<Depth> {
        match self {
            Showing::Other | Showing::Network => None,
            Showing::Letters => Some(Depth::Letters),
            Showing::Storage => Some(Depth::Page),
        }
    }
}

impl LiveShared {
    fn showing(&self) -> Showing {
        *self.showing.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Default for LiveShared {
    fn default() -> Self {
        LiveShared {
            latest: Mutex::new((0, None)),
            as_of: Mutex::default(),
            seen: Mutex::new(Instant::now()),
            running: AtomicBool::new(false),
            failures: AtomicU32::new(0),
            showing: Mutex::default(),
        }
    }
}

/// Clears [`LiveShared::running`] when the thread ends, by a return or a panic.
struct Running(Arc<LiveShared>);

impl Drop for Running {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::Release);
    }
}

/// Makes the live values' reader, on the thread that uses it (its handles stay there).
type MakeReader = fn() -> Box<dyn FnMut() -> Live>;

/// Reads the drives, as deep as asked for; and whether the Storage page was opened since the last
/// time, as what is asked once a visit is asked anew then.
type ReadDrives = Box<dyn FnMut(Depth, bool) -> storage::Snapshot>;

/// Makes the drives' reader, when a page that shows them opens.
type MakeStorage = fn() -> ReadDrives;

/// This PC's drives; or, in every test and for a screenshot, a made-up PC's, and then no real
/// drive is asked anything.
fn storage_reader() -> ReadDrives {
    #[cfg(any(test, debug_assertions, feature = "dev"))]
    if cfg!(test) || super::storage_demo::asked_for() {
        return Box::new(|_, _| super::storage_demo::shown());
    }
    let mut r = readers::StorageReader::default();
    Box::new(move |depth, opened| r.sample(depth, opened))
}

/// Reads the devices: this PC's; or, in every test and for a screenshot, a made-up PC's.
fn devices_reader() -> fn() -> Devices {
    #[cfg(any(test, debug_assertions, feature = "dev"))]
    if cfg!(test) || super::devices_demo::asked_for() {
        return super::devices_demo::shown;
    }
    readers::devices
}

/// This PC's reader.
fn live_reader() -> Box<dyn FnMut() -> Live> {
    #[cfg(windows)]
    {
        let mut r = crate::win32::LiveReader::new();
        // The made-up PC's adapter in place of this one's.
        #[cfg(any(test, debug_assertions, feature = "dev"))]
        if super::devices_demo::asked_for() {
            return Box::new(move || Live {
                gpus: super::devices_demo::gpus(),
                ..r.sample()
            });
        }
        Box::new(move || r.sample())
    }
    #[cfg(not(windows))]
    {
        // Mister Cleaner reads Windows only.
        Box::new(Live::default)
    }
}

/// The live values' thread: started when System Info is drawn, stopped once it is not.
struct Sampler {
    shared: Arc<LiveShared>,
    make: MakeReader,
    storage: MakeStorage,
}

impl Default for Sampler {
    fn default() -> Self {
        Sampler {
            shared: Arc::default(),
            make: live_reader,
            storage: storage_reader,
        }
    }
}

impl Sampler {
    /// System Info is on screen: keeps the thread going (starts it if it stopped).
    fn seen(&self, ctx: &egui::Context) {
        {
            // Never earlier than it is: a test puts it ahead, so that no pause of the machine's
            // ends the thread it waits for.
            let mut seen = self.shared.seen.lock().unwrap_or_else(|e| e.into_inner());
            *seen = (*seen).max(Instant::now());
        }
        // Drawn again within a second even when nothing else asks, so a thread that stopped
        // just before is started again.
        ctx.request_repaint_after(SAMPLE_EVERY);
        if self.shared.failures.load(Ordering::Acquire) >= MAX_FAILURES
            || self.shared.running.swap(true, Ordering::AcqRel)
        {
            return;
        }
        let running = Running(self.shared.clone());
        let (make, make_storage) = (self.make, self.storage);
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("sysinfo-live".into())
            .spawn(move || {
                // A drive with no media fails quietly, never with Windows' "No Disk" box.
                #[cfg(windows)]
                crate::win32::quiet_thread_errors();
                let shared = running.0.clone();
                // Caught as the crash reports know (caught.rs): logged, no report; `running`
                // goes back to false either way, so the next frame starts a new reader.
                let ended =
                    crate::caught::catch(|| sample_while_seen(&shared, make, make_storage, &ctx));
                if let Err(payload) = ended {
                    let n = shared.failures.fetch_add(1, Ordering::AcqRel) + 1;
                    tracing::error!(
                        "System Info: reading the live values failed ({n} of {MAX_FAILURES} \
                         times): a panic ({})",
                        crate::caught::text(payload.as_ref())
                    );
                    if n >= MAX_FAILURES {
                        // Given up: the pages say the values couldn't be read.
                        let mut latest = shared.latest.lock().unwrap_or_else(|e| e.into_inner());
                        let failed = Live {
                            failed: true,
                            ..Live::default()
                        };
                        *latest = (latest.0 + 1, Some(failed));
                        // No values, so none that are old.
                        *shared.as_of.lock().unwrap_or_else(|e| e.into_inner()) = Times::default();
                    }
                    ctx.request_repaint();
                }
                drop(running);
            });
        if let Err(e) = spawned {
            // The closure, and the guard in it, are gone: `running` is false again.
            tracing::warn!("System Info couldn't start reading its live values: {e}");
        }
    }

    /// Drops the network's facts from the latest sample, as a new sample without them.
    fn forget_network(&self) {
        let mut l = self.shared.latest.lock().unwrap_or_else(|e| e.into_inner());
        if l.1.as_mut().is_some_and(|l| l.network.take().is_some()) {
            l.0 += 1;
        }
    }

    /// When what page `id` shows of the latest sample was read, if that is too long ago to show it
    /// as now.
    fn old(&self, id: &str) -> Option<Instant> {
        let l = self.shared.latest.lock().unwrap_or_else(|e| e.into_inner());
        let live = l.1.as_ref()?;
        let at = *self.shared.as_of.lock().unwrap_or_else(|e| e.into_inner());
        let of = match id {
            "network" => [at.network.filter(|_| live.network.is_some()), None],
            "storage" => [at.drives.filter(|_| live.storage.is_some()), None],
            "summary" => [at.live, at.drives.filter(|_| !live.volumes.is_empty())],
            "motherboard" => [None, None],
            _ => [at.live, None],
        };
        let oldest = of.into_iter().flatten().min();
        oldest.filter(|t| t.elapsed() > LIVE_OLD)
    }

    /// The latest sample and its number.
    fn latest(&self) -> (u64, Option<Live>) {
        self.shared
            .latest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

/// Samples about once a second, until System Info hasn't been drawn for [`STOP_AFTER`].
fn sample_while_seen(
    shared: &LiveShared,
    make: MakeReader,
    make_storage: MakeStorage,
    ctx: &egui::Context,
) {
    let mut sample = make();
    // Kept while System Info is on screen: a page left and opened again asks nothing twice, but
    // for what is asked once a visit.
    let mut drives = None;
    let mut away = true;
    // The letters as last read, for the samples that ask no drive.
    let mut letters = Vec::new();
    let mut network = readers::NetworkReader::default();
    // What the last thread left on the page. The drives stay while this one's still say
    // "reading...", but not for longer than a read may take; the rest stays for one sample more,
    // as the first has no loads, clocks or rates yet.
    let mut before = {
        let l = shared.latest.lock().unwrap_or_else(|e| e.into_inner());
        let at = *shared.as_of.lock().unwrap_or_else(|e| e.into_inner());
        l.1.clone().filter(|old| !old.failed).map(|old| (old, at))
    };
    let mut first = true;
    let started = Instant::now();
    loop {
        let idle = shared
            .seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .elapsed();
        if idle > STOP_AFTER {
            return;
        }
        let showing = shared.showing();
        let mut now = sample();
        let mut as_of = Times {
            live: Some(Instant::now()),
            ..Times::default()
        };
        let opened = showing == Showing::Storage && std::mem::take(&mut away);
        if let Some(depth) = showing.drives() {
            let read = drives.get_or_insert_with(make_storage)(depth, opened);
            letters = read.letters();
            let reading = still_reading(&read, depth);
            now.storage = (showing == Showing::Storage).then(|| Arc::new(read));
            as_of.drives = Some(Instant::now());
            if let Some((old, at)) = &before
                && reading
                && started.elapsed() < READ_LIMIT
            {
                match depth {
                    Depth::Page if old.storage.is_some() => {
                        now.storage.clone_from(&old.storage);
                        as_of.drives = at.drives;
                    }
                    Depth::Letters if !old.volumes.is_empty() => {
                        letters.clone_from(&old.volumes);
                        as_of.drives = at.drives;
                    }
                    _ => {}
                }
            } else if let Some((old, _)) = &mut before {
                // Read again: the old ones are never shown after that.
                old.storage = None;
                old.volumes.clear();
            }
        }
        now.volumes.clone_from(&letters);
        if showing == Showing::Network {
            now.network = Some(Arc::new(network.sample()));
            as_of.network = Some(Instant::now());
        }
        if std::mem::take(&mut first) {
            let mut l = shared.latest.lock().unwrap_or_else(|e| e.into_inner());
            let mut at = shared.as_of.lock().unwrap_or_else(|e| e.into_inner());
            // As the page has it now: what an earlier visit to the Network page left is gone.
            if let Some(old) = l.1.as_ref().filter(|old| !old.failed) {
                let held = old.network.clone().filter(|_| showing == Showing::Network);
                if held.is_some() {
                    as_of.network = at.network;
                }
                now = Live {
                    storage: now.storage,
                    volumes: now.volumes,
                    network: held.or(now.network),
                    ..old.clone()
                };
                as_of.live = at.live;
            }
            l.0 += 1;
            l.1 = Some(now);
            *at = as_of;
        } else {
            let mut l = shared.latest.lock().unwrap_or_else(|e| e.into_inner());
            l.0 += 1;
            l.1 = Some(now);
            *shared.as_of.lock().unwrap_or_else(|e| e.into_inner()) = as_of;
        }
        ctx.request_repaint();
        // Until the next sample, or another page with drives opens (it shouldn't wait a second).
        let next = Instant::now() + SAMPLE_EVERY;
        while Instant::now() < next
            && (shared.showing() == showing || shared.showing() == Showing::Other)
        {
            std::thread::sleep(SAMPLE_EVERY / 10);
            away |= shared.showing() != Showing::Storage;
        }
        away |= shared.showing() != Showing::Storage;
    }
}

/// Something the page shows of the drives, read this deep, still says "reading...".
fn still_reading(read: &storage::Snapshot, depth: Depth) -> bool {
    match depth {
        Depth::Letters => match &read.volumes {
            Ok(all) => all.iter().any(|v| v.space == Err(storage::Why::Reading)),
            Err(why) => *why == storage::Why::Reading,
        },
        Depth::Page => mcl_sysinfo::copy::page_text(&storage_page::page(Got::Read(read)), false)
            .contains(summary::READING),
    }
}

/// How long a one-time read may take before its page says it took too long: the quick reads,
/// and WMI's (six queries, each given up to 15 s).
const READ_LIMIT: Duration = Duration::from_secs(20);
const WMI_LIMIT: Duration = Duration::from_secs(60);
/// Windows Update's COM object, which has no time limit of its own.
const UPDATES_LIMIT: Duration = Duration::from_secs(30);

/// A one-time read as its thread has it.
pub(super) enum Slot<T> {
    /// Not asked for on this visit.
    Idle,
    /// Being read since then.
    Reading(Instant),
    Read(Arc<T>),
    /// Its reader panicked (or couldn't start); the log says why.
    Failed,
}

impl<T> Clone for Slot<T> {
    fn clone(&self) -> Self {
        match self {
            Slot::Idle => Slot::Idle,
            Slot::Reading(t) => Slot::Reading(*t),
            Slot::Read(f) => Slot::Read(f.clone()),
            Slot::Failed => Slot::Failed,
        }
    }
}

impl<T> Slot<T> {
    /// The facts as a page takes them: a read still going after `limit` took too long.
    pub(super) fn got(&self, limit: Duration) -> Got<'_, T> {
        match self {
            Slot::Idle => Got::Reading,
            Slot::Reading(since) if since.elapsed() > limit => Got::TimedOut,
            Slot::Reading(_) => Got::Reading,
            Slot::Read(f) => Got::Read(f),
            Slot::Failed => Got::Failed,
        }
    }

    /// What a page shows of it: the pages are built again when it changes.
    fn stamp(&self, limit: Duration) -> Mark
    where
        T: Send + Sync + 'static,
    {
        match (self, self.got(limit)) {
            (Slot::Read(f), _) => Mark::Read(f.clone()),
            (_, Got::TimedOut) => Mark::TimedOut,
            (_, Got::Failed) => Mark::Failed,
            _ => Mark::Reading,
        }
    }
}

/// What the pages were built from: a state, or the very answer. The answer is kept, so that a
/// newer one is never at its address and always counts as another.
#[derive(Clone, Default)]
enum Mark {
    /// No page was built yet.
    #[default]
    None,
    Reading,
    TimedOut,
    Failed,
    Read(Arc<dyn std::any::Any + Send + Sync>),
}

impl PartialEq for Mark {
    fn eq(&self, other: &Mark) -> bool {
        match (self, other) {
            (Mark::Read(a), Mark::Read(b)) => Arc::ptr_eq(a, b),
            _ => std::mem::discriminant(self) == std::mem::discriminant(other),
        }
    }
}

/// Facts read once per visit to System Info, on a thread of their own, the first time a page
/// that shows them is drawn. Nothing runs before that, or after the facts arrive.
///
/// At most `MOST` threads read at a time: one stuck in Windows for good stays, and without a
/// limit each visit would leave another one behind. One, for a call with no time limit of its
/// own; two elsewhere, so a read that hung is read anew.
pub(super) struct Once<T, const MOST: u32 = 2> {
    slot: Arc<Mutex<Slot<T>>>,
    /// Its threads. Locked after `slot`, never before it.
    reads: Arc<Mutex<Reads>>,
    /// The last answer and when it came, shown with its age while a new one is read. Locked
    /// after `slot`, never before it.
    kept: Kept<T>,
}

type Kept<T> = Arc<Mutex<Option<(Arc<T>, Instant)>>>;

/// The threads of a [`Once`].
#[derive(Default)]
struct Reads {
    /// How many are reading now.
    running: u32,
    /// The number of the one started last.
    newest: u64,
}

impl<T, const MOST: u32> Default for Once<T, MOST> {
    fn default() -> Self {
        Once {
            slot: Arc::new(Mutex::new(Slot::Idle)),
            reads: Arc::default(),
            kept: Arc::default(),
        }
    }
}

impl<T: Send + Sync + 'static, const MOST: u32> Once<T, MOST> {
    /// How many threads read now, stuck ones included.
    fn running(&self) -> u32 {
        self.reads.lock().unwrap_or_else(|e| e.into_inner()).running
    }

    /// What has been read so far.
    pub(super) fn now(&self) -> Slot<T> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// What a page shows: what has been read, or the last visit's answer, and when that came,
    /// while a new one is read. One that failed or took too long says so itself.
    fn shown(&self, limit: Duration) -> (Slot<T>, Option<Instant>) {
        let slot = self.slot.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if matches!(slot.got(limit), Got::Reading)
            && let Some((f, at)) = &*self.kept.lock().unwrap_or_else(|e| e.into_inner())
        {
            return (Slot::Read(f.clone()), Some(*at));
        }
        (slot, None)
    }

    /// Starts reading `name` (for the log and the thread's name) with `read`, unless this visit
    /// already did, or `MOST` threads still read. A panic is caught as the crash reports know (caught.rs): logged, no report,
    /// and the page says the facts couldn't be read.
    pub(super) fn start(
        &self,
        ctx: &egui::Context,
        name: &'static str,
        read: impl FnOnce() -> T + Send + 'static,
    ) {
        let number = {
            let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            let mut reads = self.reads.lock().unwrap_or_else(|e| e.into_inner());
            if !matches!(*s, Slot::Idle) || reads.running >= MOST {
                return;
            }
            *s = Slot::Reading(Instant::now());
            reads.running += 1;
            reads.newest += 1;
            reads.newest
        };
        let (slot, reads, kept) = (self.slot.clone(), self.reads.clone(), self.kept.clone());
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("sysinfo-{}", name.replace(' ', "-")))
            .spawn(move || {
                // Firmware, drive and device queries fail quietly, never with a box.
                #[cfg(windows)]
                crate::win32::quiet_thread_errors();
                let got = match crate::caught::catch(read) {
                    Ok(f) => Slot::Read(Arc::new(f)),
                    Err(payload) => {
                        tracing::error!(
                            "System Info: reading the {name} failed: a panic ({})",
                            crate::caught::text(payload.as_ref())
                        );
                        Slot::Failed
                    }
                };
                let mut s = slot.lock().unwrap_or_else(|e| e.into_inner());
                let mut r = reads.lock().unwrap_or_else(|e| e.into_inner());
                r.running -= 1;
                // The newest read's facts always count. Those of one given up on (see `forget`)
                // that was only slow count until the newest has its own; its failure never does.
                let newest = number == r.newest;
                let counts = match (&got, &*s) {
                    (Slot::Read(_), Slot::Reading(_) | Slot::Failed) => true,
                    (Slot::Read(_), _) => newest,
                    (_, Slot::Reading(_)) => newest,
                    _ => false,
                };
                if counts {
                    *kept.lock().unwrap_or_else(|e| e.into_inner()) = match &got {
                        Slot::Read(f) => Some((f.clone(), Instant::now())),
                        _ => None,
                    };
                    *s = got;
                }
                drop((s, r));
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            tracing::warn!("System Info couldn't start reading the {name}: {e}");
            let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            self.reads.lock().unwrap_or_else(|e| e.into_inner()).running -= 1;
            *s = Slot::Failed;
        }
    }

    /// A new visit: facts read on the last one are read again when asked for. A read still
    /// running carries on, unless it has gone past `limit`: then it is read anew beside it, so
    /// one call that hangs can't keep the page saying "didn't answer in time" until restart.
    /// With `MOST` threads reading already, no other is started before one of them ends, and
    /// the page goes on saying so until an answer comes.
    pub(super) fn forget(&self, limit: Duration) {
        let mut s = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        let done = match *s {
            Slot::Read(_) | Slot::Failed => true,
            Slot::Reading(since) => since.elapsed() > limit && self.running() < MOST,
            Slot::Idle => false,
        };
        if done {
            *s = Slot::Idle;
        }
    }
}

/// This PC's readers for the one-time facts.
#[cfg(windows)]
mod readers {
    use super::*;

    pub fn os() -> OsFacts {
        os::read(&crate::win32::OsWin)
    }

    pub fn os_slow() -> OsSlow {
        use mcl_sysinfo::os::OsSystem;
        let w = crate::win32::OsWin;
        os::read_slow(&w, w.version().2)
    }

    pub fn os_updates() -> Result<UpdateTimes, WmiError> {
        mcl_sysinfo::os_more::read_updates(&crate::win32::OsWin)
    }

    pub fn ram() -> RamFacts {
        ram::read(&crate::win32::RamWin)
    }

    pub fn board() -> BoardFacts {
        board::read(&crate::win32::BoardWin)
    }

    pub fn devices() -> Devices {
        mcl_sysinfo::devices::read(&crate::win32::devices::DevicesWin)
    }

    static DISTRUST: std::sync::OnceLock<mcl_sysinfo::storage::Distrust> =
        std::sync::OnceLock::new();

    /// The drives' reader, which keeps what was read and the time.
    pub struct StorageReader {
        reader: mcl_sysinfo::storage::Reader<crate::win32::storage::StorageWin>,
        since: Instant,
    }

    impl Default for StorageReader {
        fn default() -> Self {
            StorageReader {
                reader: mcl_sysinfo::storage::Reader::new(
                    crate::win32::storage::StorageWin::default(),
                    // The program's one record: a drive that failed, or still owes an answer,
                    // stays unasked on every visit.
                    DISTRUST.get_or_init(Default::default).clone(),
                ),
                since: Instant::now(),
            }
        }
    }

    impl StorageReader {
        /// `opened`: the Storage page was, since the last time.
        pub fn sample(&mut self, depth: Depth, opened: bool) -> storage::Snapshot {
            if opened {
                self.reader.opened();
            }
            self.reader.sample(self.since.elapsed(), depth)
        }
    }

    pub fn network() -> Snapshot {
        NetworkReader::default().sample()
    }

    /// The Network page's reader, which keeps what the rates and the last minute need.
    pub struct NetworkReader {
        reader: mcl_sysinfo::network::Reader<crate::win32::network::NetWin>,
        since: Instant,
    }

    impl Default for NetworkReader {
        fn default() -> Self {
            NetworkReader {
                reader: mcl_sysinfo::network::Reader::new(Default::default()),
                since: Instant::now(),
            }
        }
    }

    impl NetworkReader {
        pub fn sample(&mut self) -> Snapshot {
            self.reader.sample(self.since.elapsed())
        }
    }
}

/// Mister Cleaner reads Windows only: elsewhere the pages say the facts couldn't be read.
#[cfg(not(windows))]
mod readers {
    use super::*;

    pub fn os() -> OsFacts {
        panic!("System Info reads Windows only")
    }

    pub fn os_slow() -> OsSlow {
        panic!("System Info reads Windows only")
    }

    pub fn os_updates() -> Result<UpdateTimes, WmiError> {
        panic!("System Info reads Windows only")
    }

    pub fn ram() -> RamFacts {
        panic!("System Info reads Windows only")
    }

    pub fn board() -> BoardFacts {
        panic!("System Info reads Windows only")
    }

    pub fn devices() -> Devices {
        panic!("System Info reads Windows only")
    }

    #[derive(Default)]
    pub struct StorageReader;

    impl StorageReader {
        pub fn sample(&mut self, _: Depth) -> storage::Snapshot {
            panic!("System Info reads Windows only")
        }
    }

    pub fn network() -> Snapshot {
        panic!("System Info reads Windows only")
    }

    #[derive(Default)]
    pub struct NetworkReader;

    impl NetworkReader {
        pub fn sample(&mut self) -> Snapshot {
            network()
        }
    }
}

/// The CPU's facts as their thread has them.
#[derive(Clone, Default)]
enum CpuRead {
    #[default]
    Reading,
    Read(Box<CpuFacts>),
    /// Its reader panicked; the log says why.
    Failed,
}

/// Reads the CPU's facts with `read` into `slot`. A panic is caught as the crash reports know
/// (caught.rs): logged, no report, and the pages say the facts couldn't be read.
fn read_cpu(slot: &Mutex<CpuRead>, read: impl FnOnce() -> CpuFacts) {
    let got = match crate::caught::catch(read) {
        Ok(f) => CpuRead::Read(Box::new(f)),
        Err(payload) => {
            tracing::error!(
                "System Info: reading the CPU failed: a panic ({})",
                crate::caught::text(payload.as_ref())
            );
            CpuRead::Failed
        }
    };
    *slot.lock().unwrap_or_else(|e| e.into_inner()) = got;
}

impl State {
    /// Starts reading, once.
    fn start(&mut self, ctx: &egui::Context) {
        if self.basics.is_none() {
            #[cfg(windows)]
            {
                self.basics = Some(crate::win32::basics());
            }
            #[cfg(not(windows))]
            {
                // Mister Cleaner reads Windows only.
                self.basics = Some(Basics::default());
            }
        }
        if !self.cpu_started {
            self.cpu_started = true;
            #[cfg(windows)]
            {
                let slot = self.cpu.clone();
                let ctx = ctx.clone();
                let spawned = std::thread::Builder::new()
                    .name("sysinfo-cpu".into())
                    .spawn(move || {
                        // The firmware and drive queries fail quietly, never with a box.
                        crate::win32::quiet_thread_errors();
                        read_cpu(&slot, || {
                            cpu::read(&crate::win32::CpuWin, &mcl_sysinfo::cpuid::Native)
                        });
                        ctx.request_repaint();
                    });
                if let Err(e) = spawned {
                    tracing::warn!("System Info couldn't start reading the CPU: {e}");
                }
            }
            #[cfg(not(windows))]
            let _ = ctx;
        }
    }

    /// Category `id`'s page, from what has been read so far.
    fn page(&mut self, ctx: &egui::Context, id: &str) -> Arc<Page> {
        let network = id == "network";
        // What the other pages show, which the Network page doesn't.
        if !network {
            self.start(ctx);
        }
        // A new visit (System Info wasn't drawn for a while): its one-time facts are read again.
        // Without a pass in between nothing else was looked at: the window was minimised, or the
        // machine was slow, which is no visit.
        let pass = ctx.cumulative_pass_nr();
        let paused = self.pass.is_some_and(|p| pass <= p + 1);
        self.pass = Some(pass);
        let away = if paused { PAUSED } else { STOP_AFTER };
        let new_visit = self.drawn.is_some_and(|t| t.elapsed() > away);
        if new_visit {
            self.os.forget(READ_LIMIT);
            self.os_slow.forget(WMI_LIMIT);
            self.os_updates.forget(UPDATES_LIMIT);
            self.ram.forget(READ_LIMIT);
            self.board.forget(READ_LIMIT);
            self.devices.forget(READ_LIMIT);
        }
        self.drawn = Some(Instant::now());
        let was = std::mem::replace(
            &mut *self
                .live
                .shared
                .showing
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
            Showing::page(id),
        );
        // Coming to the Network page: what an earlier look at it left isn't true any more. A
        // window that was only minimised goes on with it, and says how old it is.
        if network && (was != Showing::Network || new_visit && !paused) {
            self.network.forget(READ_LIMIT);
            self.live.forget_network();
        }
        // After the page is known, so a thread started now already reads for it.
        self.live.seen(ctx);
        match id {
            "os" => {
                self.os.start(ctx, "operating system", readers::os);
                self.os_slow
                    .start(ctx, "operating system's WMI facts", readers::os_slow);
                self.os_updates
                    .start(ctx, "Windows Update's times", readers::os_updates);
            }
            "ram" => self.ram.start(ctx, "memory", readers::ram),
            "motherboard" => self.board.start(ctx, "motherboard", readers::board),
            "graphics" | "optical" | "audio" | "peripherals" => {
                self.devices.start(ctx, "devices", devices_reader());
            }
            "network" => self.network.start(ctx, "network", readers::network),
            _ => {}
        }
        let (os_now, os_old) = self.os.shown(READ_LIMIT);
        let (slow_now, slow_old) = self.os_slow.shown(WMI_LIMIT);
        let (updates_now, updates_old) = self.os_updates.shown(UPDATES_LIMIT);
        let (ram_now, ram_old) = self.ram.shown(READ_LIMIT);
        let (board_now, board_old) = self.board.shown(READ_LIMIT);
        let (devices_now, devices_old) = self.devices.shown(READ_LIMIT);
        let network_now = self.network.now();
        let stamps = [
            os_now.stamp(READ_LIMIT),
            slow_now.stamp(WMI_LIMIT),
            updates_now.stamp(UPDATES_LIMIT),
            ram_now.stamp(READ_LIMIT),
            board_now.stamp(READ_LIMIT),
            network_now.stamp(READ_LIMIT),
            devices_now.stamp(READ_LIMIT),
        ];
        if stamps != self.once_in_pages {
            self.pages.clear();
            self.once_in_pages = stamps;
        }
        let mut read = self.cpu.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if !matches!(read, CpuRead::Reading) && !self.cpu_in_pages {
            self.pages.clear();
            self.cpu_in_pages = true;
        }
        let (n, live) = self.live.latest();
        if n != self.live_in_pages {
            self.pages.clear();
            self.live_in_pages = n;
        }
        // The oldest of what this page shows.
        let old = match id {
            "os" => [os_old, slow_old, updates_old, self.live.old(id)],
            "ram" => [ram_old, self.live.old(id), None, None],
            "motherboard" => [board_old, None, None, None],
            // Only the adapters have live values.
            "graphics" => [devices_old, self.live.old(id), None, None],
            "optical" | "audio" | "peripherals" => [devices_old, None, None, None],
            _ => [self.live.old(id), None, None, None],
        };
        let age = old.into_iter().flatten().min().map(|t| t.elapsed());
        let note = age.and_then(|a| Page::default().from_before(a).note);
        if note != self.note_in_pages {
            self.pages.clear();
            self.note_in_pages = note;
        }
        if let (CpuRead::Read(f), Some(l)) = (&mut read, live.as_ref().filter(|l| !l.failed)) {
            f.apply_live(l);
        }
        let cpu = match &read {
            CpuRead::Reading => Cpu::Reading,
            CpuRead::Read(f) => Cpu::Read(f),
            CpuRead::Failed => Cpu::Failed,
        };
        let basics = self.basics.clone().unwrap_or_default();
        self.pages
            .entry(id.to_string())
            .or_insert_with(|| {
                let page = match id {
                    "summary" => summary::page(&basics, cpu, live.as_ref()),
                    "cpu" => match cpu.facts() {
                        Some(f) => cpu::page(f),
                        None => waiting("cpu", "CPU", cpu.missing()),
                    },
                    "os" => os::page(
                        os_now.got(READ_LIMIT),
                        slow_now.got(WMI_LIMIT),
                        updates_now.got(UPDATES_LIMIT),
                        live.as_ref(),
                    ),
                    "ram" => ram::page(ram_now.got(READ_LIMIT), live.as_ref()),
                    "motherboard" => board::page_of(board_now.got(READ_LIMIT)),
                    "storage" => storage_page::page(storage_of(live.as_ref())),
                    "network" => network_page::page(network_now.got(READ_LIMIT), live.as_ref()),
                    other => {
                        let got = devices_now.got(READ_LIMIT);
                        devices_page::page(other, got, live.as_ref())
                            .unwrap_or_else(|| waiting(other, other, summary::NOT_READ))
                    }
                };
                Arc::new(match age {
                    Some(a) => page.from_before(a),
                    None => page,
                })
            })
            .clone()
    }
}

/// The Storage page's facts in the live sample: the samples before the page opened have none.
fn storage_of(live: Option<&Live>) -> Got<'_, storage::Snapshot> {
    match live {
        Some(l) if l.failed => Got::Failed,
        Some(l) => l.storage.as_deref().map_or(Got::Reading, Got::Read),
        None => Got::Reading,
    }
}

/// `--dump-sysinfo <folder>` (debug and `dev` builds): reads the Operating System, RAM,
/// Motherboard, Storage, Network and devices' facts as their pages do, with two live samples a
/// second apart, and writes each page as "Copy page" gives it, identifying details hidden
/// (`os.txt`, `ram.txt`, `graphics.txt`...: the page's id). For checking the readers on a
/// Windows with no screen to look at.
#[cfg(windows)]
pub fn dump(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    crate::win32::quiet_thread_errors();
    let mut reader = crate::win32::LiveReader::new();
    let _ = reader.sample();
    let mut drives = readers::StorageReader::default();
    let _ = drives.sample(Depth::Page, false);
    std::thread::sleep(SAMPLE_EVERY);
    let live = reader.sample();
    let network = readers::network();
    let (quick, slow, updates) = (readers::os(), readers::os_slow(), readers::os_updates());
    let (mem, board) = (readers::ram(), readers::board());
    let storage = drives.sample(Depth::Page, false);
    let devices = readers::devices();
    let of_devices = |id| devices_page::page(id, Got::Read(&devices), Some(&live));
    let pages = [
        os::page(
            Got::Read(&quick),
            Got::Read(&slow),
            Got::Read(&updates),
            Some(&live),
        ),
        ram::page(Got::Read(&mem), Some(&live)),
        board::page(&board),
        storage_page::page(Got::Read(&storage)),
        network_page::page(Got::Read(&network), None),
    ];
    let more = ["graphics", "optical", "audio", "peripherals"];
    for p in pages
        .into_iter()
        .chain(more.into_iter().filter_map(of_devices))
    {
        let text = mcl_sysinfo::copy::page_text(&p, true);
        std::fs::write(dir.join(format!("{}.txt", p.id)), text)?;
    }
    Ok(())
}

/// A page whose facts are still being read, or couldn't be: `why` says which.
fn waiting(id: &str, title: &str, why: &str) -> Page {
    Page {
        id: id.into(),
        title: title.into(),
        note: None,
        sections: vec![
            mcl_sysinfo::Section::new("Overview").row(mcl_sysinfo::Row::missing("Processor", why)),
        ],
    }
}

pub fn sysinfo(ui: &mut Ui, r: Rect, page: usize, st: &mut PageState) -> Option<usize> {
    let (picked, body) = super::subnav(ui, r, Section::SysInfo, page);
    let at = picked.unwrap_or(page);
    let model = st.sysinfo.page(ui.ctx(), SYSINFO[at].id);
    let icon = |id: &str| crate::icons::page(Section::SysInfo, id);
    match facts::show(ui, body, &model, &mut st.sysinfo.view, &icon, &item_known) {
        Some(Asked::Open(id)) => SYSINFO.iter().position(|p| p.id == id).or(picked),
        None => picked,
    }
}

/// What the shared icon layer needs to find a listed item's own icon, from the key mcl-sysinfo
/// gives the item: a device by its instance id (its class's icon when it has none), a device
/// class by its GUID, a drive letter by the shell's stock icon for its kind of drive. A drive's
/// own icon would come from the drive's folder, which its `autorun.inf` may point anywhere; the
/// icon layer never asks the shell for a folder's icon (appicons.rs `GENERIC_USES`).
fn item_known(key: &str) -> Option<Known> {
    let mut k = Known::default();
    if let Some(exe) = key.strip_prefix("security:") {
        // The program's own icon, else the shell's shield (GENERIC_USES).
        k.exe = Some(exe.to_string()).filter(|e| !e.is_empty());
        k.stock = Some(Stock::Shield);
    } else if let Some(id) = key.strip_prefix("device:") {
        k.device = Some(id.to_string());
    } else if let Some(g) = key.strip_prefix("class:") {
        k.device_class = Some(u128::from_str_radix(&g.replace('-', ""), 16).ok()?);
    } else {
        let kind = key.strip_prefix("volume:")?.split(':').next()?;
        k.stock = Some(match kind {
            "fixed" => Stock::DriveFixed,
            "removable" => Stock::DriveRemovable,
            "cd" => Stock::DriveCd,
            "network" => Stock::DriveNet,
            "ram" => Stock::DriveRam,
            _ => return None,
        });
    }
    Some(k)
}

/// For the window's tests (app/settings_tests.rs): a state whose live values come from `make`
/// and whose drives come from `storage`, with nothing read from this PC first.
#[cfg(test)]
pub fn read_by(make: MakeReader, storage: MakeStorage) -> State {
    State {
        live: Sampler {
            shared: Arc::default(),
            make,
            storage,
        },
        basics: Some(Basics::default()),
        cpu_started: true,
        ..State::default()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use super::*;

    /// How long a test waits for what has to come: only a hang takes this long, however busy the
    /// machine is.
    const HANG: Duration = Duration::from_secs(60);

    /// Waits for `ok`.
    fn wait(what: &str, ok: impl Fn() -> bool) {
        let end = Instant::now() + HANG;
        while !ok() {
            assert!(Instant::now() < end, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// As if System Info was drawn on and on, so that the live thread doesn't end while a test
    /// waits for it. Said before the first draw, which starts the thread; no draw takes it back.
    fn stays_seen(s: &Sampler) {
        *s.shared.seen.lock().unwrap() = Instant::now() + HANG * 10;
    }

    /// Ends a sampler's thread: System Info is no longer drawn.
    fn unseen(s: &Sampler) {
        let past = Instant::now()
            .checked_sub(STOP_AFTER * 2)
            .expect("an old enough clock");
        *s.shared.seen.lock().unwrap() = past;
        wait("the live thread to end", || {
            !s.shared.running.load(Ordering::SeqCst)
        });
    }

    static CALLS: AtomicU32 = AtomicU32::new(0);
    static CAUGHT: AtomicBool = AtomicBool::new(false);

    /// A reader whose first sample panics, then gives an uptime of 7 s.
    fn panics_once() -> Box<dyn FnMut() -> Live> {
        Box::new(|| {
            if CALLS.fetch_add(1, Ordering::SeqCst) == 0 {
                CAUGHT.store(crate::caught::catching(), Ordering::SeqCst);
                panic!("sysinfo test: the live reader fails on purpose");
            }
            Live {
                uptime_s: Some(7),
                ..Live::default()
            }
        })
    }

    /// No test here asks this PC's drives anything.
    fn made_up_drives() -> ReadDrives {
        Box::new(|_, _| crate::pages::storage_demo::snapshot())
    }

    fn quiet() -> Box<dyn FnMut() -> Live> {
        Box::new(Live::default)
    }

    /// Each draw says that System Info is on screen now, which keeps the live values going, and
    /// never takes back a later moment. After its last failure `seen` starts no thread.
    #[test]
    fn a_draw_says_that_the_page_is_on_screen_now() {
        let s = Sampler {
            shared: Arc::default(),
            make: quiet,
            storage: made_up_drives,
        };
        s.shared.failures.store(MAX_FAILURES, Ordering::SeqCst);
        let ctx = egui::Context::default();
        let set = |t: Instant| *s.shared.seen.lock().unwrap() = t;
        let now = Instant::now();
        set(now.checked_sub(STOP_AFTER).expect("an old enough clock"));
        s.seen(&ctx);
        assert!(*s.shared.seen.lock().unwrap() >= now, "still in the past");
        let later = now + HANG;
        set(later);
        s.seen(&ctx);
        assert_eq!(*s.shared.seen.lock().unwrap(), later);
        assert!(!s.shared.running.load(Ordering::SeqCst), "a thread began");
    }

    /// A live reader that panics is caught (so the crash reports log it and report nothing),
    /// its thread lets go of `running`, and the next frame starts a new one that reads.
    #[test]
    fn a_live_reader_that_panics_is_started_again() {
        let s = Sampler {
            shared: Arc::default(),
            make: panics_once,
            storage: made_up_drives,
        };
        let ctx = egui::Context::default();
        stays_seen(&s);
        s.seen(&ctx);
        wait("the failure", || {
            s.shared.failures.load(Ordering::SeqCst) == 1
                && !s.shared.running.load(Ordering::SeqCst)
        });
        assert!(
            CAUGHT.load(Ordering::SeqCst),
            "the panic wasn't caught: it would be reported as a crash"
        );
        assert_eq!(s.latest().0, 0);
        s.seen(&ctx);
        wait("a sample from the new thread", || s.latest().0 >= 1);
        assert_eq!(s.latest().1.and_then(|l| l.uptime_s), Some(7));
        unseen(&s);
    }

    /// System Info with nothing of its own read yet and quiet live values.
    #[cfg(windows)]
    fn quiet_state() -> State {
        State {
            basics: Some(Basics::default()),
            cpu_started: true,
            live: Sampler {
                shared: Arc::default(),
                make: quiet,
                storage: made_up_drives,
            },
            ..State::default()
        }
    }

    /// Draws page `id` until a new live sample does or doesn't carry the network's facts.
    #[cfg(windows)]
    fn draw_until_sampled(st: &mut State, ctx: &egui::Context, id: &str, network: bool) {
        let end = Instant::now() + HANG;
        let from = st.live.latest().0;
        stays_seen(&st.live);
        loop {
            st.page(ctx, id);
            let (n, l) = st.live.latest();
            // The one under way when the page changed may still be the last page's.
            if n > from + 1 && l.is_some_and(|l| l.network.is_some() == network) {
                return;
            }
            assert!(
                Instant::now() < end,
                "{id}: no sample with network = {network}"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The network's facts are sampled while its page is drawn, and only then.
    #[cfg(windows)]
    #[test]
    fn the_network_is_sampled_only_while_its_page_shows() {
        let ctx = egui::Context::default();
        let mut st = quiet_state();
        draw_until_sampled(&mut st, &ctx, "summary", false);
        draw_until_sampled(&mut st, &ctx, "network", true);
        draw_until_sampled(&mut st, &ctx, "ram", false);
        unseen(&st.live);
    }

    /// The Network page opens no drive, not even as the first page seen: one that is failing or
    /// asleep is left alone. Nor does it start what only the other pages show. The Summary's
    /// drives are read as before, and stay in the samples made meanwhile.
    #[cfg(windows)]
    #[test]
    fn the_network_page_asks_no_drive() {
        static DRIVES: AtomicU32 = AtomicU32::new(0);
        fn counts() -> ReadDrives {
            Box::new(|_, _| {
                DRIVES.fetch_add(1, Ordering::SeqCst);
                crate::pages::storage_demo::snapshot()
            })
        }
        let ctx = egui::Context::default();
        let mut st = State {
            live: Sampler {
                shared: Arc::default(),
                make: quiet,
                storage: counts,
            },
            ..State::default()
        };
        draw_until_sampled(&mut st, &ctx, "network", true);
        assert_eq!(DRIVES.load(Ordering::SeqCst), 0, "drives asked");
        assert!(st.basics.is_none() && !st.cpu_started);

        st.basics = Some(Basics::default());
        st.cpu_started = true;
        draw_until_sampled(&mut st, &ctx, "summary", false);
        assert!(DRIVES.load(Ordering::SeqCst) > 0);
        draw_until_sampled(&mut st, &ctx, "network", true);
        let asked = DRIVES.load(Ordering::SeqCst);
        draw_until_sampled(&mut st, &ctx, "network", true);
        assert_eq!(DRIVES.load(Ordering::SeqCst), asked, "drives asked again");
        let kept = st.live.latest().1.expect("a sample").volumes;
        assert!(!kept.is_empty(), "the Summary's drives are gone");
        unseen(&st.live);
    }

    /// Coming back to the Network page, from another page or another section, never shows what
    /// was read before as if it were now.
    #[test]
    fn the_network_page_never_shows_an_earlier_visit() {
        let old = {
            let mut s = made_up_network();
            Arc::make_mut(&mut s.slow).host_name = Some("an-earlier-visit".into());
            Arc::new(s)
        };
        let ctx = egui::Context::default();
        let shows_old = |st: &mut State| {
            let p = st.page(&ctx, "network");
            mcl_sysinfo::copy::page_text(&p, false).contains("an-earlier-visit")
        };
        // As they were left: the first read and the last sample.
        let leave = |st: &mut State| {
            *st.network.slot.lock().unwrap() = Slot::Read(old.clone());
            let live = Live {
                network: Some(old.clone()),
                ..Live::default()
            };
            let mut l = st.live.shared.latest.lock().unwrap();
            *l = (l.0 + 1, Some(live));
        };
        let mut st = quiet_state();
        // No live thread: only what `leave` put there is.
        st.live
            .shared
            .failures
            .store(MAX_FAILURES, Ordering::SeqCst);

        st.page(&ctx, "network");
        st.page(&ctx, "summary");
        leave(&mut st);
        assert!(!shows_old(&mut st), "from another page");
        assert!(!shows_old(&mut st), "from another page, the next frame");

        leave(&mut st);
        st.drawn = Instant::now().checked_sub(STOP_AFTER * 2);
        // The window drew something else meanwhile.
        for _ in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
            out.textures_delta.clear();
        }
        assert!(!shows_old(&mut st), "from another section");

        // Staying on the page, the newest sample is what shows.
        leave(&mut st);
        st.drawn = Some(Instant::now());
        assert!(shows_old(&mut st), "a new sample while the page shows");
    }

    /// A window that was minimised comes back to the Network page as it was, with its age.
    #[test]
    fn a_minimised_window_keeps_the_network_page_and_says_how_old_it_is() {
        let ctx = egui::Context::default();
        let mut st = quiet_state();
        // No live thread: only what is put there is.
        st.live
            .shared
            .failures
            .store(MAX_FAILURES, Ordering::SeqCst);
        *st.network.slot.lock().unwrap() = Slot::Reading(Instant::now());
        st.page(&ctx, "network");
        let mut facts = made_up_network();
        Arc::make_mut(&mut facts.slow).host_name = Some("as-it-was".into());
        let live = Live {
            network: Some(Arc::new(facts)),
            ..Live::default()
        };
        *st.live.shared.latest.lock().unwrap() = (1, Some(live));
        *st.live.shared.as_of.lock().unwrap() = all_read(ago(180));
        // Minimised: no pass of the window's for three minutes.
        st.drawn = Some(ago(180));
        let text = mcl_sysinfo::copy::page_text(&st.page(&ctx, "network"), false);
        assert!(text.contains("as-it-was"), "{text}");
        assert!(text.contains("Values from 3 minutes ago."), "{text}");
    }

    /// A network that is nobody's: a test that fails prints its page.
    fn made_up_network() -> Snapshot {
        Snapshot {
            build: 26_300,
            at: 1_766_000_000,
            adapters: Some(Vec::new()),
            interfaces: Some(Vec::new()),
            routes: Some(Vec::new()),
            neighbours: Some(Vec::new()),
            wifi: Ok(Vec::new()),
            slow: Arc::default(),
            rates: std::collections::HashMap::new(),
        }
    }

    /// A sample whose values were all read then.
    fn all_read(at: Instant) -> Times {
        Times {
            live: Some(at),
            drives: Some(at),
            network: Some(at),
        }
    }

    /// The age is said only of values that are on the page: not over "reading...", and not over
    /// facts just read, however old the last sample is.
    #[test]
    fn a_page_without_old_values_says_no_age() {
        let ctx = egui::Context::default();
        let mut st = quiet_state();
        st.live
            .shared
            .failures
            .store(MAX_FAILURES, Ordering::SeqCst);
        let old = |st: &mut State| {
            let live = Live {
                network: Some(Arc::new(made_up_network())),
                ..Live::default()
            };
            let mut l = st.live.shared.latest.lock().unwrap();
            *l = (l.0 + 1, Some(live));
            *st.live.shared.as_of.lock().unwrap() = all_read(ago(180));
        };
        let note = |st: &mut State, id| st.page(&ctx, id).note.clone();
        let reading = Slot::Reading(Instant::now());
        for slot in [reading, Slot::Read(Arc::new(made_up_network()))] {
            old(&mut st);
            // From another section: the network's old facts are gone.
            st.page(&ctx, "summary");
            *st.network.slot.lock().unwrap() = slot;
            st.live.forget_network();
            st.live
                .shared
                .showing
                .lock()
                .map(|mut s| *s = Showing::Network)
                .unwrap();
            assert_eq!(note(&mut st, "network"), None);
        }
        // The last sample was another page's: it has no drives.
        old(&mut st);
        assert_eq!(note(&mut st, "storage"), None);
        assert_eq!(note(&mut st, "motherboard"), None);
        assert!(note(&mut st, "cpu").is_some(), "the loads are old");
        // The drives' age is not the loads'.
        let live = Live {
            storage: Some(Arc::new(crate::pages::storage_demo::snapshot())),
            ..Live::default()
        };
        *st.live.shared.latest.lock().unwrap() = (50, Some(live));
        *st.live.shared.as_of.lock().unwrap() = Times {
            live: Some(Instant::now()),
            drives: Some(ago(180)),
            network: None,
        };
        assert!(note(&mut st, "storage").is_some());
        assert_eq!(note(&mut st, "cpu"), None);
    }

    /// The first sample after a pause has no loads yet: the old ones stay, with their age, until
    /// the second one has them.
    #[test]
    fn the_loads_stay_until_the_second_sample() {
        static SAMPLES: AtomicU32 = AtomicU32::new(0);
        static GO: AtomicBool = AtomicBool::new(false);
        fn no_load_at_first() -> Box<dyn FnMut() -> Live> {
            Box::new(|| {
                let n = SAMPLES.fetch_add(1, Ordering::SeqCst);
                while n > 0 && !GO.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Live {
                    load: (n > 0).then_some(70.0),
                    ..Live::default()
                }
            })
        }
        let mut st = quiet_state();
        st.live.make = no_load_at_first;
        let old = Live {
            load: Some(30.0),
            ..Live::default()
        };
        *st.live.shared.latest.lock().unwrap() = (1, Some(old));
        *st.live.shared.as_of.lock().unwrap() = all_read(ago(180));
        stays_seen(&st.live);
        st.live.seen(&egui::Context::default());
        wait("the first sample", || st.live.latest().0 == 2);
        assert_eq!(st.live.latest().1.expect("a sample").load, Some(30.0));
        assert!(st.live.old("cpu").is_some(), "old, and says so");
        GO.store(true, Ordering::SeqCst);
        wait("the second sample", || st.live.latest().0 > 2);
        assert_eq!(st.live.latest().1.expect("a sample").load, Some(70.0));
        assert_eq!(st.live.old("cpu"), None);
        unseen(&st.live);
    }

    fn ago(seconds: u64) -> Instant {
        Instant::now()
            .checked_sub(Duration::from_secs(seconds))
            .expect("an old enough clock")
    }

    /// Coming back to a page keeps its last values, with their age, until the new ones are
    /// there (#220). A read that fails says so, and the old values are gone.
    #[test]
    fn the_last_values_stay_with_their_age_until_the_new_ones_are_there() {
        let named = |name: &str| OsFacts {
            product_name: Some(name.into()),
            ..OsFacts::default()
        };
        let ctx = egui::Context::default();
        let mut st = quiet_state();
        st.live
            .shared
            .failures
            .store(MAX_FAILURES, Ordering::SeqCst);
        // Being read already, so that nothing of this PC is.
        *st.os_slow.slot.lock().unwrap() = Slot::Reading(Instant::now());
        *st.os_updates.slot.lock().unwrap() = Slot::Reading(Instant::now());
        let first = named("First answer");
        st.os.start(&ctx, "first", move || first);
        wait("the first read", || matches!(st.os.now(), Slot::Read(_)));
        let text = |st: &mut State| mcl_sysinfo::copy::page_text(&st.page(&ctx, "os"), false);
        let t = text(&mut st);
        assert!(t.contains("First answer") && !t.contains("ago."), "{t}");

        // Away for two hours, then the page's new read, held until the page was looked at.
        let away = |st: &mut State, read: Box<dyn FnOnce() -> OsFacts + Send>| {
            st.os.kept.lock().unwrap().as_mut().expect("an answer").1 = ago(7300);
            st.os.forget(READ_LIMIT);
            let (go, wait_for_it) = std::sync::mpsc::channel::<()>();
            st.os.start(&ctx, "again", move || {
                let _ = wait_for_it.recv();
                read()
            });
            go
        };
        let newer = named("Newer answer");
        let go = away(&mut st, Box::new(move || newer));
        let t = text(&mut st);
        assert!(t.contains("First answer"), "{t}");
        assert!(
            t.contains("Values from 2 hours ago. Reading again..."),
            "{t}"
        );
        go.send(()).expect("the read waits");
        wait("the newer read", || matches!(st.os.now(), Slot::Read(_)));
        let t = text(&mut st);
        assert!(t.contains("Newer answer") && !t.contains("ago."), "{t}");

        let go = away(&mut st, Box::new(|| panic!("a test's reader")));
        assert!(text(&mut st).contains("Newer answer"));
        go.send(()).expect("the read waits");
        wait("the failure", || matches!(st.os.now(), Slot::Failed));
        let t = text(&mut st);
        assert!(!t.contains("Newer answer") && !t.contains("ago."), "{t}");
        assert!(t.contains(summary::NOT_READ), "{t}");
    }

    /// A short pause of the window's is no visit: nothing is read again. A longer one is, and so
    /// is another page of the window's in between.
    #[test]
    fn a_short_pause_reads_nothing_again() {
        let ctx = egui::Context::default();
        let mut st = quiet_state();
        st.live
            .shared
            .failures
            .store(MAX_FAILURES, Ordering::SeqCst);
        // Whether what was read is given up when the page shows after `seconds` undrawn.
        let read_again = |st: &mut State, seconds| {
            *st.os.slot.lock().unwrap() = Slot::Failed;
            st.drawn = Some(ago(seconds));
            st.page(&ctx, "summary");
            matches!(st.os.now(), Slot::Idle)
        };
        st.page(&ctx, "summary");
        assert!(!read_again(&mut st, 4), "a slow machine");
        assert!(read_again(&mut st, 10), "a minimised window");
        for _ in 0..3 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
            out.textures_delta.clear();
        }
        assert!(read_again(&mut st, 4), "another section");
    }

    /// The Storage page's drives stay, as old as they are, while the thread started after a
    /// minimised window still reads them.
    #[test]
    fn the_drives_stay_until_they_are_read_again() {
        static READY: AtomicBool = AtomicBool::new(false);
        fn slow() -> ReadDrives {
            Box::new(|_, _| {
                let mut s = crate::pages::storage_demo::snapshot();
                if !READY.load(Ordering::SeqCst) {
                    s.volumes = Err(storage::Why::Reading);
                }
                s
            })
        }
        let ctx = egui::Context::default();
        let mut st = quiet_state();
        st.live.storage = slow;
        // One of them was still being read when the window was minimised: the others stay too.
        let mut left = crate::pages::storage_demo::snapshot();
        let reading = |v: &mut storage::Volume| v.space = Err(storage::Why::Reading);
        left.volumes
            .as_mut()
            .expect("volumes")
            .last_mut()
            .map(reading);
        let kept = "546.7 GB used";
        let old = Live {
            storage: Some(Arc::new(left)),
            ..Live::default()
        };
        *st.live.shared.latest.lock().unwrap() = (1, Some(old));
        *st.live.shared.as_of.lock().unwrap() = all_read(ago(180));
        stays_seen(&st.live);
        let text = |st: &mut State| mcl_sysinfo::copy::page_text(&st.page(&ctx, "storage"), false);
        text(&mut st);
        wait("two samples", || st.live.latest().0 > 2);
        let t = text(&mut st);
        assert!(t.contains(kept), "{t}");
        assert!(t.contains("Values from 3 minutes ago."), "{t}");
        READY.store(true, Ordering::SeqCst);
        wait("the drives read again", || st.live.old("storage").is_none());
        let t = text(&mut st);
        assert!(!t.contains("ago. Reading"), "{t}");
        unseen(&st.live);
    }

    /// After [`MAX_FAILURES`] panics the reader isn't started again.
    #[test]
    fn a_live_reader_that_always_panics_is_given_up() {
        fn always() -> Box<dyn FnMut() -> Live> {
            Box::new(|| panic!("sysinfo test: the live reader always fails, on purpose"))
        }
        let s = Sampler {
            shared: Arc::default(),
            make: always,
            storage: made_up_drives,
        };
        let ctx = egui::Context::default();
        *s.shared.latest.lock().unwrap() = (1, Some(Live::default()));
        *s.shared.as_of.lock().unwrap() = all_read(ago(180));
        stays_seen(&s);
        for n in 1..=MAX_FAILURES {
            s.seen(&ctx);
            wait("a failure", || {
                s.shared.failures.load(Ordering::SeqCst) == n
                    && !s.shared.running.load(Ordering::SeqCst)
            });
        }
        s.seen(&ctx);
        assert!(!s.shared.running.load(Ordering::SeqCst), "started again");

        // The pages say so instead of "reading..." for good, and give nothing an age.
        assert!(s.latest().1.is_some_and(|l| l.failed));
        assert_eq!(*s.shared.as_of.lock().unwrap(), Times::default());
        let mut st = State {
            basics: Some(Basics::default()),
            cpu_started: true,
            live: s,
            ..State::default()
        };
        *st.cpu.lock().unwrap() = CpuRead::Failed;
        let summary = mcl_sysinfo::copy::page_text(&st.page(&ctx, "summary"), false);
        let want = format!("Connections: {}", summary::NOT_READ);
        assert!(summary.contains(&want), "{want:?} not in:\n{summary}");
        assert!(!summary.contains(summary::READING), "{summary}");
    }

    /// A CPU reader that panics is caught (no crash report), and the pages say the facts
    /// couldn't be read instead of "reading..." for good.
    #[test]
    fn a_cpu_reader_that_panics_shows_on_the_pages() {
        let slot = Mutex::new(CpuRead::Reading);
        let caught = AtomicBool::new(false);
        read_cpu(&slot, || {
            caught.store(crate::caught::catching(), Ordering::SeqCst);
            panic!("sysinfo test: the CPU reader fails on purpose")
        });
        assert!(
            caught.load(Ordering::SeqCst),
            "the panic wasn't caught: it would be reported as a crash"
        );
        assert!(matches!(*slot.lock().unwrap(), CpuRead::Failed));

        let mut st = State {
            basics: Some(Basics::default()),
            cpu_started: true,
            live: Sampler {
                shared: Arc::default(),
                make: quiet,
                storage: made_up_drives,
            },
            ..State::default()
        };
        *st.cpu.lock().unwrap() = slot.into_inner().unwrap();
        let ctx = egui::Context::default();
        let text = |p: Arc<Page>| mcl_sysinfo::copy::page_text(&p, false);
        let summary = text(st.page(&ctx, "summary"));
        for line in ["Processor", "Modules and speed"] {
            let want = format!("{line}: {}", summary::NOT_READ);
            assert!(summary.contains(&want), "{want:?} not in:\n{summary}");
            // (The network's line still reads on: it waits for the live values, not the CPU.)
            let reading = format!("{line}: {}", summary::READING);
            assert!(!summary.contains(&reading), "{summary}");
        }
        let cpu = text(st.page(&ctx, "cpu"));
        assert!(
            cpu.contains(&format!("Processor: {}", summary::NOT_READ)),
            "{cpu}"
        );
        unseen(&st.live);
    }

    /// A one-time reader that panics is caught (no crash report), and its page says the facts
    /// couldn't be read instead of "reading..." for good.
    #[test]
    fn a_one_time_reader_that_panics_shows_on_its_page() {
        let once: Once<BoardFacts> = Once::default();
        let ctx = egui::Context::default();
        let caught = Arc::new(AtomicBool::new(false));
        let c = caught.clone();
        once.start(&ctx, "motherboard", move || {
            c.store(crate::caught::catching(), Ordering::SeqCst);
            panic!("sysinfo test: the motherboard reader fails on purpose")
        });
        wait("the failure", || matches!(once.now(), Slot::Failed));
        assert!(
            caught.load(Ordering::SeqCst),
            "the panic wasn't caught: it would be reported as a crash"
        );
        let text = mcl_sysinfo::copy::page_text(&board::page_of(once.now().got(READ_LIMIT)), false);
        let want = format!("Model: {}", summary::NOT_READ);
        assert!(text.contains(&want), "{want:?} not in:\n{text}");
    }

    /// The Storage page is read while it is drawn, and only then; its first facts don't wait for
    /// the next second's sample.
    #[test]
    fn the_storage_page_is_read_only_while_it_shows() {
        /// The drives don't answer while the test holds this.
        static BUSY: Mutex<()> = Mutex::new(());
        fn late() -> ReadDrives {
            Box::new(|_, _| {
                drop(BUSY.lock());
                crate::pages::storage_demo::snapshot()
            })
        }
        let mut st = State {
            basics: Some(Basics::default()),
            cpu_started: true,
            live: Sampler {
                shared: Arc::default(),
                make: quiet,
                storage: late,
            },
            ..State::default()
        };
        let ctx = egui::Context::default();
        stays_seen(&st.live);
        let busy = BUSY.lock().unwrap();
        let first = mcl_sysinfo::copy::page_text(&st.page(&ctx, "storage"), false);
        drop(busy);
        assert!(first.contains("Drives: reading..."), "{first}");
        wait("the drives", || {
            st.live.latest().1.is_some_and(|l| l.storage.is_some())
        });
        st.page(&ctx, "summary");
        wait("a sample without them", || {
            st.live.latest().1.is_some_and(|l| l.storage.is_none())
        });
        unseen(&st.live);
        let failed = Live {
            failed: true,
            ..Live::default()
        };
        assert!(matches!(storage_of(Some(&failed)), Got::Failed));
    }

    /// A test that forgets to bring its own drives gets made-up ones, never this PC's.
    #[test]
    fn a_test_never_gets_the_real_drives() {
        let made_up = crate::pages::storage_demo::snapshot();
        assert_eq!((Sampler::default().storage)()(Depth::Page, true), made_up);
    }

    /// Nor this PC's devices.
    #[test]
    fn a_test_never_gets_the_real_devices() {
        let made_up = crate::pages::devices_demo::shown().devices;
        assert_eq!(devices_reader()().devices, made_up);
    }

    /// The four pages are drawn from one read of the devices, and no other page starts one.
    #[test]
    fn the_devices_are_read_once_for_their_four_pages() {
        let mut st = State {
            basics: Some(Basics::default()),
            cpu_started: true,
            live: Sampler {
                shared: Arc::default(),
                make: quiet,
                storage: made_up_drives,
            },
            ..State::default()
        };
        let ctx = egui::Context::default();
        st.page(&ctx, "cpu");
        assert!(matches!(st.devices.now(), Slot::Idle));
        for (id, has) in [
            ("graphics", "Example 27"),
            ("optical", "EXAMPLE DVD-RW 24X"),
            ("audio", "Speakers (Example High Definition Audio)"),
            ("peripherals", "Example Webcam"),
        ] {
            st.page(&ctx, id);
            wait("the devices", || matches!(st.devices.now(), Slot::Read(_)));
            let page = st.page(&ctx, id);
            let text = mcl_sysinfo::copy::page_text(&page, false);
            assert!(text.contains(has), "{id}: {text}");
        }
        assert_eq!(st.devices.reads.lock().unwrap().newest, 1);
        unseen(&st.live);
    }

    /// The drives are read for the two pages that show them, as deep as each shows, and for no
    /// other page; the letters last read stay.
    #[test]
    fn only_the_pages_with_drives_ask_them() {
        static ASKED: Mutex<Vec<(Depth, bool)>> = Mutex::new(Vec::new());
        fn counted() -> ReadDrives {
            Box::new(|depth, opened| {
                ASKED.lock().unwrap().push((depth, opened));
                crate::pages::storage_demo::snapshot()
            })
        }
        let mut st = State {
            basics: Some(Basics::default()),
            cpu_started: true,
            live: Sampler {
                shared: Arc::default(),
                make: quiet,
                storage: counted,
            },
            ..State::default()
        };
        let ctx = egui::Context::default();
        // Draws page `id` again and again, as a window does (the live thread ends once System
        // Info isn't drawn), until a sample after number `from` is as wanted.
        stays_seen(&st.live);
        let mut draw = |id: &str, from: u64, ok: fn(&Live) -> bool| {
            let end = Instant::now() + HANG;
            loop {
                st.page(&ctx, id);
                let (n, l) = st.live.latest();
                if let Some(l) = l.filter(|l| n > from && ok(l)) {
                    return (n, l);
                }
                assert!(Instant::now() < end, "no such sample for {id}");
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let asked = || ASKED.lock().unwrap().clone();
        let (n, live) = draw("cpu", 1, |_| true);
        assert!(asked().is_empty(), "asked for the CPU page");
        assert!(live.volumes.is_empty());
        let (n, _) = draw("summary", n, |l| !l.volumes.is_empty());
        assert_eq!(asked().first(), Some(&(Depth::Letters, false)));
        let (n, _) = draw("storage", n, |l| l.storage.is_some());
        let visits = || {
            asked()
                .iter()
                .filter(|a| **a == (Depth::Page, true))
                .count()
        };
        assert_eq!(visits(), 1);
        let (n, _) = draw("storage", n + 1, |l| l.storage.is_some());
        assert_eq!((visits(), asked().last()), (1, Some(&(Depth::Page, false))));
        let (n, live) = draw("cpu", n, |l| l.storage.is_none());
        assert!(!live.volumes.is_empty(), "the letters stay");
        let before = asked().len();
        draw("cpu", n + 1, |_| true);
        assert_eq!(asked().len(), before, "asked for another page");
        draw("storage", n + 1, |l| l.storage.is_some());
        assert_eq!(visits(), 2, "a page without drives in between");
        unseen(&st.live);
    }

    /// Facts are read once a visit: asking again doesn't read again; a new visit does; a read
    /// still running is never started twice.
    #[test]
    fn one_time_facts_are_read_once_a_visit() {
        static READS: AtomicU32 = AtomicU32::new(0);
        fn read() -> RamFacts {
            READS.fetch_add(1, Ordering::SeqCst);
            RamFacts::default()
        }
        let once: Once<RamFacts> = Once::default();
        let ctx = egui::Context::default();
        // `start` counts a read before it returns, so nothing has to be waited for.
        let started = || once.reads.lock().unwrap().newest;
        once.start(&ctx, "memory", read);
        wait("the facts", || matches!(once.now(), Slot::Read(_)));
        once.start(&ctx, "memory", read);
        assert_eq!((started(), READS.load(Ordering::SeqCst)), (1, 1));
        once.forget(READ_LIMIT);
        once.start(&ctx, "memory", read);
        wait("the second visit's facts", || {
            READS.load(Ordering::SeqCst) == 2 && matches!(once.now(), Slot::Read(_))
        });
        // A read under way is kept through a new visit.
        *once.slot.lock().unwrap() = Slot::Reading(Instant::now());
        once.forget(READ_LIMIT);
        assert!(matches!(once.now(), Slot::Reading(_)));
        once.start(&ctx, "memory", read);
        assert_eq!((started(), READS.load(Ordering::SeqCst)), (2, 2));
    }

    /// A read stuck past its limit is given up on at the next visit and read anew; the stuck
    /// one's late answer doesn't replace the new one's.
    #[test]
    fn a_stuck_read_is_read_anew_on_the_next_visit() {
        let once: Once<u32> = Once::default();
        let ctx = egui::Context::default();
        let (release, stuck) = std::sync::mpsc::channel::<()>();
        once.start(&ctx, "stuck", move || {
            let _ = stuck.recv();
            1
        });
        // Its start, moved back past the limit, as if it had hung that long.
        let old = Instant::now()
            .checked_sub(READ_LIMIT * 2)
            .expect("an old enough clock");
        *once.slot.lock().unwrap() = Slot::Reading(old);
        once.forget(READ_LIMIT);
        assert!(matches!(once.now(), Slot::Idle));
        once.start(&ctx, "fresh", || 2);
        wait("the fresh read", || matches!(once.now(), Slot::Read(_)));
        release.send(()).expect("the stuck read waits");
        wait("the stuck read's end", || once.running() == 0);
        assert!(matches!(once.now(), Slot::Read(f) if *f == 2));
    }

    /// A read slow but still working isn't lost when the user comes back after its limit: its
    /// answer shows as soon as it is there, though a new read was started meanwhile (#121).
    #[test]
    fn a_late_answer_shows_until_the_new_read_has_one() {
        let once: Once<u32> = Once::default();
        let ctx = egui::Context::default();
        let (slow, on_slow) = std::sync::mpsc::channel::<()>();
        let (fresh, on_fresh) = std::sync::mpsc::channel::<()>();
        once.start(&ctx, "slow", move || {
            let _ = on_slow.recv();
            1
        });
        past_the_limit(&once);
        once.forget(READ_LIMIT);
        once.start(&ctx, "fresh", move || {
            let _ = on_fresh.recv();
            2
        });
        slow.send(()).expect("the slow read waits");
        wait(
            "the slow read's answer",
            || matches!(once.now(), Slot::Read(f) if *f == 1),
        );
        fresh.send(()).expect("the fresh read waits");
        wait(
            "the fresh read's answer",
            || matches!(once.now(), Slot::Read(f) if *f == 2),
        );
    }

    /// A read given up on that fails late says nothing: the new one is still under way.
    #[test]
    fn a_late_failure_doesnt_end_the_new_read() {
        let once: Once<u32> = Once::default();
        let ctx = egui::Context::default();
        let (slow, on_slow) = std::sync::mpsc::channel::<()>();
        let (fresh, on_fresh) = std::sync::mpsc::channel::<()>();
        once.start(&ctx, "slow", move || {
            let _ = on_slow.recv();
            panic!("sysinfo test: the slow reader fails on purpose")
        });
        past_the_limit(&once);
        once.forget(READ_LIMIT);
        once.start(&ctx, "fresh", move || {
            let _ = on_fresh.recv();
            2
        });
        slow.send(()).expect("the slow read waits");
        wait("the slow read's end", || once.running() == 1);
        assert!(matches!(once.now(), Slot::Reading(_)));
        fresh.send(()).expect("the fresh read waits");
        wait(
            "the fresh read's answer",
            || matches!(once.now(), Slot::Read(f) if *f == 2),
        );
    }

    /// Windows Update hanging for good keeps one thread, however often the user comes back; the
    /// other reads two. A read that ends makes room for a new one (#121).
    #[test]
    fn a_read_that_hangs_keeps_a_fixed_number_of_threads() {
        fn visits<const MOST: u32>() {
            let once: Once<u32, MOST> = Once::default();
            let ctx = egui::Context::default();
            let (release, stuck) = std::sync::mpsc::channel::<()>();
            let stuck = Arc::new(Mutex::new(stuck));
            let started = Arc::new(AtomicU32::new(0));
            for _ in 0..5 {
                let (on_stuck, count) = (stuck.clone(), started.clone());
                once.start(&ctx, "stuck", move || {
                    let n = count.fetch_add(1, Ordering::SeqCst) + 1;
                    let _ = on_stuck.lock().unwrap().recv();
                    n
                });
                // The visit's thread, if there is one, is in its read.
                wait("the read", || {
                    started.load(Ordering::SeqCst) == once.running()
                });
                past_the_limit(&once);
                assert!(matches!(once.now().got(READ_LIMIT), Got::TimedOut));
                once.forget(READ_LIMIT);
            }
            assert_eq!(started.load(Ordering::SeqCst), MOST);
            assert_eq!(once.running(), MOST);
            // They answer after all: shown, and the next visit reads anew.
            for _ in 0..MOST {
                release.send(()).expect("a stuck read waits");
            }
            wait("their end", || once.running() == 0);
            assert!(matches!(once.now(), Slot::Read(_)));
            once.forget(READ_LIMIT);
            once.start(&ctx, "fresh", || 9);
            wait(
                "the fresh read",
                || matches!(once.now(), Slot::Read(f) if *f == 9),
            );
        }
        visits::<1>();
        visits::<2>();
        // Windows Update's call has no time limit of its own: its read is the one kept to one.
        let _: &Once<Result<UpdateTimes, WmiError>, 1> = &State::default().os_updates;
    }

    /// Moves the start of the read under way back past the limit, as if it had gone on so long.
    fn past_the_limit<T, const MOST: u32>(once: &Once<T, MOST>) {
        let old = Instant::now()
            .checked_sub(READ_LIMIT * 2)
            .expect("an old enough clock");
        let mut s = once.slot.lock().unwrap();
        assert!(matches!(*s, Slot::Reading(_)));
        *s = Slot::Reading(old);
    }

    /// A read that goes on past its limit shows as taken too long, and the pages are built
    /// again when that happens (the state's stamp changes).
    #[test]
    fn a_read_that_takes_too_long_says_so() {
        let fresh: Slot<RamFacts> = Slot::Reading(Instant::now());
        assert!(matches!(fresh.got(READ_LIMIT), Got::Reading));
        let old = Instant::now()
            .checked_sub(READ_LIMIT * 2)
            .expect("an old enough clock");
        let late: Slot<RamFacts> = Slot::Reading(old);
        assert!(matches!(late.got(READ_LIMIT), Got::TimedOut));
        assert!(fresh.stamp(READ_LIMIT) != late.stamp(READ_LIMIT));
        // WMI's limit is longer: the same read is still under way for it.
        assert!(matches!(late.got(WMI_LIMIT), Got::Reading));
        let text = mcl_sysinfo::copy::page_text(&ram::page(late.got(READ_LIMIT), None), false);
        let want = format!("Modules: {}", summary::TIMED_OUT);
        assert!(text.contains(&want), "{want:?} not in:\n{text}");
        let idle: Slot<RamFacts> = Slot::Idle;
        assert!(matches!(idle.got(READ_LIMIT), Got::Reading));
    }

    /// A newer answer is shown though the one before it was an answer too, and no live value
    /// comes to build the page again (their reader was given up on).
    #[test]
    fn a_newer_answer_is_shown_without_live_values() {
        let named = |name: &str| {
            Slot::Read(Arc::new(OsFacts {
                product_name: Some(name.into()),
                ..OsFacts::default()
            }))
        };
        let mut st = quiet_state();
        st.live
            .shared
            .failures
            .store(MAX_FAILURES, Ordering::SeqCst);
        // Being read already, so that nothing of this PC is.
        *st.os_slow.slot.lock().unwrap() = Slot::Reading(Instant::now());
        *st.os_updates.slot.lock().unwrap() = Slot::Reading(Instant::now());
        let ctx = egui::Context::default();
        for name in ["First answer", "Newer answer"] {
            *st.os.slot.lock().unwrap() = named(name);
            let text = mcl_sysinfo::copy::page_text(&st.page(&ctx, "os"), false);
            assert!(text.contains(name), "{name:?} not in:\n{text}");
        }
    }

    /// Before WMI answers, the Operating System page says so on its slow parts and shows the
    /// quick ones.
    #[test]
    fn the_os_page_shows_quick_facts_before_wmi_answers() {
        let quick: Slot<OsFacts> = Slot::Read(Arc::new(OsFacts {
            version: (10, 0, 26100),
            product_name: Some("Windows 10 Pro".into()),
            ..OsFacts::default()
        }));
        let slow: Slot<OsSlow> = Slot::Reading(Instant::now());
        let updates: Slot<Result<UpdateTimes, WmiError>> = Slot::Reading(Instant::now());
        let p = os::page(
            quick.got(READ_LIMIT),
            slow.got(WMI_LIMIT),
            updates.got(UPDATES_LIMIT),
            None,
        );
        let text = mcl_sysinfo::copy::page_text(&p, false);
        assert!(text.contains("Windows 11 Pro"), "{text}");
        assert!(text.contains(summary::READING), "{text}");
    }

    /// Windows Update's times come on their own: the slow facts show without them, and
    /// Windows Update taking too long says so on its rows alone.
    #[test]
    fn windows_update_doesnt_hold_back_the_slow_facts() {
        let quick: Slot<OsFacts> = Slot::Read(Arc::new(OsFacts {
            version: (10, 0, 26100),
            ..OsFacts::default()
        }));
        let slow: Slot<OsSlow> = Slot::Read(Arc::new(OsSlow {
            licenses: Ok(vec![]),
            device_guard: Err(WmiError::Missing),
            tpm: Err(WmiError::Missing),
            hotfixes: Ok(vec![]),
            membership: Err(WmiError::Missing),
            antivirus: Ok(vec![]),
            defender: Err(WmiError::Missing),
            read_uptime_s: 0,
        }));
        let old = Instant::now()
            .checked_sub(UPDATES_LIMIT * 2)
            .expect("an old enough clock");
        let updates: Slot<Result<UpdateTimes, WmiError>> = Slot::Reading(old);
        let p = os::page(
            quick.got(READ_LIMIT),
            slow.got(WMI_LIMIT),
            updates.got(UPDATES_LIMIT),
            None,
        );
        let text = mcl_sysinfo::copy::page_text(&p, false);
        assert!(text.contains("Installed updates: 0 updates"), "{text}");
        assert!(
            text.contains(&format!("Last checked: {}", summary::TIMED_OUT)),
            "{text}"
        );
    }

    /// Each kind of drive letter gets the shell's stock icon for it (GENERIC_USES), a device
    /// its own icon, a class its class's.
    #[test]
    fn item_keys_become_what_the_icon_layer_needs() {
        use mcl_sysinfo::live::DriveKind;
        use mcl_sysinfo::model::icon;
        for (kind, stock) in [
            (DriveKind::Fixed, Stock::DriveFixed),
            (DriveKind::Removable, Stock::DriveRemovable),
            (DriveKind::Cd, Stock::DriveCd),
            (DriveKind::Network, Stock::DriveNet),
            (DriveKind::Ram, Stock::DriveRam),
        ] {
            let k = item_known(&icon::volume("E:", kind)).unwrap();
            assert_eq!(k.stock, Some(stock), "{kind:?}");
            assert!(
                crate::appicons::GENERIC_USES
                    .iter()
                    .any(|(place, _)| *place == "System Info's drive letters")
            );
        }
        let d = item_known(&icon::device(r"PCI\VEN_10EC&DEV_8125\01")).unwrap();
        assert_eq!(d.device.as_deref(), Some(r"PCI\VEN_10EC&DEV_8125\01"));
        let m = item_known(icon::MEMORY).unwrap();
        assert_eq!(m.device_class, Some(0x5099944a_f6b9_4057_a056_8c550228544c));
        assert!(
            crate::appicons::GENERIC_USES
                .iter()
                .any(|(place, _)| *place == "System Info's memory modules")
        );
        let c = item_known(icon::PROCESSOR).unwrap();
        assert_eq!(c.device_class, Some(0x50127dc3_0f36_415e_a6cc_4cb3be910b65));
        assert!(
            crate::appicons::GENERIC_USES
                .iter()
                .any(|(place, _)| *place == "System Info's processor")
        );
        let av = item_known(&icon::security_program(Some(r"C:\Program Files\AV\av.exe"))).unwrap();
        assert_eq!(av.exe.as_deref(), Some(r"C:\Program Files\AV\av.exe"));
        assert_eq!(av.stock, Some(Stock::Shield));
        let none = item_known(&icon::security_program(None)).unwrap();
        assert_eq!((none.exe, none.stock), (None, Some(Stock::Shield)));
        assert!(
            crate::appicons::GENERIC_USES
                .iter()
                .any(|(place, _)| *place == "System Info's antivirus without a program file")
        );
        assert!(item_known("volume:tape:F:\\").is_none());
        assert!(item_known("something else").is_none());
    }
}
