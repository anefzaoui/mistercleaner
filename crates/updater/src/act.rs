//! Updating some programs, one after the other. One that fails doesn't stop the others, and a
//! result is what was found afterwards, not only what winget said.
//!
//! An update can't be undone: an installer may change anything, and most programs can't go back
//! to an older version. [`Plan::question`] says so. The app keeps this switched off
//! (`abilities.rs`).

use crate::list::{Update, code, known};

/// An update the person asked for, as the page showed it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub id: String,
    pub name: String,
    /// The installed version shown; none: not known.
    pub from: Option<String>,
    /// The version to install: this one, not whatever is newest by then.
    pub to: String,
}

/// What is about to be done.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub wanted: Vec<Wanted>,
}

impl Plan {
    /// The updates of `rows` that can be made, each program once.
    pub fn new<'a>(rows: impl IntoIterator<Item = &'a Update>) -> Plan {
        let mut wanted: Vec<Wanted> = Vec::new();
        for u in rows {
            if u.can() && !wanted.iter().any(|w| w.id == u.program.id) {
                wanted.push(Wanted {
                    id: u.program.id.clone(),
                    name: u.program.name.clone(),
                    from: known(u.program.installed.as_deref()).map(str::to_owned),
                    to: u.new.clone(),
                });
            }
        }
        Plan { wanted }
    }

    /// The question before it: its title, what it says, and the button that does it.
    pub fn question(&self) -> (String, Vec<String>, String) {
        let (title, button) = match &self.wanted[..] {
            [one] => (format!("Update {}?", one.name), "Update".to_owned()),
            all => (
                format!("Update {} programs?", all.len()),
                format!("Update {} programs", all.len()),
            ),
        };
        let mut says: Vec<String> = self.wanted.iter().map(Wanted::line).collect();
        says.push(
            "An update can't be undone: most programs can't go back to an older version.".into(),
        );
        says.push(
            "winget downloads each program's own installer and runs it. An installer may close the \
             program, ask for administrator rights, or need a restart; winget can't tell which \
             ones do."
                .into(),
        );
        says.push("winget may install other programs too, when an update needs them.".into());
        if self.wanted.len() > 1 {
            says.push(
                "They go one after the other. When one fails, the others still go on. Stop works \
                 between two programs, never in the middle of one."
                    .into(),
            );
        }
        (title, says, button)
    }
}

impl Wanted {
    fn line(&self) -> String {
        match &self.from {
            Some(from) => format!("{}: {from} to {}", self.name, self.to),
            None => format!("{}: a version not known to {}", self.name, self.to),
        }
    }
}

/// What is installed of a program right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Installed {
    /// Its version, as winget gives it.
    At(Option<String>),
    Gone,
    /// More than one goes by this id: which one was meant can't be told.
    Several,
}

/// How winget says an update went (`InstallResultStatus`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    BlockedByPolicy,
    CatalogError,
    InternalError,
    InvalidOptions,
    DownloadError,
    InstallError,
    ManifestError,
    NoInstaller,
    NoUpdate,
    /// The program has terms, and nobody accepted them.
    Terms,
    /// One this version doesn't know.
    Other(i32),
}

impl Status {
    pub fn of(n: i32) -> Status {
        match n {
            0 => Status::Ok,
            1 => Status::BlockedByPolicy,
            2 => Status::CatalogError,
            3 => Status::InternalError,
            4 => Status::InvalidOptions,
            5 => Status::DownloadError,
            6 => Status::InstallError,
            7 => Status::ManifestError,
            8 => Status::NoInstaller,
            9 => Status::NoUpdate,
            10 => Status::Terms,
            n => Status::Other(n),
        }
    }
}

/// winget's answer to one update.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Answer {
    pub status: Status,
    /// winget's error code; 0: none.
    pub code: i32,
    /// The installer's own; 0: none.
    pub installer: u32,
    /// winget's word on a restart. It doesn't fill it in yet (its source says so), so the codes
    /// are read as well.
    pub restart: bool,
}

/// Why there is no answer to an update. A number is winget's or Windows' error code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoAnswer {
    /// Updating is switched off in this version: winget wasn't asked.
    Off,
    /// It failed before winget was told to install anything.
    Before(i32),
    /// It broke off after that.
    During(i32),
}

/// winget, as the updates need it. An `Err` of `installed` is an error code: it couldn't be asked.
pub trait Winget {
    fn installed(&self, id: &str) -> Result<Installed, i32>;
    /// Installs version `to` of `wanted`, and comes back when that is over.
    fn update(&self, wanted: &Wanted) -> Result<Answer, NoAnswer>;
}

/// What became of one update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The new version is there.
    Updated,
    /// winget is done, and another version than the one asked for is there now.
    UpdatedTo(Option<String>),
    /// winget is done, but the version is still the old one.
    StillOld,
    /// winget is done; what is installed now couldn't be read.
    NotChecked,
    /// The installer is done but for a restart.
    AfterRestart,
    /// It can't be installed before a restart.
    RestartFirst,
    /// Left alone: the installed version is no longer the one shown.
    Changed(Option<String>),
    /// Left alone: it isn't installed any more.
    Gone,
    /// Left alone: more than one program goes by its id.
    Several,
    /// Left alone: what is installed couldn't be read.
    NotRead(i32),
    Failed(Answer),
    /// winget couldn't be told to update it: nothing was installed.
    NotAsked(i32),
    /// winget broke off: whether anything was installed isn't known.
    Unclear(i32),
    /// Not begun: the person stopped, Windows is restarting, or updating is switched off.
    NotStarted,
}

/// One update, over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    pub wanted: Wanted,
    pub outcome: Outcome,
    /// It needs a restart.
    pub restart: bool,
}

/// winget's codes for a restart (its `AppInstallerErrors.h`), and Windows Installer's.
const RESTART_TO_FINISH: u32 = 0x8A15_0109;
const RESTART_FIRST: u32 = 0x8A15_010A;
const RESTARTING: u32 = 0x8A15_010B;
const MSI_RESTARTING: u32 = 1641;
const MSI_RESTART: u32 = 3010;

impl Answer {
    fn wants_restart(&self) -> bool {
        self.code as u32 == RESTART_TO_FINISH || self.installer == MSI_RESTART || self.restarting()
    }

    /// The installer has begun to restart Windows.
    fn restarting(&self) -> bool {
        self.code as u32 == RESTARTING || self.installer == MSI_RESTARTING
    }

    fn first(&self) -> bool {
        self.code as u32 == RESTART_FIRST
    }
}

/// Makes the updates of `plan` in order. `go_on` is asked before each: `false` leaves the rest.
/// `tell` hears of each one as it starts (its number) and when it is over.
pub fn run(
    plan: &Plan,
    winget: &dyn Winget,
    go_on: &dyn Fn() -> bool,
    tell: &mut dyn FnMut(usize, Option<&Done>),
) -> Vec<Done> {
    let mut all = Vec::new();
    let mut leave = false;
    for (n, wanted) in plan.wanted.iter().enumerate() {
        leave = leave || !go_on();
        let (outcome, restart) = if leave {
            (Outcome::NotStarted, false)
        } else {
            tell(n, None);
            let (outcome, answer) = one(wanted, winget);
            // Nothing new is begun while Windows shuts down.
            leave = answer.is_some_and(|a| a.restarting());
            let restart = answer.is_some_and(|a| a.restart || a.wants_restart() || a.first());
            (outcome, restart)
        };
        let done = Done {
            wanted: wanted.clone(),
            outcome,
            restart,
        };
        tell(n, Some(&done));
        all.push(done);
    }
    all
}

/// One update: read, made, read again.
fn one(wanted: &Wanted, winget: &dyn Winget) -> (Outcome, Option<Answer>) {
    match winget.installed(&wanted.id) {
        Err(n) => return (Outcome::NotRead(n), None),
        Ok(Installed::Gone) => return (Outcome::Gone, None),
        Ok(Installed::Several) => return (Outcome::Several, None),
        Ok(Installed::At(now)) => {
            let now = known(now.as_deref());
            if now != wanted.from.as_deref() {
                return (Outcome::Changed(now.map(str::to_owned)), None);
            }
        }
    }
    let answer = match winget.update(wanted) {
        Ok(answer) => answer,
        Err(NoAnswer::Off) => return (Outcome::NotStarted, None),
        Err(NoAnswer::Before(n)) => return (Outcome::NotAsked(n), None),
        Err(NoAnswer::During(n)) => return (Outcome::Unclear(n), None),
    };
    let outcome = if answer.first() {
        Outcome::RestartFirst
    } else if answer.status != Status::Ok && !answer.wants_restart() {
        Outcome::Failed(answer)
    } else {
        after(wanted, winget.installed(&wanted.id), &answer)
    };
    (outcome, Some(answer))
}

/// What is installed after winget was done.
fn after(wanted: &Wanted, now: Result<Installed, i32>, answer: &Answer) -> Outcome {
    let Ok(Installed::At(now)) = now else {
        return if answer.wants_restart() {
            Outcome::AfterRestart
        } else {
            Outcome::NotChecked
        };
    };
    match known(now.as_deref()) {
        Some(now) if now == wanted.to => Outcome::Updated,
        // Before the restart the old one may still be what Windows tells.
        _ if answer.wants_restart() => Outcome::AfterRestart,
        // It didn't tell its version before, and doesn't now.
        None if wanted.from.is_none() => Outcome::NotChecked,
        now if now == wanted.from.as_deref() => Outcome::StillOld,
        now => Outcome::UpdatedTo(now.map(str::to_owned)),
    }
}

impl Outcome {
    /// Whether the program was updated, as far as that was seen.
    pub fn good(&self) -> bool {
        matches!(
            self,
            Outcome::Updated | Outcome::UpdatedTo(Some(_)) | Outcome::AfterRestart
        )
    }
}

/// A version as a sentence has it.
fn version(v: Option<&str>) -> String {
    v.map_or("one that isn't known".into(), |v| format!("version {v}"))
}

impl Done {
    /// The result in a sentence, for its row.
    pub fn words(&self) -> String {
        let old = version(self.wanted.from.as_deref());
        let new = &self.wanted.to;
        let mut s = match &self.outcome {
            Outcome::Updated => format!("Updated to {new}"),
            Outcome::UpdatedTo(now) => format!(
                "winget is done, but installed is now {}, not {new}",
                version(now.as_deref())
            ),
            Outcome::StillOld => format!("winget says it is done, but installed is still {old}"),
            Outcome::NotChecked => {
                "winget says it is done; the installed version couldn't be checked".into()
            }
            Outcome::AfterRestart => return format!("{new} is installed once Windows restarts"),
            Outcome::RestartFirst => {
                return "Not updated: Windows has to restart first. Then try again".into();
            }
            Outcome::Changed(now) => format!(
                "Left alone: installed is now {}, not {old}",
                version(now.as_deref())
            ),
            Outcome::Gone => "Left alone: it isn't installed any more".into(),
            Outcome::Several => {
                "Left alone: it is installed more than once, and which one was meant can't be told"
                    .into()
            }
            Outcome::NotRead(n) => format!(
                "Left alone: the installed version couldn't be read ({})",
                code(*n)
            ),
            Outcome::Failed(a) => format!("Not updated: {}", a.why()),
            Outcome::NotAsked(n) => format!(
                "Not updated: winget couldn't be asked ({}). Nothing was installed",
                code(*n)
            ),
            Outcome::Unclear(n) => format!(
                "winget broke off ({}). Whether anything was installed isn't known",
                code(*n)
            ),
            Outcome::NotStarted => "Not started".into(),
        };
        if self.restart {
            s += ". Windows needs a restart";
        }
        s
    }
}

impl Answer {
    /// Why it failed, with the numbers there are.
    fn why(&self) -> String {
        let why = match (self.code as u32, self.status) {
            (0x8A15_010C, _) => "it was cancelled in the installer",
            (0x8A15_0101 | 0x8A15_0103 | 0x8A15_0111, _) => {
                "the program is in use. Close it, then try again"
            }
            (0x8A15_0105, _) => "the disk is full",
            (0x8A15_0107, _) => "the installer needs an internet connection",
            (0x8A15_0011, _) => {
                "the downloaded installer isn't the one winget's source names, so it wasn't run"
            }
            (0x8A15_0068, _) => "it is pinned in winget",
            (_, Status::BlockedByPolicy) => "a policy of this PC doesn't allow it",
            (_, Status::CatalogError) => "winget couldn't use its source",
            (_, Status::DownloadError) => "the download failed",
            (_, Status::InstallError) => "the program's installer failed",
            (_, Status::ManifestError) => "winget's entry for it is damaged",
            (_, Status::NoInstaller) => "winget has no installer that fits this PC",
            (_, Status::NoUpdate) => "winget has no update that fits what is installed",
            (_, Status::Terms) => {
                "it has terms to accept first. In a command prompt, winget upgrade shows them"
            }
            (_, Status::Ok | Status::InternalError | Status::InvalidOptions | Status::Other(_)) => {
                "winget failed"
            }
        };
        let mut numbers = Vec::new();
        if self.code != 0 {
            numbers.push(format!("winget's error {}", code(self.code)));
        }
        if self.installer != 0 {
            numbers.push(format!("the installer's {}", self.installer));
        }
        if numbers.is_empty() {
            why.to_owned()
        } else {
            format!("{why} ({})", numbers.join(", "))
        }
    }
}

/// All of it in a line: "2 updated, 1 not updated, 1 not started. Windows needs a restart."
pub fn summary(all: &[Done]) -> String {
    let count = |f: &dyn Fn(&Outcome) -> bool| all.iter().filter(|d| f(&d.outcome)).count();
    let good = count(&Outcome::good);
    let idle = count(&|o| *o == Outcome::NotStarted);
    let unclear = count(&|o| {
        matches!(
            o,
            Outcome::NotChecked | Outcome::Unclear(_) | Outcome::UpdatedTo(None)
        )
    });
    let bad = all.len() - good - idle - unclear;
    let mut parts = vec![format!("{good} updated")];
    for (n, what) in [
        (bad, "not updated"),
        (unclear, "not certain"),
        (idle, "not started"),
    ] {
        if n > 0 {
            parts.push(format!("{n} {what}"));
        }
    }
    let restart = if all.iter().any(|d| d.restart) {
        " Windows needs a restart."
    } else {
        ""
    };
    format!("{}.{restart}", parts.join(", "))
}

#[cfg(test)]
mod tests;
