//! What Debloat > AI features knows of this Windows, read on a thread of its own once per visit.
//! Only reads.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use mcl_debloat::ai::{Facts as Ai, Optional, Policy, Service, Set};
use mcl_sysinfo::summary::Got;

use crate::pages::debloat::programs::look::{build, number, updated_copilot};
use crate::pages::sysinfo::{Once, Slot};
use crate::tools::{Data, Hive, Pc, Value};

/// How long the reading may take before the page says Windows didn't answer.
const LIMIT: Duration = Duration::from_secs(60);

/// Where the page's facts come from: this PC, or made-up ones.
pub type Source = fn() -> Ai;

fn source() -> Source {
    if let Some(demo) = super::demo::source() {
        return demo;
    }
    // A test never reads the PC it runs on: it gives its own source.
    #[cfg(all(windows, not(test)))]
    {
        || {
            use crate::win32::desktop_apps::{neural_processor, packages, recall};
            let pc = crate::win32::programs::ThisPc;
            facts(&pc, packages(), recall, neural_processor())
        }
    }
    #[cfg(any(not(windows), test))]
    {
        Ai::default
    }
}

/// The first Windows with Recall: an older one isn't asked for it.
const RECALL: u32 = 26100;

/// The facts, from the registry of `pc` and what only Windows' own calls tell.
pub fn facts(
    pc: &dyn Pc,
    packages: Option<Vec<(String, [u16; 4])>>,
    recall: impl FnOnce() -> Optional,
    npu: Option<bool>,
) -> Ai {
    let build = build(pc);
    Ai {
        build,
        packages,
        updated_copilot: updated_copilot(pc),
        recall: if (1..RECALL).contains(&build) {
            Optional::Missing
        } else {
            recall()
        },
        policies: policies(pc),
        npu,
        service: service(pc),
    }
}

/// Each policy as the PC has it, and as the account has it where it can.
fn policies(pc: &dyn Pc) -> Vec<(Policy, Set)> {
    let mut read: HashMap<(Hive, &str), Result<Vec<Value>, String>> = HashMap::new();
    let mut out = Vec::new();
    for policy in Policy::ALL {
        let (key, value, account) = policy.place();
        for hive in [Hive::Machine, Hive::Account] {
            if hive == Hive::Account && !account {
                continue;
            }
            let values = read.entry((hive, key)).or_insert_with(|| {
                pc.values(hive, key)
                    .inspect_err(|why| tracing::warn!("Debloat: {key} couldn't be read: {why}"))
            });
            out.push((policy, set(values, value)));
        }
    }
    out
}

fn set(values: &Result<Vec<Value>, String>, name: &str) -> Set {
    let Ok(values) = values else {
        return Set::Unread;
    };
    match values.iter().find(|v| v.name.eq_ignore_ascii_case(name)) {
        None => Set::Not,
        Some(Value {
            data: Data::Number(n),
            ..
        }) => Set::To(*n),
        // Something that isn't the number it has to be.
        Some(_) => Set::Unread,
    }
}

/// Windows' AI service: whether there is one, and how it starts.
fn service(pc: &dyn Pc) -> Service {
    let key = r"SYSTEM\CurrentControlSet\Services\WSAIFabricSvc";
    match pc.values(Hive::Machine, key) {
        Ok(values) if values.is_empty() => Service::None,
        Ok(values) => number(&values, "Start").map_or(Service::Unread, Service::Start),
        Err(why) => {
            tracing::warn!("Debloat: the AI service couldn't be read: {why}");
            Service::Unread
        }
    }
}

/// The facts as the page takes them.
#[derive(Clone)]
pub enum Now {
    Reading,
    Read(Arc<Ai>),
    TimedOut,
    /// The reader broke; the log says why.
    Failed,
}

/// The page's facts.
pub struct Facts {
    source: Source,
    read: Once<Ai>,
    /// The window's frame the page was last in: a later one without it means the page was left,
    /// and the next time is a new visit.
    drawn: Option<u64>,
}

impl Default for Facts {
    fn default() -> Self {
        Facts::from(source())
    }
}

impl Facts {
    pub fn from(source: Source) -> Facts {
        Facts {
            source,
            read: Once::default(),
            drawn: None,
        }
    }

    /// The page is drawn now: reads what isn't read yet on this visit, and says what is.
    pub fn now(&mut self, ctx: &egui::Context) -> Now {
        let frame = ctx.cumulative_pass_nr();
        if self.drawn.is_some_and(|last| frame > last + 1) {
            self.read.forget(LIMIT);
        }
        self.drawn = Some(frame);
        self.read.start(ctx, "AI features", self.source);
        let slot = self.read.now();
        match (slot.got(LIMIT), &slot) {
            (Got::Reading, _) => {
                // The limit passes without anything else to wake the window.
                ctx.request_repaint_after(Duration::from_secs(1));
                Now::Reading
            }
            (Got::TimedOut, _) => Now::TimedOut,
            (Got::Read(_), Slot::Read(all)) => Now::Read(all.clone()),
            _ => Now::Failed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::fake::FakePc;
    use mcl_debloat::ai::State;

    const NT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
    const AI: &str = r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI";

    fn windows_11() -> FakePc {
        FakePc::new().text(Hive::Machine, NT, "CurrentBuildNumber", "26100")
    }

    fn state(pc: &FakePc, id: &str) -> State {
        let all = facts(pc, Some(Vec::new()), || Optional::On, Some(true));
        let row = all.features().into_iter().find(|f| f.id == id);
        row.unwrap().state
    }

    #[test]
    fn each_policy_is_read_where_it_is() {
        assert_eq!(state(&windows_11(), "ai.recall"), State::DependsOnPc);
        for (hive, value, n, id) in [
            (Hive::Machine, "AllowRecallEnablement", 0, "ai.recall"),
            (Hive::Account, "DisableAIDataAnalysis", 1, "ai.recall"),
            (Hive::Account, "DisableClickToDo", 1, "ai.click-to-do"),
            (
                Hive::Machine,
                "DisableSettingsAgent",
                1,
                "ai.settings-agent",
            ),
        ] {
            let pc = windows_11().value(hive, AI, value, Data::Number(n));
            assert_eq!(state(&pc, id), State::ByPolicy, "{value}");
        }
        // Only the PC has this one: an account's own means nothing.
        let pc = windows_11().value(Hive::Account, AI, "AllowRecallEnablement", Data::Number(0));
        assert_eq!(state(&pc, "ai.recall"), State::DependsOnPc);
    }

    #[test]
    fn what_cant_be_read_is_not_known() {
        let pc = windows_11().refuse(Hive::Machine, AI);
        assert_eq!(state(&pc, "ai.recall"), State::NotKnown);
        let pc = windows_11().text(Hive::Machine, AI, "DisableClickToDo", "1");
        assert_eq!(state(&pc, "ai.click-to-do"), State::NotKnown);
    }

    #[test]
    fn the_service_is_told_by_its_start() {
        let key = r"SYSTEM\CurrentControlSet\Services\WSAIFabricSvc";
        assert_eq!(state(&windows_11(), "ai.service"), State::NotInWindows);
        for (start, expected) in [(3, State::Available), (4, State::Off)] {
            let pc = windows_11().value(Hive::Machine, key, "Start", Data::Number(start));
            assert_eq!(state(&pc, "ai.service"), expected);
        }
    }

    #[test]
    fn an_older_windows_isnt_asked_for_recall() {
        let pc = FakePc::new().text(Hive::Machine, NT, "CurrentBuildNumber", "19045");
        let all = facts(&pc, None, || panic!("asked"), Some(false));
        assert_eq!(all.recall, Optional::Missing);
    }
}
