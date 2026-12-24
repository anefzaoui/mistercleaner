use std::cell::RefCell;
use std::io::{Seek, SeekFrom};

use super::*;

thread_local! {
    /// The files marked to go, by the name each has in its last line.
    static MARKED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Marks as Windows does, but only in [`MARKED`]: the real call is the app's, and tested there.
const BY: ByHandle = ByHandle {
    going: |file, on| {
        let name = name_in(file);
        MARKED.with_borrow_mut(|m| {
            if on {
                m.push(name);
            } else {
                m.retain(|n| *n != name);
            }
        });
        Ok(())
    },
    rename: |_, _| Err(io::Error::other("nothing is renamed here")),
};

fn name_in(mut file: &File) -> String {
    let mut all = String::new();
    file.seek(SeekFrom::Start(0)).unwrap();
    file.read_to_string(&mut all).unwrap();
    all.lines().next_back().unwrap_or_default().to_owned()
}

fn marked() -> Vec<String> {
    let mut all = MARKED.take();
    all.sort();
    all
}

/// The crashes folder of a test, and when it is.
struct Folder {
    dir: tempfile::TempDir,
    now: SystemTime,
}

impl Folder {
    fn new() -> Folder {
        Folder {
            dir: tempfile::tempdir().unwrap(),
            now: SystemTime::now(),
        }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    /// `name`, starting with `start`, written `age` ago.
    fn put(&self, name: &str, start: &[u8], age: Duration) {
        let mut bytes = start.to_vec();
        bytes.extend_from_slice(format!("\n{name}").as_bytes());
        let path = self.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        let file = OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(self.now - age).unwrap();
    }

    /// A crash's report and its dump, `days` old, and the report's name.
    fn report(&self, days: u32) -> String {
        let stem = stem(days);
        let age = DAY * days;
        self.put(&format!("{stem}.dmp"), What::Dump.starts(), age);
        self.put(&format!("{stem}.txt"), What::Text.starts(), age);
        format!("{stem}.txt")
    }

    fn look(&self, seen: &[String]) -> Vec<Saved> {
        look(self.path(), seen, self.now).unwrap().0
    }
}

/// A name that is older the more `days` there are.
fn stem(days: u32) -> String {
    format!("2026-12-01_00-00-{:02}-crash", 59 - days)
}

fn both(days: impl IntoIterator<Item = u32>) -> Vec<String> {
    let mut all: Vec<String> = days
        .into_iter()
        .flat_map(|d| ["dmp", "txt"].map(|e| format!("{}.{e}", stem(d))))
        .collect();
    all.sort();
    all
}

/// The newest reports stay, up to the limit; the others go, each with its dump.
#[test]
fn more_than_the_most_go_the_oldest_first() {
    let f = Folder::new();
    let most = MOST as u32;
    let seen: Vec<String> = (0..most + 3).map(|d| f.report(d)).collect();
    let gone = tidy(f.path(), &seen, BY).unwrap();
    assert_eq!((gone.reports, gone.failed), (3, 0));
    assert_eq!(marked(), both(most..most + 3));
}

/// A report goes once it is older than the days, however few there are.
#[test]
fn an_old_report_goes() {
    let f = Folder::new();
    let days = DAYS as u32;
    let seen = [f.report(1), f.report(days - 1), f.report(days + 1)];
    tidy(f.path(), &seen, BY).unwrap();
    assert_eq!(marked(), both([days + 1]));
}

/// A report that wasn't shown stays, however old it is and however many are newer, and also when the
/// person empties the folder.
#[test]
fn a_report_that_wasnt_shown_is_never_removed() {
    let f = Folder::new();
    let mut seen: Vec<String> = (0..MOST as u32).map(|d| f.report(d)).collect();
    f.report(DAYS as u32 + 9);
    assert_eq!(tidy(f.path(), &seen, BY).unwrap(), Gone::default());
    assert_eq!(kept(f.path(), &seen).unwrap().unseen, 1);
    // Nothing is known of what was shown: nothing goes.
    assert_eq!(empty(f.path(), &[], BY).unwrap(), Gone::default());
    assert!(marked().is_empty());
    let gone = empty(f.path(), &seen, BY).unwrap();
    assert_eq!(gone.reports, MOST);
    assert_eq!(marked(), both(0..MOST as u32));
    seen.push(format!("{}.txt", stem(DAYS as u32 + 9)));
    tidy(f.path(), &seen, BY).unwrap();
    assert_eq!(marked(), both([DAYS as u32 + 9]));
}

/// What a dump alone means: its report is being made (left alone, not counted), or never was: it goes
/// by its age, not by how many there are.
#[test]
fn a_dump_alone_may_have_its_report_still_to_come() {
    let f = Folder::new();
    let dump = |days: u32, age| f.put(&format!("{}.dmp", stem(days)), What::Dump.starts(), age);
    dump(0, UNFINISHED / 2);
    dump(1, UNFINISHED * 2);
    dump(40, DAY * 40);
    let saved = f.look(&[]);
    let stems: Vec<&str> = saved.iter().map(|s| s.stem.as_str()).collect();
    assert_eq!(stems, [stem(1), stem(40)]);
    assert!(saved.iter().all(|s| !s.unseen));
    tidy(f.path(), &[], BY).unwrap();
    assert_eq!(marked(), [format!("{}.dmp", stem(40))]);
    empty(f.path(), &[], BY).unwrap();
    assert_eq!(marked().len(), 2, "the one still being made stays");
}

/// Only what the monitor names so and what starts as it writes it: any other file, a folder and a link
/// stay and aren't counted, nor is a report beside something that only has its dump's name.
#[test]
fn only_our_own_files_are_ours() {
    let f = Folder::new();
    let old = DAY * 90;
    let (text, dump) = (What::Text.starts(), What::Dump.starts());
    f.put("notes.txt", text, old);
    f.put("offered.txt", text, old);
    f.put("2026-12-01_00-00-00-mine.txt", text, old);
    f.put("2026-12-01_00-00-00-crash.txt.part", text, old);
    f.put("2026-12-01_00-00-00-crash-02.txt", text, old);
    f.put("2026-12-01_00-00-01-crash.txt", b"my own words", old);
    f.put("2026-12-01_00-00-02-crash.txt", text, old);
    f.put("2026-12-01_00-00-02-crash.dmp", b"my own words", old);
    f.put("2026-12-01_00-00-03-crash.dmp", b"MD", old);
    f.put("2026-12-01_00-00-04-crash.txt", text, old);
    std::fs::create_dir(f.path().join("2026-12-01_00-00-04-crash.dmp")).unwrap();
    f.put("2026-12-01_00-00-05-panic-2.txt", text, old);
    f.put("2026-12-01_00-00-05-panic-2.dmp", dump, old);
    let seen: Vec<String> = std::fs::read_dir(f.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(kept(f.path(), &seen).unwrap().reports, 1);
    tidy(f.path(), &seen, BY).unwrap();
    let ours = ["dmp", "txt"].map(|e| format!("2026-12-01_00-00-05-panic-2.{e}"));
    assert_eq!(marked(), ours);
}

/// A link with a report's name is looked at itself: what it leads to is never read or removed. (Making
/// one needs a right that not every account has.)
#[test]
fn a_link_isnt_followed() {
    let f = Folder::new();
    let elsewhere = tempfile::tempdir().unwrap();
    let real = elsewhere.path().join("real.txt");
    std::fs::write(&real, What::Text.starts()).unwrap();
    let name = format!("{}.txt", stem(0));
    let link = f.path().join(&name);
    if let Err(e) = std::os::windows::fs::symlink_file(&real, &link) {
        assert!(std::env::var_os("CI").is_none(), "no link on CI: {e}");
        eprintln!("not checked here: no right to make a link ({e})");
        return;
    }
    assert!(ours(&real, What::Text, &mut to_read()).is_ok());
    assert!(ours(&link, What::Text, &mut to_read()).is_err());
    assert!(f.look(&[name]).is_empty());
}

/// A report another program has open stays whole, and is counted as one that couldn't go; the others
/// go.
#[test]
fn a_report_in_use_stays_whole() {
    let f = Folder::new();
    let seen = [f.report(1), f.report(2)];
    let open = File::open(f.path().join(&seen[0])).unwrap();
    let gone = empty(f.path(), &seen, BY).unwrap();
    assert_eq!((gone.reports, gone.failed), (1, 1));
    assert_eq!(marked(), both([2]));
    drop(open);
}

/// When Windows doesn't let the report's text go, its dump isn't removed either.
#[test]
fn a_report_that_cant_go_keeps_its_dump() {
    let f = Folder::new();
    let seen = [f.report(1)];
    let by = ByHandle {
        going: |file, on| {
            if on && name_in(file).ends_with(".txt") {
                return Err(io::Error::from_raw_os_error(5));
            }
            (BY.going)(file, on)
        },
        ..BY
    };
    assert_eq!(empty(f.path(), &seen, by).unwrap().failed, 1);
    assert!(marked().is_empty());
}

/// A dump alone is no report: it takes no report's place among those kept, nor its room.
#[test]
fn a_dump_alone_doesnt_push_a_report_out() {
    let f = Folder::new();
    let most = MOST as u32;
    let seen: Vec<String> = (1..=most).map(|d| f.report(d)).collect();
    f.put(&format!("{}.dmp", stem(0)), What::Dump.starts(), DAY);
    assert_eq!(tidy(f.path(), &seen, BY).unwrap(), Gone::default());
    // The newest report stays whatever it takes, also behind a newer dump.
    let saved = |days, files: &[What], bytes| Saved {
        stem: stem(days),
        files: files.to_vec(),
        bytes,
        age: DAY,
        unseen: false,
    };
    let all = [
        saved(0, &[What::Dump], ROOM),
        saved(1, &What::ALL, ROOM * 2),
    ];
    assert!(over(&all).is_empty(), "{:?}", over(&all));
}

/// A report that can't be read isn't one that isn't there.
#[test]
fn a_report_that_cant_be_read_is_told() {
    let f = Folder::new();
    let seen = [f.report(1)];
    let path = f.path().join(&seen[0]);
    let held = OpenOptions::new().read(true).share_mode(0).open(path);
    let held = held.unwrap();
    let unread = Kept {
        unread: 1,
        ..Kept::default()
    };
    assert_eq!(kept(f.path(), &seen).unwrap(), unread);
    assert_eq!(empty(f.path(), &seen, BY).unwrap().reports, 0);
    assert!(marked().is_empty());
    drop(held);
}

/// A file that isn't what it was when the folder was read is looked at again before it goes, and stays
/// with the one beside it.
#[test]
fn a_file_changed_since_the_folder_was_read_stays() {
    let f = Folder::new();
    let seen = [f.report(1), f.report(2)];
    let saved = f.look(&seen);
    std::fs::write(f.path().join(&seen[0]), "my own words now").unwrap();
    let gone = remove(f.path(), &saved, BY);
    assert_eq!((gone.reports, gone.failed), (1, 1));
    assert_eq!(marked(), both([2]));
}

/// The room all of them take has a limit too; the newest stays whatever it takes.
#[test]
fn what_takes_too_much_room_goes() {
    let saved = |days: u32, bytes| Saved {
        stem: stem(days),
        files: What::ALL.to_vec(),
        bytes,
        age: DAY,
        unseen: false,
    };
    let days =
        |all: &[Saved]| -> Vec<String> { over(all).iter().map(|s| s.stem.clone()).collect() };
    let fits = [saved(1, ROOM / 2), saved(2, ROOM / 2)];
    assert!(days(&fits).is_empty());
    let too_much = [saved(1, ROOM / 2), saved(2, ROOM / 2), saved(3, 1)];
    assert_eq!(days(&too_much), [stem(3)]);
    let huge = [saved(1, ROOM * 2), saved(2, 1)];
    assert_eq!(days(&huge), [stem(2)]);
}

/// How many, how much room, and no folder at all.
#[test]
fn what_is_kept_is_counted() {
    let f = Folder::new();
    assert_eq!(kept(f.path(), &[]).unwrap(), Kept::default());
    let seen = [f.report(1)];
    f.report(2);
    let bytes = std::fs::read_dir(f.path()).unwrap();
    let bytes = bytes.map(|e| e.unwrap().metadata().unwrap().len()).sum();
    let all = Kept {
        reports: 2,
        bytes,
        unseen: 1,
        unread: 0,
    };
    assert_eq!(kept(f.path(), &seen).unwrap(), all);
    assert!(f.look(&[]).iter().all(|s| s.unseen));
    let none = f.path().join("none");
    assert!(look(&none, &[], f.now).unwrap().0.is_empty());
}
