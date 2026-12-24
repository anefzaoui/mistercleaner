use std::collections::HashSet;

use crate::drives::{Drive, GIB, Kind, MIB, Medium, Never, NotNow, Uses};
use crate::fake::{FakeDisk, FakeNotes, note, only_ours};
use crate::fill::{End, Filler, Go, Report, Sizes, Step, Work, wipe};
use crate::notes::{NoteFolder, Notes, is_volume};
use crate::plan::{NoPlan, Times, What, plan};
use crate::tidy::{Left, Tidied, clear, tidy};
use crate::{Disk, Fault, FolderName, file_name, file_number, fresh};

const UNIT: u64 = 1024;

/// Three places stay free; files of four places, on the drive itself after every two.
fn work(times: u32) -> Work {
    Work {
        reserve: 3 * UNIT,
        times,
        seed: 7,
        sizes: Sizes {
            block: UNIT,
            file: 4 * UNIT,
            flush: 2 * UNIT,
        },
    }
}

/// A drive of 20 places, 6 of them the person's.
fn drive() -> FakeDisk {
    FakeDisk::new(UNIT, 20, 6)
}

fn run(disk: &FakeDisk, notes: &mut FakeNotes, times: u32) -> Report {
    wipe(&mut disk.clone(), notes, &note(1), work(times), &mut |_| {
        Go::On
    })
}

/// The bytes that really were written over on the drive itself, which is all a report may claim.
fn really(disk: &FakeDisk) -> u64 {
    (20 - disk.wiped(0)) as u64 * UNIT
}

/// Nothing of ours on the drive, nothing of the person's gone.
fn as_before(disk: &FakeDisk) {
    assert!(!disk.has_folder());
    assert_eq!((disk.persons_places(), disk.free_places()), (6, 14));
}

#[test]
fn all_free_space_but_the_reserve_is_written_over() {
    for times in [1, 3, 7] {
        let (disk, mut notes) = (drive(), FakeNotes::default());
        let r = run(&disk, &mut notes, times);
        let whole = Report {
            end: End::Done,
            reached: 11 * UNIT,
            finished: 11 * UNIT,
            left: None,
        };
        assert_eq!(r, whole);
        // Really on the drive that often, and nothing more or less than that.
        assert_eq!((disk.wiped(times), disk.wiped(0)), (11, 9));
        assert_eq!(disk.0.borrow().least_free, 3 * UNIT);
        as_before(&disk);
        assert!(notes.notes.is_empty());
    }
}

/// A cut in the middle of anything, then a start: whichever call it was, the drive is as before,
/// and nothing is left to remember.
#[test]
fn after_a_cut_anywhere_the_next_start_removes_everything() {
    let whole = drive();
    run(&whole, &mut FakeNotes::default(), 3);
    let calls = whole.calls();
    assert!(calls > 60);
    let mut there = 0;
    for at in 1..=calls {
        let (disk, mut notes) = (drive(), FakeNotes::default());
        disk.0.borrow_mut().gone_at = Some(at);
        let r = run(&disk, &mut notes, 3);
        assert!(
            matches!(r.end, End::Failed(Fault::Gone)) || r.left.is_some(),
            "call {at}: {r:?}"
        );
        assert_eq!(r.reached, really(&disk), "call {at}");
        if disk.has_folder() {
            there += 1;
            assert_eq!(
                notes.notes,
                [note(1)],
                "call {at}: a folder nobody knows of"
            );
            assert_eq!(r.left, Some(Left::Fault(Fault::Gone)), "call {at}");
            assert!(only_ours(&disk.names()));
        }
        // Not connected at the next start: the note waits.
        if !notes.notes.is_empty() {
            let waits = tidy(&mut notes, &mut |_| None).unwrap();
            assert_eq!(waits.waiting, 1);
            assert_eq!(notes.notes.len(), 1);
        }
        disk.plug_in();
        let mut again = notes.clone();
        tidy(&mut again, &mut |_| Some(Box::new(disk.clone()))).unwrap();
        as_before(&disk);
        assert!(again.notes.is_empty(), "call {at}");
        // Cut again while it tidies up: the start after that does the rest.
        if at == calls / 2 {
            let (disk, mut notes) = (drive(), FakeNotes::default());
            disk.0.borrow_mut().gone_at = Some(at);
            run(&disk, &mut notes, 3);
            disk.plug_in();
            disk.0.borrow_mut().gone_at = Some(disk.calls() + 3);
            let cut = tidy(&mut notes, &mut |_| Some(Box::new(disk.clone()))).unwrap();
            assert_eq!((cut.waiting, notes.notes.len()), (1, 1));
            disk.plug_in();
            tidy(&mut notes, &mut |_| Some(Box::new(disk.clone()))).unwrap();
            as_before(&disk);
        }
    }
    assert!(there > 50, "{there}");
}

/// Any one call that fails ends it with everything removed, or with the note kept.
#[test]
fn a_failure_anywhere_leaves_nothing_unknown() {
    let whole = drive();
    run(&whole, &mut FakeNotes::default(), 2);
    for fault in [Fault::Refused, Fault::InUse, Fault::Full, Fault::Other(23)] {
        for at in 1..=whole.calls() {
            let (disk, mut notes) = (drive(), FakeNotes::default());
            disk.0.borrow_mut().fails_at = Some((at, fault));
            let r = run(&disk, &mut notes, 2);
            assert_eq!(disk.has_folder(), r.left.is_some(), "{fault:?} at {at}");
            assert_eq!(r.reached, really(&disk), "{fault:?} at {at}");
            assert!(
                !disk.has_folder() || notes.notes.len() == 1,
                "{fault:?} at {at}"
            );
            disk.plug_in();
            tidy(&mut notes, &mut |_| Some(Box::new(disk.clone()))).unwrap();
            as_before(&disk);
        }
    }
}

#[test]
fn a_stop_is_heard_before_the_next_block_and_removes_everything() {
    let all = 3 * 11;
    for after in 0..all {
        let (disk, mut notes) = (drive(), FakeNotes::default());
        let mut asked = 0;
        let r = wipe(
            &mut disk.clone(),
            &mut notes,
            &note(1),
            work(3),
            &mut |_| {
                asked += 1;
                if asked > after { Go::Stop } else { Go::On }
            },
        );
        assert_eq!((r.end, asked), (End::Stopped, after + 1));
        // What was only in Windows' memory isn't claimed.
        let there = if after < 11 { after / 2 * 2 } else { 11 };
        assert_eq!((r.reached, really(&disk)), (there * UNIT, there * UNIT));
        assert_eq!((r.finished, r.left), (0, None));
        as_before(&disk);
        assert!(notes.notes.is_empty());
    }
}

#[test]
fn it_says_how_far_it_is_and_never_goes_back() {
    let mut steps: Vec<Step> = Vec::new();
    wipe(
        &mut drive(),
        &mut FakeNotes::default(),
        &note(1),
        work(3),
        &mut |s| {
            steps.push(s);
            Go::On
        },
    );
    assert_eq!(steps.len(), 33);
    for (i, s) in steps.iter().enumerate() {
        let want = Step {
            time: i as u32 / 11 + 1,
            times: 3,
            done: i as u64 * UNIT,
            all: 33 * UNIT,
        };
        assert_eq!(*s, want);
    }
}

#[test]
fn a_full_drive_is_left_alone() {
    // Less than the reserve and one block free: no folder, no note.
    for used in [17, 18, 20] {
        let (disk, mut notes) = (FakeDisk::new(UNIT, 20, used), FakeNotes::default());
        let r = run(&disk, &mut notes, 1);
        assert_eq!((r.end, r.reached), (End::NoRoom, 0));
        assert_eq!(disk.calls(), 1, "only its room was asked");
        assert!(notes.notes.is_empty());
    }
}

/// An account that may use less than what is free: it ends at its limit, as done.
#[test]
fn less_room_than_windows_said_ends_the_filling() {
    let (disk, mut notes) = (drive(), FakeNotes::default());
    disk.0.borrow_mut().limit = Some(5);
    let r = run(&disk, &mut notes, 3);
    assert_eq!((r.end, r.reached), (End::Done, 5 * UNIT));
    assert_eq!(disk.wiped(3), 5);
    as_before(&disk);
}

/// A drive whose free room never gets less can't make it write for ever.
#[test]
fn it_never_writes_more_than_was_free_at_the_start() {
    let (disk, mut notes) = (drive(), FakeNotes::default());
    disk.0.borrow_mut().never_less = Some(12 * UNIT);
    let r = run(&disk, &mut notes, 1);
    assert_eq!((r.end, r.reached), (End::Done, 9 * UNIT));
}

/// Another program takes the room kept for Windows, at any moment: ours goes back at once.
#[test]
fn room_is_given_back_when_windows_needs_it() {
    let whole = drive();
    run(&whole, &mut FakeNotes::default(), 3);
    let mut gave = 0;
    for at in 1..whole.calls() {
        let (disk, mut notes) = (drive(), FakeNotes::default());
        // All three of the reserve.
        disk.0.borrow_mut().taken_at = Some((at, 3));
        let mut least = Vec::new();
        let seen = disk.clone();
        let r = wipe(
            &mut disk.clone(),
            &mut notes,
            &note(1),
            work(3),
            &mut |_| {
                least.push(seen.free_places());
                Go::On
            },
        );
        assert_eq!((r.end, r.left), (End::Done, None), "call {at}");
        // Seen at most once below half the reserve: before the next write it is back.
        assert!(least.iter().filter(|n| **n < 2).count() <= 1, "call {at}");
        assert!(r.finished <= r.reached);
        gave += usize::from(r.finished < r.reached);
        assert_eq!((disk.persons_places(), disk.free_places()), (9, 11));
        assert!(!disk.has_folder());
    }
    assert!(gave > 10, "{gave}");
}

#[test]
fn without_a_note_nothing_is_made() {
    let disk = drive();
    let mut notes = FakeNotes {
        refuses: true,
        ..FakeNotes::default()
    };
    assert_eq!(run(&disk, &mut notes, 1).end, End::NoNote);
    assert!(!disk.has_folder());
    assert_eq!(disk.calls(), 1);
}

#[test]
fn a_folder_that_is_there_is_never_used_nor_removed() {
    let (disk, mut notes) = (drive(), FakeNotes::default());
    disk.put(&file_name(1), true);
    let r = run(&disk, &mut notes, 1);
    assert_eq!((r.end, r.left), (End::Failed(Fault::Exists), None));
    assert_eq!(disk.names(), [file_name(1)]);
    assert!(notes.notes.is_empty());
}

#[test]
fn a_file_somebody_holds_is_tried_again_at_the_next_start() {
    let (disk, mut notes) = (drive(), FakeNotes::default());
    disk.0.borrow_mut().held = true;
    let r = run(&disk, &mut notes, 1);
    assert_eq!(r.end, End::Done);
    assert_eq!(r.left, Some(Left::Fault(Fault::InUse)));
    assert_eq!(notes.notes.len(), 1);
    let open = |disk: &FakeDisk| Some(Box::new(disk.clone()) as Box<dyn Disk>);
    let still = tidy(&mut notes, &mut |_| open(&disk)).unwrap();
    assert_eq!(still.left, [(note(1), Left::Fault(Fault::InUse))]);
    disk.plug_in();
    let done = tidy(&mut notes, &mut |_| open(&disk)).unwrap();
    assert_eq!(
        done,
        Tidied {
            removed: 1,
            ..Tidied::default()
        }
    );
    as_before(&disk);
    assert!(notes.notes.is_empty());
}

/// Only plain files with exactly our names go: everything else in the folder stays, and with it
/// the folder.
#[test]
fn what_isnt_ours_stays() {
    let disk = drive();
    for (name, plain) in [
        ("wipe-000001.tmp", true),
        ("wipe-000002.tmp", false),
        ("holiday.jpg", true),
        ("wipe-1.tmp", true),
        ("WIPE-000003.tmp", true),
        ("wipe-000003.tmp.jpg", true),
    ] {
        disk.put(name, plain);
    }
    assert_eq!(clear(&mut disk.clone()), Err(Left::Others(5)));
    let left = disk.names();
    assert_eq!(left.len(), 5);
    assert!(!left.contains(&file_name(1)));
}

#[test]
fn a_link_in_our_folders_place_is_never_followed() {
    let disk = drive();
    disk.make_link();
    let mut notes = FakeNotes {
        notes: vec![note(1)],
        ..FakeNotes::default()
    };
    let r = tidy(&mut notes, &mut |_| Some(Box::new(disk.clone()))).unwrap();
    assert_eq!(r.left, [(note(1), Left::Fault(Fault::Link))]);
    assert!(disk.has_folder());
}

#[test]
fn a_files_name_is_its_number_and_nothing_else_is() {
    for n in [1, 9, 999_999, 1_000_000, u32::MAX] {
        assert_eq!(file_number(&file_name(n)), Some(n));
    }
    for not in [
        "",
        "wipe-000000.tmp",
        "wipe-+00001.tmp",
        "wipe-0000001.tmp",
        "wipe-00001.tmp",
        "wipe-4294967296.tmp",
        "wipe-000001.tmp ",
        r"..\wipe-000001.tmp",
    ] {
        assert_eq!(file_number(not), None, "{not:?}");
    }
}

#[test]
fn a_folders_name_is_new_each_time() {
    let names: HashSet<String> = (0..100)
        .map(|_| fresh().expect("random numbers").0.to_string())
        .collect();
    assert_eq!(names.len(), 100);
    let name = FolderName::from_bytes([0xAB; 16]);
    assert_eq!(
        name.to_string(),
        "Mister Cleaner wipe abababababababababababababababab"
    );
    assert_eq!(FolderName::from_digits(name.digits()), Some(name));
    for not in [
        "",
        "ab",
        r"..\..\abababababababababababababab",
        &"AB".repeat(16),
    ] {
        assert_eq!(FolderName::from_digits(not), None, "{not:?}");
    }
}

/// Nothing in the data repeats, in one block or from one to the next, and its bytes are spread
/// evenly: there is nothing in it to make smaller.
#[test]
fn the_data_cant_be_made_smaller() {
    let mut filler = Filler::new(0, 1 << 16);
    let (mut seen, mut bytes) = (HashSet::new(), [0u32; 256]);
    for _ in 0..4 {
        for eight in filler.next_block().as_chunks::<8>().0 {
            assert!(seen.insert(*eight));
            eight.iter().for_each(|b| bytes[usize::from(*b)] += 1);
        }
    }
    // 1,024 of each on average.
    assert!(bytes.iter().all(|n| (800..1250).contains(n)), "{bytes:?}");
}

#[test]
fn notes_are_kept_in_files_and_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("wipes");
    let mut notes = NoteFolder(folder.clone());
    assert_eq!(notes.all().unwrap(), (vec![], 0));
    notes.keep(&note(1)).unwrap();
    notes.keep(&note(2)).unwrap();
    // Cut while it was written, somebody else's file, a volume that is none.
    let digits = |n: u8| FolderName::from_bytes([n; 16]).digits().to_owned();
    std::fs::write(folder.join(format!("{}.txt", digits(3))), "Mister Cle").unwrap();
    std::fs::write(folder.join("shopping.txt"), "milk").unwrap();
    let bad = "Mister Cleaner wipe, 1\nC:\\Users\n";
    std::fs::write(folder.join(format!("{}.txt", digits(4))), bad).unwrap();
    let (mut all, unread) = NoteFolder(folder).all().unwrap();
    all.sort_by_key(|n| n.folder.digits().to_owned());
    assert_eq!((all, unread), (vec![note(1), note(2)], 3));
    notes.forget(&note(1)).unwrap();
    notes.forget(&note(1)).unwrap();
    assert_eq!(notes.all().unwrap(), (vec![note(2)], 3));
}

#[test]
fn only_a_volumes_own_name_is_one() {
    assert!(is_volume(&note(1).volume));
    for not in [
        "",
        r"C:\",
        r"\\?\Volume{00000000-0000-0000-0000-000000000001}",
        r"\\?\Volume{00000000-0000-0000-0000-000000000001}\Windows\",
        r"\\?\Volume{0000000000000-0000-0000-000000000001-}\",
        r"\\server\share\",
    ] {
        assert!(!is_volume(not), "{not:?}");
    }
}

fn data_drive() -> Drive {
    Drive {
        volume: note(1).volume,
        root: r"D:\".into(),
        label: "Photos".into(),
        file_system: "NTFS".into(),
        total: 1000 * GIB,
        free: 400 * GIB,
        kind: Kind::HardDisk,
        medium: Medium::Own,
        uses: Uses::NOTHING,
        ..Drive::default()
    }
}

/// Each thing on it alone keeps a drive from ever being offered whole, and so does not knowing.
#[test]
fn a_drive_in_use_is_never_offered_whole() {
    assert_eq!(data_drive().never(), None);
    let set: [(fn(&mut Uses, Option<bool>), Never); 6] = [
        (|u, on| u.windows = on, Never::Windows),
        (|u, on| u.starts = on, Never::Starts),
        (|u, on| u.page_file = on, Never::PageFile),
        (|u, on| u.app = on, Never::App),
        (|u, on| u.data = on, Never::Data),
        (|u, on| u.profile = on, Never::Profile),
    ];
    for (put, why) in set {
        let mut d = data_drive();
        put(&mut d.uses, Some(true));
        assert_eq!(d.never(), Some(why));
        put(&mut d.uses, None);
        assert_eq!(d.never(), Some(Never::Unsure));
        // What is known says more than what isn't.
        d.uses.page_file = Some(true);
        if why != Never::PageFile {
            assert_eq!(d.never(), Some(Never::PageFile));
        }
    }
    assert_eq!(Drive::default().never(), Some(Never::Unsure));
}

#[test]
fn a_whole_drive_is_refused_for_every_drive() {
    let d = data_drive();
    for times in Times::ALL {
        assert_eq!(plan(What::WholeDrive, times, &[&d]), Err(NoPlan::NotBuilt));
    }
}

#[test]
fn the_reserve_is_larger_where_windows_works() {
    let reserve = |total, uses| {
        Drive {
            total,
            uses,
            ..Drive::default()
        }
        .reserve()
    };
    // (size, on a drive with nothing of this PC, on one with)
    for (total, other, ours) in [
        (GIB, 100 * MIB, 4 * GIB),
        (100 * GIB, 2 * GIB, 5 * GIB),
        (8000 * GIB, 2 * GIB, 16 * GIB),
    ] {
        assert_eq!(reserve(total, Uses::NOTHING), other);
        // Not told counts as in use.
        assert_eq!(reserve(total, Uses::default()), ours);
    }
}

#[test]
fn a_drive_says_why_it_cant_be_wiped_now() {
    let with = |change: fn(&mut Drive)| {
        let mut d = data_drive();
        change(&mut d);
        d.free_space()
    };
    assert_eq!(with(|_| {}), Ok(398 * GIB));
    assert_eq!(with(|d| d.file_system.clear()), Err(NotNow::NotRead));
    assert_eq!(with(|d| d.read_only = true), Err(NotNow::ReadOnly));
    assert_eq!(
        with(|d| d.file_system = "ReFS".into()),
        Err(NotNow::FileSystem)
    );
    // A wipe could fill the drive that holds it: also refused when nobody knows.
    assert_eq!(with(|d| d.medium = Medium::Virtual), Err(NotNow::Virtual));
    assert_eq!(with(|d| d.medium = Medium::Unsure), Err(NotNow::Medium));
    assert_eq!(with(|d| d.free = 2 * GIB + MIB), Err(NotNow::NoRoom));
    assert_eq!(with(|d| d.free = 0), Err(NotNow::NoRoom));
}

#[test]
fn a_plan_has_each_ticked_drive_once_with_its_own_times() {
    let hard = data_drive();
    let ssd = Drive {
        kind: Kind::Ssd,
        root: r"E:\".into(),
        ..data_drive()
    };
    let full = Drive {
        free: 0,
        root: r"F:\".into(),
        ..data_drive()
    };
    assert_eq!(
        plan(What::FreeSpace, Times::One, &[]),
        Err(NoPlan::NothingTicked)
    );
    assert_eq!(
        plan(What::FreeSpace, Times::One, &[&full]),
        Err(NoPlan::NothingLeft)
    );
    let p = plan(What::FreeSpace, Times::Seven, &[&hard, &ssd, &full]).unwrap();
    let times: Vec<u32> = p.parts.iter().map(|p| p.times).collect();
    assert_eq!(times, [7, 1]);
    assert_eq!(p.writes(), 8 * 398 * GIB);
    assert_eq!(p.left_out, [(full, NotNow::NoRoom)]);
}

/// Only what is known to be a hard disk is written over more than once.
#[test]
fn every_other_kind_is_written_over_once_and_says_why() {
    for (kind, times) in [
        (Kind::HardDisk, 7),
        (Kind::Ssd, 1),
        (Kind::Stick, 1),
        (Kind::Usb, 1),
        (Kind::Unknown, 1),
    ] {
        let d = Drive {
            kind,
            ..data_drive()
        };
        let p = plan(What::FreeSpace, Times::Seven, &[&d]).unwrap();
        assert_eq!(p.parts[0].times, times, "{kind:?}");
        assert_eq!(p.parts[0].once.is_some(), times == 1, "{kind:?}");
        // Asked for once, there is nothing to explain.
        let p = plan(What::FreeSpace, Times::One, &[&d]).unwrap();
        assert_eq!((p.parts[0].times, p.parts[0].once), (1, None));
    }
}

#[test]
fn a_virtual_drive_is_never_offered_whole() {
    let mut d = data_drive();
    d.medium = Medium::Virtual;
    assert_eq!(d.never(), Some(Never::Virtual));
}

#[test]
fn a_drive_is_named_as_windows_names_it() {
    let mut d = data_drive();
    assert_eq!(d.name(), "Photos (D:)");
    d.label.clear();
    assert_eq!(d.name(), "Local disk (D:)");
    d.removable = true;
    d.root = r"C:\Mounted\Card\".into();
    assert_eq!(d.name(), r"Removable drive (C:\Mounted\Card)");
    assert_eq!(d.used(), Some(0.6));
    d.total = 0;
    assert_eq!(d.used(), None);
}

#[test]
fn a_page_file_is_found_in_either_list_and_a_strange_line_means_unsure() {
    use crate::drives::page_file_roots;
    let list = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let roots = |a: &[&str], b: &[&str]| page_file_roots(Some(&list(a)), Some(&list(b)));
    let now = r"\??\C:\pagefile.sys";
    assert_eq!(roots(&[now], &[r"?:\pagefile.sys"]), Some(list(&[r"C:\"])));
    assert_eq!(
        roots(
            &[now],
            &[r"d:\pagefile.sys 0 0", r"C:\pagefile.sys 16 4096"]
        ),
        Some(list(&[r"C:\", r"D:\"]))
    );
    assert_eq!(roots(&[], &[]), Some(vec![]));
    assert_eq!(roots(&[r"\Device\HarddiskVolume4\pagefile.sys"], &[]), None);
    assert_eq!(roots(&[now], &["pagefile.sys"]), None);
    assert_eq!(page_file_roots(None, Some(&[])), None);
    assert_eq!(page_file_roots(Some(&[]), None), None);
}
