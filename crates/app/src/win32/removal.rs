//! What Mister Cleaner keeps on this PC outside its program's folder, looked at and removed for the
//! uninstaller (#249, #44; tools/installer/mister-cleaner.iss): `mistercleaner --remove-kept <what>`.
//!
//! - `look`: changes nothing.
//! - `account`: removes this account's: settings, logs, crash reports, the undo data of the person's
//!   own changes, and logs that had to go to the temporary folder.
//! - `computer`, as administrator: removes the administrators' folders and their registry key
//!   ([`admin_home::remove`]).
//!
//! Its exit code is the answer: [`ANSWER`], with [`ACCOUNT`] and [`COMPUTER`] for what is there **now**,
//! after the removal if one was asked for, and [`OFF`] while this version doesn't remove anything
//! (`abilities::REMOVE_KEPT`). A code without `ANSWER` isn't an answer: the program didn't start, or is
//! a version that doesn't know the switch. Each place that is left is a line on the standard output, with
//! why.
//!
//! What goes is gone for good, the undo data with it: the uninstaller asks before, and says so. All of it
//! goes by handle, as the change engine purges what it held (`System::delete_tree`): no link is followed,
//! whatever another program does meanwhile. While a copy of Mister Cleaner uses one of the places, none
//! of them is touched. The places themselves are fixed names of ours: nothing a person or another
//! program names is ever removed. Not removed: a portable copy's `data` folder, other accounts' settings.
//! In a profile moved to another disk by a junction the account's places are left too, and named: what is
//! deleted has to be where its path says.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mcl_changes::System;

use super::admin_home::{self, Left};
use super::changes::{Win32System, may_delete};
use crate::abilities;

/// In every answer: no other program's exit code, and not Windows' for one that can't start.
const ANSWER: u8 = 8;
/// Something of this account's is there.
const ACCOUNT: u8 = 1;
/// The administrators' folders or their key are there.
const COMPUTER: u8 = 2;
/// This version can't remove them.
const OFF: u8 = 4;
/// The command line isn't one of the three.
const NOT_ASKED: u8 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Look,
    Account,
    Computer,
}

/// The remover's run.
pub fn main(args: &[String]) -> ExitCode {
    let Some(what) = asked(args) else {
        return ExitCode::from(NOT_ASKED);
    };
    // The switch may be typed by hand too: the act asks its own constant, not only the uninstaller.
    let done = if abilities::REMOVE_KEPT {
        match what {
            What::Look => Ok(Left::new()),
            What::Account => account_places().map(|places| remove_places(&places)),
            What::Computer => admin_home::remove(),
        }
    } else {
        Ok(Left::new())
    };
    say(&done);
    let account = account_places().map_or(true, |places| places.iter().any(|p| there(p)));
    ExitCode::from(answer(account, admin_home::any(), abilities::REMOVE_KEPT))
}

fn asked(args: &[String]) -> Option<What> {
    match args {
        [_, _, what] => match what.as_str() {
            "look" => Some(What::Look),
            "account" => Some(What::Account),
            "computer" => Some(What::Computer),
            _ => None,
        },
        _ => None,
    }
}

fn answer(account: bool, computer: bool, can: bool) -> u8 {
    let flag = |on: bool, flag: u8| if on { flag } else { 0 };
    ANSWER | flag(account, ACCOUNT) | flag(computer, COMPUTER) | flag(!can, OFF)
}

/// What is left, for whoever reads the output: nobody may, and that is no reason to stop.
fn say(done: &Result<Left, String>) {
    use std::io::Write;
    let mut out = std::io::stdout().lock();
    match done {
        Ok(left) => {
            for (place, why) in left {
                let _ = writeln!(out, "left {}: {why}", place.display());
            }
        }
        Err(why) => {
            let _ = writeln!(out, "{why}");
        }
    }
}

/// Whether anything is at `path`; what can't be looked at counts as there.
fn there(path: &Path) -> bool {
    !matches!(Win32System::new().file_id(path), Ok(None))
}

/// The account's places, and the logs of runs that had no data folder.
fn account_places() -> Result<Vec<PathBuf>, String> {
    let mut places = crate::own_places::account_places()?;
    places.extend(in_temp(&std::env::temp_dir()));
    Ok(places)
}

/// Mister Cleaner's own in the temporary folder `temp`: `MisterCleaner`, and the log folders
/// `MisterCleaner-<16 hex digits>` (startup.rs).
fn in_temp(temp: &Path) -> Vec<PathBuf> {
    let ours = |name: &str| {
        name.strip_prefix(mcl_ipc::FOLDER).is_some_and(|end| {
            end.is_empty()
                || end.strip_prefix('-').is_some_and(|hex| {
                    hex.len() == 16 && hex.bytes().all(|b| b.is_ascii_hexdigit())
                })
        })
    };
    let Ok(entries) = std::fs::read_dir(temp) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(ours))
        .map(|e| e.path())
        .collect()
}

/// Removes `places` with all they hold; those left, with why. One that a program holds, or that can't be
/// reached, keeps all of them: settings without their undo data, or the other way round, help nobody.
fn remove_places(places: &[PathBuf]) -> Left {
    let mut sys = Win32System::new();
    let mut going = Vec::new();
    let mut stopped = None;
    for place in places {
        match sys.file_id(place) {
            Ok(None) => {}
            Ok(Some(id)) => {
                if let Err(e) = may_delete(place) {
                    stopped.get_or_insert(format!("{}: {e}", place.display()));
                }
                going.push((place.clone(), id));
            }
            Err(e) => {
                stopped.get_or_insert(format!("{}: {e}", place.display()));
            }
        }
    }
    if let Some(why) = stopped {
        let kept = |(place, _)| (place, format!("nothing was removed: {why}"));
        return going.into_iter().map(kept).collect();
    }
    let mut left = Left::new();
    for (place, id) in going {
        if let Err(e) = sys.delete_tree(&place, id) {
            left.push((place, e.to_string()));
        }
    }
    left
}

#[cfg(test)]
mod tests;
