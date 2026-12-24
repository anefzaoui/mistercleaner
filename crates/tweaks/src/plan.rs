//! What a switch would change, as changes of the change engine. The engine previews them, keeps
//! what was there before in its journal and undoes them exactly (`Engine::undo_batch`): that is the
//! way back for a tweak Mister Cleaner switched. Switching a tweak off that something else turned on
//! is a plan like any other, to what Windows has by default ([`crate::act::turn_off`] does both).

use std::fmt;

use mcl_changes::{Change, RegRoot};

use crate::model::*;
use crate::read::takes_admin;
use crate::state::{Ask, Fact, Facts, Stand, State, of_person, stand, state};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    On,
    /// As Windows has it by default.
    Off,
}

/// The changes one process makes: one batch of its engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// Made by a process with an administrator's rights (the engine's `Side::Windows`); else with
    /// the person's own (`Side::Person`).
    pub admin: bool,
    pub changes: Vec<Change>,
}

/// What a switch changes. The administrator's part comes first: when the person says no to
/// Windows' question, nothing was changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    /// The batch's title in the journal ("Turn off the advertising ID").
    pub title: String,
    pub parts: Vec<Part>,
    pub after: After,
}

/// Why there is no plan.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoPlan {
    /// It is already so.
    Already,
    NotForThis(String),
    Organisation,
    /// Not everything could be read, so what would change isn't known.
    Unread(String),
    /// A protection is never turned off.
    Protection,
    /// It sets something of the person's own that takes an administrator's rights, and whose
    /// account it is couldn't be read.
    WhoseAccount,
    /// Going back would take a whole key away that holds something else too: whose, isn't known.
    KeyInUse(String),
}

impl fmt::Display for NoPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoPlan::Already => f.write_str("It is already so."),
            NoPlan::NotForThis(why) => f.write_str(why),
            NoPlan::Organisation => f.write_str("A policy decides it."),
            NoPlan::Unread(why) => write!(f, "It couldn't be read: {why}."),
            NoPlan::Protection => f.write_str("Mister Cleaner never turns a protection off."),
            NoPlan::KeyInUse(key) => write!(f, "{key} holds something else too, so it stays."),
            NoPlan::WhoseAccount => f.write_str("Whose account this is couldn't be read."),
        }
    }
}

/// The changes that make a tweak `want`: only of what isn't so already.
pub fn plan(t: &Tweak, facts: &Facts, want: Want) -> Result<Plan, NoPlan> {
    if t.kind == Kind::Protection && want == Want::Off {
        return Err(NoPlan::Protection);
    }
    match state(t, facts) {
        State::NotForThis(why) => return Err(NoPlan::NotForThis(why)),
        State::Organisation => return Err(NoPlan::Organisation),
        State::Unread(why) => return Err(NoPlan::Unread(why)),
        State::On | State::Off | State::Partly | State::Changed => {}
    }
    let wanted = match want {
        Want::On => Stand::On,
        Want::Off => Stand::Off,
    };
    let (mut admins, mut own) = (Vec::new(), Vec::new());
    for step in t.steps.iter().filter(|s| s.is_for(facts.windows.build)) {
        let now = stand(&step.what, &facts.get(&step.what.ask()));
        if now == wanted || now == Stand::Nothing {
            continue;
        }
        let on = want == Want::On;
        let (admin, change) = match &step.what {
            What::Value {
                place,
                on: yes,
                off: no,
                ..
            } => {
                let admin = takes_admin(&place.key);
                let key = if admin && place.key.root == RegRoot::CurrentUser {
                    let sid = facts.person.as_deref().ok_or(NoPlan::WhoseAccount)?;
                    of_person(&place.key, sid)
                } else {
                    place.key.clone()
                };
                let name = place.name.clone();
                let change = match if on { yes } else { no } {
                    Set::Value(value) => Change::SetValue {
                        key,
                        name,
                        value: value.clone(),
                    },
                    Set::NoValue => Change::DeleteValue { key, name },
                    // The key goes only with the tweak's own value in it, as the tweak set it.
                    Set::NoKey => match facts.get(&Ask::Contents(place.key.clone())) {
                        Fact::Unread(why) => return Err(NoPlan::Unread(why)),
                        Fact::Holds { values: 1, keys: 0 } if now == Stand::On => {
                            Change::DeleteKey { key }
                        }
                        _ => return Err(NoPlan::KeyInUse(place.key.to_string())),
                    },
                };
                (admin, change)
            }
            What::Service {
                name,
                on: yes,
                off: no,
                ..
            } => (
                true,
                Change::ServiceStart {
                    service: name.clone(),
                    start: if on { *yes } else { *no },
                },
            ),
            What::Task { path, on: yes } => (
                true,
                Change::Task {
                    task: path.clone(),
                    enabled: *yes == on,
                },
            ),
        };
        if admin { &mut admins } else { &mut own }.push(change);
    }
    let parts: Vec<Part> = [(true, admins), (false, own)]
        .into_iter()
        .filter(|(_, changes)| !changes.is_empty())
        .map(|(admin, changes)| Part { admin, changes })
        .collect();
    if parts.is_empty() {
        return Err(NoPlan::Already);
    }
    Ok(Plan {
        title: match want {
            Want::On => t.name.clone(),
            Want::Off => format!("Back to Windows' default: {}", t.name),
        },
        parts,
        after: t.after,
    })
}
