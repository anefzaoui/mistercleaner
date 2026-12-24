//! Mister Cleaner's own update (#17), as the app sees it: a newer release found (bottom_bar.rs), the
//! window that shows it (pages/update.rs), its download and check ([`mcl_update::Job`]), and what
//! happens as the app starts and ends around it ([`finish`]).
//!
//! **Nothing is downloaded or put in place yet**: [`crate::abilities::INSTALL_UPDATE`] is `false`,
//! and there is no release key ([`mcl_update::has_release_key`]). [`may_install`] asks both, each time
//! something would start. Until then the window only shows what is new, and the release's page.

pub mod finish;

use std::path::PathBuf;
use std::sync::atomic::Ordering::Relaxed;

use mcl_update::exchange::PROGRAM;
use mcl_update::job::{Job, Ready, Wanted};
use mcl_update::notes::Line;
use mcl_update::say::Said;
use mcl_update::{Install, Release};

/// How far the update in the window is.
pub enum Step {
    /// What is new, and "Update now".
    Offer,
    /// On its way.
    Loading(Job),
    /// It waits for "Restart and update".
    Ready(Ready),
    /// The setup was started, and the app closes once that is at work.
    Starting(finish::Setup),
    /// Handed over: the app closes.
    Closing,
    Failed(Said),
}

/// The open window.
pub struct Open {
    pub release: Release,
    pub notes: Vec<Line>,
    pub step: Step,
    /// Why this copy can't update itself, if it can't.
    pub cannot: Option<&'static str>,
    /// How far its words are scrolled.
    pub scroll: f32,
}

/// The update window and what is behind it.
#[derive(Default)]
pub struct Updater {
    pub open: Option<Open>,
}

/// What decides whether this copy can update itself.
#[derive(Clone, Copy)]
struct ThisCopy {
    may: Result<(), &'static str>,
    install: Install,
    /// The program has the name every release has it by.
    named: bool,
    /// It is the one running copy: its lock tells the helper when it has ended.
    only: bool,
    /// The release has a signed file for it.
    file: bool,
}

impl ThisCopy {
    /// Why it can't, in words for the window.
    fn cannot(self) -> Option<&'static str> {
        if self.install == Install::Source {
            return Some("This copy was built from source, so it doesn't update itself.");
        }
        if let Err(why) = self.may {
            return Some(why);
        }
        if !self.named {
            return Some(
                "The program's file has another name than mistercleaner.exe, so it can't be replaced.",
            );
        }
        if !self.only {
            return Some(
                "This copy can't make sure that it is the only one running, so it can't be replaced.",
            );
        }
        if !self.file {
            return Some("The release has no signed file for this copy.");
        }
        None
    }
}

const SWITCHED_OFF: &str =
    "Installing updates isn't switched on in this version yet. You can get it from its page.";
const NO_KEY: &str = "This copy has no key to check an update with, so it doesn't download one. You can get it from \
     its page.";

/// Whether an update may be downloaded and put in place at all; else why not. Asked where the
/// button is drawn, and again by everything that starts one of the two.
pub fn may_install() -> Result<(), &'static str> {
    may(
        crate::abilities::INSTALL_UPDATE,
        mcl_update::has_release_key(),
    )
}

fn may(switched_on: bool, key: bool) -> Result<(), &'static str> {
    match (switched_on, key) {
        (false, _) => Err(SWITCHED_OFF),
        (true, false) => Err(NO_KEY),
        (true, true) => Ok(()),
    }
}

/// The running program's folder and name.
fn program() -> Option<(PathBuf, bool)> {
    let exe = std::env::current_exe().ok()?;
    let named = exe.file_name()?.eq_ignore_ascii_case(PROGRAM);
    Some((exe.parent()?.to_owned(), named))
}

/// Whether this run has the lock of the one running copy, as the start found it.
static ONLY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

impl Updater {
    /// Show `release`; an update that is on its way stays.
    pub fn show(&mut self, release: Release) {
        if let Some(open) = &self.open
            && !matches!(open.step, Step::Offer | Step::Failed(_))
        {
            return;
        }
        let install = Install::detect();
        let cannot = ThisCopy {
            may: may_install(),
            install,
            named: program().is_some_and(|(_, named)| named),
            only: ONLY.get().is_some_and(|only| *only) && mcl_ipc::data_dir().is_some(),
            file: release.update_file(install).is_some(),
        }
        .cannot();
        self.show_as(release, cannot);
    }

    pub(crate) fn show_as(&mut self, release: Release, cannot: Option<&'static str>) {
        self.open = Some(Open {
            notes: mcl_update::notes::lines(&release.notes),
            release,
            step: Step::Offer,
            cannot,
            scroll: 0.0,
        });
    }

    /// Takes a job's end, or a started setup's word; whether the app is to close now.
    pub fn poll(&mut self) -> bool {
        use finish::SetupIs;
        let Some(open) = &mut self.open else {
            return false;
        };
        open.step = match std::mem::replace(&mut open.step, Step::Offer) {
            Step::Loading(job) => match job.poll() {
                None => Step::Loading(job),
                Some(Ok(ready)) => Step::Ready(ready),
                Some(Err(e)) => Step::Failed(mcl_update::say::said(&e)),
            },
            Step::Starting(mut setup) => match setup.look() {
                SetupIs::Waiting => Step::Starting(setup),
                SetupIs::AtWork => {
                    setup.keep();
                    open.step = Step::Closing;
                    return true;
                }
                SetupIs::Over => Step::Failed(Said {
                    what: "The setup ended before it began. Perhaps it wasn't given administrator rights, \
                           which it needs where Mister Cleaner is installed for everyone."
                        .to_owned(),
                    todo: "Nothing was changed. Try again, or get the new version from its page.",
                }),
            },
            step => step,
        };
        false
    }

    /// The window's button was pressed; whether the app is to close now.
    pub fn go_on(&mut self, ctx: &egui::Context) -> bool {
        let Some(open) = &mut self.open else {
            return false;
        };
        if open.cannot.is_some() {
            return false;
        }
        match std::mem::replace(&mut open.step, Step::Offer) {
            Step::Offer | Step::Failed(_) => {
                open.step = start(&open.release, ctx);
                false
            }
            Step::Ready(ready) => match finish::hand_over(ready) {
                Ok(finish::Handed::Close) => {
                    open.step = Step::Closing;
                    true
                }
                Ok(finish::Handed::Setup(setup)) => {
                    open.step = Step::Starting(setup);
                    false
                }
                Err(what) => {
                    open.step = Step::Failed(Said {
                        what,
                        todo: "Nothing was changed. Try again, or get the new version from its page.",
                    });
                    false
                }
            },
            step @ (Step::Loading(_) | Step::Starting(_) | Step::Closing) => {
                open.step = step;
                false
            }
        }
    }

    /// Cancel, Escape or the cross: a download stops and the window goes back to what is new; else
    /// the window closes, and an update that was ready is taken back. A setup that was started isn't
    /// ended: the window stays until it is at work or over.
    pub fn cancel(&mut self) {
        let Some(mut open) = self.open.take() else {
            return;
        };
        match std::mem::replace(&mut open.step, Step::Offer) {
            Step::Loading(job) => {
                job.cancel();
                self.open = Some(open);
            }
            step @ Step::Starting(_) => {
                open.step = step;
                self.open = Some(open);
            }
            Step::Ready(Ready::Files) => {
                if let Some((dir, _)) = program() {
                    mcl_update::exchange::abandon(&dir);
                }
            }
            Step::Offer | Step::Ready(Ready::Setup(_)) | Step::Closing | Step::Failed(_) => {}
        }
    }
}

/// Start downloading `release` for this copy.
fn start(release: &Release, ctx: &egui::Context) -> Step {
    let failed = |what: &str| {
        Step::Failed(Said {
            what: what.to_owned(),
            todo: "",
        })
    };
    if let Err(why) = may_install() {
        return failed(why);
    }
    let (Some((program_dir, _)), Some(data)) = (program(), mcl_ipc::data_dir()) else {
        return failed("Mister Cleaner has no folder to download the update into.");
    };
    let wanted = Wanted {
        release: release.clone(),
        install: Install::detect(),
        current: mcl_version::VERSION.to_owned(),
        updates: data.join(mcl_update::UPDATES_FOLDER),
        program_dir,
    };
    let ctx = ctx.clone();
    Step::Loading(Job::start(wanted, move || ctx.request_repaint()))
}

/// What the window says of a download: how much has arrived, and the bar's share of it once the
/// size is known.
pub fn progress(job: &Job) -> (String, Option<f32>) {
    let p = &job.progress;
    if p.arrived.load(Relaxed) {
        return (
            "Checking the download and getting it ready...".to_owned(),
            Some(1.0),
        );
    }
    let size = crate::pages::size_text;
    let (got, total) = (p.got.load(Relaxed), p.total.load(Relaxed));
    let text = match (got, total) {
        (0, 0) => "Connecting...".to_owned(),
        (got, 0) => format!("Downloading: {}", size(got)),
        (got, total) => format!("Downloading: {} of {}", size(got), size(total)),
    };
    (text, p.fraction())
}

/// As the app starts, by the copy that holds the lock (`only`): what an earlier update left is
/// finished or undone. What to say of it, and whether this is a new version that has to confirm
/// that it starts ([`confirm`]).
pub fn at_start(only: bool, args: &[String]) -> (Option<String>, bool) {
    let _ = ONLY.set(only);
    let told = finish::told(args);
    if !only || may_install().is_err() {
        return (None, false);
    }
    let Some((dir, _)) = program() else {
        return (None, false);
    };
    let settled = mcl_update::exchange::settle(&dir);
    if let Some(data) = mcl_ipc::data_dir() {
        let updates = data.join(mcl_update::UPDATES_FOLDER);
        mcl_update::fetch::tidy(&updates, mcl_version::VERSION);
    }
    said_at_start(settled, told)
}

fn said_at_start(
    settled: mcl_update::exchange::Settled,
    told: Option<finish::Why>,
) -> (Option<String>, bool) {
    use mcl_update::exchange::Settled;
    let version = mcl_version::VERSION;
    let undone = |why: &str| {
        format!("The update was undone, and this is version {version} as before. {why}")
    };
    match (settled, told) {
        (Settled::Confirm, _) => (
            Some(format!("Mister Cleaner is updated to version {version}.")),
            true,
        ),
        (_, Some(why)) => (Some(undone(why.words())), false),
        (Settled::Undone, None) => (Some(undone("It was cut short.")), false),
        (Settled::Later, None) => (
            Some(
                "Files of an earlier update are still in use. Mister Cleaner puts them in order at its \
                 next start."
                    .to_owned(),
            ),
            false,
        ),
        (Settled::NeverBegan, None) => (
            Some(format!(
                "An update that was ready wasn't put in place, and this is version {version} as before. \
                 \"Check for updates\" gets it again."
            )),
            false,
        ),
        (Settled::Nothing, None) => (None, false),
    }
}

/// The new version's window is there: the old version's files go.
pub fn confirm() {
    if may_install().is_err() {
        return;
    }
    let Some((dir, _)) = program() else { return };
    let spawned = std::thread::Builder::new()
        .name("update: confirm".into())
        .spawn(move || {
            if !mcl_update::exchange::confirm(&dir) {
                tracing::warn!("update: the old version's files stay until the next start");
            }
        });
    if let Err(e) = spawned {
        tracing::warn!("update: no thread to confirm it ({e})");
    }
}

#[cfg(test)]
mod tests;
