//! The data folder's order, the command line, and the channel on loopback (ported from Mister
//! Download Manager's, with its download and browser cases left out).

use super::*;

/// The data folder is worked out once; later calls (every tick of the window) don't look at the
/// disk again.
#[test]
fn a_kept_value_is_worked_out_once() {
    let cell = OnceLock::new();
    let calls = std::cell::Cell::new(0);
    let make = || {
        calls.set(calls.get() + 1);
        Some(PathBuf::from("data"))
    };
    assert_eq!(once(&cell, make), Some(PathBuf::from("data")));
    assert_eq!(once(&cell, make), Some(PathBuf::from("data")));
    assert_eq!(once(&cell, make), Some(PathBuf::from("data")));
    assert_eq!(calls.get(), 1);
}

/// A junction at `link` to `target` (Windows: `mklink /J`, which needs no administrator), as an
/// unelevated program could plant one.
#[cfg(windows)]
pub(crate) fn junction(link: &Path, target: &Path) {
    let ok = std::process::Command::new("cmd")
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(link)
        .arg(target)
        .stdout(std::process::Stdio::null())
        .status()
        .expect("cmd runs")
        .success();
    assert!(ok, "the junction was made");
}

/// Takes any folder as it is (the order's own test).
fn anywhere(dir: &Path) -> Result<PathBuf, String> {
    Ok(dir.to_owned())
}

/// Writes anywhere (the order's own test).
fn writes(_: &Path) -> Result<(), String> {
    Ok(())
}

/// Sets nothing aside (a copy without the app's set-aside: tests, tools, not elevated).
fn no_aside(_: &Path) -> Option<Result<PathBuf, String>> {
    None
}

/// `MCL_DATA_DIR` first, then the portable folder, then the profile's places in order; a later
/// one isn't even looked for (the portable check writes to the disk).
#[test]
fn the_data_folder_is_chosen_in_order() {
    let tmp = tempfile::tempdir().unwrap();
    let chosen = tmp.path().join("chosen");
    let portable = tmp.path().join("bin").join("data");
    let roaming = tmp.path().join("Roaming").join(FOLDER);
    let local = tmp.path().join("Local").join(FOLDER);
    let never = || -> Option<PathBuf> { panic!("not asked") };
    let no_places = || -> Vec<PathBuf> { panic!("not asked") };
    let dir = |r: Resolved| r.dir;
    assert_eq!(
        dir(choose_data_dir(
            Some(chosen.clone()),
            never,
            no_places,
            anywhere,
            writes,
            no_aside
        )),
        Some(chosen)
    );
    assert_eq!(
        dir(choose_data_dir(
            None,
            || Some(portable.clone()),
            no_places,
            anywhere,
            writes,
            no_aside
        )),
        Some(portable)
    );
    let places = || vec![roaming.clone(), local.clone()];
    let got = choose_data_dir(None, || None, places, anywhere, writes, no_aside);
    assert_eq!(got.dir, Some(roaming.clone()));
    assert!(got.refused.is_empty());
    assert_eq!(
        choose_data_dir(None, || None, Vec::new, anywhere, writes, no_aside),
        Resolved::default()
    );
    // A relative folder is made full.
    assert!(
        choose_data_dir(
            Some("rel".into()),
            never,
            no_places,
            anywhere,
            writes,
            no_aside
        )
        .dir
        .unwrap()
        .is_absolute()
    );
}

/// A place that isn't trusted is passed over for the next, and why is kept for the log; a
/// portable folder that can't be written too. A refused `MCL_DATA_DIR` gives no folder at all:
/// a test copy never takes the installed copy's.
#[test]
fn a_refused_place_falls_back_to_the_next_and_says_why() {
    let roaming = PathBuf::from("roaming");
    let local = PathBuf::from("local");
    let portable = PathBuf::from("portable");
    let not = |bad: &'static str| {
        move |p: &Path| {
            if p.ends_with(bad) {
                Err(format!("{} is a link", p.display()))
            } else {
                Ok(p.to_owned())
            }
        }
    };
    let places = || vec![roaming.clone(), local.clone()];
    let got = choose_data_dir(None, || None, places, not("roaming"), writes, no_aside);
    assert_eq!(got.dir, Some(local.clone()));
    assert_eq!(got.refused, ["roaming is a link"]);

    let got = choose_data_dir(
        None,
        || Some(portable.clone()),
        places,
        not("portable"),
        writes,
        no_aside,
    );
    assert_eq!(got.dir, Some(roaming.clone()));
    assert_eq!(got.refused, ["portable copy: portable is a link"]);

    let read_only = |_: &Path| Err("portable takes no file".to_string());
    let got = choose_data_dir(
        None,
        || Some(portable.clone()),
        places,
        anywhere,
        read_only,
        no_aside,
    );
    assert_eq!(got.dir, Some(roaming.clone()));
    assert_eq!(got.refused, ["portable copy: portable takes no file"]);

    let both = |p: &Path| not("roaming")(p).and_then(|_| not("local")(p));
    let got = choose_data_dir(None, || None, places, both, writes, no_aside);
    assert_eq!(got.dir, None);
    assert_eq!(got.refused.len(), 2);

    let never = || -> Vec<PathBuf> { panic!("not asked") };
    let got = choose_data_dir(
        Some("chosen".into()),
        || None,
        never,
        not("chosen"),
        writes,
        no_aside,
    );
    assert_eq!(got.dir, None, "no fallback for a test copy's own folder");
    assert!(
        got.refused[0].starts_with("MCL_DATA_DIR: "),
        "{:?}",
        got.refused
    );
}

/// A profile's folder an elevated copy refused for who made it or who can change it: set aside,
/// the place made new and taken (with nothing of the old folder's), and the set-aside kept for the
/// log. The next place isn't used: settings don't split between two folders.
#[test]
fn a_refused_profile_folder_is_set_aside_and_made_new() {
    let roaming = PathBuf::from("roaming");
    let local = PathBuf::from("local");
    let places = || vec![roaming.clone(), local.clone()];
    let aside = std::cell::Cell::new(0);
    // Refused until it is set aside (a program that wasn't elevated made it).
    let take = |p: &Path| {
        if p == roaming && aside.get() == 0 {
            Err("roaming was made by a program that wasn't elevated: not used".to_string())
        } else {
            Ok(p.to_owned())
        }
    };
    let set_aside = |p: &Path| {
        assert_eq!(p, roaming, "the refused place only");
        aside.set(aside.get() + 1);
        Some(Ok(PathBuf::from("roaming.refused-1")))
    };
    let got = choose_data_dir(None, || None, places, take, writes, set_aside);
    assert_eq!(got.dir, Some(roaming.clone()));
    assert_eq!(aside.get(), 1);
    assert_eq!(
        got.set_aside,
        [SetAside {
            was: roaming.clone(),
            now: PathBuf::from("roaming.refused-1"),
            settings: OldFile::None,
        }]
    );
    assert_eq!(
        got.refused,
        ["roaming was made by a program that wasn't elevated: not used"]
    );
}

/// The settings file read as the folder was set aside comes with it, as it was read.
#[test]
fn a_folder_set_aside_brings_its_settings_file() {
    for settings in [
        OldFile::Read(b"{}".as_slice().into()),
        OldFile::Left("it is a link".into()),
        OldFile::None,
    ] {
        let asked = std::cell::Cell::new(false);
        let take = |p: &Path| match asked.get() {
            true => Ok(p.to_owned()),
            false => Err("theirs".to_string()),
        };
        let set_aside = |_: &Path| {
            asked.set(true);
            Some(Ok(Aside {
                now: "roaming.refused-1".into(),
                settings: settings.clone(),
            }))
        };
        let places = || vec![PathBuf::from("roaming")];
        let got = choose_data_dir(None, || None, places, take, writes, set_aside);
        assert_eq!(got.set_aside[0].settings, settings);
    }
}

/// A refused folder that isn't set aside (a link, one that can't be judged): left as it is, why
/// kept for the log, and the next place used. One made again in its place after it was set aside
/// (a program racing the app) isn't set aside twice: the next place. A copy without a set-aside
/// (tests, tools, not elevated) never asks.
#[test]
fn a_folder_not_set_aside_is_passed_over_as_before() {
    let roaming = PathBuf::from("roaming");
    let local = PathBuf::from("local");
    let places = || vec![roaming.clone(), local.clone()];
    let refuse_roaming = |p: &Path| {
        if p == roaming {
            Err("roaming is a link: not used".to_string())
        } else {
            Ok(p.to_owned())
        }
    };
    let left = |_: &Path| {
        Some(Err::<PathBuf, _>(
            "roaming is a link: not set aside".to_string(),
        ))
    };
    let got = choose_data_dir(None, || None, places, refuse_roaming, writes, left);
    assert_eq!(got.dir, Some(local.clone()));
    assert!(got.set_aside.is_empty());
    assert_eq!(
        got.refused,
        [
            "roaming is a link: not used",
            "roaming is a link: not set aside"
        ]
    );

    let asked = std::cell::Cell::new(0);
    let again = |_: &Path| {
        asked.set(asked.get() + 1);
        Some(Ok(PathBuf::from("roaming.refused-1")))
    };
    let got = choose_data_dir(None, || None, places, refuse_roaming, writes, again);
    assert_eq!(got.dir, Some(local.clone()));
    assert_eq!(asked.get(), 1, "set aside once");
    assert_eq!(got.set_aside.len(), 1);
    assert_eq!(got.refused.len(), 2, "{:?}", got.refused);

    let got = choose_data_dir(None, || None, places, refuse_roaming, writes, no_aside);
    assert_eq!(got.dir, Some(local));
    assert_eq!(got.refused, ["roaming is a link: not used"]);
}

/// Another copy starting at the same time set the folder aside and made it new first: this
/// one's set-aside finds the new folder kept from the account's programs and leaves it, and the
/// place is taken again.
#[test]
fn a_folder_another_copy_made_new_meanwhile_is_taken() {
    let roaming = PathBuf::from("roaming");
    let tries = std::cell::Cell::new(0);
    let take = |p: &Path| {
        tries.set(tries.get() + 1);
        if tries.get() == 1 {
            Err("roaming was made by a program that wasn't elevated: not used".to_string())
        } else {
            Ok(p.to_owned())
        }
    };
    let kept = |_: &Path| {
        Some(Err::<PathBuf, _>(
            "roaming is kept: not set aside".to_string(),
        ))
    };
    let got = choose_data_dir(None, || None, || vec![roaming.clone()], take, writes, kept);
    assert_eq!(got.dir, Some(roaming));
    assert!(got.set_aside.is_empty());
}

/// `MCL_DATA_DIR` and a portable copy's folder are never set aside: only the profile's places.
#[test]
fn only_the_profiles_places_are_set_aside() {
    let never = |p: &Path| -> Option<Result<PathBuf, String>> { panic!("{p:?} set aside") };
    let refuse = |p: &Path| {
        Err(format!(
            "{} was made by a program that wasn't elevated",
            p.display()
        ))
    };
    let got = choose_data_dir(
        Some("chosen".into()),
        || None,
        Vec::new,
        refuse,
        writes,
        never,
    );
    assert_eq!(got.dir, None);
    let got = choose_data_dir(
        None,
        || Some(PathBuf::from("portable")),
        Vec::new,
        refuse,
        writes,
        never,
    );
    assert_eq!(got.dir, None);
}

/// Whether the data folder was made now (it wasn't there: a first start, or renamed or removed
/// since the last run) is kept for the log; one that was there is not.
#[test]
fn a_data_folder_made_now_is_told_from_one_that_was_there() {
    let tmp = tempfile::tempdir().unwrap();
    let there = tmp.path().join("there");
    std::fs::create_dir(&there).unwrap();
    let missing = tmp.path().join("missing");
    let made = |place: &Path| {
        choose_data_dir(
            None,
            || None,
            || vec![place.to_owned()],
            anywhere,
            writes,
            no_aside,
        )
        .made
    };
    assert!(!made(&there));
    assert!(made(&missing));
    let chosen = choose_data_dir(Some(there), || None, Vec::new, anywhere, writes, no_aside);
    assert!(!chosen.made);
}

/// The data folder is the path the place was taken by (the hold's: links resolved), and whether
/// it is a portable copy's is kept as such, not told from how its path is written.
#[test]
fn the_data_folder_is_the_path_it_was_taken_by() {
    let held = |p: &Path| Ok::<_, String>(PathBuf::from("held").join(p));
    let got = choose_data_dir(
        None,
        || Some(PathBuf::from("portable")),
        Vec::new,
        held,
        writes,
        no_aside,
    );
    assert_eq!(got.dir, Some(PathBuf::from("held").join("portable")));
    assert!(got.portable);
    let got = choose_data_dir(
        None,
        || None,
        || vec![PathBuf::from("roaming")],
        held,
        writes,
        no_aside,
    );
    assert_eq!(got.dir, Some(PathBuf::from("held").join("roaming")));
    assert!(!got.portable);
    // The portable folder is probed where it was taken.
    let probed = std::cell::RefCell::new(Vec::new());
    let probe = |p: &Path| {
        probed.borrow_mut().push(p.to_owned());
        Ok(())
    };
    choose_data_dir(
        None,
        || Some(PathBuf::from("portable")),
        Vec::new,
        held,
        probe,
        no_aside,
    );
    assert_eq!(*probed.borrow(), [PathBuf::from("held").join("portable")]);
}

/// Without a hold (tests, tools), a trusted folder is taken as it is and nothing is made; one
/// that isn't trusted is refused.
#[test]
fn without_a_hold_a_folder_is_taken_as_it_is() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("not").join("made");
    assert_eq!(take_dir(&dir), Ok(dir.clone()));
    assert!(!tmp.path().join("not").exists());
}

/// For real: a junction planted where the profile's folder goes is refused (with the real link
/// check), and the next place is used.
#[cfg(windows)]
#[test]
fn a_planted_junction_as_the_data_folder_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("system");
    std::fs::create_dir(&target).unwrap();
    let roaming = tmp.path().join("Roaming");
    std::fs::create_dir(&roaming).unwrap();
    let planted = roaming.join(FOLDER);
    junction(&planted, &target);
    let local = tmp.path().join("Local").join(FOLDER);
    let places = || vec![planted.clone(), local.clone()];
    let got = choose_data_dir(None, || None, places, take_dir, writable::probe, no_aside);
    assert_eq!(got.dir, Some(local.clone()));
    assert!(got.refused[0].contains("is a link"), "{:?}", got.refused);
    // The same junction as `MCL_DATA_DIR`, or above it: no data folder.
    for chosen in [planted.clone(), planted.join("sub")] {
        let got = choose_data_dir(
            Some(chosen),
            || None,
            Vec::new,
            take_dir,
            writable::probe,
            no_aside,
        );
        assert_eq!(got.dir, None, "{:?}", got.refused);
    }
    // Made or used through `private_dir`: refused too, and nothing written where it points.
    let err = private_dir(&planted.join("logs")).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::PermissionDenied, "{err}");
    assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0);
}

/// `MCL_DATA_DIR` is read only in a build that reads it: a release ignores it, set or not.
#[test]
fn a_release_build_ignores_the_data_dir_variable() {
    let set = Some(std::ffi::OsString::from("C:\\elsewhere"));
    assert_eq!(chosen_from(set.clone(), false), None, "a release");
    assert_eq!(
        chosen_from(set, true),
        Some(PathBuf::from("C:\\elsewhere")),
        "a debug build or the dev feature"
    );
    assert_eq!(chosen_from(Some("".into()), true), None, "empty: unset");
    assert_eq!(chosen_from(None, true), None);
    // This build's switch follows its configuration.
    assert_eq!(
        DATA_DIR_VAR_READ,
        cfg!(debug_assertions) || cfg!(feature = "dev")
    );
}

/// Portable mode takes the marker file beside the program: a `data` folder alone isn't enough
/// (an elevated app can write one anywhere). With the marker, the `data` folder is the data
/// folder, made when missing.
#[test]
fn portable_mode_needs_the_marker() {
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(portable_folder(tmp.path()), None);
    std::fs::create_dir(tmp.path().join("data")).unwrap();
    assert_eq!(portable_folder(tmp.path()), None, "a data folder alone");
    std::fs::create_dir(tmp.path().join(PORTABLE_MARKER)).unwrap();
    assert_eq!(
        portable_folder(tmp.path()),
        None,
        "a folder named as the marker"
    );
    std::fs::remove_dir(tmp.path().join(PORTABLE_MARKER)).unwrap();
    std::fs::write(tmp.path().join(PORTABLE_MARKER), b"").unwrap();
    let data = tmp.path().join("data");
    assert_eq!(portable_folder(tmp.path()), Some(data.clone()));
    std::fs::remove_dir(&data).unwrap();
    // Missing: made by the test write, which leaves nothing behind.
    let got = choose_data_dir(
        None,
        || portable_folder(tmp.path()),
        Vec::new,
        take_dir,
        writable::probe,
        no_aside,
    );
    assert_eq!(got.dir, Some(data.clone()));
    assert_eq!(std::fs::read_dir(&data).unwrap().count(), 0);
}

/// The lock held by another instance is told apart from a lock nobody can take: a file where the
/// data folder should be, or a lock file that can't be opened, fails with why.
#[test]
fn a_held_lock_is_told_apart_from_one_that_cant_be_taken() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let first = lock_in(&data).expect("the first takes it");
    assert_eq!(lock_in(&data).unwrap_err(), LockError::Held);
    drop(first);
    let again = lock_in(&data).expect("free again");
    drop(again);
    // A file in the data folder's place.
    let file = tmp.path().join("a file");
    std::fs::write(&file, b"").unwrap();
    match lock_in(&file) {
        Err(LockError::Failed(why)) => assert!(why.contains("is not a folder"), "{why}"),
        other => panic!("{other:?}"),
    }
    // A folder in the lock file's place.
    let odd = tmp.path().join("odd");
    std::fs::create_dir_all(odd.join("instance.lock")).unwrap();
    match lock_in(&odd) {
        Err(LockError::Failed(why)) => assert!(why.contains("can't be opened"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_command_line() {
    let a = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
    let c = parse_args(&a("/show Registry")).unwrap();
    assert_eq!(c.show.as_deref(), Some("registry"));
    assert!(!c.exit);
    // The app's own switch, and the other spellings.
    assert_eq!(
        parse_args(&a("--section tools/Startup")).unwrap().show,
        Some("tools/startup".into())
    );
    assert_eq!(
        parse_args(&a("-SHOW custom")).unwrap().show,
        Some("custom".into())
    );
    assert!(parse_args(&a("/exit")).unwrap().exit);
    assert!(parse_args(&a("/EXIT")).unwrap().exit);
    // Others are not the running app's.
    assert!(parse_args(&a("stray")).is_none());
    assert!(parse_args(&a("--measure")).is_none());
    assert!(parse_args(&[]).is_none());
}

/// Send `data` to a fresh local socket and return what `read_request` makes of it.
fn request_from(data: Vec<u8>) -> Result<String, Option<TooLarge>> {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let addr = l.local_addr().unwrap();
    let client = std::thread::spawn(move || {
        let mut s = TcpStream::connect(addr).unwrap();
        let _ = s.write_all(&data);
        std::thread::sleep(Duration::from_millis(300));
    });
    let (conn, _) = l.accept().unwrap();
    let got = read_request(&conn);
    client.join().unwrap();
    got
}

#[test]
fn request_lines_are_bounded() {
    assert_eq!(
        request_from(b"{\"a\":1}\nrest".to_vec()).ok().as_deref(),
        Some("{\"a\":1}")
    );
    assert!(
        matches!(
            request_from(vec![b'x'; MAX_REQUEST + 10]),
            Err(Some(TooLarge))
        ),
        "oversized"
    );
}

/// A running accept loop on a fresh port: (port, received commands).
fn test_server(token: &str) -> (u16, std::sync::mpsc::Receiver<Incoming>) {
    test_server_waking(token, || {})
}

/// A running accept loop whose app is woken through `wake`: (port, received commands).
fn test_server_waking(
    token: &str,
    wake: impl Fn() + Send + Sync + 'static,
) -> (u16, std::sync::mpsc::Receiver<Incoming>) {
    let (port, rx, _) = test_server_gated(token, wake);
    (port, rx)
}

/// [`test_server_waking`] with the app's [`Gate`].
fn test_server_gated(
    token: &str,
    wake: impl Fn() + Send + Sync + 'static,
) -> (u16, std::sync::mpsc::Receiver<Incoming>, Gate) {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = l.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    let token = token.to_owned();
    let delivered = std::sync::Arc::new(std::sync::Mutex::new(Delivered::default()));
    let gate = Gate(delivered.clone());
    std::thread::spawn(move || accept_loop(l, token, tx, delivered, wake));
    (port, rx, gate)
}

fn exchange(port: u16, data: &[u8]) -> String {
    let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    // Only a hang gets there: a server that says nothing closes the line.
    s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    s.write_all(data).unwrap();
    let mut reply = String::new();
    let _ = BufReader::new(s).read_line(&mut reply);
    reply
}

/// A client that connects and says nothing is waited for (3 s) while others are served: a real
/// command is answered with the silent one's line still open. A server that took one at a time would
/// have closed that line first, every time. A machine that stands still for those 3 s closes it too,
/// which shows nothing: then a new silent client is tried.
#[test]
fn a_slow_client_does_not_hold_up_a_real_command() {
    let (port, rx) = test_server("secret");
    let line = r#"{"token":"secret","show":"registry"}"#.to_owned() + "\n";
    let still_open = (0..10).any(|_| {
        let slow = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        assert_eq!(exchange(port, line.as_bytes()), "ok\n");
        slow.set_nonblocking(true).unwrap();
        matches!(slow.peek(&mut [0]), Err(e) if e.kind() == std::io::ErrorKind::WouldBlock)
    });
    assert!(still_open, "the silent client was always done with first");
    assert_eq!(rx.recv().unwrap().cmd.show.as_deref(), Some("registry"));
}

#[test]
fn too_large_and_quitting_are_said() {
    let (port, rx) = test_server("secret");
    let big = format!(
        "{{\"token\":\"secret\",\"show\":\"{}\"}}\n",
        "x".repeat(MAX_REQUEST + 10)
    );
    assert_eq!(exchange(port, big.as_bytes()), "too-large\n");
    // A line just under the cap still goes through.
    let fits = format!(
        "{{\"token\":\"secret\",\"show\":\"{}\"}}\n",
        "x".repeat(MAX_REQUEST - 100)
    );
    assert_eq!(exchange(port, fits.as_bytes()), "ok\n");
    drop(rx);
    let line = b"{\"token\":\"secret\",\"exit\":true}\n";
    assert_eq!(exchange(port, line), "gone\n", "the app is quitting");
}

/// The app's gate closed (its window closing): a command is answered `gone` and never reaches
/// the receiver, though the receiver lives; what came before is all there. Opened again (the
/// window stayed open), commands are taken again.
#[test]
fn a_closed_gate_takes_nothing_more() {
    let (port, rx, gate) = test_server_gated("secret", || {});
    let line = b"{\"token\":\"secret\",\"show\":\"custom\"}\n";
    assert_eq!(exchange(port, line), "ok\n");
    gate.close();
    assert_eq!(exchange(port, line), "gone\n");
    assert_eq!(given(&rx), [show("custom")], "only the one taken before");
    gate.open();
    assert_eq!(exchange(port, line), "ok\n");
    assert_eq!(given(&rx), [show("custom")]);
}

#[test]
fn web_pages_and_wrong_tokens_get_nothing() {
    let (port, rx) = test_server("secret");
    let post = b"POST / HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n{\"token\":\"secret\"}";
    assert_eq!(exchange(port, post), "", "no answer to a web page");
    let get = b"GET /?token=secret HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";
    assert_eq!(exchange(port, get), "", "no answer to a web page");
    let wrong = b"{\"token\":\"guess\",\"exit\":true}\n";
    assert_eq!(exchange(port, wrong), "denied\n");
    let none = b"{\"exit\":true}\n";
    assert_eq!(exchange(port, none), "denied\n");
    assert!(rx.try_recv().is_err());
}

/// Every command the app was given so far (waiting a moment for the last ones).
fn given(rx: &std::sync::mpsc::Receiver<Incoming>) -> Vec<Command> {
    let mut all = Vec::new();
    while let Ok(inc) = rx.recv_timeout(Duration::from_millis(500)) {
        all.push(inc.cmd);
    }
    all
}

fn show(section: &str) -> Command {
    Command {
        show: Some(section.into()),
        ..Default::default()
    }
}

/// One hand-over sent again with its id (its `ok` lost) reaches the app once; another hand-over
/// of the same command (a second `/show` of the same section) is a new one.
#[test]
fn a_hand_over_sent_again_is_given_once() {
    let (port, rx) = test_server("secret");
    let cmd = show("registry");
    let wait = Duration::from_secs(5);
    for _ in 0..3 {
        let answer = exchange_at(port, "secret".into(), &cmd, Some("hand-over-1"), wait);
        assert_eq!(answer.ok().as_deref(), Some("ok"));
    }
    let other = exchange_at(port, "secret".into(), &cmd, Some("hand-over-2"), wait);
    assert_eq!(other.ok().as_deref(), Some("ok"));
    // No id: taken as it comes.
    for _ in 0..2 {
        assert_eq!(
            exchange_at(port, "secret".into(), &cmd, None, wait)
                .ok()
                .as_deref(),
            Some("ok")
        );
    }
    assert_eq!(given(&rx).len(), 4);
    // An id that isn't one is ignored, not trusted.
    let bad = "x".repeat(65);
    for _ in 0..2 {
        let answer = exchange_at(port, "secret".into(), &cmd, Some(&bad), wait);
        assert_eq!(answer.ok().as_deref(), Some("ok"));
    }
    assert_eq!(given(&rx).len(), 2);
}

/// An app slow to wake (its window busy) answers before it is woken, and a sender that gave up on
/// the answer and sent again doesn't give the command twice.
#[test]
fn an_answer_too_late_does_not_give_a_command_twice() {
    let (port, rx) = test_server_waking("secret", || {
        std::thread::sleep(Duration::from_secs(2));
    });
    let cmd = show("custom");
    let started = std::time::Instant::now();
    let answer = exchange_at(
        port,
        "secret".into(),
        &cmd,
        Some("slow-1"),
        Duration::from_secs(5),
    );
    assert_eq!(answer.ok().as_deref(), Some("ok"));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "answered before the app was woken: {:?}",
        started.elapsed()
    );
    // Every attempt with the one id, at once.
    let attempts: Vec<_> = (0..8)
        .map(|_| {
            let cmd = cmd.clone();
            std::thread::spawn(move || {
                exchange_at(
                    port,
                    "secret".into(),
                    &cmd,
                    Some("slow-2"),
                    Duration::from_secs(5),
                )
            })
        })
        .collect();
    for a in attempts {
        let _ = a.join().unwrap();
    }
    assert_eq!(given(&rx).len(), 2, "slow-1 and slow-2, once each");
}

/// More connections than the channel handles at once are told `busy` (nothing was taken), not
/// closed unanswered; a [`Handover`]'s attempts go on until one is taken.
#[test]
fn over_the_limit_is_busy_and_nothing_is_lost() {
    let (port, rx) = test_server("secret");
    // Connections that say nothing hold every place for up to 3 s.
    let silent: Vec<_> = (0..MAX_IN_FLIGHT)
        .map(|_| TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap())
        .collect();
    std::thread::sleep(Duration::from_millis(300));
    let cmd = show("tools");
    let answer = exchange_at(
        port,
        "secret".into(),
        &cmd,
        Some("busy-1"),
        Duration::from_secs(5),
    );
    // `busy`, or the line reset as it closed (the request unread): not `ok`.
    assert_ne!(answer.ok().as_deref(), Some("ok"), "nothing was taken");
    assert!(rx.try_recv().is_err());
    // Sent again with the same id until the places free up: taken once.
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while exchange_at(
        port,
        "secret".into(),
        &cmd,
        Some("busy-1"),
        Duration::from_secs(5),
    )
    .ok()
    .as_deref()
        != Some("ok")
    {
        assert!(std::time::Instant::now() < until, "never taken");
        std::thread::sleep(Duration::from_millis(100));
    }
    drop(silent);
    assert_eq!(given(&rx).len(), 1);
}

/// Under load: many hand-overs at once, each attempted several times over, and every one reaches
/// the app exactly once.
#[test]
fn many_hand_overs_at_once_each_given_exactly_once() {
    let (port, rx) = test_server("secret");
    let senders: Vec<_> = (0..64)
        .map(|i| {
            std::thread::spawn(move || {
                let cmd = show(&format!("section-{i}"));
                let id = format!("load-{i}");
                let mut oks = 0;
                let until = std::time::Instant::now() + Duration::from_secs(20);
                // Three attempts that each must be taken, or seen as taken before.
                while oks < 3 && std::time::Instant::now() < until {
                    let a = exchange_at(
                        port,
                        "secret".into(),
                        &cmd,
                        Some(&id),
                        Duration::from_secs(5),
                    );
                    if a.ok().as_deref() == Some("ok") {
                        oks += 1;
                    } else {
                        std::thread::sleep(Duration::from_millis(20));
                    }
                }
                oks
            })
        })
        .collect();
    for s in senders {
        assert_eq!(s.join().unwrap(), 3);
    }
    let mut shown: Vec<_> = given(&rx).into_iter().filter_map(|c| c.show).collect();
    shown.sort();
    let mut want: Vec<_> = (0..64).map(|i| format!("section-{i}")).collect();
    want.sort();
    assert_eq!(shown, want);
}

/// A hand-over's line carries its id and the command's fields, flat.
#[test]
fn a_hand_over_line_carries_its_id() {
    let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = l.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (conn, _) = l.accept().unwrap();
        let line = read_request(&conn).ok().unwrap();
        let _ = (&conn).write_all(b"ok\n");
        line
    });
    let wait = Duration::from_secs(5);
    let answer = exchange_at(port, "t".into(), &show("sysinfo"), Some("d-1"), wait);
    assert_eq!(answer.ok().as_deref(), Some("ok"));
    let line = server.join().unwrap();
    assert!(line.contains("\"id\":\"d-1\""), "{line}");
    assert!(line.contains("\"show\":\"sysinfo\""), "{line}");
    assert!(line.contains("\"token\":\"t\""), "{line}");
}

#[test]
fn secrets_compare_whole() {
    assert!(same_secret("abc", "abc"));
    assert!(!same_secret("abc", "abx") && !same_secret("abc", "ab"));
}

#[test]
fn tokens_are_random() {
    assert_ne!(random_token(), random_token());
    let t = random_token();
    assert_eq!(t.len(), 64);
    assert!(t.bytes().all(|b| b.is_ascii_hexdigit()));
    // Its four parts differ (each under its own key).
    let parts: std::collections::HashSet<_> = (0..4).map(|i| &t[i * 16..i * 16 + 16]).collect();
    assert_eq!(parts.len(), 4, "{t}");
    // Each fresh thread takes fresh keys from the system: with a fixed seed every one of these
    // first tokens would be the same (same process, same words hashed).
    let firsts: std::collections::HashSet<String> = (0..16)
        .map(|_| std::thread::spawn(random_token))
        .collect::<Vec<_>>()
        .into_iter()
        .map(|h| h.join().unwrap())
        .collect();
    assert_eq!(firsts.len(), 16);
}

/// Two copies starting at the same moment (#84): the first is setting the profile's folder aside
/// (open without sharing delete), so the second's hold meets it busy. The second tries again,
/// waiting a moment each time, and takes the same folder once the first is done, rather than
/// passing over to the next place. Deterministic: the busy folder is a hook, and so are the
/// pauses (nothing sleeps).
#[test]
fn a_place_another_copy_holds_for_a_moment_is_waited_for() {
    let roaming = PathBuf::from("roaming");
    let local = PathBuf::from("local");
    let places = || vec![roaming.clone(), local.clone()];
    let tries = std::cell::Cell::new(0);
    // Busy for the first two tries: the other copy's set-aside.
    let take = |p: &Path| {
        if p != roaming {
            return Ok(p.to_owned());
        }
        tries.set(tries.get() + 1);
        if tries.get() <= 2 {
            Err(Refused {
                why: "roaming is open in another program: not used".into(),
                busy: true,
                cause: Cause::Busy,
            })
        } else {
            Ok(p.to_owned())
        }
    };
    let pauses = std::cell::Cell::new(0);
    let pause = || {
        pauses.set(pauses.get() + 1);
        true
    };
    let got = choose_waiting(None, || None, places, take, writes, no_aside, pause);
    assert_eq!(got.dir, Some(roaming), "{:?}", got.refused);
    assert_eq!(tries.get(), 3);
    assert_eq!(pauses.get(), 2, "one pause before each new try");
    assert!(got.refused.is_empty(), "{:?}", got.refused);
}

/// A place still busy when the wait is over (one of the account's programs holding it without
/// sharing, for good): refused as before, why kept for the log, and the next place used. Only the
/// profile's places wait: `MCL_DATA_DIR` and a portable folder are refused at once.
#[test]
fn a_place_busy_for_longer_than_the_wait_is_passed_over() {
    let roaming = PathBuf::from("roaming");
    let local = PathBuf::from("local");
    let places = || vec![roaming.clone(), local.clone()];
    let busy = |p: &Path| {
        if p == local {
            Ok(p.to_owned())
        } else {
            Err(Refused {
                why: format!("{} is open in another program: not used", p.display()),
                busy: true,
                cause: Cause::Busy,
            })
        }
    };
    let pauses = std::cell::Cell::new(0);
    let pause = || {
        pauses.set(pauses.get() + 1);
        pauses.get() <= 3
    };
    let got = choose_waiting(None, || None, places, busy, writes, no_aside, pause);
    assert_eq!(got.dir, Some(local.clone()));
    assert_eq!(pauses.get(), 4, "three pauses, then no more");
    assert_eq!(
        got.refused,
        ["roaming is open in another program: not used"]
    );

    let never = || -> bool { panic!("a pause for a place that isn't the profile's") };
    let got = choose_waiting(
        Some("chosen".into()),
        || None,
        Vec::new,
        busy,
        writes,
        no_aside,
        never,
    );
    assert_eq!(got.dir, None);
    let got = choose_waiting(
        None,
        || Some(PathBuf::from("portable")),
        Vec::new,
        busy,
        writes,
        no_aside,
        never,
    );
    assert_eq!(got.dir, None);
}

/// The first copy set the folder aside while this one's take after its own set-aside attempt
/// found it busy: that take waits too, and the folder made new is taken.
#[test]
fn the_take_after_a_set_aside_waits_for_a_busy_place_too() {
    let roaming = PathBuf::from("roaming");
    let tries = std::cell::Cell::new(0);
    let take = |p: &Path| {
        tries.set(tries.get() + 1);
        match tries.get() {
            1 => Err(Refused::from(
                "roaming was made by a program that wasn't elevated: not used".to_string(),
            )),
            2 => Err(Refused {
                why: "roaming is open in another program: not used".into(),
                busy: true,
                cause: Cause::Busy,
            }),
            _ => Ok(p.to_owned()),
        }
    };
    // The other copy has it open to set it aside: this one's set-aside can't open it.
    let left = |_: &Path| {
        Some(Err::<PathBuf, _>(
            "roaming can't be opened to be renamed".to_string(),
        ))
    };
    let pauses = std::cell::Cell::new(0);
    let pause = || {
        pauses.set(pauses.get() + 1);
        true
    };
    let got = choose_waiting(
        None,
        || None,
        || vec![roaming.clone()],
        take,
        writes,
        left,
        pause,
    );
    assert_eq!(got.dir, Some(roaming));
    assert_eq!(pauses.get(), 1);
}

/// The real pause: none once its time is over (here at once, so nothing sleeps).
#[test]
fn the_pause_for_a_busy_place_ends() {
    let mut pause = pause_while_busy(Duration::ZERO);
    assert!(!pause());
    assert!(!pause());
}

/// The profile's application data folders (#83): fixed places in the profile when the app knows
/// it, whatever the account's settings say (those are never asked then); none when the profile
/// can't be found (never the account's settings in its place); the system's own answer only in a
/// copy that doesn't know the profile (tests, tools).
#[test]
fn the_profiles_places_are_fixed_places_in_it() {
    let profile = PathBuf::from(r"C:\Users\someone");
    let elsewhere = || -> Vec<PathBuf> { panic!("the account's settings asked") };
    assert_eq!(
        app_data(&Profile::In(profile.clone()), elsewhere),
        [
            profile.join("AppData").join("Roaming"),
            profile.join("AppData").join("Local")
        ]
    );
    assert_eq!(
        profile_places(&Profile::In(profile.clone())),
        [
            profile.join("AppData").join("Roaming").join(FOLDER),
            profile.join("AppData").join("Local").join(FOLDER)
        ]
    );
    assert!(app_data(&Profile::Unknown("no list".into()), elsewhere).is_empty());
    let known = || vec![PathBuf::from(r"D:\Elsewhere")];
    assert_eq!(
        app_data(&Profile::Known, known),
        [PathBuf::from(r"D:\Elsewhere")]
    );
}
