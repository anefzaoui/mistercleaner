//! The Windows side on a real tree in the test's own temporary folder, and on made-up answers.

use super::super::tests::{junction, scratch};
use super::*;
use mcl_disk::{Ask, Kinds, Outcome, Progress, Report, walk};

/// What a search of `folder` finds.
fn search(folder: &Path) -> Box<Report> {
    let (root, below) = place(folder).unwrap();
    let ask = Ask {
        root,
        kinds: Kinds::EVERY,
        left_out: Vec::new(),
        threads: 3,
    };
    match walk(&below, &ask, &Progress::default()) {
        Outcome::Done(r) => r,
        other => panic!("{other:?}"),
    }
}

fn names(r: &Report) -> Vec<String> {
    let name = |f: &mcl_disk::FileRow| f.name.to_string_lossy().into_owned();
    let mut all: Vec<String> = r.files.iter().map(name).collect();
    all.sort();
    all
}

#[test]
fn a_real_tree_is_counted_and_a_junction_isnt_followed() {
    let dir = scratch();
    let (tree, other) = (dir.path().join("tree"), dir.path().join("other"));
    std::fs::create_dir_all(tree.join("in")).unwrap();
    std::fs::create_dir(&other).unwrap();
    std::fs::write(tree.join("a.jpg"), vec![7; 100_000]).unwrap();
    std::fs::write(tree.join("in").join("b.txt"), vec![7; 50_000]).unwrap();
    std::fs::write(other.join("not here.zip"), vec![7; 70_000]).unwrap();
    junction(&tree.join("link"), &other);
    // To itself: followed, it would never end.
    junction(&tree.join("round"), &tree);

    let r = search(&tree);
    assert_eq!(names(&r), ["a.jpg", "b.txt"]);
    assert_eq!((r.total.files, r.total.size), (2, 150_000));
    assert!(r.total.on_disk > 0);
    assert_eq!((r.aside.links, r.aside.unread), (2, 0));
    assert!(r.files.iter().all(|f| f.modified > 0));
}

/// The place picked may itself be a link: what it leads to is looked through, under its own path.
#[test]
fn a_picked_junction_is_the_folder_it_leads_to() {
    let dir = scratch();
    let real = dir.path().join("real");
    std::fs::create_dir(&real).unwrap();
    std::fs::write(real.join("a.jpg"), b"x").unwrap();
    let link = dir.path().join("link");
    junction(&link, &real);
    let r = search(&link);
    assert_eq!(names(&r), ["a.jpg"]);
    assert_eq!(r.root, std::fs::canonicalize(&real).unwrap());
}

#[test]
fn a_file_with_two_names_counts_once() {
    let dir = scratch();
    let first = dir.path().join("first.bin");
    std::fs::write(&first, vec![7; 90_000]).unwrap();
    std::fs::hard_link(&first, dir.path().join("second.bin")).unwrap();
    std::fs::write(dir.path().join("own.bin"), vec![7; 10_000]).unwrap();
    let r = search(dir.path());
    assert_eq!((r.total.files, r.total.size), (2, 100_000));
    assert_eq!(r.aside.more_names, 1);
}

/// A folder nobody may list is counted as unread, and the rest goes on; picked itself, it is an
/// error.
#[test]
fn a_folder_without_the_right_is_counted() {
    let dir = scratch();
    let shut = dir.path().join("shut");
    std::fs::create_dir(&shut).unwrap();
    std::fs::write(shut.join("a.jpg"), b"x").unwrap();
    std::fs::write(dir.path().join("b.jpg"), b"x").unwrap();
    super::super::set_rule(&shut, "D:P").unwrap();
    let r = search(dir.path());
    assert_eq!(names(&r), ["b.jpg"]);
    assert_eq!(r.aside.unread, 1);
}

/// Names only a path with the long prefix reaches: longer than 260 characters in all, ending in a
/// dot.
#[test]
fn names_windows_itself_stumbles_over_are_read() {
    let dir = scratch();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let odd = root.join("ends in a dot.");
    let long = root.join("l".repeat(200)).join("m".repeat(200));
    for folder in [&odd, &long] {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("a.jpg"), b"x").unwrap();
    }
    let r = search(dir.path());
    // Before the check: the scratch folder's own cleanup doesn't use the long prefix.
    std::fs::remove_dir_all(&odd).unwrap();
    std::fs::remove_dir_all(root.join("l".repeat(200))).unwrap();
    assert_eq!((r.total.files, r.aside.unread), (2, 0));
}

#[test]
fn a_place_that_isnt_a_folder_of_this_pc_is_refused() {
    let dir = scratch();
    let file = dir.path().join("a.jpg");
    std::fs::write(&file, b"x").unwrap();
    for no in [
        dir.path().join("nothing"),
        file,
        r"\\server\share".into(),
        r"\\?\GLOBALROOT\Device".into(),
        "relative".into(),
        PathBuf::new(),
    ] {
        assert!(matches!(place(&no), Err(NoRoot::NotHere)), "{no:?}");
    }
}

#[test]
fn attributes_and_tags_tell_what_an_entry_is() {
    const DIR: u32 = FILE_ATTRIBUTE_DIRECTORY;
    const POINT: u32 = FILE_ATTRIBUTE_REPARSE_POINT;
    const CLOUD: u32 = 0x9000_001A;
    for (attributes, tag, is) in [
        (0x20, 0, What::File),
        (DIR, 0, What::Folder),
        // The field is the size of extended attributes when it isn't a reparse point.
        (0x20, 0xA000_000C, What::File),
        // A symbolic link, to a file and to a folder; a junction or a mounted volume.
        (POINT, 0xA000_000C, What::Link),
        (POINT | DIR, 0xA000_000C, What::Link),
        (POINT | DIR, 0xA000_0003, What::Link),
        // Compressed by Windows' own packing, and deduplicated: files like others.
        (POINT, 0x8000_0017, What::File),
        (POINT, 0x8000_0013, What::File),
        // A cloud folder's: here, and online only.
        (POINT, CLOUD, What::File),
        (POINT | DIR, CLOUD, What::Folder),
        (
            POINT | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
            CLOUD,
            What::OnlineFile,
        ),
        (
            POINT | DIR | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
            CLOUD,
            What::OnlineFolder,
        ),
        (FILE_ATTRIBUTE_RECALL_ON_OPEN, 0, What::OnlineFile),
        (DIR | FILE_ATTRIBUTE_RECALL_ON_OPEN, 0, What::OnlineFolder),
        // Moved to a slower store; on a folder the mark says nothing of what is in it.
        (FILE_ATTRIBUTE_OFFLINE, 0, What::OnlineFile),
        (DIR | FILE_ATTRIBUTE_OFFLINE, 0, What::Folder),
    ] {
        assert_eq!(what(attributes, tag), is, "{attributes:#x} {tag:#x}");
    }
}

/// One entry of an answer, `next` bytes before the one after it.
fn answer(name: &str, next: u32) -> Vec<u8> {
    let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let start = offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
    let mut b = vec![0; start];
    let mut put = |at: usize, v: &[u8]| b[at..at + v.len()].copy_from_slice(v);
    put(
        offset_of!(FILE_ID_BOTH_DIR_INFO, NextEntryOffset),
        &next.to_le_bytes(),
    );
    put(
        offset_of!(FILE_ID_BOTH_DIR_INFO, EndOfFile),
        &5u64.to_le_bytes(),
    );
    put(
        offset_of!(FILE_ID_BOTH_DIR_INFO, FileId),
        &9u64.to_le_bytes(),
    );
    let len = (name.len() as u32).to_le_bytes();
    put(offset_of!(FILE_ID_BOTH_DIR_INFO, FileNameLength), &len);
    b.extend(name);
    b.resize(b.len().max(next as usize), 0);
    b
}

fn read(bytes: &[u8], numbers: bool) -> (Option<bool>, Vec<Entry>) {
    let mut all = Vec::new();
    let end = entries(bytes, numbers, &mut |e| {
        all.push(e);
        true
    });
    (end, all)
}

#[test]
fn an_answer_is_read_to_its_end_and_a_damaged_one_refused() {
    let whole = [answer("one", 128), answer("two", 0)].concat();
    let (end, all) = read(&whole, true);
    assert_eq!(end, Some(true));
    let names: Vec<_> = all.iter().map(|e| e.name.to_str().unwrap()).collect();
    assert_eq!(names, ["one", "two"]);
    assert_eq!((all[0].size, all[0].id), (5, Some(9)));
    // Where the numbers can't be trusted, none is given.
    assert_eq!(read(&whole, false).1[0].id, None);
    // Cut anywhere, it is refused, or read as far as the first entry; it never reads past its end.
    for n in 0..whole.len() {
        assert_eq!(read(&whole[..n], true).0, None, "{n}");
    }
    assert_eq!(read(&answer("one", 4000)[..200], true).0, None);
    let mut long = answer("one", 0);
    let at = offset_of!(FILE_ID_BOTH_DIR_INFO, FileNameLength);
    long[at..at + 4].fill(0xFF);
    assert_eq!(read(&long, true).0, None);
}

/// How a list ends: with "no more files", or, on an empty FAT or exFAT drive, with "file not
/// found". Anything else is an error, also after some entries.
#[test]
fn an_empty_drive_isnt_an_unread_one() {
    let list = |codes: &[u32]| {
        let mut codes = codes.iter();
        let mut next = |buf: &mut [u64]| match codes.next().unwrap() {
            0 => {
                for (to, from) in buf.iter_mut().zip(answer("one", 0).chunks(8)) {
                    let mut eight = [0; 8];
                    eight[..from.len()].copy_from_slice(from);
                    *to = u64::from_le_bytes(eight);
                }
                Ok(())
            }
            code => Err(std::io::Error::from_raw_os_error(*code as i32)),
        };
        let mut n = 0;
        let mut each = |_| {
            n += 1;
            true
        };
        let end = answers(&mut next, &mut [0; 64], false, &mut each);
        (end.is_ok(), n)
    };
    assert_eq!(list(&[ERROR_FILE_NOT_FOUND]), (true, 0));
    assert_eq!(list(&[ERROR_NO_MORE_FILES]), (true, 0));
    assert_eq!(list(&[0, ERROR_NO_MORE_FILES]), (true, 1));
    const ERROR_ACCESS_DENIED: u32 = 5;
    assert_eq!(list(&[ERROR_ACCESS_DENIED]), (false, 0));
    assert_eq!(list(&[0, ERROR_ACCESS_DENIED]), (false, 1));
}

/// While a folder is listed, the thread sees cloud files as what they are; not before, nor after.
#[test]
fn a_walking_thread_sees_what_is_online_only() {
    use super::super::changes::Exposed;
    let dir = scratch();
    std::fs::write(dir.path().join("a.jpg"), b"x").unwrap();
    let (root, below) = place(dir.path()).unwrap();
    let before = Exposed::now().before();
    let mut inside = None;
    below
        .list(&root, &mut |_| {
            inside = Some(Exposed::now().before());
            true
        })
        .unwrap();
    // None: this Windows has no such mode (and no such files before Windows 10 1709).
    assert_eq!(inside, Some(before.map(|_| true)));
    assert_eq!(Exposed::now().before(), before);
}

#[test]
fn a_time_is_shown_and_none_isnt() {
    assert_eq!(time_text(0), None);
    assert_eq!(time_text(u64::MAX).filter(String::is_empty), None);
    // Noon of 1 December 2026, UTC: the same year on every clock.
    let shown = time_text(13_440_600_000 * 10_000_000).unwrap();
    assert!(shown.contains("2026"), "{shown}");
}
