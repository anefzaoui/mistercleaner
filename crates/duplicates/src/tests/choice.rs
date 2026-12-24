//! One file of each group always stays.

use super::*;
use crate::choice::{Choice, MOST_AT_ONCE, Refused, Ticked};
use crate::list;

fn three_and_two() -> Found {
    let disk = FakeDisk::new()
        .file(r"D:\a1", "1234567")
        .file(r"D:\a2", "1234567")
        .file(r"D:\a3", "1234567")
        .file(r"D:\b1", "123")
        .file(r"D:\b2", "123");
    find(&disk, &by_content(&[r"D:\"]))
}

#[test]
fn nothing_is_ticked_by_itself() {
    let found = three_and_two();
    let choice = Choice::default();
    assert!(choice.is_empty());
    assert_eq!(choice.plan(&found.groups), Err(Refused::Nothing));
}

#[test]
fn the_last_file_of_a_group_cant_be_ticked() {
    let found = three_and_two();
    let mut c = Choice::default();
    let one = |done, last| Ticked {
        done,
        last,
        ..Ticked::default()
    };
    assert_eq!(c.tick(&found.groups, &[(0, 0)]), one(1, 0));
    assert_eq!(c.tick(&found.groups, &[(0, 2)]), one(1, 0));
    assert_eq!(c.tick(&found.groups, &[(0, 1)]), one(0, 1), "the last one");
    assert!(!c.is_ticked((0, 1)));
    // Another one can stay instead.
    c.untick(&[(0, 0)]);
    assert_eq!(c.tick(&found.groups, &[(0, 1)]), one(1, 0));
    assert_eq!(c.bytes(&found.groups), 14);
    // Ticked again: nothing new, nothing refused.
    assert_eq!(c.tick(&found.groups, &[(0, 1)]), one(0, 0));
}

/// All rows at once: no group loses its last file, and none is picked to stay by the program.
#[test]
fn ticking_everything_ticks_nothing_of_a_group() {
    let found = three_and_two();
    let all: Vec<_> = (0..3).map(|f| (0, f)).chain([(1, 0), (1, 1)]).collect();
    let mut c = Choice::default();
    let t = c.tick(&found.groups, &all);
    assert_eq!((t.done, t.last), (0, 2));
    assert!(c.is_empty());
    // Part of one group with all of the other.
    let t = c.tick(&found.groups, &[(0, 0), (1, 0), (1, 1)]);
    assert_eq!((t.done, t.last), (1, 1));
    // The same file named over and over is one file.
    let t = c.tick(&found.groups, &[(1, 0), (1, 0)]);
    assert_eq!((t.done, t.last), (1, 0));
}

/// The plan counts for itself: a selection that takes all is refused however it was made.
#[test]
fn a_plan_that_leaves_none_cant_be_made() {
    let found = three_and_two();
    let g = &found.groups;
    for all in [
        vec![(1, 0), (1, 1)],
        vec![(0, 0), (1, 0), (1, 1)],
        vec![(0, 0), (0, 1), (0, 2)],
    ] {
        assert_eq!(Choice::forced(&all).plan(g), Err(Refused::NoneStays));
    }
    // Made for other results.
    for other in [vec![(7, 0)], vec![(0, 3)]] {
        assert_eq!(Choice::forced(&other).plan(g), Err(Refused::Unknown));
    }
    let many: Vec<_> = (0..=MOST_AT_ONCE).map(|f| (0, f)).collect();
    assert_eq!(Choice::forced(&many).plan(g), Err(Refused::TooMany));
    let plan = Choice::forced(&[(0, 0), (0, 2), (1, 1)]).plan(g).unwrap();
    assert_eq!((plan.count(), plan.bytes()), (3, 17));
    for (goes, stays) in plan.lines() {
        assert_ne!(goes.path, stays.path);
        assert_eq!(goes.facts.size, stays.facts.size);
    }
}

#[test]
fn a_group_nobody_compared_has_nothing_to_tick() {
    let disk = FakeDisk::new()
        .file(r"D:\1\a", "123")
        .file(r"D:\2\a", "456");
    let mut s = by_content(&[r"D:\"]);
    (s.by.name, s.by.content) = (true, false);
    let found = find(&disk, &s);
    let mut c = Choice::default();
    let t = c.tick(&found.groups, &[(0, 0)]);
    assert_eq!((t.done, t.possible), (0, 1));
    let forced = Choice::forced(&[(0, 0)]);
    assert_eq!(forced.plan(&found.groups), Err(Refused::NotCompared));
}

#[test]
fn a_file_with_another_name_frees_no_room() {
    let disk = FakeDisk::new()
        .file(r"D:\In\a", "12345")
        .file(r"D:\In\b", "12345")
        .hard_link(r"D:\In\a", r"D:\Elsewhere");
    let found = find(&disk, &by_content(&[r"D:\In"]));
    let mut c = Choice::default();
    c.tick(&found.groups, &[(0, 0)]);
    assert_eq!(c.bytes(&found.groups), 0);
    assert_eq!(found.groups[0].extra(), 5, "b can go");
}

#[test]
fn the_list_is_saved_with_every_group_in_lines() {
    let disk = FakeDisk::new()
        .file("D:\\a\t1", "123")
        .file("D:\\b\u{202e}2", "123");
    let found = find(&disk, &by_content(&[r"D:\"]));
    let mut c = Choice::default();
    c.tick(&found.groups, &[(0, 1)]);
    let text = list::text(
        &found.groups,
        &c,
        &|g| format!("{} equal files", g.files().len()),
        &|n| format!("{n} bytes"),
        &|_| "17/12/2026".into(),
    );
    assert_eq!(
        text,
        "Ticked\tName\tFolder\tSize\tBytes\tDate changed\r\n\r\n2 equal files\r\n\
         No\ta\u{fffd}1\tD:\\\t3 bytes\t3\t17/12/2026\r\n\
         Yes\tb\u{fffd}2\tD:\\\t3 bytes\t3\t17/12/2026\r\n"
    );
}

/// On FAT and exFAT the change engine takes no file: none can be ticked there.
#[test]
fn files_without_a_lasting_identity_cant_be_ticked() {
    let disk = FakeDisk::new()
        .file(r"E:\a", "12345")
        .file(r"E:\b", "12345")
        .without_ids("E:");
    let found = find(&disk, &by_content(&[r"E:\"]));
    assert!(found.groups[0].compared() && !found.groups[0].removable());
    let mut c = Choice::default();
    assert_eq!(c.tick(&found.groups, &[(0, 0)]).fixed, 1);
    assert!(c.is_empty());
    let forced = Choice::forced(&[(0, 0)]);
    assert_eq!(
        forced.plan(&found.groups).err(),
        Some(Refused::NotRemovable)
    );
}
