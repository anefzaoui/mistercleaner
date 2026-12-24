//! What can be done with updates: which ones an act takes and why it leaves the others, what it
//! asks first, and what became of each. The system is behind [`Updater`], so all of it is tested
//! without one. Whether an act is offered at all is the app's (`abilities.rs`).

use crate::codes;
use crate::update::{Class, Update};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Download and install.
    Install,
    Hide,
    /// Offer a hidden update again.
    Unhide,
    /// Take an installed update off.
    Remove,
    /// Give a device the driver it had before.
    RollBack,
}

impl Act {
    /// The button's word.
    pub fn label(self) -> &'static str {
        match self {
            Act::Install => "Install",
            Act::Hide => "Hide",
            Act::Unhide => "Show again",
            Act::Remove => "Remove",
            Act::RollBack => "Roll back",
        }
    }

    /// Whether a restore point comes first. Hiding is a mark of Windows Update's own, taken back
    /// by the other act.
    pub fn wants_restore_point(self) -> bool {
        !matches!(self, Act::Hide | Act::Unhide)
    }

    /// Why this act leaves `u`; none when it takes it.
    fn leaves(self, u: &Update) -> Option<&'static str> {
        let driver = u.driver.as_ref();
        match self {
            _ if !u.id.is_sound() => Some("Windows gave no id for it that can be used."),
            Act::Install if u.installed => Some("It is installed already."),
            Act::Install if u.class == Class::Upgrade => {
                Some("It is a new version of Windows. Install it from Windows' own update page.")
            }
            Act::Install if u.asks => Some(
                "It may ask something while it installs. Install it from Windows' own update page.",
            ),
            Act::Install => u.terms.as_deref().and_then(unreadable),
            Act::Hide if u.hidden => Some("It is hidden already."),
            Act::Hide if u.mandatory => Some("Windows doesn't let it be hidden."),
            Act::Unhide if !u.hidden => Some("It isn't hidden."),
            Act::Remove | Act::RollBack if !u.installed => Some("It isn't installed."),
            Act::Remove if driver.is_some() => Some("It is a driver: Roll back is the way."),
            Act::Remove if u.class == Class::Definitions => {
                Some("Definitions are replaced by the next ones, not removed.")
            }
            Act::Remove if u.kbs.is_empty() && !u.removable => {
                Some("It has no KB number, and Windows has no way to remove it alone.")
            }
            Act::RollBack if driver.is_none() => Some("It isn't a driver."),
            Act::RollBack if driver.is_some_and(|d| d.is_addition()) => {
                Some("It adds to a driver, and can't be rolled back by itself.")
            }
            Act::RollBack if u.running_on().is_empty() => Some("No device of this PC uses it now."),
            _ => None,
        }
    }
}

/// An update an act leaves alone, and why.
#[derive(Clone, Debug, PartialEq)]
pub struct Left {
    pub title: String,
    pub why: String,
}

/// An act on chosen updates, before anybody said yes.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub act: Act,
    pub takes: Vec<Update>,
    pub leaves: Vec<Left>,
}

/// "1 update", "3 updates".
fn count(n: usize, what: &str) -> String {
    match n {
        1 => format!("1 {what}"),
        n => format!("{n} {what}s"),
    }
}

impl Plan {
    pub fn new(act: Act, chosen: &[Update]) -> Plan {
        let (mut takes, mut leaves) = (Vec::new(), Vec::new());
        for u in chosen {
            match act.leaves(u) {
                None => takes.push(u.clone()),
                Some(why) => leaves.push(Left {
                    title: u.title.clone(),
                    why: why.into(),
                }),
            }
        }
        // One that has to be alone waits until the others are done.
        if act == Act::Install && takes.len() > 1 {
            let (alone, others): (Vec<_>, Vec<_>) = takes.into_iter().partition(|u| u.alone);
            takes = others;
            let mut alone = alone.into_iter();
            if takes.is_empty() {
                takes.extend(alone.next());
            }
            leaves.extend(alone.map(|u| Left {
                title: u.title,
                why: "It has to be installed alone. Choose it by itself.".into(),
            }));
        }
        Plan { act, takes, leaves }
    }

    pub fn is_empty(&self) -> bool {
        self.takes.is_empty()
    }

    /// The question's title.
    pub fn title(&self) -> String {
        let n = self.takes.len();
        match self.act {
            Act::Install => format!("Install {}?", count(n, "update")),
            Act::Hide => format!("Hide {}?", count(n, "update")),
            Act::Unhide => format!("Offer {} again?", count(n, "update")),
            Act::Remove => format!("Remove {}?", count(n, "update")),
            Act::RollBack => format!("Roll back {}?", count(n, "driver")),
        }
    }

    /// The button that does it.
    pub fn button(&self) -> String {
        let n = self.takes.len();
        match self.act {
            Act::Unhide => format!("Offer {} again", count(n, "update")),
            Act::RollBack => format!("Roll back {}", count(n, "driver")),
            act => format!("{} {}", act.label(), count(n, "update")),
        }
    }

    /// What the question says, a paragraph each. `size` writes a number of bytes.
    pub fn question(&self, size: &dyn Fn(u64) -> String) -> Vec<String> {
        let mut out = Vec::new();
        for u in &self.takes {
            out.push(self.line(u, size));
        }
        match self.act {
            Act::Install => self.about_install(size, &mut out),
            Act::Hide => out.push(
                "Windows Update stops offering a hidden update. The Hidden tab offers it again."
                    .into(),
            ),
            Act::Unhide => out.push("Windows Update offers it again, and may install it by itself.".into()),
            Act::Remove => {
                out.push(
                    "Removing a security update opens the hole it closed. Windows Update may offer \
                     and install it again; hide it to stop that."
                        .into(),
                );
                if self.takes.iter().any(|u| !u.removable) {
                    out.push(
                        "For an update without a removal of Windows Update's own, Windows asks once \
                         more in a window of its own. It may refuse: some updates are permanent."
                            .into(),
                    );
                }
            }
            Act::RollBack => out.push(
                "Windows keeps one earlier driver for a device, and puts that one back. The device \
                 may stop working for a moment. If Windows kept none, nothing changes. Windows \
                 Update may offer the newer driver again; hide it to stop that."
                    .into(),
            ),
        }
        if self.act.wants_restore_point() {
            out.push(
                "Mister Cleaner makes a restore point first. If Windows can't make one, nothing is \
                 done, and you are asked again."
                    .into(),
            );
            out.push(
                "Mister Cleaner never restarts the PC by itself. It says when Windows needs it."
                    .into(),
            );
        }
        for l in &self.leaves {
            out.push(format!("Left out: {}. {}", l.title, l.why));
        }
        for u in &self.takes {
            if let (Act::Install, Some(terms)) = (self.act, &u.terms) {
                out.push(format!(
                    "Licence terms of {}, which you accept by installing it:",
                    u.title
                ));
                out.extend(paragraphs(terms));
            }
        }
        out
    }

    fn line(&self, u: &Update, size: &dyn Fn(u64) -> String) -> String {
        let mut s = u.title.clone();
        match self.act {
            Act::Install => {
                if let Some(n) = u.size {
                    s += &format!(", up to {}", size(n));
                }
                if let Some(d) = u.driver.as_ref().filter(|d| !d.devices.is_empty()) {
                    let names: Vec<&str> = d.devices.iter().map(|d| d.name.as_str()).collect();
                    s += &format!(", for {}", names.join(", "));
                    if let Some(v) = d.installed_version() {
                        s += &format!(", which has version {v} now");
                    }
                }
            }
            Act::RollBack => {
                let names: Vec<&str> = u.running_on().iter().map(|d| d.name.as_str()).collect();
                s += &format!(", for {}", names.join(", "));
            }
            _ => {}
        }
        s
    }

    fn about_install(&self, size: &dyn Fn(u64) -> String, out: &mut Vec<String>) {
        let known: Vec<u64> = self.takes.iter().filter_map(|u| u.size).collect();
        let total = known.iter().fold(0u64, |a, b| a.saturating_add(*b));
        if self.takes.len() > 1 && total > 0 {
            let part = if known.len() < self.takes.len() {
                " The size of some isn't known."
            } else {
                ""
            };
            out.push(format!(
                "Up to {} to download in all; Windows usually takes less.{part}",
                size(total)
            ));
        }
        use crate::update::Restart;
        let sure = |r| self.takes.iter().filter(|u| u.restart == r).count();
        let (always, may) = (sure(Restart::Always), sure(Restart::May));
        if always > 0 {
            out.push(format!("{} will need a restart.", count(always, "update")));
        }
        if may > 0 {
            out.push(format!("{} may need a restart.", count(may, "update")));
        }
        out.push(
            "The way back: an update with a KB number can usually be removed again, and a driver \
             rolled back to the one before."
                .into(),
        );
        let stay: Vec<&str> = self
            .takes
            .iter()
            .filter(|u| stays(u))
            .map(|u| u.title.as_str())
            .collect();
        if !stay.is_empty() {
            out.push(format!("Can't be removed again: {}.", stay.join("; ")));
        }
    }
}

/// Whether an update can't be taken off once it is on.
fn stays(u: &Update) -> bool {
    u.driver.is_none()
        && !u.removable
        && (u.kbs.is_empty()
            || u.class == Class::Definitions
            || u.title.to_ascii_lowercase().contains("servicing stack"))
}

/// The most characters of licence terms shown, far more than real ones have.
const MOST_TERMS: usize = 200_000;

/// Why terms nobody accepted yet can't be put to the person; none: they can. Nobody accepts here
/// what they couldn't read.
fn unreadable(terms: &str) -> Option<&'static str> {
    if terms.trim().is_empty() {
        Some("Its licence terms couldn't be read. Install it from Windows' own update page.")
    } else if terms.chars().nth(MOST_TERMS).is_some() {
        Some(
            "Its licence terms are too long to show here. Install it from Windows' own update \
             page.",
        )
    } else {
        None
    }
}

/// A text's paragraphs, without the empty ones.
fn paragraphs(s: &str) -> Vec<String> {
    s.lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect()
}

/// What became of one update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Became {
    Done {
        restart: bool,
    },
    /// Done, but Windows reports a fault on the way.
    DoneWithErrors {
        code: i32,
        restart: bool,
    },
    Failed(i32),
    /// The person said no in Windows' own window, or stopped it.
    Stopped,
    /// It wasn't tried, and why.
    NotTried(&'static str),
}

impl Became {
    pub fn words(&self, act: Act) -> String {
        let done = match act {
            Act::Install => "Installed",
            Act::Hide => "Hidden",
            Act::Unhide => "Offered again",
            Act::Remove => "Removed",
            Act::RollBack => "Rolled back",
        };
        match self {
            Became::Done { restart: false } => format!("{done}."),
            Became::Done { restart: true } => {
                format!("{done}. Windows has to restart to finish.")
            }
            Became::DoneWithErrors { code, restart } => {
                let after = if *restart {
                    " Windows has to restart to finish."
                } else {
                    ""
                };
                format!("{done}, with errors. {}{after}", codes::words(*code))
            }
            Became::Failed(code) => format!("Failed. {}", codes::words(*code)),
            Became::Stopped => "Stopped.".into(),
            Became::NotTried(why) => format!("Not done: {why}"),
        }
    }
}

/// How an act as a whole ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    /// What became of each update taken, in the plan's order.
    Ran(Vec<Became>),
    /// Nothing was done: no restore point, and why. The person decides whether to go on without.
    NoRestorePoint(String),
    /// Nothing was done.
    Refused(&'static str),
}

/// What the restore point's making may end in, beside having one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoPoint {
    Failed(String),
    Stopped,
}

/// Whether the person stopped it. Asked from the acts' own thread and from beside it.
pub type Stop<'a> = &'a (dyn Fn() -> bool + Sync);

/// The system's side of the acts.
pub trait Updater {
    /// Whether this program may change the PC.
    fn is_administrator(&self) -> bool;
    /// Whether Windows waits for a restart to finish earlier updates.
    fn restart_waits(&self) -> bool;
    fn restore_point(&mut self, description: &str, stop: Stop) -> Result<(), NoPoint>;
    /// Does `act` to `update`, found anew by its id. `tell` hears how far it is, 0 to 100.
    fn act(&mut self, act: Act, update: &Update, tell: &dyn Fn(u8), stop: Stop) -> Became;
}

/// Does what the person said yes to. `without_point`: they said to go on without a restore point.
/// `tell` hears the update's place in the plan and how far it is.
pub fn run(
    plan: &Plan,
    system: &mut dyn Updater,
    without_point: bool,
    tell: &dyn Fn(usize, u8),
    stop: Stop,
) -> Report {
    if plan.is_empty() {
        return Report::Refused("There is nothing to do.");
    }
    if !system.is_administrator() {
        return Report::Refused(
            "Windows asks for administrator rights for this. Start Mister Cleaner as administrator.",
        );
    }
    if plan.act != Act::Hide && plan.act != Act::Unhide && system.restart_waits() {
        return Report::Refused(
            "Windows has to restart first, to finish earlier updates. Nothing was changed.",
        );
    }
    if plan.act.wants_restore_point() && !without_point {
        let text = format!("Before Mister Cleaner: {}", plan.button());
        match system.restore_point(&text, stop) {
            Ok(()) => {}
            Err(NoPoint::Failed(why)) => return Report::NoRestorePoint(why),
            Err(NoPoint::Stopped) => {
                return Report::Refused("It was stopped. Nothing was changed.");
            }
        }
    }
    let mut out = Vec::new();
    for (i, u) in plan.takes.iter().enumerate() {
        if stop() {
            out.push(Became::NotTried("it was stopped before this one."));
            continue;
        }
        // The plan's own rule again, on what is about to be done.
        if let Some(why) = plan.act.leaves(u) {
            out.push(Became::NotTried(why));
            continue;
        }
        tell(i, 0);
        out.push(system.act(plan.act, u, &|percent| tell(i, percent.min(100)), stop));
    }
    Report::Ran(out)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::made_up::{driver, update};
    use crate::update::Restart;

    fn size(n: u64) -> String {
        format!("{n} B")
    }

    /// A made-up system that writes down what it was asked.
    struct Fake {
        administrator: bool,
        restart: bool,
        point: Result<(), NoPoint>,
        log: RefCell<Vec<String>>,
        answers: Vec<Became>,
    }

    impl Default for Fake {
        fn default() -> Self {
            Fake {
                administrator: true,
                restart: false,
                point: Ok(()),
                log: RefCell::default(),
                answers: vec![Became::Done { restart: false }; 9],
            }
        }
    }

    impl Updater for Fake {
        fn is_administrator(&self) -> bool {
            self.administrator
        }
        fn restart_waits(&self) -> bool {
            self.restart
        }
        fn restore_point(&mut self, d: &str, _: Stop) -> Result<(), NoPoint> {
            self.log.borrow_mut().push(format!("point: {d}"));
            self.point.clone()
        }
        fn act(&mut self, act: Act, u: &Update, tell: &dyn Fn(u8), _: Stop) -> Became {
            self.log.borrow_mut().push(format!("{act:?}: {}", u.title));
            tell(250);
            self.answers.remove(0)
        }
    }

    fn go(plan: &Plan, system: &mut Fake, without: bool) -> Report {
        run(plan, system, without, &|_, _| {}, &|| false)
    }

    #[test]
    fn a_restore_point_comes_before_the_first_update() {
        let plan = Plan::new(Act::Install, &[update("a"), driver("b")]);
        let mut pc = Fake::default();
        let done = Became::Done { restart: false };
        assert_eq!(
            go(&plan, &mut pc, false),
            Report::Ran(vec![done.clone(), done])
        );
        assert_eq!(
            pc.log.into_inner(),
            [
                "point: Before Mister Cleaner: Install 2 updates",
                "Install: a",
                "Install: b"
            ]
        );
    }

    #[test]
    fn without_a_restore_point_nothing_is_done_until_the_person_says_so() {
        let plan = Plan::new(Act::Install, &[update("a")]);
        let mut pc = Fake {
            point: Err(NoPoint::Failed("it is off".into())),
            ..Fake::default()
        };
        assert_eq!(
            go(&plan, &mut pc, false),
            Report::NoRestorePoint("it is off".into())
        );
        assert_eq!(pc.log.borrow().len(), 1, "only the point was asked for");
        pc.log.borrow_mut().clear();
        assert!(matches!(go(&plan, &mut pc, true), Report::Ran(_)));
        assert_eq!(pc.log.into_inner(), ["Install: a"]);
    }

    #[test]
    fn a_stop_while_the_point_is_made_changes_nothing() {
        let plan = Plan::new(Act::Install, &[update("a")]);
        let mut pc = Fake {
            point: Err(NoPoint::Stopped),
            ..Fake::default()
        };
        assert!(matches!(go(&plan, &mut pc, false), Report::Refused(_)));
        assert_eq!(pc.log.borrow().len(), 1);
    }

    #[test]
    fn no_rights_or_a_waiting_restart_do_nothing() {
        let install = Plan::new(Act::Install, &[update("a")]);
        let mut pc = Fake {
            administrator: false,
            ..Fake::default()
        };
        assert!(
            matches!(go(&install, &mut pc, false), Report::Refused(w) if w.contains("administrator"))
        );
        let mut waits = Fake {
            restart: true,
            ..Fake::default()
        };
        assert!(
            matches!(go(&install, &mut waits, false), Report::Refused(w) if w.contains("restart"))
        );
        assert!(pc.log.borrow().is_empty() && waits.log.borrow().is_empty());
        // Hiding needs neither a restart nor a restore point.
        let hide = Plan::new(Act::Hide, &[update("a")]);
        assert!(matches!(go(&hide, &mut waits, false), Report::Ran(_)));
        assert_eq!(waits.log.into_inner(), ["Hide: a"]);
    }

    #[test]
    fn each_update_has_its_own_result_and_a_failure_doesnt_stop_the_others() {
        let plan = Plan::new(Act::Install, &[update("a"), update("b"), update("c")]);
        let mut pc = Fake {
            answers: vec![
                Became::Failed(0x8007_0070_u32 as i32),
                Became::Done { restart: true },
                Became::Stopped,
            ],
            ..Fake::default()
        };
        let Report::Ran(all) = go(&plan, &mut pc, false) else {
            panic!("it ran");
        };
        let words: Vec<String> = all.iter().map(|b| b.words(Act::Install)).collect();
        assert_eq!(
            words,
            [
                "Failed. There isn't enough room on Windows' drive. (0x80070070)",
                "Installed. Windows has to restart to finish.",
                "Stopped."
            ]
        );
    }

    #[test]
    fn after_a_stop_the_rest_isnt_tried() {
        let plan = Plan::new(Act::Install, &[update("a"), update("b"), update("c")]);
        let (mut pc, asked) = (Fake::default(), AtomicUsize::new(0));
        // Yes from the second look between updates on.
        let stop = || asked.fetch_add(1, Ordering::SeqCst) > 0;
        let Report::Ran(all) = run(&plan, &mut pc, true, &|_, _| {}, &stop) else {
            panic!("it ran");
        };
        assert_eq!(all[0], Became::Done { restart: false });
        assert!(all[1..].iter().all(|b| matches!(b, Became::NotTried(_))));
        assert_eq!(pc.log.into_inner(), ["Install: a"]);
    }

    #[test]
    fn progress_never_goes_past_100() {
        let heard = RefCell::new(Vec::new());
        let plan = Plan::new(Act::Hide, &[update("a")]);
        run(
            &plan,
            &mut Fake::default(),
            false,
            &|i, p| heard.borrow_mut().push((i, p)),
            &|| false,
        );
        assert_eq!(heard.into_inner(), [(0, 0), (0, 100)]);
    }

    #[test]
    fn what_an_act_leaves_is_said_with_its_reason() {
        let installed = |u: Update| Update {
            installed: true,
            ..u
        };
        let upgrade = Update {
            class: Class::Upgrade,
            ..update("Windows 12")
        };
        let asks = Update {
            asks: true,
            ..update("asks")
        };
        let mandatory = Update {
            mandatory: true,
            ..update("must")
        };
        let with_kb = Update {
            kbs: vec!["5031234".into()],
            ..update("kb")
        };
        let mut replaced = installed(driver("d"));
        let d = replaced.driver.as_mut().unwrap();
        d.devices[0].provider = Some("Someone Else".into());
        let unused = Update {
            driver: Some(Default::default()),
            ..installed(driver("d"))
        };
        let no_id = Update {
            id: Default::default(),
            ..update("no id")
        };
        for (act, u, taken) in [
            (Act::Install, update("a"), true),
            (Act::Install, installed(update("a")), false),
            (Act::Install, upgrade, false),
            (Act::Install, asks, false),
            (Act::Install, no_id, false),
            (Act::Hide, mandatory, false),
            (Act::Hide, update("a"), true),
            (Act::Unhide, update("a"), false),
            (Act::Remove, with_kb.clone(), false),
            (Act::Remove, installed(with_kb), true),
            (Act::Remove, installed(update("no number")), false),
            (Act::Remove, installed(driver("d")), false),
            (Act::RollBack, installed(driver("d")), true),
            (Act::RollBack, driver("d"), false),
            (Act::RollBack, unused, false),
            (Act::RollBack, replaced, false),
            (Act::RollBack, installed(update("a")), false),
        ] {
            let plan = Plan::new(act, std::slice::from_ref(&u));
            assert_eq!(!plan.is_empty(), taken, "{act:?} {}", u.title);
            assert_eq!(plan.leaves.len(), usize::from(!taken));
            assert!(plan.leaves.iter().all(|l| l.why.ends_with('.')));
        }
    }

    #[test]
    fn an_update_that_has_to_be_alone_is_installed_alone() {
        let alone = |t: &str| Update {
            alone: true,
            ..update(t)
        };
        let titles = |p: &Plan| p.takes.iter().map(|u| u.title.clone()).collect::<Vec<_>>();
        let p = Plan::new(Act::Install, &[alone("x"), update("a"), update("b")]);
        assert_eq!(
            (titles(&p), p.leaves.len()),
            (vec!["a".into(), "b".into()], 1)
        );
        let p = Plan::new(Act::Install, &[alone("x"), alone("y")]);
        assert_eq!((titles(&p), p.leaves.len()), (vec!["x".into()], 1));
        let p = Plan::new(Act::Install, &[alone("x")]);
        assert_eq!((titles(&p), p.leaves.len()), (vec!["x".into()], 0));
    }

    #[test]
    fn the_question_names_everything_that_matters() {
        let a = Update {
            size: Some(100),
            restart: Restart::Always,
            terms: Some("First line.\n\n  Second   line.".into()),
            kbs: vec!["5031234".into()],
            ..update("Example update")
        };
        let stack = Update {
            size: Some(20),
            restart: Restart::May,
            kbs: vec!["5031235".into()],
            ..update("Example Servicing Stack Update")
        };
        let plan = Plan::new(Act::Install, &[a, stack, driver("Example driver")]);
        assert_eq!(plan.title(), "Install 3 updates?");
        assert_eq!(plan.button(), "Install 3 updates");
        let all = plan.question(&size);
        for want in [
            "Example update, up to 100 B",
            "Example driver, for Example Network Adapter, which has version 1.0.0.1 now",
            "Up to 120 B to download in all; Windows usually takes less. The size of some isn't \
             known.",
            "1 update will need a restart.",
            "1 update may need a restart.",
            "Can't be removed again: Example Servicing Stack Update.",
            "Licence terms of Example update, which you accept by installing it:",
            "First line.",
            "Second line.",
        ] {
            assert!(all.iter().any(|p| p == want), "{want}\nin {all:#?}");
        }
        assert!(all.iter().any(|p| p.contains("restore point first")));
    }

    #[test]
    fn hiding_promises_no_restore_point() {
        let all = Plan::new(Act::Hide, &[update("a")])
            .question(&size)
            .join(" ");
        assert!(!all.contains("restore point"), "{all}");
        assert!(all.contains("The Hidden tab offers it again."));
    }

    #[test]
    fn a_question_says_what_it_leaves_out() {
        let installed = Update {
            installed: true,
            ..update("old")
        };
        let all = Plan::new(Act::Install, &[update("a"), installed]).question(&size);
        assert!(all.contains(&"Left out: old. It is installed already.".to_owned()));
    }

    #[test]
    fn an_update_whose_terms_cant_be_shown_isnt_taken() {
        for (terms, taken) in [
            ("x".repeat(MOST_TERMS), true),
            ("x".repeat(MOST_TERMS + 1), false),
            (" \n".to_owned(), false),
        ] {
            let u = Update {
                terms: Some(terms),
                ..update("a")
            };
            let plan = Plan::new(Act::Install, &[u]);
            assert_eq!(!plan.is_empty(), taken);
        }
    }
}
