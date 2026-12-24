//! The AI features of this Windows for Debloat > AI features (#31): what it has, whether it is on
//! and what decides it. It only shows them; the switches join by each row's fixed name
//! ([`Feature::id`]).
//!
//! The rules follow Microsoft's documentation of each policy. A policy that is set is told before
//! anything else; what couldn't be read is "not known", never "off".

/// Windows 11 22H2: the first with AI in Notepad and in Paint.
const WINDOWS_11_22H2: u32 = 22621;
/// Windows 11 24H2: the first with Recall and Click to Do.
const WINDOWS_11_24H2: u32 = 26100;

/// A policy the page reads: a number in the registry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Policy {
    /// `AllowRecallEnablement`: 0, Recall isn't available.
    AllowRecall,
    /// `DisableAIDataAnalysis`: 1, Recall saves no snapshots.
    NoSnapshots,
    /// `DisableClickToDo`: 1, off.
    NoClickToDo,
    /// `DisableSettingsAgent`: 1, off.
    NoSettingsAgent,
    /// Paint's `DisableCocreator`, `DisableGenerativeFill`, `DisableImageCreator`: 1, off.
    NoCocreator,
    NoGenerativeFill,
    NoImageCreator,
    /// Notepad's `DisableAIFeatures`: 1, off.
    NoNotepadAi,
}

impl Policy {
    pub const ALL: [Policy; 8] = [
        Policy::AllowRecall,
        Policy::NoSnapshots,
        Policy::NoClickToDo,
        Policy::NoSettingsAgent,
        Policy::NoCocreator,
        Policy::NoGenerativeFill,
        Policy::NoImageCreator,
        Policy::NoNotepadAi,
    ];

    /// Its key, its value, and whether an account can have its own.
    pub fn place(self) -> (&'static str, &'static str, bool) {
        const WINDOWS: &str = r"SOFTWARE\Policies\Microsoft\Windows\WindowsAI";
        const PAINT: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Paint";
        match self {
            Policy::AllowRecall => (WINDOWS, "AllowRecallEnablement", false),
            Policy::NoSnapshots => (WINDOWS, "DisableAIDataAnalysis", true),
            Policy::NoClickToDo => (WINDOWS, "DisableClickToDo", true),
            Policy::NoSettingsAgent => (WINDOWS, "DisableSettingsAgent", false),
            Policy::NoCocreator => (PAINT, "DisableCocreator", false),
            Policy::NoGenerativeFill => (PAINT, "DisableGenerativeFill", false),
            Policy::NoImageCreator => (PAINT, "DisableImageCreator", false),
            Policy::NoNotepadAi => (
                r"SOFTWARE\Policies\WindowsNotepad",
                "DisableAIFeatures",
                false,
            ),
        }
    }

    /// The number that turns the feature off.
    fn off(self) -> u32 {
        match self {
            Policy::AllowRecall => 0,
            _ => 1,
        }
    }
}

/// How a policy stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Set {
    /// Not set: Windows' own way.
    Not,
    To(u32),
    Unread,
}

/// The Windows AI service.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Service {
    /// This Windows has none.
    None,
    /// Its start type: 4 is disabled.
    Start(u32),
    #[default]
    Unread,
}

/// Windows' optional feature `Recall`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Optional {
    On,
    Off,
    /// Its files are gone from the PC.
    Removed,
    /// Windows lists no such feature.
    Missing,
    #[default]
    Unread,
}

/// What was read of the PC.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// Windows' build number; 0: not known.
    pub build: u32,
    /// The account's Store packages by name (`Microsoft.Copilot`), with their versions; none:
    /// couldn't be read. A Windows without a Store has an empty list.
    pub packages: Option<Vec<(String, [u16; 4])>>,
    /// Edge's updater has put Copilot on the PC, which leaves no Store package; none: not known.
    pub updated_copilot: Option<bool>,
    pub recall: Optional,
    /// Those that were asked for: twice where the PC and the account can each have one. One that
    /// is missing here counts as not read.
    pub policies: Vec<(Policy, Set)>,
    /// Windows lists a neural processor.
    pub npu: Option<bool>,
    pub service: Service,
}

/// Where a feature is on the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Copilot,
    Recall,
    Windows,
    Apps,
}

impl Group {
    pub const ALL: [Group; 4] = [Group::Copilot, Group::Recall, Group::Windows, Group::Apps];

    pub fn label(self) -> &'static str {
        match self {
            Group::Copilot => "Copilot",
            Group::Recall => "Recall and Click to Do",
            Group::Windows => "AI parts of Windows",
            Group::Apps => "AI inside apps",
        }
    }
}

/// How a feature stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Installed,
    /// It is there and nothing Mister Cleaner reads turns it off. Its own switch isn't read.
    Available,
    /// It needs a Copilot+ PC. There is a neural processor; whether it is fast enough isn't known.
    DependsOnPc,
    Off,
    ByPolicy,
    NotInstalled,
    /// Needs a neural processor, and Windows lists none.
    NeedsPc,
    NotInWindows,
    NotKnown,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            State::Installed => "Installed",
            State::Available => "Available",
            State::DependsOnPc => "Depends on the PC",
            State::Off => "Off",
            State::ByPolicy => "Off by policy",
            State::NotInstalled => "Not installed",
            State::NeedsPc => "Needs a Copilot+ PC",
            State::NotInWindows => "Not in this Windows",
            State::NotKnown => "Not known",
        }
    }
}

/// A row of the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Feature {
    /// Its fixed name, by which a switch joins its row (`ai.recall`).
    pub id: &'static str,
    pub name: &'static str,
    pub group: Group,
    pub state: State,
    /// What decides its state.
    pub by: &'static str,
    /// What it is.
    pub what: &'static str,
    /// The Store package its icon comes from.
    pub package: Option<&'static str>,
}

const COPILOT: &str = "Microsoft.Copilot";
const COPILOT_365: &str = "Microsoft.MicrosoftOfficeHub";
const PAINT: &str = "Microsoft.Paint";
const NOTEPAD: &str = "Microsoft.WindowsNotepad";
/// The first Notepad whose AI features the policy knows.
const NOTEPAD_AI: [u16; 4] = [11, 2503, 16, 0];

const STORE: &str = "The account's Store apps";
const UPDATER: &str = "Microsoft Edge's updater";
const POLICY: &str = "A policy";
const VERSION: &str = "Windows' version";
const HARDWARE: &str = "The PC's processors";
const OPTIONAL: &str = "Windows' optional features";
const SERVICES: &str = "Windows' services";

impl Facts {
    fn policy(&self, of: Policy) -> Set {
        let own = self.policies.iter().filter(|(p, _)| *p == of);
        // The one that turns it off counts first, then what couldn't be read.
        let rank = |s: Set| match s {
            Set::To(n) if n == of.off() => 3,
            Set::Unread => 2,
            Set::To(_) => 1,
            Set::Not => 0,
        };
        own.map(|(_, s)| *s)
            .max_by_key(|s| rank(*s))
            .unwrap_or(Set::Unread)
    }

    /// The answer the policies give, before anything else is asked: off when one says so, not
    /// known when one couldn't be read.
    fn by_policy(&self, of: &[Policy]) -> Option<(State, &'static str)> {
        let set: Vec<(Policy, Set)> = of.iter().map(|p| (*p, self.policy(*p))).collect();
        if set.iter().any(|(p, s)| *s == Set::To(p.off())) {
            return Some((State::ByPolicy, POLICY));
        }
        let unread = set.iter().any(|(_, s)| *s == Set::Unread);
        unread.then_some((State::NotKnown, POLICY))
    }

    /// The version of a package; `Err`: the list couldn't be read.
    fn package(&self, name: &str) -> Result<Option<[u16; 4]>, ()> {
        let all = self.packages.as_ref().ok_or(())?;
        let mut own = all.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name));
        Ok(own.next().map(|(_, v)| *v))
    }

    fn app(&self, name: &str) -> (State, &'static str) {
        let state = match self.package(name) {
            Ok(Some(_)) => State::Installed,
            Ok(None) => State::NotInstalled,
            Err(()) => State::NotKnown,
        };
        (state, STORE)
    }

    /// Copilot is a Store app, or a program that Edge's updater installed.
    fn copilot(&self) -> (State, &'static str) {
        match (self.app(COPILOT), self.updated_copilot) {
            (store @ (State::Installed, _), _) => store,
            (_, Some(true)) => (State::Installed, UPDATER),
            (_, None) => (State::NotKnown, UPDATER),
            (store, Some(false)) => store,
        }
    }

    /// The answer Windows' version gives, for a feature that came with the build `first`.
    fn by_version(&self, first: u32) -> Option<(State, &'static str)> {
        match self.build {
            0 => Some((State::NotKnown, VERSION)),
            b if b < first => Some((State::NotInWindows, VERSION)),
            _ => None,
        }
    }

    /// The answer the hardware gives, for a feature of Copilot+ PCs.
    fn by_hardware(&self) -> (State, &'static str) {
        let state = match self.npu {
            Some(true) => State::DependsOnPc,
            Some(false) => State::NeedsPc,
            None => State::NotKnown,
        };
        (state, HARDWARE)
    }

    fn recall(&self) -> (State, &'static str) {
        if let Some(said) = self.by_version(WINDOWS_11_24H2) {
            return said;
        }
        if let Some(said) = self.by_policy(&[Policy::AllowRecall, Policy::NoSnapshots]) {
            return said;
        }
        let state = match self.recall {
            Optional::On => {
                return self.by_hardware();
            }
            Optional::Off => State::Off,
            // Windows doesn't list it on a PC that can't have it.
            Optional::Missing if self.npu == Some(false) => return (State::NeedsPc, HARDWARE),
            Optional::Removed | Optional::Missing => State::NotInstalled,
            Optional::Unread => State::NotKnown,
        };
        (state, OPTIONAL)
    }

    /// A feature of Copilot+ PCs that came with the build `first`, and the policy that turns it off.
    fn copilot_pc(&self, first: u32, policy: Policy) -> (State, &'static str) {
        self.by_version(first)
            .or_else(|| self.by_policy(&[policy]))
            .unwrap_or_else(|| self.by_hardware())
    }

    /// A feature inside the Store app `app`.
    fn inside(&self, app: &str, from: [u16; 4], policy: Policy) -> (State, &'static str) {
        if let Some(said) = self.by_version(WINDOWS_11_22H2) {
            return said;
        }
        match self.package(app) {
            Ok(Some(v)) if v >= from => {}
            Ok(_) => return (State::NotInstalled, STORE),
            Err(()) => return (State::NotKnown, STORE),
        }
        self.by_policy(&[policy])
            .unwrap_or((State::Available, STORE))
    }

    fn service(&self) -> (State, &'static str) {
        let state = match self.service {
            Service::None => State::NotInWindows,
            Service::Start(4) => State::Off,
            Service::Start(_) => State::Available,
            Service::Unread => State::NotKnown,
        };
        (state, SERVICES)
    }

    /// Every feature the page lists, by group.
    pub fn features(&self) -> Vec<Feature> {
        let row = |id, name, group, (state, by), what, package| Feature {
            id,
            name,
            group,
            state,
            by,
            what,
            package,
        };
        // Paint's first two run on the PC's own neural processor; the third in the cloud.
        let paint = |policy| match self.inside(PAINT, [0; 4], policy) {
            (State::Available, _) => self.by_hardware(),
            other => other,
        };
        vec![
            row(
                "ai.copilot",
                "Copilot",
                Group::Copilot,
                self.copilot(),
                "Microsoft's AI assistant. Where it is a Store app, its removal is in Debloat > Apps.",
                Some(COPILOT),
            ),
            row(
                "ai.copilot-365",
                "Microsoft 365 Copilot",
                Group::Copilot,
                self.app(COPILOT_365),
                "The app that was called Office: documents and Copilot for work. Its removal is \
                 in Debloat > Apps.",
                Some(COPILOT_365),
            ),
            row(
                "ai.recall",
                "Recall",
                Group::Recall,
                self.recall(),
                "Saves pictures of your screen so you can search them later, once you have turned \
                 that on yourself.",
                None,
            ),
            row(
                "ai.click-to-do",
                "Click to Do",
                Group::Recall,
                self.copilot_pc(WINDOWS_11_24H2, Policy::NoClickToDo),
                "Finds text and pictures on your screen and offers actions for them. Its own \
                 switch is in Settings > Privacy & security.",
                None,
            ),
            row(
                "ai.settings-agent",
                "AI search in Settings",
                Group::Windows,
                self.copilot_pc(WINDOWS_11_24H2, Policy::NoSettingsAgent),
                "Finds and changes settings from a sentence you write.",
                None,
            ),
            row(
                "ai.service",
                "Windows AI service",
                Group::Windows,
                self.service(),
                "The service WSAIFabricSvc, which runs AI on this PC for Windows and apps. \
                 Microsoft doesn't describe it.",
                None,
            ),
            row(
                "ai.paint-cocreator",
                "Paint: Cocreator",
                Group::Apps,
                paint(Policy::NoCocreator),
                "Makes a picture from your drawing and a description.",
                Some(PAINT),
            ),
            row(
                "ai.paint-fill",
                "Paint: Generative fill",
                Group::Apps,
                paint(Policy::NoGenerativeFill),
                "Adds what you describe to a part of a picture.",
                Some(PAINT),
            ),
            row(
                "ai.paint-image",
                "Paint: Image Creator",
                Group::Apps,
                self.inside(PAINT, [0; 4], Policy::NoImageCreator),
                "Makes a picture from a description, in the cloud.",
                Some(PAINT),
            ),
            row(
                "ai.notepad",
                "Notepad: writing with AI",
                Group::Apps,
                self.inside(NOTEPAD, NOTEPAD_AI, Policy::NoNotepadAi),
                "Rewrites and shortens text, in the cloud.",
                Some(NOTEPAD),
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unset() -> Vec<(Policy, Set)> {
        Policy::ALL.iter().map(|p| (*p, Set::Not)).collect()
    }

    fn copilot_pc() -> Facts {
        Facts {
            build: 26100,
            packages: Some(vec![
                (COPILOT.into(), [1, 0, 0, 0]),
                (PAINT.into(), [11, 2504, 0, 0]),
                (NOTEPAD.into(), NOTEPAD_AI),
            ]),
            updated_copilot: Some(false),
            recall: Optional::On,
            policies: unset(),
            npu: Some(true),
            service: Service::Start(3),
        }
    }

    fn state(f: &Facts, id: &str) -> State {
        let all = f.features();
        all.iter().find(|x| x.id == id).expect(id).state
    }

    fn set(f: &mut Facts, policy: Policy, to: Set) {
        f.policies.retain(|(p, _)| *p != policy);
        f.policies.push((policy, to));
    }

    #[test]
    fn a_copilot_pc_has_them_all() {
        let f = copilot_pc();
        for x in f.features() {
            let expected = match x.id {
                "ai.copilot" => State::Installed,
                "ai.copilot-365" => State::NotInstalled,
                "ai.service" | "ai.paint-image" | "ai.notepad" => State::Available,
                // A neural processor alone doesn't make a Copilot+ PC.
                _ => State::DependsOnPc,
            };
            assert_eq!(x.state, expected, "{}", x.id);
        }
    }

    #[test]
    fn each_row_has_its_own_fixed_name_and_the_groups_are_together() {
        let all = copilot_pc().features();
        let mut ids: Vec<_> = all.iter().map(|x| x.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), all.len());
        let mut groups: Vec<_> = all.iter().map(|x| x.group).collect();
        groups.dedup();
        assert_eq!(groups, Group::ALL);
    }

    #[test]
    fn copilot_from_edges_updater_counts_too() {
        let mut f = copilot_pc();
        f.packages = Some(Vec::new());
        for (updated, expected) in [
            (Some(true), State::Installed),
            (Some(false), State::NotInstalled),
            (None, State::NotKnown),
        ] {
            f.updated_copilot = updated;
            assert_eq!(state(&f, "ai.copilot"), expected, "{updated:?}");
        }
    }

    #[test]
    fn a_policy_is_told_by_its_own_number() {
        let mut f = copilot_pc();
        // 1 allows Recall; 0 takes it away. The others are the other way round.
        set(&mut f, Policy::AllowRecall, Set::To(1));
        assert_eq!(state(&f, "ai.recall"), State::DependsOnPc);
        set(&mut f, Policy::AllowRecall, Set::To(0));
        assert_eq!(state(&f, "ai.recall"), State::ByPolicy);
        for (policy, id) in [
            (Policy::NoClickToDo, "ai.click-to-do"),
            (Policy::NoSettingsAgent, "ai.settings-agent"),
            (Policy::NoCocreator, "ai.paint-cocreator"),
            (Policy::NoGenerativeFill, "ai.paint-fill"),
            (Policy::NoImageCreator, "ai.paint-image"),
            (Policy::NoNotepadAi, "ai.notepad"),
        ] {
            set(&mut f, policy, Set::To(0));
            assert_ne!(state(&f, id), State::ByPolicy, "{id}");
            set(&mut f, policy, Set::To(1));
            assert_eq!(state(&f, id), State::ByPolicy, "{id}");
        }
    }

    #[test]
    fn no_snapshots_is_recall_off_by_policy() {
        let mut f = copilot_pc();
        set(&mut f, Policy::NoSnapshots, Set::To(1));
        assert_eq!(state(&f, "ai.recall"), State::ByPolicy);
        // Said even when the other one couldn't be read.
        set(&mut f, Policy::AllowRecall, Set::Unread);
        assert_eq!(state(&f, "ai.recall"), State::ByPolicy);
    }

    #[test]
    fn a_policy_of_the_pc_or_of_the_account_is_enough() {
        for off_first in [true, false] {
            let mut f = copilot_pc();
            f.policies.retain(|(p, _)| *p != Policy::NoClickToDo);
            let mut two = [Set::To(1), Set::Not];
            if !off_first {
                two.reverse();
            }
            f.policies.extend(two.map(|s| (Policy::NoClickToDo, s)));
            assert_eq!(state(&f, "ai.click-to-do"), State::ByPolicy);
        }
        let mut f = copilot_pc();
        f.policies.push((Policy::NoClickToDo, Set::Unread));
        assert_eq!(state(&f, "ai.click-to-do"), State::NotKnown);
    }

    #[test]
    fn an_ordinary_pc_needs_other_hardware() {
        let mut f = copilot_pc();
        f.npu = Some(false);
        f.recall = Optional::Missing;
        for id in [
            "ai.recall",
            "ai.click-to-do",
            "ai.settings-agent",
            "ai.paint-fill",
        ] {
            assert_eq!(state(&f, id), State::NeedsPc, "{id}");
        }
        // These work in the cloud.
        for id in ["ai.paint-image", "ai.notepad"] {
            assert_eq!(state(&f, id), State::Available, "{id}");
        }
    }

    #[test]
    fn older_windows_has_only_the_apps() {
        for build in [7601, 9600, 19045] {
            let f = Facts {
                build,
                packages: Some(vec![(COPILOT.into(), [1, 0, 0, 0])]),
                updated_copilot: Some(false),
                policies: unset(),
                service: Service::None,
                npu: Some(false),
                recall: Optional::Missing,
            };
            assert_eq!(state(&f, "ai.copilot"), State::Installed);
            for x in f.features().iter().filter(|x| x.group != Group::Copilot) {
                assert_eq!(x.state, State::NotInWindows, "{build} {}", x.id);
            }
        }
    }

    #[test]
    fn an_old_notepad_has_no_ai() {
        let mut f = copilot_pc();
        f.packages = Some(vec![(NOTEPAD.into(), [11, 2503, 15, 9])]);
        assert_eq!(state(&f, "ai.notepad"), State::NotInstalled);
    }

    #[test]
    fn nothing_read_is_never_off_or_missing() {
        for build in [0, 26100] {
            let f = Facts {
                build,
                ..Facts::default()
            };
            for x in f.features() {
                assert_eq!(x.state, State::NotKnown, "{build} {}", x.id);
            }
        }
    }
}
