//! A search in Recover: it runs on a thread of its own, says how far it is, and stops when it is
//! told to or when nobody waits for it any more. It only reads.

use std::io::{self, Read, Seek};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use mcl_recover::{Disk, Fs, Scan, Step, When, deep, quick};

/// How far a search is, is shown this often.
const SHOW_EVERY: Duration = Duration::from_millis(100);

/// What a drive is read through.
pub trait Image: Read + Seek + Send {}
impl<T: Read + Seek + Send> Image for T {}

/// A drive people can choose.
#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    pub letter: char,
    pub name: String,
    pub fs: Fs,
    pub size: u64,
    pub used: u64,
    pub removable: bool,
}

/// Where the drives come from.
#[derive(Clone, Copy)]
pub struct Source {
    pub drives: fn() -> Vec<Drive>,
    pub open: fn(char) -> io::Result<Box<dyn Image>>,
}

impl Default for Source {
    /// Made-up drives when they are asked for, else none: opening a real drive is the next step
    /// (#60), and is tried on test machines first.
    fn default() -> Source {
        super::demo::source().unwrap_or(Source {
            drives: Vec::new,
            open: |_| Err(io::ErrorKind::Unsupported.into()),
        })
    }
}

/// The drive that was searched, kept to look into its files.
pub type Open = Arc<Mutex<Disk<Box<dyn Image>>>>;

pub struct Got {
    pub drive: Drive,
    pub scan: Scan,
    pub disk: Open,
    /// When each file was changed and deleted, in words; empty where that isn't known. Worked out
    /// here: each asks Windows, and there can be many.
    pub dates: Vec<[String; 2]>,
    /// The deep scan was asked for.
    pub deep: bool,
}

/// How a search stands.
#[derive(Clone)]
pub enum Now {
    /// The step, and how much of it is done.
    Running(Step, f32),
    Done(Arc<Got>),
    /// In words for people.
    Failed(String),
}

pub struct Search {
    now: Arc<Mutex<Now>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Search {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Search {
    pub fn start(ctx: &egui::Context, source: Source, drive: Drive, all: bool) -> Search {
        let now = Arc::new(Mutex::new(Now::Running(Step::Records, 0.0)));
        let stop = Arc::new(AtomicBool::new(false));
        let search = Search {
            now: now.clone(),
            stop: stop.clone(),
        };
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("recover-search".into())
            .spawn(move || {
                let work = || run(&ctx, source, drive, all, &now, &stop);
                let end = crate::caught::catch(work).unwrap_or_else(|p| {
                    tracing::error!("Recover's search broke: {}", crate::caught::text(&*p));
                    Now::Failed("Something went wrong inside Mister Cleaner.".into())
                });
                *lock(&now) = end;
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            tracing::warn!("Recover couldn't start its search: {e}");
            *lock(&search.now) = Now::Failed("The search couldn't be started.".into());
        }
        search
    }

    pub fn now(&self) -> Now {
        lock(&self.now).clone()
    }

    /// It ends soon, with what it has found so far.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub fn stop_flag(&self) -> Arc<AtomicBool> {
        self.stop.clone()
    }

    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }
}

fn run(
    ctx: &egui::Context,
    source: Source,
    drive: Drive,
    all: bool,
    now: &Mutex<Now>,
    stop: &AtomicBool,
) -> Now {
    let failed = |why: String| {
        tracing::warn!("Recover: {why}");
        Now::Failed(why)
    };
    let opened = (source.open)(drive.letter).and_then(Disk::new);
    let mut disk = match opened {
        Ok(d) => d,
        Err(e) => return failed(format!("The drive couldn't be opened: {e}.")),
    };
    let mut shown: Option<(Step, Instant)> = None;
    let mut watch = |step: Step, done: u64, of: u64| {
        if shown.is_none_or(|(s, at)| s != step || at.elapsed() > SHOW_EVERY) {
            shown = Some((step, Instant::now()));
            let part = (done as f64 / of.max(1) as f64) as f32;
            *lock(now) = Now::Running(step, part.clamp(0.0, 1.0));
            ctx.request_repaint();
        }
        !stop.load(Ordering::SeqCst)
    };
    let mut scan = match quick(&mut disk, &mut watch) {
        Ok(scan) => scan,
        // Files can still be known by their content.
        Err(_) if all => Scan::default(),
        Err(e) => {
            return failed(format!(
                "The drive's own list of files can't be read: {e}. Deep scan can still find files \
                 by their content."
            ));
        }
    };
    if all && !scan.stopped {
        deep(&mut disk, &mut scan, &mut watch);
    }
    let words = |w: Option<When>| w.map_or(String::new(), date);
    let dates = scan.files.iter();
    let dates = dates.map(|f| [words(f.changed), words(f.deleted)]).collect();
    Now::Done(Arc::new(Got {
        drive,
        dates,
        scan,
        disk: Arc::new(Mutex::new(disk)),
        deep: all,
    }))
}

/// A date by this PC's clock: `2026-12-24 02:34`.
fn date(when: When) -> String {
    #[cfg(windows)]
    if when.utc {
        use mcl_sysinfo::os::OsSystem;
        if let Some(s) = crate::win32::OsWin.local(when.secs) {
            return format!(
                "{:04}-{:02}-{:02} {:02}:{:02}",
                s.year, s.month, s.day, s.hour, s.minute
            );
        }
    }
    when.text(0)
}
