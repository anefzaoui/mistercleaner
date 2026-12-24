//! Tools > Duplicate Finder (#27): the search on a thread of its own, saving the list, the act that
//! deletes (off), and a made-up disk for tests and pictures. What counts as the same, what is left
//! out and what may go is `crates/duplicates`' to say.

use std::fs::File;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::{Arc, Mutex, PoisonError};

use mcl_duplicates::disk::Disk;
use mcl_duplicates::{Found, Plan, Progress, Settings, Stop, search};

/// How a search ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    Found(Found),
    Stop(Stop),
    /// It broke off by a fault of ours; the log has it.
    Failed,
}

/// A search under way. Dropped, it stops by itself.
pub struct Running {
    cancel: Arc<AtomicBool>,
    seen: Arc<Mutex<Progress>>,
    end: Receiver<Ended>,
}

impl Running {
    /// Starts `work` on its own thread; `wake` is called when it ended. None when Windows gives no
    /// thread.
    pub fn start(
        work: impl FnOnce(&mut dyn FnMut(Progress) -> bool) -> Result<Found, Stop> + Send + 'static,
        wake: impl FnOnce() + Send + 'static,
    ) -> Option<Running> {
        let cancel = Arc::new(AtomicBool::new(false));
        let seen = Arc::new(Mutex::new(Progress::default()));
        let (send, end) = channel();
        let (stop, shown) = (cancel.clone(), seen.clone());
        let run = move || {
            let mut tell = |p: Progress| {
                *shown.lock().unwrap_or_else(PoisonError::into_inner) = p;
                !stop.load(Ordering::Relaxed)
            };
            let ended = match crate::caught::catch(|| work(&mut tell)) {
                Ok(Ok(found)) => Ended::Found(found),
                Ok(Err(stop)) => Ended::Stop(stop),
                Err(e) => {
                    tracing::error!("Duplicate Finder broke off: {}", crate::caught::text(&*e));
                    Ended::Failed
                }
            };
            // Nobody listens once the page's state is gone.
            let _ = send.send(ended);
            wake();
        };
        std::thread::Builder::new()
            .name("duplicates".into())
            .spawn(run)
            .map_err(|e| tracing::error!("no thread for Duplicate Finder: {e}"))
            .ok()?;
        Some(Running { cancel, seen, end })
    }

    /// The person asks it to stop: what was compared to its end is still told.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_stopping(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn progress(&self) -> Progress {
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How it ended, once it has.
    pub fn ended(&self) -> Option<Ended> {
        match self.end.try_recv() {
            Ok(ended) => Some(ended),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Ended::Failed),
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// Searches this PC as `settings` say.
pub fn on_this_pc(
    settings: &Settings,
    tell: &mut dyn FnMut(Progress) -> bool,
) -> Result<Found, Stop> {
    #[cfg(windows)]
    {
        use crate::win32::duplicates::{ThisPc, programs_folders};
        crate::win32::quiet_thread_errors();
        // Made here, on the thread that reads.
        search(&ThisPc::here(), settings, &programs_folders(), tell)
    }
    // Only Windows' disks are read.
    #[cfg(not(windows))]
    {
        let _ = (settings, tell);
        Ok(Found::default())
    }
}

/// The folders a search starts with: the account's own.
pub fn first_folders() -> Vec<PathBuf> {
    if super::demo::asked_for().is_some() {
        return demo::folders();
    }
    #[cfg(windows)]
    return crate::win32::duplicates::persons_folders();
    #[cfg(not(windows))]
    Vec::new()
}

/// When a file was changed, as this PC's clock shows it.
pub fn date(modified: u64) -> String {
    #[cfg(windows)]
    return crate::win32::duplicates::local_time(modified).unwrap_or_default();
    #[cfg(not(windows))]
    {
        let _ = modified;
        String::new()
    }
}

// ---- Deleting: off. ----

/// Deleting isn't there yet ([`crate::abilities::DELETE_DUPLICATES`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Off;

/// Deletes what `plan` says through the change engine, which can put it back. Whoever calls it, by a
/// button, a key or a command: it asks the ability itself, before anything else.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "no button starts it while the ability is off (#27)"
    )
)]
pub fn delete<S: mcl_changes::System>(
    engine: &mut mcl_changes::Engine<S>,
    plan: &Plan,
    disk: &dyn Disk,
    ask: &mut dyn mcl_changes::Ask,
    progress: &mcl_changes::RunProgress,
    tell: &mut dyn FnMut(u64) -> bool,
) -> Result<Result<mcl_duplicates::remove::Removed, mcl_changes::EngineError>, Off> {
    if !crate::abilities::DELETE_DUPLICATES {
        return Err(Off);
    }
    Ok(mcl_duplicates::remove::remove(
        engine, plan, disk, ask, progress, tell,
    ))
}

/// The question before it: its title, its words, and the button's name.
pub fn question(plan: &Plan, size: impl Fn(u64) -> String) -> (String, Vec<String>, String) {
    /// More lines than anybody reads: the box says how many are left.
    const MOST: usize = 200;
    let n = plan.count();
    let files = if n == 1 { "file" } else { "files" };
    let mut words = vec![
        format!(
            "{n} {files} will be deleted, {}. At least one file of each group stays.",
            size(plan.bytes())
        ),
        "Every file is compared with one that stays once more, right before it goes. One that \
         has changed, or is in use, stays too."
            .to_string(),
        "Mister Cleaner keeps what it deletes, so you can put it back. The room is free only once \
         it lets go of them."
            .to_string(),
    ];
    let lines = plan.lines();
    for (go, stay) in lines.iter().take(MOST) {
        let text = |p: &Path| mcl_duplicates::list::plain(&p.to_string_lossy());
        words.push(format!("{} (stays: {})", text(&go.path), text(&stay.path)));
    }
    if lines.len() > MOST {
        words.push(format!("… and {} more", lines.len() - MOST));
    }
    (
        format!("Delete {n} duplicate {files}?"),
        words,
        format!("Delete {n} {files}"),
    )
}

// ---- Saving the list. ----

/// A list being written, on a thread of its own: with a million files it takes a while.
pub struct Saving(Receiver<Option<PathBuf>>);

impl Saving {
    /// Writes what `text` gives to a new file in `folder`. None when Windows gives no thread.
    pub fn start(
        folder: PathBuf,
        text: impl FnOnce() -> String + Send + 'static,
        wake: impl FnOnce() + Send + 'static,
    ) -> Option<Saving> {
        let (send, end) = channel();
        let run = move || {
            let saved = match crate::caught::catch(|| save(&folder, &text())) {
                Ok(Ok(path)) => Some(path),
                Ok(Err(e)) => {
                    tracing::warn!("Duplicate Finder: the list wasn't saved: {e}");
                    None
                }
                Err(e) => {
                    let e = crate::caught::text(&*e);
                    tracing::error!("Duplicate Finder: saving broke off: {e}");
                    None
                }
            };
            let _ = send.send(saved);
            wake();
        };
        std::thread::Builder::new()
            .name("duplicates-save".into())
            .spawn(run)
            .map_err(|e| tracing::error!("no thread to save the list: {e}"))
            .ok()?;
        Some(Saving(end))
    }

    /// Once it ended: the file, or none when it couldn't be written.
    pub fn ended(&self) -> Option<Option<PathBuf>> {
        match self.0.try_recv() {
            Ok(saved) => Some(saved),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(None),
        }
    }
}

/// The file's name; a second one gets a number.
const NAME: &str = "Mister Cleaner duplicate files";

/// Where the list is saved: Documents; for a made-up PC, Mister Cleaner's own data folder.
pub fn save_folder() -> Option<PathBuf> {
    if super::demo::asked_for().is_some() {
        return mcl_ipc::data_dir();
    }
    #[cfg(windows)]
    return crate::win32::shell_folder("Personal").map(PathBuf::from);
    #[cfg(not(windows))]
    None
}

/// Writes `text` to a new file in `folder` and gives its path; another file is never written over.
pub fn save(folder: &Path, text: &str) -> std::io::Result<PathBuf> {
    for n in 1..1000 {
        let name = match n {
            1 => format!("{NAME}.txt"),
            _ => format!("{NAME} ({n}).txt"),
        };
        let path = folder.join(name);
        match File::create_new(&path) {
            Ok(mut file) => {
                // Marked as UTF-8, for Windows 7's Notepad.
                file.write_all(b"\xEF\xBB\xBF")?;
                file.write_all(text.as_bytes())?;
                file.sync_all()?;
                return Ok(path);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// A made-up disk, for tests and published pictures.
pub mod demo {
    use std::path::PathBuf;

    use mcl_duplicates::fake::{FakeDisk, WRITTEN};

    const HOME: &str = r"C:\Users\someone";

    pub fn folders() -> Vec<PathBuf> {
        ["Documents", "Downloads", "Pictures"]
            .map(|f| PathBuf::from(format!(r"{HOME}\{f}")))
            .to_vec()
    }

    /// Four groups: a pair of pictures, three copies of a report, a setup file downloaded twice, and a
    /// pair with a very long name. One file is kept online, one is a link, one differs in a byte.
    pub fn disk() -> FakeDisk {
        let at = |p: &str| format!(r"{HOME}\{p}");
        let long = "Minutes of the meeting about the plans for the garden, the shed and the fence";
        let mut disk = FakeDisk::new();
        for (path, bytes, days) in [
            (r"Pictures\Harbour.jpg", vec![1; 2_500_000], 30),
            (r"Pictures\2024\Harbour.jpg", vec![1; 2_500_000], 30),
            (r"Pictures\Lighthouse.jpg", vec![2; 1_900_000], 12),
            (r"Documents\Report.txt", vec![3; 48_000], 9),
            (r"Documents\Old\Report.txt", vec![3; 48_000], 9),
            (r"Downloads\Report.txt", vec![3; 48_000], 2),
            (r"Downloads\Setup.exe", vec![4; 7_300_000], 100),
            (r"Downloads\Tools\Setup.exe", vec![4; 7_300_000], 90),
            (r"Downloads\List.csv", vec![5; 900], 5),
            (r"Documents\List.csv", vec![6; 900], 5),
        ] {
            let path = at(path);
            disk = disk
                .file(&path, bytes)
                .written(&path, WRITTEN - days * 864_000_000_000);
        }
        disk.file(&at(&format!(r"Documents\{long}.txt")), [7; 5_000])
            .file(&at(&format!(r"Downloads\{long}.txt")), [7; 5_000])
            .online(&at(r"Pictures\Online\Harbour.jpg"), 2_500_000)
            .link(&at(r"Downloads\Pictures"), &at("Pictures"))
    }
}

#[cfg(test)]
mod tests;
