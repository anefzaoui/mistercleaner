//! The walk's rules on made-up trees.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::fake::Tree;
use crate::report::{LeftOut, MOST_FILES, Report, Tally};
use crate::tree::{MOST_IN_ONE, Row, rows};
use crate::walk::{Ask, Outcome, Progress, What, walk};
use crate::{Kind, Kinds};

fn ask() -> Ask {
    Ask {
        root: "R:/".into(),
        kinds: Kinds::EVERY,
        left_out: Vec::new(),
        threads: 4,
    }
}

fn done(tree: &Tree, ask: &Ask) -> Report {
    match walk(tree, ask, &Progress::default()) {
        Outcome::Done(r) => *r,
        other => panic!("{other:?}"),
    }
}

fn tally(files: u64, bytes: u64) -> Tally {
    Tally {
        files,
        size: bytes,
        on_disk: bytes,
    }
}

/// The number of the folder at `path`.
fn at(r: &Report, path: &str) -> u32 {
    (0..r.folders.len() as u32)
        .find(|i| r.folder_path(*i) == Path::new(path))
        .unwrap()
}

/// The listed files' paths, as shown.
fn listed(r: &Report, kinds: Kinds) -> Vec<PathBuf> {
    let path = |i| r.file_path(&r.files[i]);
    r.largest(kinds).ids.into_iter().map(path).collect()
}

/// The place in the list of the file at `path`.
fn listed_at(r: &Report, path: &str) -> usize {
    let is = |f| r.file_path(f) == Path::new(path);
    r.files.iter().position(is).unwrap()
}

fn left_out(all: &[&str]) -> Vec<LeftOut> {
    let out = |p: &&str| LeftOut {
        path: p.into(),
        id: None,
    };
    all.iter().map(out).collect()
}

fn paths(all: &[&str]) -> Vec<PathBuf> {
    all.iter().map(PathBuf::from).collect()
}

fn sample() -> Tree {
    Tree::new()
        .file("R:/a.jpg", 10)
        .file("R:/one/b.jpg", 20)
        .file("R:/one/c.mp3", 300)
        .file("R:/one/deep/d.zip", 4000)
        .file("R:/two/e.xyz", 50)
        .folder("R:/empty")
}

#[test]
fn everything_is_counted_by_kind_file_and_folder() {
    let r = done(&sample(), &ask());
    assert_eq!(r.total, tally(5, 4380));
    assert_eq!(r.kinds[Kind::Pictures as usize], tally(2, 30));
    assert_eq!(r.kinds[Kind::Music as usize], tally(1, 300));
    assert_eq!(r.kinds[Kind::Archives as usize], tally(1, 4000));
    assert_eq!(r.kinds[Kind::Other as usize], tally(1, 50));
    assert_eq!(r.kinds[Kind::Email as usize], Tally::default());
    assert_eq!(r.folders[at(&r, "R:/one") as usize].total, tally(3, 4320));
    assert_eq!(r.folders[at(&r, "R:/one") as usize].own(), tally(2, 320));
    assert_eq!(
        listed(&r, Kinds::EVERY),
        paths(&[
            "R:/one/deep/d.zip",
            "R:/one/c.mp3",
            "R:/two/e.xyz",
            "R:/one/b.jpg",
            "R:/a.jpg"
        ])
    );
    let pictures = [Kind::Pictures].into_iter().collect();
    assert_eq!(listed(&r, pictures), paths(&["R:/one/b.jpg", "R:/a.jpg"]));
    assert_eq!(r.aside, Default::default());
}

/// However many threads: the same numbers.
#[test]
fn the_number_of_threads_changes_nothing() {
    let mut t = Tree::new();
    for a in 0..12 {
        for b in 0..12 {
            t = t.file(&format!("R:/{a}/{b}/f{a}-{b}.png"), a * 100 + b + 1);
        }
    }
    let one = done(
        &t,
        &Ask {
            threads: 1,
            ..ask()
        },
    );
    for threads in [0, 2, 16] {
        let r = done(&t, &Ask { threads, ..ask() });
        assert_eq!((r.total, r.kinds), (one.total, one.kinds));
        assert_eq!(listed(&r, Kinds::EVERY), listed(&one, Kinds::EVERY));
        assert_eq!(r.folders.len(), one.folders.len());
    }
}

#[test]
fn links_are_not_followed() {
    let t = sample().entry("R:/two/link", What::Link, 0);
    let r = done(&t, &ask());
    assert_eq!((r.total, r.aside.links), (tally(5, 4380), 1));
    let asked = t.asked.lock().unwrap();
    assert!(!asked.contains(&PathBuf::from("R:/two/link")));
}

/// A folder's own two entries for itself and the one it is in.
#[test]
fn a_folder_isnt_in_itself() {
    let t = Tree::new().folder("R:/x/.y");
    let t = t.dot("R:/x", ".").dot("R:/x", "..");
    assert_eq!(done(&t, &ask()).folders.len(), 3);
}

#[test]
fn a_file_with_several_names_counts_once() {
    let t = Tree::new()
        .name_of("R:/a/x.jpg", 7, 100)
        .name_of("R:/b/y.jpg", 7, 100)
        .name_of("R:/b/z.jpg", 7, 100)
        // 64 further: the same part of the memory of numbers seen.
        .name_of("R:/b/other.jpg", 71, 5)
        // No number to trust: each is a file.
        .file("R:/c/1.jpg", 1)
        .file("R:/c/2.jpg", 1);
    let r = done(&t, &ask());
    assert_eq!((r.total, r.aside.more_names), (tally(4, 107), 2));
    assert_eq!(r.files.len(), 4);
}

#[test]
fn what_is_online_only_takes_no_space_and_isnt_opened() {
    let t = Tree::new()
        .file("R:/here.jpg", 10)
        .entry("R:/away.jpg", What::OnlineFile, 5000)
        .entry("R:/cloud", What::OnlineFolder, 0);
    let r = done(&t, &ask());
    assert_eq!(r.total, tally(1, 10));
    let online = Tally {
        files: 1,
        size: 5000,
        on_disk: 0,
    };
    assert_eq!((r.aside.online, r.aside.online_folders), (online, 1));
    assert_eq!(listed(&r, Kinds::EVERY), paths(&["R:/here.jpg"]));
    assert_eq!(*t.asked.lock().unwrap(), paths(&["R:/"]));
}

/// The walk goes on, what the folder gave before it failed counts, and it is said.
#[test]
fn a_folder_that_cant_be_read_is_counted() {
    let t = sample()
        .unread("R:/one")
        .folder("R:/shut")
        .unread("R:/shut");
    let r = done(&t, &ask());
    assert_eq!((r.total, r.aside.unread), (tally(5, 4380), 2));
    assert!(r.folders[at(&r, "R:/shut") as usize].unread);
    assert!(!r.folders[at(&r, "R:/two") as usize].unread);
}

#[test]
fn a_place_that_cant_be_read_is_an_error() {
    let t = Tree::new().unread("R:/");
    let why = walk(&t, &ask(), &Progress::default());
    assert!(matches!(why, Outcome::Unread(w) if w == "access denied"));
    // One that gave something isn't.
    let r = done(&sample().unread("R:/"), &ask());
    assert_eq!((r.total, r.aside.unread), (tally(5, 4380), 1));
    // An empty one is just empty.
    assert_eq!(done(&Tree::new(), &ask()).total, Tally::default());
}

#[test]
fn size_and_space_on_disk_are_apart() {
    let t = Tree::new()
        .file_on_disk("R:/sparse.zip", 1_000_000, 10)
        .file_on_disk("R:/full.zip", 100, 4096);
    let r = done(&t, &ask());
    assert_eq!((r.total.size, r.total.on_disk), (1_000_100, 4106));
    // The one that takes more is first, however long the other is.
    assert_eq!(
        listed(&r, Kinds::EVERY),
        paths(&["R:/full.zip", "R:/sparse.zip"])
    );
}

#[test]
fn only_the_kinds_asked_for_count() {
    let kinds = [Kind::Music, Kind::Other].into_iter().collect();
    let r = done(&sample(), &Ask { kinds, ..ask() });
    assert_eq!(r.total, tally(2, 350));
    assert_eq!(r.kinds[Kind::Pictures as usize], Tally::default());
}

#[test]
fn what_was_left_out_is_passed_over() {
    let t = sample();
    let left_out = left_out(&["R:/one/deep", "R:/a.jpg"]);
    let r = done(&t, &Ask { left_out, ..ask() });
    assert_eq!((r.total, r.aside.left_out), (tally(3, 370), 2));
    let asked = t.asked.lock().unwrap();
    assert!(!asked.contains(&PathBuf::from("R:/one/deep")));
}

/// Leaving out after the walk gives what a new walk without it would.
#[test]
fn leaving_out_after_the_walk_is_as_walking_without_it() {
    let t = sample();
    let mut r = done(&t, &ask());
    let one = at(&r, "R:/one");
    let deep = at(&r, "R:/one/deep");
    let e = listed_at(&r, "R:/two/e.xyz");
    let taken = r.leave_out(&[e, e, 999], &[deep, one, one, 0]);
    // Each once, never the whole; what is in a folder that goes may go before it.
    assert_eq!(taken, left_out(&["R:/two/e.xyz", "R:/one/deep", "R:/one"]));
    assert_eq!(r.leave_out(&[], &[one, deep, 0]), []);
    let left_out = left_out(&["R:/one", "R:/two/e.xyz"]);
    let again = done(&t, &Ask { left_out, ..ask() });
    assert_eq!(
        (r.total, r.kinds, r.aside),
        (again.total, again.kinds, again.aside)
    );
    assert_eq!(listed(&r, Kinds::EVERY), listed(&again, Kinds::EVERY));
    assert_eq!(r.folders[0].children.len(), 2);
}

#[test]
fn only_the_largest_files_are_listed_and_all_are_counted() {
    let n = MOST_FILES as u64 + 50;
    let mut t = Tree::new();
    for i in 0..n {
        // In several folders, so several threads bring theirs.
        t = t.file(&format!("R:/{}/{i}.jpg", i % 7), i + 1);
    }
    t = t.file("R:/small.mp3", 1);
    let r = done(&t, &ask());
    assert_eq!(r.total.files, n + 1);
    let sizes: Vec<u64> = r
        .largest([Kind::Pictures].into_iter().collect())
        .ids
        .iter()
        .map(|i| r.files[*i].size)
        .collect();
    assert_eq!(sizes, (51..=n).rev().collect::<Vec<_>>());
    // The small one is among the largest of its kind, not among the largest of all.
    let music = r.largest([Kind::Music].into_iter().collect());
    assert_eq!((music.ids.len(), music.short), (1, false));
    let all = r.largest(Kinds::EVERY);
    assert_eq!((all.ids.len(), all.short), (MOST_FILES, false));
}

/// Only the largest files of each kind are kept: once some are left out, those that come next aren't
/// known, and the list says so and shows none out of turn.
#[test]
fn a_list_that_lost_files_says_it_is_short() {
    let mut t = Tree::new().file("R:/small.mp3", 1).file("R:/big.mp3", 5000);
    for i in 0..MOST_FILES as u64 {
        t = t.file(&format!("R:/large/{i}.jpg"), 2000 + i);
    }
    // Seven more pictures, not listed.
    for i in 0..7 {
        t = t.file(&format!("R:/{i}.jpg"), 100 + i);
    }
    let mut r = done(&t, &ask());
    let pictures: Kinds = [Kind::Pictures].into_iter().collect();
    assert!(!r.largest(pictures).short);

    // One less: the rest of the list holds, but isn't the 1,000 largest any more.
    let i = listed_at(&r, "R:/large/500.jpg");
    r.leave_out(&[i], &[]);
    let list = r.largest(pictures);
    assert_eq!((list.ids.len(), list.short), (MOST_FILES - 1, true));

    // All that were listed: pictures are left, and none of them is known.
    let large = at(&r, "R:/large");
    r.leave_out(&[], &[large]);
    assert_eq!(r.kinds[Kind::Pictures as usize].files, 7);
    let list = r.largest(pictures);
    assert_eq!((list.ids.len(), list.short), (0, true));
    // Of all kinds: the small one doesn't show, as the pictures between aren't known.
    assert_eq!(listed(&r, Kinds::EVERY), paths(&["R:/big.mp3"]));
    assert!(r.largest(Kinds::EVERY).short);
    // A kind that is listed whole isn't touched.
    assert!(!r.largest([Kind::Music].into_iter().collect()).short);

    // A new walk without the folder knows them.
    let again = done(
        &t,
        &Ask {
            left_out: left_out(&["R:/large"]),
            ..ask()
        },
    );
    let list = again.largest(pictures);
    assert_eq!((list.ids.len(), list.short), (7, false));
}

/// A file with several names stays out under each of them; another drive's file with the same
/// number isn't it.
#[test]
fn a_file_left_out_doesnt_come_back_under_another_name() {
    let t = Tree::new()
        .name_of("R:/first.zip", 7, 100)
        .name_of("R:/second.zip", 7, 100)
        .name_of("R:/other.zip", 8, 50);
    let mut r = done(&t, &ask());
    let i = r.files.iter().position(|f| f.id == Some(7)).unwrap();
    let mut left_out = r.leave_out(&[i], &[]);
    assert_eq!(r.total, tally(1, 50));
    let again = done(
        &t,
        &Ask {
            left_out: left_out.clone(),
            ..ask()
        },
    );
    assert_eq!((again.total, again.aside.left_out), (tally(1, 50), 2));
    if cfg!(windows) {
        left_out[0].path = "S:/first.zip".into();
        assert_eq!(done(&t, &Ask { left_out, ..ask() }).total, tally(2, 150));
    }
}

/// Cancel, pressed while a folder is being listed: no other folder is asked for.
#[test]
fn a_stopped_walk_asks_for_nothing_more() {
    let mut t = sample();
    let progress = Arc::new(Progress::default());
    let p = progress.clone();
    t.hook = Some(Box::new(move |_| p.stop()));
    assert!(matches!(walk(&t, &ask(), &progress), Outcome::Stopped));
    assert_eq!(*t.asked.lock().unwrap(), paths(&["R:/"]));
}

/// A fault in one thread comes out; the others don't wait for it for ever.
#[test]
fn a_panic_ends_the_walk() {
    let mut t = sample();
    t.hook = Some(Box::new(|d| {
        assert!(d != Path::new("R:/two"), "made up");
    }));
    let end = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        walk(&t, &ask(), &Progress::default())
    }));
    assert!(end.is_err());
}

#[test]
fn progress_tells_what_was_counted() {
    let p = Progress::default();
    assert!(matches!(walk(&sample(), &ask(), &p), Outcome::Done(_)));
    assert_eq!(p.now(), (5, 5, 4380));
}

/// Damaged numbers don't wrap round.
#[test]
fn impossible_sizes_stay_at_the_top() {
    let t = Tree::new().file("R:/a.zip", u64::MAX).file("R:/b.zip", 9);
    assert_eq!(done(&t, &ask()).total, tally(2, u64::MAX));
}

// ---- The tree of folders. ----

fn shown(r: &Report, open: &[u32]) -> Vec<(String, usize)> {
    let open: HashSet<u32> = open.iter().copied().collect();
    let name = |row| match row {
        Row::Folder(i) => r.folder_path(i).to_string_lossy().replace('\\', "/"),
        Row::Files(_) => "files".into(),
        Row::Rest(_) => "rest".into(),
    };
    rows(r, &open, None)
        .into_iter()
        .map(|(row, depth)| (name(row), depth))
        .collect()
}

#[test]
fn an_open_folder_shows_what_is_in_it_largest_first() {
    let r = done(&sample(), &ask());
    let row = |s: &str, d: usize| (s.to_string(), d);
    assert_eq!(shown(&r, &[]), [row("R:/", 0)]);
    let one = at(&r, "R:/one");
    assert_eq!(
        shown(&r, &[0, one]),
        [
            row("R:/", 0),
            row("R:/one", 1),
            row("R:/one/deep", 2),
            row("files", 2),
            row("R:/two", 1),
            row("files", 1),
            row("R:/empty", 1),
        ]
    );
    // What is open in a closed folder stays hidden; one with files only has nothing to open.
    assert_eq!(shown(&r, &[one]).len(), 1);
    assert!(!Row::Folder(at(&r, "R:/two")).opens(&r));
}

/// Each folder is as large as the rows in it together.
#[test]
fn the_rows_in_a_folder_add_up_to_it() {
    let mut t = sample();
    for i in 0..MOST_IN_ONE as u64 + 3 {
        t = t.file(&format!("R:/many/{i}/f.jpg"), i + 1);
    }
    let r = done(&t, &ask());
    let open: HashSet<u32> = (0..r.folders.len() as u32).collect();
    let all = rows(&r, &open, None);
    for i in 0..r.folders.len() as u32 {
        if !Row::Folder(i).opens(&r) {
            continue;
        }
        let mut sum = Tally::default();
        for (row, _) in &all {
            if row.parent(&r) == Some(i) {
                sum.join(row.tally(&r));
            }
        }
        assert_eq!(sum, r.folders[i as usize].total, "{:?}", r.folder_path(i));
    }
    let many = at(&r, "R:/many");
    assert_eq!(Row::Rest(many).tally(&r), tally(3, 6));
}

#[test]
fn an_order_holds_inside_each_folder() {
    let r = done(&sample(), &ask());
    let by = |all: &mut Vec<Row>| all.sort_by_key(|a| a.tally(&r).on_disk);
    let open = [0, at(&r, "R:/one")].into();
    let sizes: Vec<u64> = rows(&r, &open, Some(&by))
        .iter()
        .map(|(row, _)| row.tally(&r).on_disk)
        .collect();
    assert_eq!(sizes, [4380, 0, 10, 50, 4320, 320, 4000]);
}

#[test]
fn a_very_deep_tree_is_shown() {
    let depth = 5000;
    let path = format!("R:/{}f.jpg", "d/".repeat(depth));
    let r = done(&Tree::new().file(&path, 1), &ask());
    let open = (0..r.folders.len() as u32).collect();
    assert_eq!(rows(&r, &open, None).len(), depth + 1);
}

#[test]
fn a_rows_number_is_its_own() {
    for i in [0, 1, 77, u32::MAX / 3] {
        for row in [Row::Folder(i), Row::Files(i), Row::Rest(i)] {
            assert_eq!(Row::from_id(row.id()), row);
        }
    }
}
