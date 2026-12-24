//! The kind `sets`: the files go in sets of three, and the caller that is asked before each set
//! ([`Ask::before_set`]) takes its time over one of them. The loop waits there, and between the moves
//! of another set, so that a cut hits both moments. All else is as in `files`, and so is the check: each
//! file is in its place or held, and all of it comes back.

use std::any::Any;

use mcl_changes::{Ask, Left, Preview};

use super::*;

/// The question about a set is open: its intents are on the disk, and nothing of it has moved.
pub(super) const ASKED: &str = "stop: a set asked about, none of it moved";
/// One file of a set has moved, the other two haven't.
pub(super) const BETWEEN: &str = "stop: between the moves of a set";

const SIZE: usize = 3;
/// The set whose question takes its time, and the one that is waited in: that one is in the engine's
/// second portion.
const SLOW: usize = 40;
const HALTED: usize = 90;

fn files_of(set: usize) -> std::ops::Range<usize> {
    set * SIZE..(set + 1) * SIZE
}

/// Every three files together.
pub(super) fn together(preview: Preview) -> Preview {
    let first = |set: usize| (set * SIZE) as u32 + 1;
    (0..FILES / SIZE).fold(preview, |p, set| {
        p.together(first(set), first(set) + SIZE as u32 - 1)
    })
}

/// The caller that takes its time.
pub(super) struct Slow;

impl Ask for Slow {
    fn continue_without_restore_point(&mut self, _: &SysError) -> bool {
        true
    }

    fn before_set(&mut self, set: &[u32]) -> Result<Box<dyn Any>, (Left, String)> {
        // Where the scanner has the first one open, its set is asked about by another number.
        if files_of(SLOW).contains(&(set[0] as usize - 1)) {
            stops::wait(ASKED, &mut log());
        }
        Ok(Box::new(()))
    }
}

/// Called before the engine's calls to Windows.
pub(super) fn before(what: &str, path: &Path, log: &mut File) {
    if what == "take_file" && path == file(files_of(HALTED).start + 1) {
        stops::wait(BETWEEN, log);
    }
}

/// Before the engine opens: what the cut may not have begun is in its place. (Whether the first file of
/// the halted set is away is said only: its move needn't have reached the disk.)
pub(super) fn check(last_step: Option<&str>) {
    let there = |i: usize| std::fs::read(file(i)).is_ok_and(|c| c == content(i));
    let away = |set| files_of(set).filter(|i| !there(*i)).collect::<Vec<usize>>();
    match last_step.map(str::trim) {
        Some(ASKED) => {
            let away = away(SLOW);
            println!("of the set asked about, away: {}", away.len());
            assert!(away.is_empty(), "moved before the answer: {away:?}");
        }
        Some(BETWEEN) => {
            let away = away(HALTED);
            println!("of the set under way, away: {}", away.len());
            assert!(
                away.iter().all(|i| *i == files_of(HALTED).start),
                "moved before its turn: {away:?}"
            );
        }
        _ => {}
    }
}
