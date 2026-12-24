//! An update on its way: the signed list, the file, its check, and a zip copy's new files unpacked
//! beside the program. On a thread of its own, which the window can stop. At its end nothing of the
//! program has changed yet: that takes the person's "Restart and update" and the app's end.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use tokio::sync::oneshot;

use crate::fetch::{Checked, Progress, fetch_with};
use crate::{Error, Install, Net, Release, exchange};

/// What an update of this copy needs.
#[derive(Clone, Debug)]
pub struct Wanted {
    pub release: Release,
    pub install: Install,
    /// The running version.
    pub current: String,
    /// Where the file is downloaded to ([`crate::UPDATES_FOLDER`] in the data folder).
    pub updates: PathBuf,
    /// The program's folder.
    pub program_dir: PathBuf,
}

/// An update that only waits for the app to end.
#[derive(Debug)]
pub enum Ready {
    /// A zip copy's new files wait beside the program ([`exchange::prepare`]).
    Files,
    /// The setup program, checked and held.
    Setup(Checked),
}

/// Who an installed copy is there for. A PC can have one of each, and the setup would pick by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstalledFor {
    /// Everyone who uses the PC: the setup asks for administrator rights.
    Everyone,
    /// This account.
    Account,
}

impl InstalledFor {
    /// Who the copy in `program_dir` is there for, by the folders that setups wrote down in Windows'
    /// lists of installed programs: `everyones`, and the `accounts`. In both, it is everyone's: only
    /// an administrator writes that list, and any program the account's. `None` when it is in neither.
    pub fn of(program_dir: &Path, everyones: &[String], accounts: &[String]) -> Option<Self> {
        // By the text alone: a folder that any program may have written down is never looked at.
        let plain = |dir: &str| {
            let dir = dir.replace('/', "\\").to_lowercase();
            dir.trim_end_matches('\\').to_owned()
        };
        let here = plain(program_dir.to_str()?);
        let has = |dirs: &[String]| dirs.iter().any(|dir| plain(dir) == here);
        if here.is_empty() {
            None
        } else if has(everyones) {
            Some(InstalledFor::Everyone)
        } else if has(accounts) {
            Some(InstalledFor::Account)
        } else {
            None
        }
    }
}

/// The switches the setup is started with: none of its windows, no restart of Windows, Mister Cleaner
/// started again at its end, and which copy it updates: the one that runs, by its kind and its folder
/// `program_dir`. A contract with the setup program (tools/installer/mister-cleaner.iss, #302), which
/// stops when that isn't the folder it wrote down.
///
/// `/relaunch=1` means: the setup waits up to a minute for this copy, which closes once the setup is at
/// work. When the files are in place it starts the new version, without a question and with the rights
/// this copy had: a copy that ran as administrator comes back as administrator, another one doesn't get
/// the setup's rights. When it stops after that, it starts the version that is there with
/// `/update-undone=in-use` or `/update-undone=other`, which that version explains. A setup that never got
/// to work (its question for administrator rights was refused) starts nothing: this copy is still open.
pub fn setup_args(installed_for: InstalledFor, program_dir: &Path) -> Vec<OsString> {
    let whose = match installed_for {
        InstalledFor::Everyone => "/ALLUSERS",
        InstalledFor::Account => "/CURRENTUSER",
    };
    let mut args: Vec<OsString> = [
        "/VERYSILENT",
        "/SUPPRESSMSGBOXES",
        "/NORESTART",
        "/relaunch=1",
        whose,
    ]
    .map(Into::into)
    .into();
    let mut folder = OsString::from("/DIR=");
    folder.push(program_dir);
    args.push(folder);
    args
}

/// How the person ended the download before its end.
enum Stop {
    /// Cancel: what has arrived goes too.
    Cancel,
}

/// An update on its way. Dropped, the download stops, and what has arrived stays for the next time.
pub struct Job {
    pub progress: Arc<Progress>,
    stop: Option<oneshot::Sender<Stop>>,
    answer: Receiver<Result<Ready, Error>>,
}

/// Whether a list is signed by the release key.
type Signed = Arc<dyn Fn(&[u8], &[u8]) -> bool + Send + Sync>;

impl Job {
    /// Start it; `wake` is called when it has ended. A program without a release key asks no server
    /// for anything: the job ends with [`Error::NoKey`].
    pub fn start(wanted: Wanted, wake: impl FnOnce() + Send + 'static) -> Job {
        if !crate::has_release_key() {
            return Job::ended(Error::NoKey, wake);
        }
        Job::start_with(wanted, Net::new, Arc::new(crate::signed_by_mcl), wake)
    }

    fn ended(e: Error, wake: impl FnOnce()) -> Job {
        let (tell, answer) = channel();
        let _ = tell.send(Err(e));
        wake();
        Job {
            progress: Arc::default(),
            stop: None,
            answer,
        }
    }

    /// One that stands where it is and does nothing: for a screenshot of the window, and its tests.
    pub fn standing(got: u64, total: u64) -> Job {
        use std::sync::atomic::Ordering::Relaxed;
        let (tell, answer) = channel();
        // Never answered, nor closed, which would read as a failed update.
        std::mem::forget(tell);
        let progress = Arc::new(Progress::default());
        progress.got.store(got, Relaxed);
        progress.total.store(total, Relaxed);
        Job {
            progress,
            stop: None,
            answer,
        }
    }

    pub(crate) fn start_with(
        wanted: Wanted,
        net: impl FnOnce() -> Result<Net, Error> + Send + 'static,
        signed: Signed,
        wake: impl FnOnce() + Send + 'static,
    ) -> Job {
        let progress = Arc::new(Progress::default());
        let (stop, stopped) = oneshot::channel();
        let (tell, answer) = channel();
        let shown = progress.clone();
        let spawned = std::thread::Builder::new()
            .name("update".into())
            .spawn(move || {
                let done = net().and_then(|net| run(&wanted, &net, &*signed, &shown, stopped));
                match &done {
                    Ok(Some(_)) => tracing::info!("update: {} is ready", wanted.release.version),
                    Ok(None) => tracing::info!("update: stopped"),
                    Err(e) => tracing::warn!("update: {e}"),
                }
                // Stopped: nobody waits for an answer.
                if let Some(done) = done.transpose() {
                    let _ = tell.send(done);
                }
                wake();
            });
        if let Err(e) = spawned {
            tracing::warn!("update: no thread ({e})");
        }
        Job {
            progress,
            stop: Some(stop),
            answer,
        }
    }

    /// How it ended, once it has. A job that ended without an answer (its thread panicked, or was
    /// never there) failed.
    pub fn poll(&self) -> Option<Result<Ready, Error>> {
        match self.answer.try_recv() {
            Ok(done) => Some(done),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(Error::Io(std::io::Error::other(
                "the update ended without an answer",
            )))),
        }
    }

    /// The person cancelled it: it stops, and what has arrived is removed.
    pub fn cancel(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(Stop::Cancel);
        }
    }
}

/// The whole way, on this thread; `None` when it was stopped.
fn run(
    wanted: &Wanted,
    net: &Net,
    signed: &(dyn Fn(&[u8], &[u8]) -> bool + Sync),
    progress: &Progress,
    mut stopped: oneshot::Receiver<Stop>,
) -> Result<Option<Ready>, Error> {
    let release = &wanted.release;
    if !crate::check::offered(&release.version, &wanted.current) {
        return Err(Error::NotNewer(
            release.version.clone(),
            wanted.current.clone(),
        ));
    }
    let name = release
        .update_file(wanted.install)
        .ok_or_else(|| Error::Missing("signed file for this copy".into()))?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let fetched = runtime.block_on(first(
        &mut stopped,
        fetch_with(
            net,
            &release.assets,
            name,
            &wanted.updates,
            progress,
            signed,
        ),
    ));
    // The download's own file operations end before its files are touched again.
    drop(runtime);
    let file = match fetched {
        First::Done(file) => file?,
        First::Stopped(how) => {
            if matches!(how, Some(Stop::Cancel)) {
                crate::fetch::discard(&wanted.updates, name);
            }
            return Ok(None);
        }
    };
    progress
        .arrived
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let ready = if wanted.install == Install::Installer {
        Ready::Setup(file)
    } else {
        exchange::prepare(file.file(), &wanted.program_dir)?;
        Ready::Files
    };
    // Cancelled meanwhile, or the app is closing: an update nobody waits for isn't left there.
    match stopped.try_recv() {
        Err(oneshot::error::TryRecvError::Empty) => Ok(Some(ready)),
        how => {
            drop(ready);
            exchange::abandon(&wanted.program_dir);
            if how.is_ok() {
                crate::fetch::discard(&wanted.updates, name);
            }
            Ok(None)
        }
    }
}

enum First<T> {
    Done(T),
    /// Told to stop, or (`None`) left alone.
    Stopped(Option<Stop>),
}

/// `work`, unless `stopped` comes first: then `work` is dropped where it is.
async fn first<T>(
    stopped: &mut oneshot::Receiver<Stop>,
    work: impl Future<Output = T>,
) -> First<T> {
    let mut work = std::pin::pin!(work);
    std::future::poll_fn(|cx| {
        use std::task::Poll;
        if let Poll::Ready(how) = std::pin::Pin::new(&mut *stopped).poll(cx) {
            return Poll::Ready(First::Stopped(how.ok()));
        }
        work.as_mut().poll(cx).map(First::Done)
    })
    .await
}

#[cfg(test)]
mod tests;
