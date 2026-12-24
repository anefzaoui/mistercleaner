//! The crate from the outside: bytes in, figures, map and plan out. The drives are made up; none of
//! this PC's is asked anything.

use std::cell::Cell as Counter;

use crate::made_up::{Dice, Disk, drives};
use crate::*;

fn read(disk: &Disk) -> Analysis {
    analyze(disk, &mut |_| true).expect("an analysis")
}

fn hard_disk() -> Drive {
    Drive {
        name: "D:".into(),
        label: String::new(),
        kind: Kind::HardDisk,
        file_system: "NTFS".into(),
        size: 0,
        free: 0,
        writable: true,
        dirty: Some(false),
        encrypting: Some(false),
    }
}

/// A drive of 100 clusters: a.txt in three pieces with a hole, b.txt whole, c.txt in two pieces that
/// touch, the page file in two.
fn small() -> Disk {
    Disk::new(100)
        .file(
            r"\a.txt",
            &[(Some(10), 5), (None, 11), (Some(20), 5), (Some(40), 2)],
        )
        .file(r"\b.txt", &[(Some(30), 10)])
        .file(r"\c.txt", &[(Some(50), 3), (Some(53), 4)])
        .file(r"\pagefile.sys", &[(Some(60), 4), (Some(70), 4)])
        .file(r"\empty.txt", &[])
}

#[test]
fn the_figures_are_the_ones_defined() {
    let a = read(&small());
    let f = a.figures;
    assert_eq!((f.files, f.fragmented_files), (3, 1));
    assert_eq!((f.clusters, f.fragmented_clusters), (12 + 10 + 7, 12));
    assert_eq!((f.fragments, f.still, f.still_fragmented), (3, 1, 1));
    assert_eq!(f.fragmentation().text(), "41 %", "12 of 29");
    // 0-9, 15-19, 25-29, 42-49, 57-59, 64-69, 74-99.
    assert_eq!((f.free, f.free_runs, f.largest_free), (63, 7, 26));
    let names: Vec<_> = a
        .fragmented
        .iter()
        .map(|f| (&*f.path, f.fragments))
        .collect();
    assert_eq!(names, [(r"\a.txt", 3), (r"\pagefile.sys", 2)]);
    assert_eq!(a.fragmented[1].still, Some(Still::PageFile));
}

#[test]
fn holes_and_touching_extents_split_nothing() {
    let e = |vcn, lcn, len| Extent { vcn, lcn, len };
    assert_eq!(fragments(&[]), 0);
    assert_eq!(fragments(&[e(0, None, 16)]), 0);
    // A compressed file: five clusters stored, eleven saved, and the next five right behind.
    let packed = [e(0, Some(8), 5), e(5, None, 11), e(16, Some(13), 5)];
    assert_eq!(fragments(&packed), 1);
    // The next piece lies before the first: two.
    assert_eq!(fragments(&[e(0, Some(8), 4), e(4, Some(4), 4)]), 2);
}

#[test]
fn a_share_is_never_rounded_to_nothing_or_all() {
    let text = |part, whole| Share { part, whole }.text();
    assert_eq!(text(0, 0), "0 %");
    assert_eq!(text(0, 9), "0 %");
    assert_eq!(text(1, 1000), "under 1 %");
    assert_eq!(text(1, 200), "1 %");
    assert_eq!(text(23, 100), "23 %");
    assert_eq!(text(999, 1000), "99 %");
    assert_eq!(text(9, 9), "100 %");
    assert_eq!(text(u64::MAX / 2, u64::MAX), "50 %");
}

/// The answers come in parts and start before the place asked for: the same as in one.
#[test]
fn parts_make_the_same_drive_as_one_answer() {
    let mut dice = Dice(1);
    for _ in 0..40 {
        let disk = any(&mut dice);
        let whole = read(&disk.clone().parts(1 << 20, 1 << 20));
        assert_eq!(read(&disk.parts(16, 2)), whole);
    }
}

#[test]
fn a_file_with_two_names_counts_once() {
    struct Twice(Disk);
    impl Volume for Twice {
        fn bitmap(&self, from: u64) -> Result<Answer, u32> {
            self.0.bitmap(from)
        }
        fn ntfs(&self) -> Result<Option<Vec<u8>>, u32> {
            self.0.ntfs()
        }
        fn cluster(&self) -> u64 {
            4096
        }
        fn files(&self, each: &mut dyn FnMut(Seen) -> bool) -> Result<(), u32> {
            self.0.files(&mut |f| each(f.clone()) && each(f))
        }
        fn extents(&self, file: &Seen, from: u64) -> Result<Option<Answer>, u32> {
            self.0.extents(file, from)
        }
    }
    assert_eq!(read(&Twice(small())), read(&small()));
}

/// A drive whose answers a test writes itself.
#[derive(Default)]
struct Odds {
    bitmap: Vec<u8>,
    more: bool,
    extents: Vec<u8>,
    extents_more: bool,
    ntfs: Option<Vec<u8>>,
}

fn buffer(numbers: &[i64], rest: &[u8]) -> Vec<u8> {
    let mut b: Vec<u8> = numbers.iter().flat_map(|n| n.to_le_bytes()).collect();
    b.extend(rest);
    b
}

impl Odds {
    /// 64 free clusters and one file with these extents.
    fn file(extents: Vec<u8>) -> Odds {
        Odds {
            bitmap: buffer(&[0, 64], &[0; 8]),
            extents,
            ..Odds::default()
        }
    }
}

impl Volume for Odds {
    fn bitmap(&self, _: u64) -> Result<Answer, u32> {
        let b = self.bitmap.clone();
        Ok(if self.more {
            Answer::More(b)
        } else {
            Answer::Whole(b)
        })
    }
    fn ntfs(&self) -> Result<Option<Vec<u8>>, u32> {
        Ok(self.ntfs.clone())
    }
    fn cluster(&self) -> u64 {
        4096
    }
    fn files(&self, each: &mut dyn FnMut(Seen) -> bool) -> Result<(), u32> {
        let seen = Seen {
            path: r"\odd".into(),
            id: None,
            size: 1,
        };
        each(seen);
        Ok(())
    }
    fn extents(&self, _: &Seen, _: u64) -> Result<Option<Answer>, u32> {
        let b = self.extents.clone();
        Ok(Some(if self.extents_more {
            Answer::More(b)
        } else {
            Answer::Whole(b)
        }))
    }
}

#[test]
fn an_odd_bitmap_ends_the_reading() {
    let ends = |v: Odds| analyze(&v, &mut |_| true).unwrap_err();
    let bitmap = |bitmap: Vec<u8>, more: bool| Odds {
        bitmap,
        more,
        ..Odds::default()
    };
    for (buf, more, odd) in [
        (vec![0; 15], false, Odd::Short),
        (buffer(&[0, 64], &[0; 7]), false, Odd::Short),
        (buffer(&[-8, 64], &[0; 8]), false, Odd::Number),
        (buffer(&[i64::MAX, i64::MAX], &[]), false, Odd::Short),
        (buffer(&[8, 64], &[0; 8]), false, Odd::Start),
        // It gives the same part for ever.
        (buffer(&[0, 640], &[0; 8]), true, Odd::Stuck),
        (buffer(&[0, 640], &[]), true, Odd::Stuck),
    ] {
        let stop = ends(bitmap(buf.clone(), more));
        // A start that is no whole byte is told before the length is looked at.
        let odd = if buf[..8.min(buf.len())] == i64::MAX.to_le_bytes() {
            Odd::Start
        } else {
            odd
        };
        assert_eq!(stop, Stop::Odd(odd), "{buf:?}");
    }
    let mut zone = vec![0; 96];
    zone[16] = 64;
    zone[88] = 65;
    let mut v = Odds::file(vec![0; 16]);
    v.ntfs = Some(zone);
    assert_eq!(ends(v), Stop::Odd(Odd::Outside));
}

/// One file's odd answer costs that file alone, and it is told.
#[test]
fn a_file_with_an_odd_answer_is_counted_as_unread() {
    for (what, extents, more) in [
        ("cut", buffer(&[1, 0, 4], &[]), false),
        ("fewer than it says", buffer(&[9, 0, 4, 0], &[]), false),
        ("outside the drive", buffer(&[1, 0, 4, 61], &[]), false),
        ("far outside", buffer(&[1, 0, 4, i64::MAX], &[]), false),
        ("a place below none", buffer(&[1, 0, 4, -2], &[]), false),
        ("empty extent", buffer(&[1, 0, 0, 5], &[]), false),
        ("backwards", buffer(&[2, 0, 4, 0, 3, 9], &[]), false),
        ("starts too late", buffer(&[1, 4, 8, 0], &[]), false),
        ("for ever the same", buffer(&[1, 0, 4, 0], &[]), true),
    ] {
        let v = Odds {
            extents_more: more,
            ..Odds::file(extents)
        };
        let a = analyze(&v, &mut |_| true).unwrap();
        assert_eq!((a.figures.unread, a.figures.files), (1, 0), "{what}");
    }
    let whole = Odds::file(buffer(&[1, 0, 4, 60], &[]));
    assert_eq!(read_odds(&whole).figures.files, 1, "the last clusters");
}

fn read_odds(v: &Odds) -> Analysis {
    analyze(v, &mut |_| true).unwrap()
}

/// Any bytes at all give an answer or an error, never a panic.
#[test]
fn any_bytes_are_survived() {
    let mut dice = Dice(9);
    for _ in 0..20_000 {
        let n = dice.below(80);
        let noise: Vec<u8> = (0..n)
            // Mostly small numbers: the ones that nearly fit.
            .map(|i| {
                if i % 8 == 0 {
                    dice.below(70) as u8
                } else {
                    u8::from(dice.below(40) == 0)
                }
            })
            .collect();
        let odd = Odds {
            bitmap: if dice.below(2) == 0 {
                noise.clone()
            } else {
                buffer(&[0, 64], &[7; 8])
            },
            extents: noise,
            ..Odds::default()
        };
        if let Ok(a) = analyze(&odd, &mut |_| true) {
            cells(&a, 7);
            let _ = plan(&hard_disk(), &a);
        }
    }
}

#[test]
fn a_reading_can_be_cancelled_at_every_look() {
    let mut disk = Disk::new(5000).parts(16, 2);
    for i in 0..200 {
        disk = disk.file(&format!(r"\{i}"), &[(Some(i * 20), 10)]);
    }
    // A file in many parts: two extents an answer, so a look after each but the last.
    let pieces: Vec<_> = (0..40).map(|i| (Some(4100 + i * 20), 10)).collect();
    disk = disk.file(r"\many", &pieces);
    let looks = Counter::new(0);
    analyze(&disk, &mut |_| {
        looks.set(looks.get() + 1);
        true
    })
    .unwrap();
    let all = looks.get();
    assert!(all > 27, "{all}");
    for stop_at in 1..=all {
        looks.set(0);
        let got = analyze(&disk, &mut |_| {
            looks.set(looks.get() + 1);
            looks.get() < stop_at
        });
        assert_eq!(got, Err(Stop::Cancelled));
        assert_eq!(looks.get(), stop_at, "it stops at once");
    }
}

#[test]
fn the_progress_ends_at_the_clusters_in_use() {
    let mut last = None;
    analyze(&small(), &mut |p| {
        last = Some(p);
        true
    })
    .unwrap();
    let last = last.unwrap();
    assert_eq!((last.files, last.clusters, last.of), (5, 37, 37));
}

#[test]
fn what_stays_where_it_is() {
    for (path, why) in [
        (r"\pagefile.sys", Some(Still::PageFile)),
        (r"\PageFile.SYS", Some(Still::PageFile)),
        (r"\swapfile.sys", Some(Still::PageFile)),
        (r"\hiberfil.sys", Some(Still::Hibernation)),
        (r"\$MFT", Some(Still::FileTable)),
        (r"\$MFTMirr", Some(Still::FileTable)),
        (r"\$LogFile", Some(Still::FileSystem)),
        (r"\$Extend\$UsnJrnl:$J", Some(Still::FileSystem)),
        (r"\$Secure:$SDS", Some(Still::FileSystem)),
        (
            r"\System Volume Information\{1}{2}",
            Some(Still::RestorePoints),
        ),
        (r"\bootmgr", Some(Still::Boot)),
        (r"\Boot\BCD", Some(Still::Boot)),
        (r"\EFI\Microsoft\Boot\bootmgfw.efi", Some(Still::Boot)),
        (r"\ldlinux.sys", Some(Still::Boot)),
        // A person's own files with such names, and folders that only look like NTFS' own.
        (r"\Old\pagefile.sys", None),
        (r"\Documents\bootmgr", None),
        (r"\Boots\a.jpg", None),
        (r"\boot", None),
        (r"\$Recycle.Bin\S-1-5-21\a.txt", None),
        (r"\$WinREAgent\a.bin", None),
        (r"\Users\someone\a.txt", None),
    ] {
        assert_eq!(still(path), why, "{path}");
    }
}

#[test]
fn a_block_shows_the_worst_in_it() {
    let disk = small().file(r"\$MFT", &[(Some(80), 5)]).taken(90..92);
    let a = read(&disk);
    let shown: Vec<State> = cells(&a, 10).iter().map(Cell::shows).collect();
    use State::*;
    assert_eq!(
        shown,
        [
            Free, Fragmented, Fragmented, Whole, Fragmented, Whole, Still, Still, Table, Still
        ]
    );
    let c = &cells(&a, 10)[4];
    assert_eq!(c.at, 40..50);
    assert_eq!((c.clusters(Fragmented), c.clusters(Free)), (2, 8));
    // Two blocks, asked by what lies in them.
    assert_eq!(fragmented_in(&a, &(0..10)), [0; 0]);
    assert_eq!(fragmented_in(&a, &(20..21)), [0]);
    assert_eq!(fragmented_in(&a, &(41..61)), [0, 1]);
}

/// A small drive with files anywhere on it.
fn any(dice: &mut Dice) -> Disk {
    let clusters = dice.from(1..3000);
    let zone = dice.below(clusters);
    let mut disk = Disk::new(clusters)
        .parts(dice.from(16..64) as usize, dice.from(2..5) as usize)
        .zone(Some(zone..dice.from(zone..clusters + 1)));
    let mut at = 0;
    let mut runs = Vec::new();
    loop {
        at += [0, 0, 1, 30][dice.below(4) as usize] * dice.below(6);
        let len = dice.from(1..40);
        if at + len > clusters {
            break;
        }
        runs.push((at, len));
        at += len;
    }
    for i in (1..runs.len()).rev() {
        runs.swap(i, dice.below(i as u64 + 1) as usize);
    }
    let mut n = 0;
    while !runs.is_empty() {
        let mut extents = Vec::new();
        for _ in 0..dice.from(1..7) {
            if dice.below(5) == 0 {
                extents.push((None, dice.from(1..20)));
            }
            if let Some((l, len)) = runs.pop() {
                extents.push((Some(l), len));
            }
        }
        n += 1;
        let path = match dice.below(12) {
            0 => r"\$MFT".to_string(),
            1 => r"\hiberfil.sys".to_string(),
            _ => format!(r"\{n}.txt"),
        };
        disk = if dice.below(10) == 0 {
            extents
                .iter()
                .filter_map(|e| Some((e.0?, e.1)))
                .fold(disk, |d, (l, n)| d.taken(l..l + n))
        } else {
            disk.file(&path, &extents)
        };
    }
    disk
}

/// For any drive: the blocks are the whole drive, each cluster once, and agree with the bitmap.
#[test]
fn the_blocks_are_the_drive() {
    let mut dice = Dice(3);
    for _ in 0..300 {
        let a = read(&any(&mut dice));
        let clusters = a.bitmap.clusters();
        let most = dice.from(1..900) as usize;
        let cells = cells(&a, most);
        assert_eq!(cells.len() as u64, clusters.min(most as u64));
        let mut at = 0;
        for (i, c) in cells.iter().enumerate() {
            assert_eq!(c.at.start, at);
            assert!(c.at.end > at);
            at = c.at.end;
            let sum: u64 = State::ALL.iter().map(|s| c.clusters(*s)).sum();
            let size = c.at.end - c.at.start;
            assert_eq!(sum, size);
            assert_eq!(c.clusters(State::Free), size - a.bitmap.used(c.at.clone()));
            for x in c.at.clone() {
                assert_eq!(cell_at(x, cells.len(), clusters), i);
            }
        }
        assert_eq!(at, clusters);
        let total = |s| cells.iter().map(|c| c.clusters(s)).sum::<u64>();
        assert_eq!(total(State::Fragmented), a.figures.fragmented_clusters);
        assert_eq!(total(State::Free), a.figures.free);
    }
}

/// For any drive, the plan carried out on paper, cluster by cluster: every move goes to a free
/// cluster outside the zone, no two to the same one; the file is in one piece after it, with the
/// same content; every other file is where it was; and what stays has no room or a reason.
#[test]
fn a_plan_joins_files_and_touches_nothing_else() {
    let mut dice = Dice(5);
    let mut moved = 0;
    for _ in 0..600 {
        let a = read(&any(&mut dice));
        let p = plan(&hard_disk(), &a).unwrap();
        let mut to_taken = std::collections::HashSet::new();
        let mut clusters = 0;
        for m in &p.moves {
            let f = &a.fragmented[m.file];
            assert_eq!(f.still, None);
            // Each cluster of the file on the drive, in its order, goes to the next free one.
            let mine: Vec<(u64, u64)> = f
                .extents
                .iter()
                .filter_map(|e| Some((e.vcn, e.lcn?, e.len)))
                .flat_map(|(v, l, n)| (0..n).map(move |i| (v + i, l + i)))
                .collect();
            let planned: Vec<(u64, u64, u64)> = m
                .pieces
                .iter()
                .flat_map(|p| (0..p.len).map(move |i| (p.vcn + i, p.from + i, p.to + i)))
                .collect();
            let from: Vec<(u64, u64)> = planned.iter().map(|x| (x.0, x.1)).collect();
            assert_eq!(from, mine);
            for (i, (.., to)) in planned.iter().enumerate() {
                assert_eq!(*to, m.to + i as u64, "in one piece");
                assert_eq!(a.bitmap.used(*to..to + 1), 0, "free");
                assert!(*to < a.bitmap.clusters());
                assert!(!a.zone.contains(to), "outside the zone");
                assert!(to_taken.insert(*to), "used once");
            }
            clusters += mine.len() as u64;
        }
        assert_eq!(p.clusters, clusters);
        moved += p.moves.len();
        // Each fragmented file is planned or stays, once.
        let mut all: Vec<usize> = p.moves.iter().map(|m| m.file).collect();
        all.extend(p.stay.iter().map(|s| s.0));
        all.sort_unstable();
        assert_eq!(all, (0..a.fragmented.len()).collect::<Vec<_>>());
        // What had no room has none now either: no run left is long enough.
        let mut longest = 0;
        let mut run = 0;
        for c in 0..a.bitmap.clusters() {
            let free =
                a.bitmap.used(c..c + 1) == 0 && !a.zone.contains(&c) && !to_taken.contains(&c);
            run = if free { run + 1 } else { 0 };
            longest = longest.max(run);
        }
        for (i, why) in &p.stay {
            let f = &a.fragmented[*i];
            match why {
                Stay::Still(s) => assert_eq!(f.still, Some(*s)),
                Stay::NoRoom => assert!(f.clusters() > longest),
            }
        }
    }
    assert!(moved > 300, "the drives have something to move: {moved}");
}

/// The bitmap was read before a file came to lie there: the file wins.
#[test]
fn a_place_a_file_was_read_at_is_not_free() {
    let mut a = read(&small());
    a.bitmap = Bitmap::free(100);
    let p = plan(&hard_disk(), &a).unwrap();
    let [m] = &p.moves[..] else {
        panic!("{p:?}");
    };
    // 0-9, 15-19, 25-29, 42-49, 57-59, 64-69 are too short for 12.
    assert_eq!(m.to, 74);
}

#[test]
fn the_smallest_run_that_fits_is_taken() {
    let disk = Disk::new(100)
        .file(r"\a", &[(Some(0), 2), (Some(4), 2)])
        .file(r"\b", &[(Some(30), 1)])
        .file(r"\c", &[(Some(36), 1)])
        .file(r"\d", &[(Some(41), 1)]);
    let p = plan(&hard_disk(), &read(&disk)).unwrap();
    // Runs: 2-3, 6-29, 31-35, 37-40 (four), 42-99.
    assert_eq!(p.moves[0].to, 37);
    assert!(!p.low_space);
}

#[test]
fn no_plan_for_an_ssd_or_what_isnt_known() {
    let base = hard_disk;
    assert_eq!(refused(&base()), None);
    for (no, drive) in [
        (
            No::Ssd,
            Drive {
                kind: Kind::Ssd,
                ..base()
            },
        ),
        (
            No::KindNotKnown,
            Drive {
                kind: Kind::Unknown,
                ..base()
            },
        ),
        (
            No::NotWritable,
            Drive {
                writable: false,
                ..base()
            },
        ),
        (
            No::FileSystem,
            Drive {
                file_system: "exFAT".into(),
                ..base()
            },
        ),
        (
            No::FileSystem,
            Drive {
                file_system: "ReFS".into(),
                ..base()
            },
        ),
        (
            No::FileSystem,
            Drive {
                file_system: String::new(),
                ..base()
            },
        ),
        (
            No::MarkedForCheck,
            Drive {
                dirty: Some(true),
                encrypting: None,
                ..base()
            },
        ),
        (
            No::Encrypting,
            Drive {
                encrypting: Some(true),
                dirty: None,
                ..base()
            },
        ),
        (
            No::NotSure,
            Drive {
                dirty: None,
                ..base()
            },
        ),
        (
            No::NotSure,
            Drive {
                encrypting: None,
                ..base()
            },
        ),
    ] {
        assert_eq!(refused(&drive), Some(no));
        assert_eq!(plan(&drive, &read(&small())), Err(no));
    }
    assert_eq!(Kind::from_seek_penalty(None), Kind::Unknown);
    assert_eq!(Kind::from_seek_penalty(Some(false)), Kind::Ssd);
    assert_eq!(Kind::from_seek_penalty(Some(true)), Kind::HardDisk);
}

/// The page's drives: each file is there in the pieces it was given, on clusters of its own.
#[test]
fn the_made_up_drives_hold_together() {
    for m in drives() {
        let name = &m.drive.name;
        let a = read(&*m.disk);
        let f = a.figures;
        assert_eq!(f.unread, 0, "{name}");
        assert_eq!(f.free * a.cluster, m.drive.free, "{name}");
        // No two files on one cluster.
        let known: u64 = a.runs.iter().map(|r| r.0.end - r.0.start).sum();
        assert_eq!(known + f.free, a.bitmap.clusters(), "{name}");
        assert!(a.runs.iter().all(|r| r.0.end <= a.bitmap.clusters()));
    }
    let data = &drives()[1];
    let a = read(&data.disk);
    assert_eq!(a.fragmented.len(), 24);
    let p = plan(&data.drive, &a).unwrap();
    assert!(!p.moves.is_empty());
    let stays = |w| p.stay.iter().any(|s| s.1 == w);
    assert!(stays(Stay::Still(Still::PageFile)));
    assert!(
        plan(&drives()[2].drive, &read(&drives()[2].disk))
            .unwrap()
            .low_space
    );
}
