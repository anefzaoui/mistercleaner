//! What the engine knows of services and scheduled tasks: what it reads of one, which it never
//! changes, and when a cut left a start type half set.

use serde::{Deserialize, Serialize};

use crate::engine::Refusal;
use crate::model::{Change, StartType, State, fold};

/// A service as [`crate::System::service`] reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceInfo {
    pub start: StartType,
    /// It runs, or is on its way there (starting, going on after a pause); a paused one runs too.
    pub running: bool,
    /// Neither running nor stopped just now: starting, stopping, paused or on the way to or from it.
    pub between: bool,
    /// Running, it takes a request to stop.
    pub stoppable: bool,
    /// The running services that need this one: Windows doesn't stop it before them.
    pub needed_by: Vec<String>,
    /// Why nothing of it may be changed, if so.
    pub stays: Option<Stays>,
}

/// Why a service is never changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stays {
    /// Windows protects it: its launch protection, or its rules, refuse even an administrator.
    Protected,
    /// It is marked for deletion: it goes when Windows starts again, or when nobody has it open.
    Deleted,
    /// A driver: one that doesn't start can keep Windows from starting.
    Driver,
    /// One of a service that Windows makes anew at each sign-in, or the pattern it makes them from.
    PerUser,
}

/// A scheduled task, whole: what its removal keeps in the journal, and its undo registers again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskCopy {
    /// Its definition as Windows gives it (whether it is on is in it).
    pub xml: String,
    /// Its access rule (the DACL as SDDL).
    pub security: String,
}

/// A scheduled task as [`crate::System::task`] reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskInfo {
    pub enabled: bool,
    pub copy: TaskCopy,
    /// This process may write it.
    pub writable: bool,
    /// Registered again from its copy it would be the same: it runs under no stored password, and
    /// nothing starts it that only Windows itself can register.
    pub comes_back: bool,
}

/// The largest definition of a task its removal keeps: every one is in the journal, in memory too.
const MOST_XML: usize = 256 * 1024;

/// Services Windows can't start, sign in or be put right without. Their start type and state are
/// never changed: the undo needs a Windows that starts, somebody signed in (with a password, a PIN, a
/// card or a domain's account, typed), administrator rights, which come from `appinfo`, and the
/// service manager and the task scheduler themselves.
const CORE: [&str; 26] = [
    "appinfo",
    "brokerinfrastructure",
    "coremessagingregistrar",
    "cryptsvc",
    "dcomlaunch",
    "eventlog",
    "eventsystem",
    "gpsvc",
    "keyiso",
    "lsm",
    "netlogon",
    "ngcctnrsvc",
    "ngcsvc",
    "plugplay",
    "power",
    "profsvc",
    "rpceptmapper",
    "rpcss",
    "samss",
    "scardsvr",
    "schedule",
    "sens",
    "staterepository",
    "systemeventsbroker",
    "textinputmanagementservice",
    "usermanager",
];

/// Why nothing of this service may be changed.
pub(crate) fn stays(service: &str, info: &ServiceInfo) -> Option<Refusal> {
    if CORE.contains(&fold(service).as_str()) {
        return Some(Refusal::Protected);
    }
    info.stays.map(|why| match why {
        Stays::Protected => Refusal::Protected,
        Stays::Deleted => Refusal::BeingDeleted,
        Stays::Driver => Refusal::Driver,
        Stays::PerUser => Refusal::PerUser,
    })
}

/// Why a service can't be started or stopped now, or couldn't be put back after. `start` is its start
/// type when the turn of this change comes, `stopped` the services stopped before it.
pub(crate) fn no_run(
    info: &ServiceInfo,
    run: bool,
    start: StartType,
    stopped: &[String],
) -> Option<Refusal> {
    if info.between {
        return Some(Refusal::Between);
    }
    // A disabled one can't be started: not now, and not by the undo of its stop.
    if start == StartType::Disabled {
        return Some(Refusal::StartsNever);
    }
    if run {
        return None;
    }
    if !info.stoppable {
        return Some(Refusal::NotStoppable);
    }
    info.needed_by
        .iter()
        .any(|n| !stopped.contains(&fold(n)))
        .then_some(Refusal::NeededRunning)
}

/// Why a path isn't one task's: not from the root folder, or with a part that is empty, `.` or `..`.
pub(crate) fn task_path(task: &str) -> Option<Refusal> {
    let Some(rest) = task.strip_prefix('\\') else {
        return Some(Refusal::NotAbsolute);
    };
    if rest.contains(['/', ':']) {
        return Some(Refusal::NotAbsolute);
    }
    rest.split('\\')
        .any(|part| part.trim_end_matches(['.', ' ']).is_empty())
        .then_some(Refusal::DotPart)
}

/// Why a task isn't removed though it may be written.
pub(crate) fn no_removal(task: &str, info: &TaskInfo) -> Option<Refusal> {
    // Windows' own parts bring theirs with a registration no other program can make.
    if crate::model::key_within(&fold(task), r"\microsoft\windows") {
        return Some(Refusal::WindowsTask);
    }
    (!info.comes_back || info.copy.xml.len() > MOST_XML).then_some(Refusal::NoWayBack)
}

/// Whether two copies are of the same task. Windows writes a definition anew when it is registered:
/// the space between its elements, its first line and its own path in it say nothing.
fn same_task(a: &TaskCopy, b: &TaskCopy) -> bool {
    fn plain(xml: &str) -> String {
        let xml = xml.trim_start_matches('\u{feff}').trim_start();
        let body = match xml.strip_prefix("<?xml") {
            Some(rest) => rest.split_once("?>").map_or(rest, |(_, body)| body),
            None => xml,
        };
        let mut out = String::with_capacity(body.len());
        for (i, piece) in body.split('<').enumerate() {
            if i > 0 {
                out.push('<');
            }
            // Between two elements only: a text's own space is the task's.
            match piece.split_once('>') {
                Some((tag, text)) if text.trim().is_empty() => {
                    out.push_str(tag);
                    out.push('>');
                }
                _ => out.push_str(piece),
            }
        }
        if let (Some(from), Some(to)) = (out.find("<URI>"), out.find("</URI>"))
            && from < to
        {
            out.replace_range(from..to + "</URI>".len(), "");
        }
        out
    }
    a.security == b.security && plain(&a.xml) == plain(&b.xml)
}

/// Whether a target is in this state, as far as a change of it goes.
pub(crate) fn same(a: &State, b: &State) -> bool {
    match (a, b) {
        (State::WholeTask(Some(a)), State::WholeTask(Some(b))) => same_task(a, b),
        _ => a == b,
    }
}

/// Whether `now` is what a cut leaves in the middle of setting the start type `to`: Windows keeps
/// "automatic" and "delayed" apart, and the second is written after the first.
pub(crate) fn half_set(to: &State, now: &State) -> bool {
    *to == State::Service(Some(StartType::AutomaticDelayed))
        && *now == State::Service(Some(StartType::Automatic))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(xml: &str) -> TaskCopy {
        TaskCopy {
            xml: xml.to_owned(),
            security: "D:".to_owned(),
        }
    }

    #[test]
    fn a_definition_written_anew_is_the_same_task() {
        let a =
            copy("<?xml version=\"1.0\"?>\r\n<Task>\r\n  <A>x  y</A>\r\n  <URI>\\T</URI></Task>");
        assert!(same_task(&a, &copy("<Task><A>x  y</A></Task>")));
        // Its own texts count, and so do its rights.
        assert!(!same_task(&a, &copy("<Task><A>x y</A></Task>")));
        assert!(!same_task(&a, &copy("<Task><A>x  y</A><B/></Task>")));
        let other = TaskCopy {
            security: "D:P".to_owned(),
            ..a.clone()
        };
        assert!(!same_task(&a, &other));
    }

    #[test]
    fn only_a_tasks_full_path_is_taken() {
        for good in [r"\T", r"\Paper Boat\Up.date", r"\a\b\c"] {
            assert_eq!(task_path(good), None, "{good}");
        }
        for bad in ["T", r"a\b", "/a", r"\a/b", r"\C:\x", ""] {
            assert_eq!(task_path(bad), Some(Refusal::NotAbsolute), "{bad}");
        }
        for bad in [r"\", r"\\a", r"\a\", r"\a\..\b", r"\.\b", r"\a\. "] {
            assert_eq!(task_path(bad), Some(Refusal::DotPart), "{bad}");
        }
    }
}
