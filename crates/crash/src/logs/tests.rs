use super::*;
use std::sync::atomic::{AtomicBool, Ordering};

/// Only a hang gets there, not a busy machine: how fast one is says nothing about the log.
const HANG: Duration = Duration::from_secs(60);

#[test]
fn it_rolls_over_and_the_tail_spans_the_files() {
    let tmp = tempfile::tempdir().unwrap();
    let mut w = Rolling::new(dir(tmp.path()), APP).unwrap();
    let line = "x".repeat(1023) + "\n";
    // Past the size: the first lines move to mcl.1.log.
    for _ in 0..(MAX_BYTES / 1024 + 10) {
        w.write_all(line.as_bytes()).unwrap();
    }
    writeln!(w, "last").unwrap();
    w.flush().unwrap();
    assert!(rolled(&dir(tmp.path()), APP, 1).exists());
    let t = tail(tmp.path(), 20);
    assert_eq!(t.len(), 20);
    assert_eq!(t.last().unwrap(), "last");
}

/// A link in the log's place isn't followed: what it leads to (a file only an administrator may
/// read, for a monitor that runs as one) never gets into a report. Making a symbolic link takes a
/// privilege or Developer Mode; where it can't be made nothing is checked, and the run's output says
/// which it was. CI's runners can make one: there, not checking is a failure.
#[cfg(windows)]
#[test]
fn a_link_in_the_logs_place_isnt_followed() {
    let tmp = tempfile::tempdir().unwrap();
    let secret = tmp.path().join("secret.txt");
    std::fs::write(&secret, "not for a report\n").unwrap();
    let logs = dir(tmp.path());
    std::fs::create_dir(&logs).unwrap();
    // Past the test harness, which shows what a test that passed printed to no one.
    let say = |what: &str| {
        let line = format!("a_link_in_the_logs_place_isnt_followed: {what}\n");
        let _ = std::io::stderr().write_all(line.as_bytes());
    };
    for log in [current(&logs, APP), rolled(&logs, APP, 1)] {
        if let Err(e) = std::os::windows::fs::symlink_file(&secret, &log) {
            say(&format!(
                "NOT CHECKED, symbolic links can't be made here ({e})"
            ));
            assert!(std::env::var_os("CI").is_none(), "not checked in CI: {e}");
            return;
        }
        // Followed, it gives the other file's text.
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "not for a report\n");
    }
    assert!(tail(tmp.path(), 20).is_empty());
    say("checked, with a symbolic link");
}

/// Written past the size again and again: no file grows past [`MAX_BYTES`], [`KEEP`] older
/// files are kept and no more, newest first, and no line is lost or doubled across them.
#[test]
fn it_keeps_three_older_files_and_drops_the_oldest() {
    let tmp = tempfile::tempdir().unwrap();
    let logs = dir(tmp.path());
    let mut w = Rolling::new(logs.clone(), APP).unwrap();
    // Lines of 1 KiB, numbered: five files' worth, so two of them fall off the end.
    let per_file = (MAX_BYTES / 1024) as usize;
    let total = per_file * (KEEP + 2);
    for k in 0..total {
        let head = format!("{k:08} ");
        let line = head.clone() + &"x".repeat(1023 - head.len()) + "\n";
        w.write_all(line.as_bytes()).unwrap();
    }
    w.flush().unwrap();

    let mut names: Vec<String> = fs::read_dir(&logs)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["mcl.1.log", "mcl.2.log", "mcl.3.log", "mcl.log"]);

    // Oldest file first: the line numbers run on without a gap or a repeat, to the last one.
    let mut numbers = Vec::new();
    for path in [
        rolled(&logs, APP, 3),
        rolled(&logs, APP, 2),
        rolled(&logs, APP, 1),
        current(&logs, APP),
    ] {
        let size = fs::metadata(&path).unwrap().len();
        assert!(size <= MAX_BYTES, "{}: {size}", path.display());
        let text = fs::read_to_string(&path).unwrap();
        numbers.extend(text.lines().map(|l| l[..8].parse::<usize>().unwrap()));
    }
    let first = numbers[0];
    let want: Vec<usize> = (first..total).collect();
    assert_eq!(numbers, want);
    assert!(
        first > 0,
        "the oldest lines were dropped with the oldest file"
    );
}

/// The monitor's log is a file of its own beside the app's, rolled over the same way.
#[test]
fn the_monitor_has_a_log_of_its_own() {
    let tmp = tempfile::tempdir().unwrap();
    let mut app = Rolling::new(dir(tmp.path()), APP).unwrap();
    let mut monitor = Rolling::new(dir(tmp.path()), MONITOR).unwrap();
    writeln!(app, "from the app").unwrap();
    writeln!(monitor, "from the monitor").unwrap();
    app.flush().unwrap();
    monitor.flush().unwrap();
    let read = |name| fs::read_to_string(current(&dir(tmp.path()), name)).unwrap();
    assert_eq!(read(APP), "from the app\n");
    assert_eq!(read(MONITOR), "from the monitor\n");
    assert_eq!(
        tail(tmp.path(), 10),
        ["from the app"],
        "a report reads the app's"
    );
}

/// A disk that holds every write until it is let go (Windows making a shadow copy, a disk that
/// doesn't answer); `out` gets what it lets through.
#[derive(Clone)]
struct Held {
    /// How many more writes it lets through ([`Held::ALL`]: every one).
    lets: Arc<(Mutex<usize>, Condvar)>,
    out: Arc<Mutex<Vec<u8>>>,
    /// A write is waiting for the disk now (the log's thread holds a line it took).
    waiting: Arc<AtomicBool>,
}

impl Held {
    const ALL: usize = usize::MAX;

    fn new(open: bool) -> Held {
        let lets = if open { Held::ALL } else { 0 };
        Held {
            lets: Arc::new((Mutex::new(lets), Condvar::new())),
            out: Arc::new(Mutex::new(Vec::new())),
            waiting: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Wait until the log's thread is held writing a line.
    fn until_held(&self) {
        let until = Instant::now() + HANG;
        while !self.waiting.load(Ordering::SeqCst) {
            assert!(
                Instant::now() < until,
                "the log's thread never reached the disk"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn set(&self, open: bool) {
        self.let_through(if open { Held::ALL } else { 0 });
    }

    /// Let `writes` more writes through, and hold those after them.
    fn let_through(&self, writes: usize) {
        *self.lets.0.lock().unwrap() = writes;
        self.lets.1.notify_all();
    }

    fn text(&self) -> String {
        String::from_utf8(self.out.lock().unwrap().clone()).unwrap()
    }

    /// A log writing into this disk, with `queue` lines waiting at most.
    fn log(&self, queue: usize) -> Rolling {
        Rolling::over(
            Inner {
                // Never written to: `file` is this disk, and nothing here rolls over.
                dir: std::env::temp_dir(),
                name: APP,
                file: Some(Box::new(self.clone())),
                size: 0,
            },
            queue,
            Homes::default(),
        )
        .unwrap()
    }
}

impl Write for Held {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let (lets, cv) = &*self.lets;
        let mut lets = lets.lock().unwrap();
        while *lets == 0 {
            self.waiting.store(true, Ordering::SeqCst);
            lets = cv.wait(lets).unwrap();
        }
        if *lets != Held::ALL {
            *lets -= 1;
        }
        self.waiting.store(false, Ordering::SeqCst);
        self.out.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Log `n` lines ("line 0" …) on a thread of its own (the window's), `logged` told of each; fails
/// when it waits for a disk that is held until it is done.
fn log_from_another_thread(log: &Rolling, n: usize, logged: impl Fn() + Send + 'static) {
    let (said, done) = mpsc::channel();
    let mut w = log.clone();
    let window = std::thread::spawn(move || {
        for k in 0..n {
            w.write_all(format!("line {k}\n").as_bytes()).unwrap();
            logged();
        }
        said.send(()).unwrap();
    });
    done.recv_timeout(HANG)
        .expect("logging waited for the held disk");
    window.join().unwrap();
}

/// A line is logged at once while the disk holds the log's writes (Windows making a shadow copy
/// held every write on C: for 8 s, and the window with them): only the log's own thread waits,
/// and the lines are all written, in order, once the disk lets go.
#[test]
fn logging_never_waits_for_the_disk() {
    let disk = Held::new(false);
    let log = disk.log(QUEUE);
    log_from_another_thread(&log, 100, || {});
    assert_eq!(disk.text(), "", "all logged before the disk took one");
    assert!(!log.flush_within(Duration::from_millis(100)), "still held");

    disk.set(true);
    assert!(log.flush_within(HANG));
    let text = disk.text();
    let lines: Vec<&str> = text.lines().collect();
    let want: Vec<String> = (0..100).map(|k| format!("line {k}")).collect();
    assert_eq!(lines, want, "every line, in order");
}

/// A disk that works all along and is always behind slows only the log's thread: it finishes each
/// line only once that line's logging is over, so logging that waited for it would never end.
#[test]
fn a_slow_disk_slows_only_the_logs_thread() {
    /// The lines whose logging is over, and those written.
    #[derive(Default)]
    struct Lines {
        logged: Mutex<usize>,
        more: Condvar,
        written: Mutex<Vec<u8>>,
    }
    struct Slow(Arc<Lines>);
    impl Write for Slow {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let mut written = self.0.written.lock().unwrap();
            let this = written.iter().filter(|b| **b == b'\n').count() + 1;
            let logged = self.0.logged.lock().unwrap();
            let _logged = self.0.more.wait_while(logged, |n| *n < this).unwrap();
            written.extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let lines = Arc::new(Lines::default());
    let log = Rolling::over(
        Inner {
            dir: std::env::temp_dir(),
            name: APP,
            file: Some(Box::new(Slow(lines.clone()))),
            size: 0,
        },
        QUEUE,
        Homes::default(),
    )
    .unwrap();
    let logged = lines.clone();
    log_from_another_thread(&log, 40, move || {
        *logged.logged.lock().unwrap() += 1;
        logged.more.notify_all();
    });
    assert!(log.flush_within(HANG));
    let text = String::from_utf8(lines.written.lock().unwrap().clone()).unwrap();
    let want: String = (0..40).map(|k| format!("line {k}\n")).collect();
    assert_eq!(text, want, "every line, in order");
}

/// The disk stuck past the queue: the lines that don't fit are dropped rather than waited for,
/// and once the disk answers the file says how many, before the next line.
#[test]
fn a_full_queue_drops_lines_and_says_how_many() {
    let disk = Held::new(false);
    let log = disk.log(8);
    // The log's thread holds a line of its own at the disk before the others are logged, so no
    // place in the queue frees up meanwhile. (It could take "line 0" as late as just before
    // "line 99": that line then found a place and took the count with it, rightly, and none was
    // left for "after", #105. The next test has that case.)
    log.clone().write_all(b"first\n").unwrap();
    disk.until_held();
    log_from_another_thread(&log, 100, || {});
    assert!(!log.flush_within(Duration::from_millis(50)), "still held");

    // The disk answers again and takes the lines that waited; the next line logged brings the
    // count with it.
    disk.set(true);
    let waited = log.hand().queued;
    let deadline = Instant::now() + HANG;
    assert!(log.shared.done.wait_for(waited, deadline));
    writeln!(log.clone(), "after").unwrap();
    assert!(log.flush_within(HANG));
    // The line being written and the queue's 8, in order, the count, and the line logged after.
    let mut want = vec!["first".to_owned()];
    want.extend((0..8).map(|k| format!("line {k}")));
    want.extend(["(92 dropped)".to_owned(), "after".to_owned()]);
    assert_eq!(kept_and_dropped(&disk.text()), want);
    // Memory kept them all.
    let recent = log.recent();
    assert_eq!(recent.len(), 102);
    assert_eq!(
        (recent[0].as_str(), recent[101].as_str()),
        ("first", "after")
    );
}

/// A place that frees up while lines are being dropped: the next line takes it, and the count of
/// those dropped before it goes with it, in the gap they left. Lines dropped after it are counted
/// anew, before the line that follows them.
#[test]
fn each_gap_has_its_own_count_where_its_lines_were() {
    let disk = Held::new(false);
    let log = disk.log(2);
    let mut w = log.clone();
    writeln!(w, "first").unwrap();
    disk.until_held();
    log_from_another_thread(&log, 10, || {});
    // "first" is written, and the log's thread takes "line 0" to the disk: one place is free.
    disk.let_through(1);
    let deadline = Instant::now() + HANG;
    assert!(log.shared.done.wait_for(1, deadline));
    disk.until_held();
    writeln!(w, "in the free place").unwrap();
    writeln!(w, "dropped again").unwrap();

    disk.set(true);
    let waited = log.hand().queued;
    assert!(log.shared.done.wait_for(waited, deadline));
    writeln!(w, "after").unwrap();
    assert!(log.flush_within(HANG));
    assert_eq!(
        kept_and_dropped(&disk.text()),
        [
            "first",
            "line 0",
            "line 1",
            "(8 dropped)",
            "in the free place",
            "(1 dropped)",
            "after"
        ]
    );
}

/// The lines of a log, each count of dropped lines as "(<n> dropped)".
fn kept_and_dropped(text: &str) -> Vec<String> {
    text.lines()
        .map(|l| match dropped_in(l) {
            Some(n) => format!("({n} dropped)"),
            None => l.to_owned(),
        })
        .collect()
}

/// The count of lines in a "… dropped" line of the log's own.
fn dropped_in(line: &str) -> Option<usize> {
    let (_, said) = line.split_once("  WARN mcl log mcl_crash::logs: ")?;
    if said == "1 log line was dropped while the disk didn't answer" {
        return Some(1);
    }
    said.strip_suffix(" log lines were dropped while the disk didn't answer")?
        .parse()
        .ok()
}

/// A line written in pieces is one line among the recent ones.
#[test]
fn a_line_written_in_pieces_is_remembered_whole() {
    let disk = Held::new(true);
    let mut log = disk.log(QUEUE);
    let (a, b) = ("in", "pieces");
    writeln!(log, "{a} {b}").unwrap();
    log.write_all(b"two\r\nlines\n").unwrap();
    assert_eq!(log.recent(), ["in pieces", "two", "lines"]);
    assert!(log.flush_within(HANG));
    assert_eq!(disk.text(), "in pieces\ntwo\r\nlines\n");
}

/// A piece with no line end yet is written by a flush, not held back.
#[test]
fn a_flush_writes_a_piece_with_no_end() {
    let disk = Held::new(true);
    let mut log = disk.log(QUEUE);
    log.write_all(b"no end").unwrap();
    assert!(log.recent().is_empty(), "not a line yet");
    assert!(log.flush_within(HANG));
    assert_eq!(disk.text(), "no end");
    assert_eq!(log.recent(), ["no end"]);
}

/// Only the last [`RECENT`] lines stay in memory.
#[test]
fn memory_keeps_the_last_lines_only() {
    let disk = Held::new(true);
    let mut log = disk.log(QUEUE);
    for k in 0..RECENT + 50 {
        writeln!(log, "line {k}").unwrap();
    }
    let recent = log.recent();
    assert_eq!(recent.len(), RECENT);
    assert_eq!(recent[0], "line 50");
    assert_eq!(recent[RECENT - 1], format!("line {}", RECENT + 49));
}

/// A count with no line after it is written by a flush (MCL ending, a report).
#[test]
fn a_flush_writes_the_count_too() {
    let disk = Held::new(false);
    let log = disk.log(2);
    // The log's thread first holds a line of its own at the disk, so no place in the queue frees
    // up meanwhile: two of the ten wait, the last eight are dropped, and no later line carries
    // their count (it did on a slow runner, where the thread took "line 0" while the ten were
    // being logged and "line 9" found a place).
    log.clone().write_all(b"first\n").unwrap();
    disk.until_held();
    log_from_another_thread(&log, 10, || {});
    disk.set(true);
    assert!(log.flush_within(HANG));
    let text = disk.text();
    let (mut kept, mut dropped) = (0, 0);
    for l in text.lines() {
        match dropped_in(l) {
            Some(n) => dropped += n,
            None => kept += 1,
        }
    }
    assert!(dropped_in(text.lines().last().unwrap()).is_some(), "{text}");
    assert_eq!((kept, dropped), (3, 8), "{text}");
}

/// A report made while the disk holds the log's last lines still has them: the app's memory of
/// them, sent with its freeze, stands in for the file's end.
#[test]
fn a_report_has_the_last_lines_while_the_disk_holds_them() {
    /// The real log file, behind a disk that can hold its writes.
    struct HeldFile(Held, fs::File);
    impl Write for HeldFile {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.write_all(buf)?;
            self.1.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.1.flush()
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path();
    fs::create_dir_all(dir(data)).unwrap();
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(current(&dir(data), APP))
        .unwrap();
    let disk = Held::new(true);
    let log = Rolling::over(
        Inner {
            dir: dir(data),
            name: APP,
            file: Some(Box::new(HeldFile(disk.clone(), file))),
            size: 0,
        },
        QUEUE,
        Homes::default(),
    )
    .unwrap();
    let mut w = log.clone();
    writeln!(w, "before the freeze").unwrap();
    assert!(log.flush_within(HANG));

    disk.set(false);
    writeln!(w, "a slow frame").unwrap();
    writeln!(w, "the window stopped responding").unwrap();
    assert!(!log.flush_within(Duration::from_millis(100)), "held");
    assert_eq!(tail(data, RECENT), ["before the freeze"], "not in the file");

    // As the monitor will get them: with the freeze. (MDM's test goes on through its report;
    // MCL's report comes with the monitor, later.)
    let sent = log.recent();
    let want = [
        "before the freeze",
        "a slow frame",
        "the window stopped responding",
    ];
    assert_eq!(tail_or_recent(data, RECENT, &sent), want);
    // Never more than asked for.
    assert_eq!(
        tail_or_recent(data, 1, &sent),
        ["the window stopped responding"]
    );

    // Once the disk caught up, the file is taken again (it may have lines logged since).
    disk.set(true);
    writeln!(w, "recovered").unwrap();
    assert!(log.flush_within(HANG));
    let file = tail_or_recent(data, RECENT, &want.map(String::from));
    assert_eq!(file.last().map(String::as_str), Some("recovered"));
}

// Account folders (the rule itself is tested in scrub.rs).

/// An account whose home folder is `<tmp>\Ann Example`, beside another's, `<tmp>\Bob Example`:
/// temporary folders, so no real account's name is written here.
fn accounts() -> (tempfile::TempDir, PathBuf, PathBuf, Homes) {
    let tmp = tempfile::tempdir().unwrap();
    let (mine, other) = (
        tmp.path().join("Ann Example"),
        tmp.path().join("Bob Example"),
    );
    let var = mine.clone().into_os_string();
    let homes = Homes::from_vars(|k| (k == "USERPROFILE").then(|| var.clone()));
    (tmp, mine, other, homes)
}

/// A path under the home folder that reaches the log comes out as `~`, and one under another
/// account's as `<user>`: in the file, in the lines kept in memory for a report, and in a
/// report's tail.
#[test]
fn a_logged_path_under_the_home_folder_comes_out_scrubbed() {
    let (_accounts, home, other, homes) = accounts();
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path();
    let mut log = Rolling::with_homes(dir(data), APP, homes).unwrap();
    let item = home
        .join("AppData")
        .join("Local")
        .join("Temp")
        .join("a.tmp");
    writeln!(log, "INFO mcl_app: skipped {}", item.display()).unwrap();
    // `Debug` writes a path in many pieces (each escape apart): still one line, scrubbed whole.
    writeln!(log, "INFO mcl_app: skipped {item:?}").unwrap();
    writeln!(log, "INFO mcl_app: and {}", other.join("x.tmp").display()).unwrap();
    log.flush().unwrap();

    let file = fs::read_to_string(current(&dir(data), APP)).unwrap();
    for name in ["Ann Example", "Bob Example"] {
        assert!(!file.contains(name), "{file}");
    }
    let sep = std::path::MAIN_SEPARATOR;
    let shown = format!("skipped ~{sep}AppData{sep}Local{sep}Temp{sep}a.tmp");
    assert!(file.contains(&shown), "{file}");
    assert!(file.contains(&format!("{sep}<user>{sep}x.tmp")), "{file}");
    assert_eq!(file.lines().count(), 3, "{file}");
    let lines: Vec<String> = log.recent().into_iter().chain(tail(data, RECENT)).collect();
    assert_eq!(lines.len(), 6);
    for line in lines {
        assert!(
            !line.contains("Ann Example") && !line.contains("Bob Example"),
            "{line}"
        );
        assert!(
            line.contains("skipped \"~") || line.contains(&shown) || line.contains("<user>"),
            "{line}"
        );
    }
}

/// The log of this account hides this account's home folder, and its temporary folder as its
/// own variable writes it (on Windows often the home's short, 8.3, form): a cleaner's first
/// target.
#[test]
fn the_log_hides_this_accounts_home_and_temp_folders() {
    let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) else {
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let mut log = Rolling::new(dir(tmp.path()), APP).unwrap();
    writeln!(log, "{}", PathBuf::from(home).join("Documents").display()).unwrap();
    let temp = std::env::temp_dir().join("x.tmp");
    writeln!(log, "{}", temp.display()).unwrap();
    log.flush().unwrap();
    let sep = std::path::MAIN_SEPARATOR;
    let tail = tail(tmp.path(), 2);
    assert_eq!(tail[0], format!("~{sep}Documents"));
    let temp = temp.display().to_string();
    if temp
        .to_ascii_lowercase()
        .contains(&format!("{sep}appdata{sep}"))
    {
        assert!(
            tail[1].starts_with(&format!("~{sep}")),
            "{temp} became {}",
            tail[1]
        );
    }
}

/// A writer that never ends its line: past [`PIECE`] its piece is written as a line, so memory
/// doesn't grow without end.
#[test]
fn a_line_that_never_ends_is_written_in_pieces_of_a_bounded_size() {
    let disk = Held::new(true);
    let mut log = disk.log(QUEUE);
    let chunk = [b'x'; 1000];
    for _ in 0..(PIECE / 1000) * 3 {
        log.write_all(&chunk).unwrap();
        assert!(log.hand().partial.len() < PIECE + chunk.len());
    }
    assert!(log.flush_within(HANG));
    assert_eq!(disk.text().len(), (PIECE / 1000) * 3 * 1000, "nothing lost");
    assert!(log.hand().partial.is_empty());
    assert!(log.recent().len() >= 3, "written as lines of their own");
}

/// `MCL_LOG` sets the filter when it parses; the default otherwise.
#[test]
fn the_filter_variable_overrides_the_default() {
    assert_eq!(
        filter(None).to_string(),
        filter(Some(DEFAULT_FILTER)).to_string()
    );
    assert_eq!(filter(Some("debug")).to_string(), "debug");
    assert_eq!(
        filter(Some("mcl_app=loud")).to_string(),
        filter(None).to_string(),
        "one that doesn't parse leaves the default"
    );
}

/// A thread that logs while it is inside the log (the panic hook, after a panic in there) doesn't
/// wait for itself: its line is left out, and the log works on once it is out.
#[test]
fn a_thread_inside_the_log_does_not_wait_for_itself() {
    let tmp = tempfile::tempdir().unwrap();
    let mut log = Rolling::new(dir(tmp.path()), APP).unwrap();
    let (told, over) = std::sync::mpsc::channel();
    // Of its own, so that one that waits for ever fails the test instead of hanging it.
    std::thread::spawn(move || {
        let same = log.clone();
        let inside = same.hand();
        log.write_all(b"from inside\n").unwrap();
        let flushed = log.flush_within(Duration::from_secs(5));
        let recent = log.recent();
        drop(inside);
        log.write_all(b"after it\n").unwrap();
        told.send((flushed, recent, log.recent())).unwrap();
    });
    let (flushed, recent, after) = over
        .recv_timeout(Duration::from_secs(60))
        .expect("the thread waits for itself");
    assert!(!flushed);
    assert!(recent.is_empty(), "{recent:?}");
    assert_eq!(after, ["after it"]);
}
