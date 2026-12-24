//! The page's rules on a made-up disk, one test or more for each. No real file is opened.

use std::path::{Path, PathBuf};

use crate::disk::{Fail, Identity};
use crate::fake::{FakeDisk, WRITTEN};
use crate::rules::{Ignore, Match, Problem, Settings, is_plain, is_programs, normal};
use crate::search::{Found, HEAD, Progress, Step, Stop, search, search_within};

mod choice;
mod remove;
mod rules;

/// Compares by content alone and leaves nothing out.
fn by_content(include: &[&str]) -> Settings {
    Settings {
        by: Match {
            name: false,
            size: false,
            date: false,
            content: true,
        },
        ignore: Ignore {
            empty: false,
            hidden: false,
            system: false,
            ..Ignore::default()
        },
        include: include.iter().map(PathBuf::from).collect(),
        exclude: Vec::new(),
    }
}

fn find(disk: &FakeDisk, settings: &Settings) -> Found {
    search(disk, settings, &[], &mut |_| true).expect("a search")
}

/// Each group's paths.
fn paths(found: &Found) -> Vec<Vec<String>> {
    let path = |t: &crate::Twin| t.path.to_string_lossy().into_owned();
    let group = |g: &crate::Group| g.files().iter().map(path).collect();
    found.groups.iter().map(group).collect()
}

/// `n` bytes that differ from place to place.
fn long(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 % 251) as u8).collect()
}

fn opened(disk: &FakeDisk, path: &str) -> bool {
    disk.opened()
        .iter()
        .any(|p| normal(p) == normal(Path::new(path)))
}

#[test]
fn the_same_content_is_found_whatever_the_name() {
    let disk = FakeDisk::new()
        .file(r"D:\Docs\a.txt", "hello")
        .file(r"D:\Docs\More\b.txt", "hello")
        .file(r"D:\Docs\c.txt", "hallo")
        .file(r"D:\Docs\d.txt", "hello!");
    let found = find(&disk, &by_content(&[r"D:\Docs"]));
    assert_eq!(
        paths(&found),
        [[r"D:\Docs\More\b.txt", r"D:\Docs\a.txt"]],
        "one group, by path"
    );
    assert!(found.groups[0].compared());
    assert_eq!((found.files, found.cancelled), (4, false));
    assert_eq!(found.groups[0].extra(), 5);
}

/// Differences after the first part, in the last byte, and none at all.
#[test]
fn every_byte_counts() {
    let whole = long(HEAD as usize * 3 + 11);
    let mut last = whole.clone();
    *last.last_mut().unwrap() ^= 1;
    let mut middle = whole.clone();
    middle[HEAD as usize + 5] ^= 1;
    let disk = FakeDisk::new()
        .file(r"D:\a", &whole)
        .file(r"D:\b", &last)
        .file(r"D:\c", &middle)
        .file(r"D:\d", &whole);
    let found = find(&disk, &by_content(&[r"D:\"]));
    assert_eq!(paths(&found), [[r"D:\a", r"D:\d"]]);
}

/// The bytes decide, not the hash: a file whose bytes become others after it was hashed, with its
/// size and time as before, isn't called equal.
#[test]
fn a_hash_alone_never_decides() {
    let disk = FakeDisk::new()
        .file(r"D:\a", "12345")
        .file(r"D:\b", "12345");
    // Opened once for its hash; the next opening is the comparing.
    disk.before_open(r"D:\b", 1, |d| d.write_unseen(r"D:\b", "12346"));
    let found = find(&disk, &by_content(&[r"D:\"]));
    assert_eq!(paths(&found), Vec::<Vec<String>>::new());
}

/// Files with one hash that fall into two kinds by their bytes make two groups.
#[test]
fn one_hash_two_contents_two_groups() {
    let disk = FakeDisk::new()
        .file(r"D:\a", "same")
        .file(r"D:\b", "same")
        .file(r"D:\c", "same")
        .file(r"D:\d", "same");
    disk.before_open(r"D:\b", 1, |d| {
        d.write_unseen(r"D:\b", "diff");
        d.write_unseen(r"D:\d", "diff");
    });
    let mut groups = paths(&find(&disk, &by_content(&[r"D:\"])));
    groups.sort();
    assert_eq!(groups, [[r"D:\a", r"D:\c"], [r"D:\b", r"D:\d"]]);
}

#[test]
fn a_file_that_changes_meanwhile_is_left_out() {
    // Between the listing and its first opening.
    let disk = FakeDisk::new()
        .file(r"D:\a", "12345")
        .file(r"D:\b", "12345");
    disk.before_open(r"D:\b", 0, |d| assert!(d.write(r"D:\b", "12345")));
    let found = find(&disk, &by_content(&[r"D:\"]));
    assert!(found.groups.is_empty());
    assert_eq!(found.left_out.changed, 1);

    // Between its hash and the comparing; the other two are still equal.
    for gone in [r"D:\a", r"D:\b", r"D:\c"] {
        let disk = FakeDisk::new()
            .file(r"D:\a", "12345")
            .file(r"D:\b", "12345")
            .file(r"D:\c", "12345");
        disk.before_open(gone, 1, move |d| assert!(d.delete(gone)));
        let found = find(&disk, &by_content(&[r"D:\"]));
        let rest: Vec<&str> = [r"D:\a", r"D:\b", r"D:\c"]
            .into_iter()
            .filter(|p| *p != gone)
            .collect();
        assert_eq!(paths(&found), [rest], "{gone}");
        assert_eq!(found.left_out.changed, 1);
    }
}

#[test]
fn name_size_and_date_match_alone_and_together() {
    let later = WRITTEN + 10_000_000;
    let disk = FakeDisk::new()
        .file(r"D:\1\Note.txt", "abc")
        .file(r"D:\2\note.TXT", "xyz")
        .file(r"D:\3\note.txt", "abcd")
        .file(r"D:\4\other.txt", "abc")
        .written(r"D:\2\note.TXT", later)
        .written(r"D:\3\note.txt", later);
    let groups = |name, size, date, content| {
        let mut s = by_content(&[r"D:\"]);
        s.by = Match {
            name,
            size,
            date,
            content,
        };
        let mut found = paths(&find(&disk, &s));
        found.sort();
        let short = |p: String| p[3..4].to_string();
        let text = |g: Vec<String>| g.into_iter().map(short).collect::<String>();
        found.into_iter().map(text).collect::<Vec<_>>()
    };
    assert_eq!(groups(true, false, false, false), ["123"], "name");
    assert_eq!(groups(false, true, false, false), ["124"], "size");
    assert_eq!(groups(false, false, true, false), ["14", "23"], "date");
    assert_eq!(groups(false, false, false, true), ["14"], "content");
    assert_eq!(groups(true, true, false, false), ["12"], "name and size");
    assert_eq!(groups(true, false, true, false), ["23"], "name and date");
    assert_eq!(groups(true, true, true, true), Vec::<String>::new());
}

/// Without the content nothing is called equal, and no file is read.
#[test]
fn without_content_a_group_is_only_possible() {
    let disk = FakeDisk::new()
        .file(r"D:\1\a.txt", "abc")
        .file(r"D:\2\a.txt", "xyz");
    let mut s = by_content(&[r"D:\"]);
    s.by = Match {
        name: true,
        size: true,
        date: false,
        content: false,
    };
    let found = find(&disk, &s);
    assert_eq!(found.groups.len(), 1);
    assert!(!found.groups[0].compared());
}

#[test]
fn what_is_ignored_is_not_opened() {
    let disk = FakeDisk::new()
        .file(r"D:\empty1", "")
        .file(r"D:\empty2", "")
        .file(r"D:\ro1", "read-only")
        .file(r"D:\ro2", "read-only")
        .file(r"D:\hid1", "hidden!")
        .file(r"D:\hid2", "hidden!")
        .file(r"D:\sys1", "system")
        .file(r"D:\sys2", "system")
        .marked(r"D:\ro1", true, false, false)
        .marked(r"D:\ro2", true, false, false)
        .marked(r"D:\hid1", false, true, false)
        .marked(r"D:\hid2", false, true, false)
        .marked(r"D:\sys1", false, false, true)
        .marked(r"D:\sys2", false, false, true);
    let nothing = by_content(&[r"D:\"]).ignore;
    let cases: [(&str, Ignore, &[&str]); 7] = [
        ("nothing", nothing, &["empty1", "hid1", "ro1", "sys1"]),
        (
            "empty",
            Ignore {
                empty: true,
                ..nothing
            },
            &["hid1", "ro1", "sys1"],
        ),
        (
            "read-only",
            Ignore {
                read_only: true,
                ..nothing
            },
            &["empty1", "hid1", "sys1"],
        ),
        (
            "hidden",
            Ignore {
                hidden: true,
                ..nothing
            },
            &["empty1", "ro1", "sys1"],
        ),
        (
            "system",
            Ignore {
                system: true,
                ..nothing
            },
            &["empty1", "hid1", "ro1"],
        ),
        (
            "under 7",
            Ignore {
                under: Some(7),
                ..nothing
            },
            &["hid1", "ro1"],
        ),
        (
            "over 7",
            Ignore {
                over: Some(7),
                ..nothing
            },
            &["empty1", "hid1", "sys1"],
        ),
    ];
    for (what, ignore, want) in cases {
        let mut s = by_content(&[r"D:\"]);
        s.ignore = ignore;
        let mut first: Vec<String> = paths(&find(&disk, &s))
            .into_iter()
            .map(|g| g[0][3..].to_string())
            .collect();
        first.sort();
        assert_eq!(first, want, "{what}");
    }
}

/// Two names of one file are one file, also when a real copy is there as well.
#[test]
fn hard_links_are_never_offered() {
    let disk = FakeDisk::new()
        .file(r"D:\a", "12345")
        .hard_link(r"D:\a", r"D:\a too");
    let found = find(&disk, &by_content(&[r"D:\"]));
    assert!(found.groups.is_empty());
    assert_eq!(found.left_out.names, 1);

    let disk = disk.file(r"D:\copy", "12345");
    let found = find(&disk, &by_content(&[r"D:\"]));
    assert_eq!(paths(&found), [[r"D:\a", r"D:\copy"]]);
    assert_eq!(found.groups[0].extra(), 5, "the copy frees its room");

    // By name and size alone too.
    let disk = FakeDisk::new()
        .file(r"D:\1\a", "12345")
        .hard_link(r"D:\1\a", r"D:\2\a");
    let mut s = by_content(&[r"D:\"]);
    s.by = Match {
        name: true,
        size: true,
        date: false,
        content: false,
    };
    assert!(find(&disk, &s).groups.is_empty());
}

/// A drive without lasting ids: a file with several names could be any of the others.
#[test]
fn where_names_cant_be_told_apart_the_file_is_left_out() {
    let disk = FakeDisk::new()
        .without_ids("E:")
        .file(r"E:\a", "12345")
        .hard_link(r"E:\a", r"E:\b")
        .file(r"E:\c", "12345")
        .file(r"E:\d", "12345");
    let found = find(&disk, &by_content(&[r"E:\"]));
    assert_eq!(paths(&found), [[r"E:\c", r"E:\d"]]);
    assert_eq!(found.left_out.unread, 2);
}

#[test]
fn links_are_neither_offered_nor_followed() {
    let disk = FakeDisk::new()
        .file(r"D:\In\a", "12345")
        .file(r"D:\Out\b", "12345")
        .link(r"D:\In\folder", r"D:\Out")
        .link(r"D:\In\file", r"D:\Out\b")
        .link(r"D:\In\again", r"D:\In");
    let found = find(&disk, &by_content(&[r"D:\In"]));
    assert!(found.groups.is_empty());
    assert_eq!(found.left_out.links, 3);
    assert!(!opened(&disk, r"D:\Out\b"));
    assert_eq!(disk.listed(), [PathBuf::from(r"D:\In")]);
}

#[test]
fn what_is_kept_online_is_never_opened() {
    let disk = FakeDisk::new()
        .file(r"D:\Cloud\here", "12345")
        .online(r"D:\Cloud\there", 5)
        .online(r"D:\Cloud\there too", 5);
    let found = find(&disk, &by_content(&[r"D:\Cloud"]));
    assert!(found.groups.is_empty());
    assert_eq!(found.left_out.online, 2);
    assert!(!opened(&disk, r"D:\Cloud\there"));
}

/// A folder asked for twice, inside another one, or by another spelling is searched once.
#[test]
fn a_folder_is_searched_once() {
    let disk = FakeDisk::new()
        .file(r"D:\Docs\In\a", "12345")
        .link(r"D:\Way", r"D:\Docs");
    for include in [
        vec![r"D:\Docs", r"D:\Docs\In"],
        vec![r"D:\Docs\In", r"D:\Docs"],
        vec![r"D:\Docs", r"d:/DOCS\", r"\\?\D:\Docs"],
        vec![r"D:\Docs", r"D:\Way"],
    ] {
        let found = find(&disk, &by_content(&include));
        assert_eq!(found.files, 1, "{include:?}");
        assert!(found.groups.is_empty());
    }
}

/// A search may be stopped at every place it says how far it is. What it gives then was compared
/// to its end.
#[test]
fn a_search_can_be_stopped_anywhere() {
    let big = long(HEAD as usize * 2);
    let disk = || {
        FakeDisk::new()
            .file(r"D:\1\big", &big)
            .file(r"D:\2\big", &big)
            .file(r"D:\1\small", "12345")
            .file(r"D:\2\small", "12345")
    };
    let settings = by_content(&[r"D:\"]);
    let mut calls = 0;
    let whole = search(&disk(), &settings, &[], &mut |_| {
        calls += 1;
        true
    })
    .unwrap();
    assert_eq!(whole.groups.len(), 2);
    assert!(calls > 5, "{calls}");
    for stop in 0..calls {
        let mut n = 0;
        let found = search(&disk(), &settings, &[], &mut |_| {
            n += 1;
            n <= stop
        })
        .unwrap();
        assert!(found.cancelled, "at {stop}");
        assert_eq!(n, stop + 1, "it stops at once");
        for g in &found.groups {
            assert!(whole.groups.contains(g), "at {stop}");
        }
    }
}

#[test]
fn progress_only_grows_and_ends_whole() {
    let disk = FakeDisk::new()
        .file(r"D:\1\a", long(HEAD as usize * 2))
        .file(r"D:\2\a", long(HEAD as usize * 2))
        .file(r"D:\1\b", "")
        .file(r"D:\2\b", "");
    let mut seen: Vec<Progress> = Vec::new();
    search(&disk, &by_content(&[r"D:\"]), &[], &mut |p| {
        seen.push(p);
        true
    })
    .unwrap();
    assert_eq!(seen[0].step, Step::Folders);
    assert_eq!(seen[0].share(), None);
    let shares: Vec<f32> = seen.iter().filter_map(Progress::share).collect();
    assert!(shares.is_sorted(), "{shares:?}");
    assert_eq!(shares.last(), Some(&1.0));
}

#[test]
fn what_cant_be_read_is_counted_not_hidden() {
    let disk = FakeDisk::new()
        .file(r"D:\a", "12345")
        .file(r"D:\b", "12345")
        .file(r"D:\c", "12345")
        .folder(r"D:\Locked")
        .closed(r"D:\c", Fail::InUse)
        .closed(r"D:\Locked", Fail::Unread);
    let found = find(&disk, &by_content(&[r"D:\", r"F:\Nothing"]));
    assert_eq!(paths(&found), [[r"D:\a", r"D:\b"]]);
    assert_eq!(found.left_out.unread, 3, "the file, the folder, the drive");
}

#[test]
fn too_many_files_are_said_to_be_too_many() {
    let mut disk = FakeDisk::new();
    for i in 0..10 {
        disk = disk.file(&format!(r"D:\{i}"), "12345");
    }
    let s = by_content(&[r"D:\"]);
    let found = search_within(&disk, &s, &[], &mut |_| true, 4).unwrap();
    assert!(found.cut);
    assert_eq!(found.groups[0].files().len(), 4);
    assert!(!find(&disk, &s).cut);
}

/// The most room first.
#[test]
fn groups_come_by_the_room_they_take() {
    let disk = FakeDisk::new()
        .file(r"D:\a1", "123")
        .file(r"D:\a2", "123")
        .file(r"D:\b1", "1234567")
        .file(r"D:\b2", "1234567")
        .file(r"D:\c1", "12")
        .file(r"D:\c2", "12")
        .file(r"D:\c3", "12");
    let found = find(&disk, &by_content(&[r"D:\"]));
    let extra: Vec<u64> = found.groups.iter().map(|g| g.extra()).collect();
    assert_eq!(extra, [7, 4, 3]);
}

/// Random small disks: every pair the search calls equal is equal and two files, and every equal
/// pair is found.
#[test]
fn it_agrees_with_comparing_everything_with_everything() {
    let mut seed = 20_261_224_u64;
    let mut next = |n: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % n
    };
    for round in 0..200 {
        let mut disk = FakeDisk::new();
        let mut files: Vec<(String, String, usize)> = Vec::new();
        for i in 0..2 + next(8) as usize {
            let path = format!(r"D:\{}\{i}", next(3));
            if i > 0 && next(4) == 0 {
                let (of, text, id) = files[next(i as u64) as usize].clone();
                disk = disk.hard_link(&of, &path);
                files.push((path, text, id));
            } else {
                let text = ["", "a", "b", "ab", "bb"][next(5) as usize].to_string();
                disk = disk.file(&path, &text);
                files.push((path, text, i));
            }
        }
        let found = paths(&find(&disk, &by_content(&[r"D:\"])));
        let text = |p: &String| files.iter().find(|f| f.0 == *p).unwrap();
        for g in &found {
            let mut ids: Vec<usize> = g.iter().map(|p| text(p).2).collect();
            ids.sort();
            ids.dedup();
            assert_eq!(ids.len(), g.len(), "round {round}: one file twice");
            assert!(g.iter().all(|p| text(p).1 == text(&g[0]).1));
        }
        for t in ["", "a", "b", "ab", "bb"] {
            let mut ids: Vec<usize> = files.iter().filter(|f| f.1 == t).map(|f| f.2).collect();
            ids.sort();
            ids.dedup();
            let group = found.iter().find(|g| text(&g[0]).1 == t);
            let want = if ids.len() > 1 { ids.len() } else { 0 };
            assert_eq!(group.map_or(0, Vec::len), want, "round {round}, {t:?}");
        }
    }
}

#[test]
fn an_identity_is_the_drive_and_the_file() {
    let a = Identity { volume: 1, id: 7 };
    assert_ne!(a, Identity { volume: 2, id: 7 });
}

/// Files that were never compared may all differ: nothing is said to be free without them.
#[test]
fn files_never_compared_free_nothing() {
    let disk = FakeDisk::new()
        .file(r"D:\A\x", "123")
        .file(r"D:\B\x", "456");
    let mut settings = by_content(&[r"D:\"]);
    settings.by.content = false;
    settings.by.name = true;
    let found = find(&disk, &settings);
    assert_eq!(found.groups.len(), 1);
    assert_eq!(found.groups[0].extra(), 0);
}

/// Another drive with the same numbers, as a copy of a drive has: its folders are counted.
#[test]
fn a_folder_with_the_number_of_another_is_counted() {
    let disk = FakeDisk::new()
        .file(r"D:\Docs\a", "12345")
        .file(r"E:\Docs\a", "12345")
        .same_ids(r"D:\Docs", r"E:\Docs");
    let found = find(&disk, &by_content(&[r"D:\Docs", r"E:\Docs"]));
    assert_eq!((found.groups.len(), found.left_out.twice), (0, 1));
    assert!(!found.whole());
    // The same folder asked for twice is no miss.
    let found = find(&disk, &by_content(&[r"D:\Docs", r"D:\Docs"]));
    assert!(found.whole());
}

#[test]
fn a_cloud_folder_that_cant_be_judged_is_counted() {
    let disk = FakeDisk::new()
        .file(r"D:\Docs\a", "12345")
        .file(r"D:\Docs\Cloud\a", "12345")
        .closed(r"D:\Docs\Cloud", Fail::Cloud);
    let found = find(&disk, &by_content(&[r"D:\Docs"]));
    assert_eq!((found.groups.len(), found.left_out.cloud), (0, 1));
    assert!(!found.whole());
}

#[test]
fn a_folder_to_leave_out_that_isnt_there_is_counted() {
    let disk = FakeDisk::new().file(r"D:\Docs\a", "12345");
    let mut settings = by_content(&[r"D:\Docs"]);
    settings.exclude = vec![PathBuf::from(r"D:\Docs\Gone")];
    assert_eq!(find(&disk, &settings).left_out.not_there, 1);
}
