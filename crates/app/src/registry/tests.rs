//! The scan's thread and the list of issues, on a made-up PC.

use super::*;
use mcl_registry::fake::{FakePc, hklm};

const DLLS: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\SharedDLLs";

/// Looks until the scan is over (its thread is another's: seen, not timed).
fn wait(scan: &mut Scan) {
    while scan.stand == Stand::Scanning {
        scan.look(Instant::now());
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_scan_lists_what_it_found_and_ticks_what_is_proven() {
    let mut scan = Scan::default();
    assert_eq!((scan.stand, scan.fraction()), (Stand::Never, 0.0));
    scan.start(Box::new(demo::pc()), Check::ALL.to_vec(), || {});
    assert_eq!(scan.stand, Stand::Scanning);
    wait(&mut scan);
    assert_eq!((scan.stand, scan.fraction()), (Stand::Done, 1.0));
    for issue in &scan.issues {
        assert_eq!(issue.ticked, issue.finding.proven(), "{issue:?}");
    }
    // Some of every check, ticked and not.
    let kinds: BTreeSet<Check> = scan.issues.iter().map(|i| i.finding.check).collect();
    assert_eq!(kinds.len(), Check::ALL.len());
    assert!(scan.ticked() > 0 && !scan.all_ticked());
    assert!(
        !scan
            .issues
            .iter()
            .any(|i| i.finding.data.contains("chat.dll"))
    );

    scan.tick_all(false);
    let dll = 0;
    let same = scan.same_kind(&[dll]);
    assert_eq!(scan.issues[dll].finding.check, Check::SharedDlls);
    scan.tick(&same, true);
    let ticked = scan.issues.iter().filter(|i| i.ticked);
    assert!(ticked.clone().all(|i| i.finding.check == Check::SharedDlls));
    assert_eq!(ticked.count(), same.len());
    scan.tick_all(true);
    assert!(scan.all_ticked());

    // Only the checks asked for; the issues of the last scan go.
    scan.start(Box::new(demo::pc()), vec![Check::Startup], || {});
    assert!(scan.issues.is_empty());
    wait(&mut scan);
    assert_eq!(scan.issues.len(), 1);
}

#[test]
fn a_stopped_scan_says_so() {
    let mut pc = FakePc::default();
    for n in 0..50 {
        let dll = format!(r"C:\Gone\{n}.dll");
        pc.value(&hklm(DLLS), &dll, mcl_changes::RegValue::dword(1));
    }
    let mut scan = Scan::default();
    // The first news wakes the page, which the test holds back: the stop is asked for by then.
    let (go, wait_for) = std::sync::mpsc::channel::<()>();
    scan.start(Box::new(pc), Check::ALL.to_vec(), move || {
        let _ = wait_for.recv();
    });
    scan.stop();
    assert!(scan.stopping());
    drop(go);
    wait(&mut scan);
    assert_eq!(scan.stand, Stand::Stopped);
    assert!(scan.issues.len() < 50, "{}", scan.issues.len());
}

/// A scan that is done lets the next one start at once, also while its thread is still ending.
#[test]
fn a_new_scan_doesnt_wait_for_the_last_ones_thread() {
    let mut scan = Scan::default();
    let (go, wait_for) = std::sync::mpsc::channel::<()>();
    let news = std::sync::atomic::AtomicUsize::new(0);
    // Nothing to look at: one piece of news on the way, then the report, where the thread stays.
    scan.start(
        Box::new(FakePc::default()),
        vec![Check::Startup],
        move || {
            if news.fetch_add(1, Ordering::SeqCst) == 1 {
                let _ = wait_for.recv();
            }
        },
    );
    wait(&mut scan);
    assert_eq!(scan.stand, Stand::Done);
    scan.start(Box::new(demo::pc()), vec![Check::Startup], || {});
    assert_eq!(scan.stand, Stand::Scanning);
    drop(go);
    wait(&mut scan);
    assert_eq!(scan.issues.len(), 1);
}

/// Tests run side by side, each with scans of its own: more at once than the app allows itself.
#[test]
fn the_scans_of_other_tests_take_no_place() {
    let scans = [(); 8].map(|()| {
        let mut scan = Scan::default();
        let (go, wait_for) = std::sync::mpsc::channel::<()>();
        scan.start(Box::new(demo::pc()), vec![Check::Startup], move || {
            let _ = wait_for.recv();
        });
        (scan, go)
    });
    for (mut scan, go) in scans {
        assert_eq!(scan.stand, Stand::Scanning);
        drop(go);
        wait(&mut scan);
        assert_eq!(scan.issues.len(), 1);
    }
}

#[test]
fn a_scan_that_breaks_is_a_failure() {
    let mut scan = Scan::default();
    scan.start(Box::new(Broken), vec![Check::Startup], || {});
    wait(&mut scan);
    assert_eq!(scan.stand, Stand::Failed);
}

/// A PC whose reading panics.
struct Broken;

impl Pc for Broken {
    fn two_views(&self) -> bool {
        panic!("made up")
    }
    fn windows(&self) -> Option<String> {
        None
    }
    fn expand(&self, text: &str) -> String {
        text.into()
    }
    fn account_classes(&self) -> Result<mcl_changes::RegKey, mcl_registry::Unread> {
        Err(mcl_registry::Unread)
    }
    fn roams(&self) -> bool {
        true
    }
    fn values(
        &self,
        _: &mcl_changes::RegKey,
    ) -> Result<mcl_registry::Listed<mcl_changes::NamedValue>, mcl_registry::Unread> {
        Err(mcl_registry::Unread)
    }
    fn keys(
        &self,
        _: &mcl_changes::RegKey,
    ) -> Result<mcl_registry::Listed<String>, mcl_registry::Unread> {
        Err(mcl_registry::Unread)
    }
    fn key_exists(&self, _: &mcl_changes::RegKey) -> Result<bool, mcl_registry::Unread> {
        Err(mcl_registry::Unread)
    }
    fn tree(
        &self,
        _: &mcl_changes::RegKey,
    ) -> Result<Option<mcl_changes::RegTree>, mcl_registry::Unread> {
        Err(mcl_registry::Unread)
    }
    fn at(&self, _: &str) -> mcl_registry::There {
        mcl_registry::There::Unknown
    }
    fn program(&self, _: &str) -> mcl_registry::There {
        mcl_registry::There::Unknown
    }
}

/// The app's own tests never look at the registry of the PC they run on.
#[test]
fn tests_scan_a_made_up_pc() {
    assert!(demo::asked_for().is_some());
}

#[test]
fn the_list_is_saved_as_text_never_over_another_file() {
    let mut scan = Scan::default();
    scan.start(Box::new(demo::pc()), vec![Check::Startup], || {});
    wait(&mut scan);
    let issues: Vec<&Issue> = scan.issues.iter().collect();
    let text = save::text(&issues, |i| {
        let odd = format!("{}\t\r\n\u{202E}x", i.finding.data);
        [
            problem(i.finding.check).into(),
            odd,
            "key".into(),
            "me".into(),
        ]
    });
    let lines: Vec<&str> = text.split_terminator("\r\n").collect();
    assert_eq!(lines.len(), 2, "{text:?}");
    assert_eq!(lines[0], "Ticked\tProblem\tData\tRegistry Key\tUser");
    let cells: Vec<&str> = lines[1].split('\t').collect();
    assert_eq!(cells.len(), 5, "{cells:?}");
    assert_eq!(
        (cells[0], cells[1], cells[4]),
        ("Yes", "Run At Startup", "me")
    );

    // As the list shows it.
    assert_eq!(cells[2], format!("{} x", scan.issues[0].finding.data));

    let folder = tempfile::tempdir().unwrap();
    let first = save::write(folder.path(), &text).unwrap();
    let second = save::write(folder.path(), "other").unwrap();
    assert_ne!(first, second);
    let read = std::fs::read(&first).unwrap();
    assert_eq!(read, [b"\xEF\xBB\xBF", text.as_bytes()].concat());
    assert!(save::write(&folder.path().join("gone"), "x").is_err());
}

/// A disk that fills up during the save: no cut list stays, and no other file goes.
#[test]
fn a_save_that_fails_half_way_leaves_no_file() {
    use std::io::Write;
    let folder = tempfile::tempdir().unwrap();
    let whole = save::write(folder.path(), "whole").unwrap();
    let cut = save::write_with(folder.path(), |file| {
        file.write_all(b"half of")?;
        Err(std::io::ErrorKind::StorageFull.into())
    });
    assert_eq!(cut.unwrap_err().kind(), std::io::ErrorKind::StorageFull);
    let left = std::fs::read_dir(folder.path()).unwrap();
    let left: Vec<_> = left.map(|f| f.unwrap().path()).collect();
    assert_eq!(left, [whole]);
}

#[test]
fn a_save_without_an_answer_is_left_behind() {
    let now = Instant::now();
    let (go, wait_for) = std::sync::mpsc::channel::<()>();
    let folder = move || {
        let _ = wait_for.recv();
        None
    };
    let mut saving = save::Saving::start("x".into(), folder, || {}).unwrap();
    assert_eq!(saving.look(now), None);
    let late = Instant::now() + crate::tools::reading::LIMIT;
    let said = saving.look(late).unwrap();
    assert!(said.contains("doesn't answer"), "{said}");
    drop(go);

    let mut broken = save::Saving::start("x".into(), || panic!("made up"), || {}).unwrap();
    let said = loop {
        if let Some(said) = broken.look(now) {
            break said;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(said, save::FAILED);
}
