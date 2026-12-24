//! The acts that follow an uninstall (#21): taking out what a program left, and an entry's Rename and
//! Delete. Each is asked about first, with what the change engine's preview says; the yes is good for
//! that one act, which is judged again right before it is made. All of them are still switched off
//! ([`crate::abilities`]), and [`go`] asks that itself.

use mcl_changes::{Ask, BatchKind, BatchReport, Change, Engine, EngineError, Preview, RunProgress};
use mcl_changes::{Side, System};
use mcl_uninstall::entry::{self, Cant, Entry};
use mcl_uninstall::{Before, Leftover, Pc, Why, again, changes};

use crate::abilities;

/// One act on this PC.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Takes the chosen leftovers out: the ones of the side the engine is for.
    Leftovers {
        before: Before,
        chosen: Vec<Leftover>,
    },
    Rename {
        entry: Entry,
        name: String,
    },
    Delete {
        entry: Entry,
    },
}

/// Why nothing was done.
#[derive(Debug)]
pub enum Not {
    /// This Mister Cleaner doesn't do it yet.
    Off,
    Search(Why),
    Entry(Cant),
    /// It isn't what the question said any more.
    Changed,
    Engine(EngineError),
}

impl Act {
    /// Whether Mister Cleaner does this for people.
    pub fn is_there(&self) -> bool {
        match self {
            Act::Leftovers { .. } => abilities::REMOVE_LEFTOVERS,
            Act::Rename { .. } | Act::Delete { .. } => abilities::CHANGE_PROGRAM_ENTRY,
        }
    }

    fn title(&self) -> String {
        match self {
            Act::Leftovers { before, .. } => format!("Leftovers of {}", before.name()),
            Act::Rename { entry, .. } => format!("Rename {}", entry.name),
            Act::Delete { entry } => format!("Delete the entry of {}", entry.name),
        }
    }

    /// What it changes on `side`, worked out from the PC as it is now.
    fn changes(&self, side: &Side, pc: &dyn Pc) -> Result<Vec<Change>, Not> {
        let everyones = *side == Side::Windows;
        let one = |change, is_everyones| match is_everyones == everyones {
            true => Ok(vec![change]),
            false => Ok(Vec::new()),
        };
        match self {
            Act::Leftovers { before, chosen } => {
                let checked = again(pc, before, chosen, &|| true).map_err(Not::Search)?;
                let batches = changes(&checked);
                Ok(match everyones {
                    true => batches.everyones,
                    false => batches.accounts,
                })
            }
            Act::Rename { entry, name } => {
                let change = entry::rename(pc, entry, name).map_err(Not::Entry)?;
                one(change, entry::is_everyones(entry))
            }
            Act::Delete { entry } => {
                let removal = entry::remove(pc, entry).map_err(Not::Entry)?;
                one(removal.change, entry::is_everyones(entry))
            }
        }
    }
}

/// What the person is asked: an act, and what the engine says it would do. Nothing was changed.
#[derive(Clone, Debug)]
pub struct Question {
    act: Act,
    side: Side,
    changes: Vec<Change>,
    preview: Preview,
}

impl Question {
    pub fn preview(&self) -> &Preview {
        &self.preview
    }

    /// The person's yes to this question.
    pub fn yes(self) -> Yes {
        Yes(self)
    }
}

/// A question that was answered with yes, good for one act.
#[derive(Debug)]
pub struct Yes(Question);

/// The question about `act`, for the engine of one side. It only reads.
pub fn ask<S: System>(
    act: Act,
    side: &Side,
    engine: &Engine<S>,
    pc: &dyn Pc,
) -> Result<Question, Not> {
    let changes = act.changes(side, pc)?;
    let preview = engine.preview(&act.title(), changes.clone());
    Ok(Question {
        act,
        side: side.clone(),
        changes,
        preview: preview.made_by(BatchKind::Uninstall),
    })
}

/// Does what was answered with yes, when Mister Cleaner does that at all, and when it is still what
/// the question said.
pub fn go<S: System>(
    yes: Yes,
    engine: &mut Engine<S>,
    pc: &dyn Pc,
    restore_point: &mut dyn Ask,
    progress: &RunProgress,
) -> Result<BatchReport, Not> {
    let there = yes.0.act.is_there();
    go_when(there, yes, engine, pc, restore_point, progress)
}

fn go_when<S: System>(
    there: bool,
    Yes(asked): Yes,
    engine: &mut Engine<S>,
    pc: &dyn Pc,
    restore_point: &mut dyn Ask,
    progress: &RunProgress,
) -> Result<BatchReport, Not> {
    if !there {
        return Err(Not::Off);
    }
    if asked.act.changes(&asked.side, pc)? != asked.changes {
        return Err(Not::Changed);
    }
    engine
        .run_with_progress(&asked.preview, restore_point, progress)
        .map_err(Not::Engine)
}

#[cfg(test)]
mod tests {
    use mcl_changes::fake::FakeSystem;
    use mcl_changes::{Config, Outcome, RegValue, SysError};
    use mcl_uninstall::fake::FakePc;
    use mcl_uninstall::{after, before};

    use super::*;

    const LOG: &str = r"C:\Program Files\Foo\a.log";

    /// A PC on which Foo was uninstalled and left its folder, for the rules and for the engine; and
    /// a program whose uninstaller is gone.
    fn pc() -> (FakePc, FakeSystem, Act, Act) {
        let (mut pc, sys) = (FakePc::new(), FakeSystem::new());
        let folder = r"C:\Program Files\Foo";
        let foo = pc.program(
            "Foo",
            &[("DisplayName", "Foo"), ("InstallLocation", folder)],
        );
        pc.file(LOG, 1);
        sys.put_file(std::path::Path::new(LOG), 1);
        let seen = before(&pc, &foo, &|| true).unwrap();
        pc.take_key(&foo);
        let chosen = after(&pc, &seen, &|| true).unwrap().leftovers;
        assert_eq!(chosen.len(), 1);
        let gone = [
            ("DisplayName", "Bar"),
            ("UninstallString", r"C:\Bar\un.exe"),
        ];
        let bar = pc.program("Bar", &gone);
        for (name, text) in gone {
            sys.put_value(&bar, name, RegValue::sz(text));
        }
        let entry = Entry {
            key: bar,
            name: "Bar".into(),
            uninstaller: Some(gone[1].1.into()),
        };
        let leftovers = Act::Leftovers {
            before: seen,
            chosen,
        };
        (pc, sys, leftovers, Act::Delete { entry })
    }

    fn engine(sys: &FakeSystem) -> (Engine<FakeSystem>, tempfile::TempDir) {
        let tmp = tempfile::tempdir().unwrap();
        let config = Config {
            side: Side::Windows,
            dir: tmp.path().join("changes"),
            protected_paths: Vec::new(),
            protected_keys: Vec::new(),
        };
        (Engine::open(sys.clone(), config).unwrap().0, tmp)
    }

    /// Off is off, also after a yes: nothing on the PC changes.
    #[test]
    fn a_switched_off_act_does_nothing() {
        let (pc, sys, leftovers, delete) = pc();
        let Act::Delete { entry } = &delete else {
            unreachable!()
        };
        let rename = Act::Rename {
            entry: entry.clone(),
            name: "Mine".into(),
        };
        let (mut engine, _tmp) = engine(&sys);
        let was = sys.snapshot();
        for act in [leftovers, rename, delete] {
            let question = ask(act.clone(), &Side::Windows, &engine, &pc).unwrap();
            assert_eq!(question.preview().to_apply().count(), 1, "{act:?}");
            let mut on = |_: &SysError| true;
            let progress = RunProgress::default();
            let done = go(question.yes(), &mut engine, &pc, &mut on, &progress);
            assert!(act.is_there() || matches!(done, Err(Not::Off)), "{act:?}");
            assert!(act.is_there() || sys.snapshot() == was, "{act:?}");
        }
    }

    /// The way behind the switch, on made-up PCs: each act is made, but not when the PC is another by then.
    #[test]
    fn a_yes_is_good_for_what_was_asked() {
        for n in [0, 1] {
            let (mut pc, sys, leftovers, delete) = pc();
            let act = [leftovers, delete][n].clone();
            let (mut engine, _tmp) = engine(&sys);
            let mut on = |_: &SysError| true;
            let progress = RunProgress::default();
            let question = ask(act, &Side::Windows, &engine, &pc).unwrap();
            let late = question.clone().yes();
            let done = go_when(true, question.yes(), &mut engine, &pc, &mut on, &progress);
            assert_eq!(done.unwrap().outcome, Outcome::Complete);
            // A letter in the folder; the uninstaller is back.
            pc.file(r"C:\Program Files\Foo\letter.docx", 1);
            pc.file(r"C:\Bar\un.exe", 1);
            let was = sys.snapshot();
            let done = go_when(true, late, &mut engine, &pc, &mut on, &progress);
            assert!(
                matches!(done, Err(Not::Changed | Not::Entry(_))),
                "{done:?}"
            );
            assert_eq!(sys.snapshot(), was);
        }
    }
}
