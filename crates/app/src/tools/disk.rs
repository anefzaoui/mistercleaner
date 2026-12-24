//! Tools > Disk Analyzer (#26), without a call to Windows of its own: a search on threads of its own,
//! which the page looks at once a frame and can end at any time. The walk and its rules are
//! `mcl_disk`'s; this PC's folders come from `win32/disk.rs`.

pub mod demo;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use mcl_disk::{Ask, Kinds, LeftOut, Outcome, Progress, Report, Source, walk};

use crate::appicons::Stock;

/// A drive of this PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    /// `C:\`.
    pub path: PathBuf,
    pub label: String,
    pub stock: Stock,
    /// Its size and what is free of it; none when it didn't say (no disc in it, locked).
    pub space: Option<(u64, u64)>,
}

/// Why a picked folder can't be looked through.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoRoot {
    /// Nothing there, no right to look, or not on a drive of this PC.
    NotHere,
    /// Windows' own words.
    Unread(String),
}

/// `path` as people write it, without the prefix Windows puts before a resolved one.
pub fn without_prefix(path: &Path) -> PathBuf {
    let Some(s) = path.to_str() else {
        // Not valid text: its parts, one by one.
        let mut parts = path.components();
        if let Some(std::path::Component::Prefix(p)) = parts.next()
            && let std::path::Prefix::VerbatimDisk(d) = p.kind()
        {
            let mut plain = PathBuf::from(format!("{}:\\", d as char));
            plain.extend(parts.filter(|c| *c != std::path::Component::RootDir));
            return plain;
        }
        return path.to_path_buf();
    };
    match (s.strip_prefix(r"\\?\UNC\"), s.strip_prefix(r"\\?\")) {
        (Some(share), _) => format!(r"\\{share}").into(),
        (None, Some(plain)) if plain.as_bytes().get(1) == Some(&b':') => plain.into(),
        _ => path.to_path_buf(),
    }
}

/// How a search ended.
#[derive(Debug)]
pub enum End {
    Done(Box<Report>),
    Stopped,
    NoRoot(NoRoot),
    /// A fault of ours (the log has it).
    Failed,
}

/// The most searches at once, those that were left behind (a drive that never answers) among them.
const MOST: usize = 3;

/// The searches that haven't ended.
pub static SEARCHES: AtomicUsize = AtomicUsize::new(0);

/// How long without anything new before the page says that the drive doesn't answer.
const QUIET: Duration = Duration::from_secs(10);

/// One of the searches there are, until it ends, by a panic too.
struct Place(&'static AtomicUsize);

impl Drop for Place {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// A search that runs.
pub struct Search {
    progress: Arc<Progress>,
    end: Receiver<End>,
    /// What was counted at the last look, and since when it is that.
    last: ((u64, u64, u64), Instant),
}

impl Drop for Search {
    /// Nobody looks at it any more.
    fn drop(&mut self) {
        self.progress.stop();
    }
}

impl Search {
    /// Starts `work` on a thread. None when too many are left behind, or there is no thread.
    /// `wake` is called at its end.
    pub fn start(
        searches: &'static AtomicUsize,
        work: impl FnOnce(&Progress) -> End + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Option<Search> {
        let took = searches.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
            (n < MOST).then_some(n + 1)
        });
        if took.is_err() {
            tracing::warn!("Disk Analyzer: {MOST} searches haven't ended, no new one is started");
            return None;
        }
        let place = Place(searches);
        let progress = Arc::new(Progress::default());
        let (tell, end) = channel();
        let theirs = progress.clone();
        std::thread::Builder::new()
            .name("mcl-disk-search".into())
            .spawn(move || {
                let _place = place;
                #[cfg(windows)]
                crate::win32::quiet_thread_errors();
                // A panic inside is in the log; the page hears `Failed`.
                let how = crate::caught::catch(|| work(&theirs)).unwrap_or(End::Failed);
                let _ = tell.send(how);
                wake();
            })
            .map_err(|e| tracing::error!("Disk Analyzer: no thread for the search: {e}"))
            .ok()?;
        Some(Search {
            progress,
            end,
            last: ((0, 0, 0), Instant::now()),
        })
    }

    /// Files counted, folders listed and space so far.
    pub fn counted(&self) -> (u64, u64, u64) {
        self.last.0
    }

    /// Looks at `now`: how it ended, if it has.
    pub fn look(&mut self, now: Instant) -> Option<End> {
        let counted = self.progress.now();
        if counted != self.last.0 {
            self.last = (counted, now);
        }
        match self.end.try_recv() {
            Ok(end) => Some(end),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(End::Failed),
        }
    }

    /// Whether nothing new has come for a while.
    pub fn quiet(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last.1) >= QUIET
    }
}

/// Looks through `folder` of this PC, on the calling thread and a few more.
pub fn search(folder: &Path, kinds: Kinds, left_out: Vec<LeftOut>, progress: &Progress) -> End {
    #[cfg(windows)]
    match crate::win32::disk::place(folder) {
        Ok((root, below)) => through(&below, root, kinds, left_out, progress),
        Err(why) => End::NoRoot(why),
    }
    // Only Windows has these drives.
    #[cfg(not(windows))]
    {
        let _ = (folder, kinds, left_out, progress);
        End::NoRoot(NoRoot::NotHere)
    }
}

/// Looks through `root` as `source` lists it.
pub fn through(
    source: &dyn Source,
    root: PathBuf,
    kinds: Kinds,
    left_out: Vec<LeftOut>,
    progress: &Progress,
) -> End {
    let ask = Ask {
        root,
        kinds,
        left_out,
        // Most of the time goes into waiting for the disk's answers, which Windows has at hand
        // after the first time; more threads than this only wait for each other.
        threads: std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 8)),
    };
    match walk(source, &ask, progress) {
        Outcome::Done(report) => End::Done(report),
        Outcome::Stopped => End::Stopped,
        Outcome::Unread(why) => End::NoRoot(NoRoot::Unread(why)),
    }
}

/// The drives of this PC. Asks each one: on a thread that may wait.
pub fn drives() -> Vec<Drive> {
    #[cfg(windows)]
    return crate::win32::disk::drives();
    #[cfg(not(windows))]
    Vec::new()
}

/// A file's time as this PC's clock shows it; empty when it isn't known.
pub fn time_text(modified: u64) -> String {
    #[cfg(windows)]
    return crate::win32::disk::time_text(modified).unwrap_or_default();
    #[cfg(not(windows))]
    {
        let _ = modified;
        String::new()
    }
}

/// Writes `text` to a new file in the account's Documents folder and gives its path: never over
/// another file, a name that is taken gets a number.
pub fn save(folder: &Path, text: &str) -> std::io::Result<PathBuf> {
    use std::io::{ErrorKind, Write};
    const NAME: &str = "Mister Cleaner disk analysis";
    for n in 1..1000 {
        let path = folder.join(match n {
            1 => format!("{NAME}.txt"),
            _ => format!("{NAME} ({n}).txt"),
        });
        match std::fs::File::create_new(&path) {
            Ok(mut file) => {
                // Marked as UTF-8, for Windows 7's Notepad.
                let written = file
                    .write_all(b"\xEF\xBB\xBF")
                    .and_then(|()| file.write_all(text.as_bytes()))
                    .and_then(|()| file.sync_all());
                drop(file);
                if let Err(e) = written {
                    let _ = std::fs::remove_file(&path);
                    return Err(e);
                }
                return Ok(path);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// Where a list is saved: Documents; with made-up files shown, Mister Cleaner's own data folder.
pub fn save_folder() -> Option<PathBuf> {
    if super::demo::asked_for().is_some() {
        return mcl_ipc::data_dir();
    }
    #[cfg(windows)]
    return crate::win32::shell_folder("Personal").map(PathBuf::from);
    #[cfg(not(windows))]
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resolved_path_loses_its_prefix() {
        for (path, plain) in [
            (r"\\?\C:\Users\someone", r"C:\Users\someone"),
            (r"\\?\C:\", r"C:\"),
            (r"C:\x", r"C:\x"),
            (r"\\?\UNC\server\share\x", r"\\server\share\x"),
            (r"\\?\Volume{0}\x", r"\\?\Volume{0}\x"),
        ] {
            assert_eq!(without_prefix(Path::new(path)), PathBuf::from(plain));
        }
    }

    fn ended(s: &mut Search) -> End {
        loop {
            if let Some(end) = s.look(Instant::now()) {
                return end;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// A search nobody looks at any more is told to end; no more than three wait at once.
    #[test]
    fn a_search_left_behind_is_told_to_stop() {
        static N: AtomicUsize = AtomicUsize::new(0);
        let wait = |p: &Progress| {
            while !p.stopped() {
                std::thread::sleep(Duration::from_millis(1));
            }
            End::Stopped
        };
        let running: Vec<Search> = (0..MOST)
            .map(|_| Search::start(&N, wait, || {}).unwrap())
            .collect();
        assert!(Search::start(&N, wait, || {}).is_none());
        let now = Instant::now();
        assert!(!running[0].quiet(now) && running[0].quiet(now + QUIET));
        drop(running);
        while N.load(Ordering::SeqCst) > 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(Search::start(&N, wait, || {}).is_some());
    }

    #[test]
    fn a_panic_is_a_failure() {
        static N: AtomicUsize = AtomicUsize::new(0);
        let mut s = Search::start(&N, |_| panic!("made up"), || {}).unwrap();
        assert!(matches!(ended(&mut s), End::Failed));
    }

    #[test]
    fn a_list_is_never_saved_over_another() {
        let dir = tempfile::tempdir().unwrap();
        let first = save(dir.path(), "a").unwrap();
        let second = save(dir.path(), "b").unwrap();
        assert_ne!(first, second);
        assert_eq!(std::fs::read(first).unwrap(), b"\xEF\xBB\xBFa");
        assert_eq!(std::fs::read(second).unwrap(), b"\xEF\xBB\xBFb");
    }
}
