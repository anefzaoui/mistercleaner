//! What is chosen, judged once more and handed to the change engine. [`changes`] takes only what
//! [`again`] gave back, so nothing goes on the word of an old list.

use std::path::PathBuf;

use mcl_changes::{Change, StartType};

use crate::path::{low, parent, within};
use crate::search::after;
use crate::{Before, Leftover, Pc, What, Why};

/// What was chosen and is still as it was listed, and what isn't any more and stays.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Checked {
    same: Vec<Leftover>,
    pub stays: Vec<Leftover>,
}

impl Checked {
    pub fn same(&self) -> &[Leftover] {
        &self.same
    }
}

/// Looks at everything once more, for right before it goes: each of `chosen` has to be listed still,
/// for the same reason and no less surely.
pub fn again(
    pc: &dyn Pc,
    before: &Before,
    chosen: &[Leftover],
    go_on: &dyn Fn() -> bool,
) -> Result<Checked, Why> {
    let now = after(pc, before, go_on)?.leftovers;
    let is_same = |l: &Leftover| {
        now.iter()
            .any(|n| n.what == l.what && n.proof == l.proof && n.level() >= l.level())
    };
    let (same, stays) = chosen.iter().cloned().partition(is_same);
    Ok(Checked { same, stays })
}

/// The changes for each side of the engine: what is everyone's takes an administrator's rights, what is
/// the account's own must not have them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Batches {
    pub everyones: Vec<Change>,
    pub accounts: Vec<Change>,
}

/// What takes `checked` out: first what starts a program, the folders last. A folder in another chosen
/// one goes with it.
pub fn changes(checked: &Checked) -> Batches {
    let mut chosen = outermost(&checked.same);
    chosen.sort_by_key(|l| match l.what {
        What::Service { .. } | What::Task { .. } => 0,
        What::Value { .. } | What::Shortcut { .. } => 1,
        What::Key { .. } => 2,
        What::Folder { .. } => 3,
    });
    let mut out = Batches::default();
    for l in chosen {
        let side = if l.everyones {
            &mut out.everyones
        } else {
            &mut out.accounts
        };
        side.push(change(&l.what));
    }
    out
}

/// What the chosen ones take together. A folder in another one counts once.
pub fn total(chosen: &[Leftover]) -> u64 {
    let sizes = outermost(chosen).into_iter().filter_map(|l| l.size);
    sizes.fold(0, u64::saturating_add)
}

fn outermost(chosen: &[Leftover]) -> Vec<&Leftover> {
    let holds = |outer: &What, inner: &What| match (outer, inner) {
        (What::Folder { path: outer }, What::Folder { path: inner }) => {
            low(outer) != low(inner) && within(&low(inner), &low(outer))
        }
        (What::Key { key: outer }, What::Key { key: inner }) => {
            outer != inner && inner.is_within(outer)
        }
        _ => false,
    };
    chosen
        .iter()
        .filter(|l| !chosen.iter().any(|other| holds(&other.what, &l.what)))
        .collect()
}

fn change(what: &What) -> Change {
    let remove = |path: &str| Change::Remove {
        path: PathBuf::from(path),
        root: parent(path).map(PathBuf::from),
    };
    match what {
        What::Folder { path } | What::Shortcut { path, .. } => remove(path),
        What::Key { key } => Change::DeleteKey { key: key.clone() },
        What::Value { key, name, .. } => Change::DeleteValue {
            key: key.clone(),
            name: name.clone(),
        },
        // Switched off, not deleted: the engine can switch both on again exactly.
        What::Task { path } => Change::Task {
            task: path.clone(),
            enabled: false,
        },
        What::Service { name, .. } => Change::ServiceStart {
            service: name.clone(),
            start: StartType::Disabled,
        },
    }
}
