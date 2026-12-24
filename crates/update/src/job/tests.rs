//! An update's whole way against the fake GitHub on this computer's loopback, in a program's folder
//! of the test's own: what stops it at each step, and what is then left.

use std::path::Path;
use std::sync::mpsc::channel;
use std::time::Duration;

use super::*;
use crate::exchange::{State, disk, exchange, state};
use crate::openpgp::test_key::{self, Sig, TestKey};
use crate::release::{SUMS, SUMS_SIG};
use crate::tests::{
    Cut, Fake, Reply, Server, VERSION, found, left, net, net_through, object_path, sums_of,
    zip_name,
};
use crate::unpack::tests::zip_of;

/// Longer than any of these takes on a busy machine.
const WAIT: Duration = Duration::from_secs(60);

fn signed_by(key: &TestKey) -> Signed {
    let public = key.public_armored();
    Arc::new(move |sums: &[u8], sig: &[u8]| crate::signed_by(&public, sums, sig))
}

/// A release whose zip holds a program, signed by `key`.
fn release_of_a_program(key: &TestKey, dir: &Path) -> (Fake, Vec<u8>) {
    let at = dir.join("made.zip");
    drop(zip_of(
        &at,
        &[
            ("MisterCleaner/mistercleaner.exe", "the new program"),
            ("MisterCleaner/README.txt", "new words"),
            ("MisterCleaner/data/settings.json", "never brought"),
        ],
    ));
    let zip = std::fs::read(&at).unwrap();
    std::fs::remove_file(&at).unwrap();
    let mut fake = Fake::new(key);
    let sums = sums_of(&[(&zip_name(), &zip)]);
    fake.set(SUMS_SIG, Some(key.sign(&sums)));
    fake.set(SUMS, Some(sums));
    fake.set(&zip_name(), Some(zip.clone()));
    (fake, zip)
}

/// A copy of version 0.1.0 in `dir`.
fn program_in(dir: &Path) {
    std::fs::create_dir_all(dir.join("data")).unwrap();
    std::fs::write(dir.join("mistercleaner.exe"), "the old program").unwrap();
    std::fs::write(dir.join("README.txt"), "old words").unwrap();
    std::fs::write(dir.join("data/settings.json"), "the person's").unwrap();
}

async fn wanted(server: &Server, dir: &Path) -> Wanted {
    Wanted {
        release: found(server).await,
        install: Install::PlainZip,
        current: "0.1.0".into(),
        updates: dir.join("updates"),
        program_dir: dir.join("program"),
    }
}

/// The job's end.
fn ended(wanted: Wanted, key: &TestKey) -> Result<Ready, Error> {
    let (woken, wakes) = channel();
    let job = Job::start_with(wanted, Net::new, signed_by(key), move || {
        woken.send(()).unwrap();
    });
    wakes.recv_timeout(WAIT).expect("it never ended");
    job.poll().expect("an answer")
}

fn read(path: impl AsRef<Path>) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[tokio::test]
async fn an_update_of_a_zip_copy_waits_beside_the_program_until_it_is_put_in_place() {
    let key = TestKey::ed25519();
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("program");
    program_in(&program);
    let (fake, _) = release_of_a_program(&key, dir.path());
    let server = fake.serve();
    let ready = ended(wanted(&server, dir.path()).await, &key).unwrap();
    assert!(matches!(ready, Ready::Files));
    // Ready, and nothing of the program has changed.
    assert_eq!(state(&program), State::Waiting);
    assert_eq!(read(program.join("mistercleaner.exe")), "the old program");
    assert_eq!(read(program.join("README.txt")), "old words");

    exchange(&program).unwrap();
    assert_eq!(state(&program), State::Placed);
    assert_eq!(read(program.join("mistercleaner.exe")), "the new program");
    assert_eq!(read(program.join("README.txt")), "new words");
    assert_eq!(read(program.join("data/settings.json")), "the person's");
}

#[tokio::test]
async fn a_setup_is_handed_over_checked_and_held() {
    let key = TestKey::ed25519();
    let dir = tempfile::tempdir().unwrap();
    let setup = Install::Installer.assets(VERSION).remove(0);
    let mut fake = Fake::new(&key);
    let sums = sums_of(&[(&setup, b"a setup")]);
    fake.set(SUMS_SIG, Some(key.sign(&sums)));
    fake.set(SUMS, Some(sums));
    // Whatever this processor is, its setup is the one served.
    fake.publish(&setup, b"a setup");
    let server = fake.serve();
    let mut wanted = wanted(&server, dir.path()).await;
    wanted.install = Install::Installer;
    let Ready::Setup(file) = ended(wanted, &key).unwrap() else {
        panic!("not a setup");
    };
    assert_eq!(file.path(), dir.path().join("updates").join(&setup));
    file.check().unwrap();
    // Held: no other program can change it, or put another in its place.
    #[cfg(windows)]
    {
        assert!(std::fs::write(file.path(), "another").is_err());
        assert!(std::fs::rename(file.path(), dir.path().join("away")).is_err());
        assert!(std::fs::remove_file(file.path()).is_err());
        file.check().unwrap();
    }
}

/// The setup is told to update the copy that runs, also where the PC has one of each kind.
#[test]
fn the_setup_updates_the_copy_that_runs() {
    let everyones = [r"C:\Program Files\Mister Cleaner\".to_owned()];
    let accounts = [r"C:\Users\someone\AppData\Local\Programs\Mister Cleaner".to_owned()];
    let of = |dir: &str| InstalledFor::of(Path::new(dir), &everyones, &accounts);
    for (dir, installed_for, switch) in [
        (
            r"c:\program files\mister cleaner",
            InstalledFor::Everyone,
            "/ALLUSERS",
        ),
        (
            r"C:\Users\someone\AppData\Local\Programs\Mister Cleaner\",
            InstalledFor::Account,
            "/CURRENTUSER",
        ),
    ] {
        assert_eq!(of(dir), Some(installed_for), "{dir}");
        let folder = format!("/DIR={dir}");
        assert_eq!(
            setup_args(installed_for, Path::new(dir)),
            [
                "/VERYSILENT",
                "/SUPPRESSMSGBOXES",
                "/NORESTART",
                "/relaunch=1",
                switch,
                folder.as_str(),
            ]
        );
    }
    // One folder in both lists: only an administrator could write everyone's.
    let both = InstalledFor::of(Path::new(&everyones[0]), &everyones, &everyones);
    assert_eq!(both, Some(InstalledFor::Everyone));
    for dir in [
        r"D:\Mister Cleaner",
        r"C:\Program Files\Mister Cleaner 2",
        "",
    ] {
        assert_eq!(of(dir), None, "{dir}");
    }
    let empty = [String::new()];
    assert_eq!(InstalledFor::of(Path::new(""), &empty, &empty), None);
}

/// Each release that must not be installed ends the job with its own error, before the program's
/// folder is touched.
#[tokio::test]
async fn what_must_not_be_installed_ends_it_with_nothing_changed() {
    type Spoil = fn(&mut Fake, &mut Wanted, &TestKey, &[u8]);
    type Is = fn(&Error) -> bool;
    let cases: [(&str, Spoil, Is); 7] = [
        (
            "a downgrade",
            |_, w, _, _| w.current = "10.0.0".into(),
            |e| matches!(e, Error::NotNewer(..)),
        ),
        (
            "the same version",
            |_, w, _, _| w.current = VERSION.into(),
            |e| matches!(e, Error::NotNewer(..)),
        ),
        (
            "a test version",
            |_, w, _, _| w.release.version = "10.0.0-pre.1".into(),
            |e| matches!(e, Error::NotNewer(..)),
        ),
        (
            "an expired signature",
            |f, _, key, zip| {
                let sums = sums_of(&[(&zip_name(), zip)]);
                let sig = Sig {
                    created: test_key::now() - 100,
                    expires: Some(50),
                    ..Sig::default()
                };
                f.set(SUMS_SIG, Some(key.sign_with(&sums, &sig)));
            },
            |e| matches!(e, Error::BadSignature),
        ),
        (
            "a foreign signature",
            |f, _, _, zip| {
                let sums = sums_of(&[(&zip_name(), zip)]);
                f.set(SUMS_SIG, Some(TestKey::ed25519().sign(&sums)));
            },
            |e| matches!(e, Error::BadSignature),
        ),
        (
            "a changed file",
            |f, _, _, zip| {
                let mut changed = zip.to_vec();
                changed[10] ^= 1;
                f.set(&zip_name(), Some(changed));
            },
            |e| matches!(e, Error::BadChecksum),
        ),
        (
            "a file that isn't there",
            |f, _, _, _| f.set(&zip_name(), None),
            |e| matches!(e, Error::Http(_)),
        ),
    ];
    let key = TestKey::ed25519();
    for (name, spoil, is) in cases {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("program");
        program_in(&program);
        let before = left(&program);
        let (mut fake, zip) = release_of_a_program(&key, dir.path());
        let mut want = wanted(&fake.serve(), dir.path()).await;
        spoil(&mut fake, &mut want, &key, &zip);
        // The spoilt one, at addresses of its own.
        let server = fake.serve();
        want.release.assets = found(&server).await.assets;
        let e = ended(want, &key).expect_err(name);
        assert!(is(&e), "{name}: {e:?}");
        assert_eq!(left(&program), before, "{name}");
        assert_eq!(read(program.join("mistercleaner.exe")), "the old program");
        let zip = zip_name();
        assert!(!dir.path().join("updates").join(&zip).exists(), "{name}");
    }
}

/// The connection drops half way: what has arrived stays, and the next try asks for the rest only.
#[tokio::test]
async fn a_lost_connection_is_gone_on_from() {
    let key = TestKey::ed25519();
    let server = Fake::new(&key).serve();
    let release = found(&server).await;
    let dir = tempfile::tempdir().unwrap();
    let signed = signed_by(&key);
    let (path, name) = (object_path(&zip_name()), zip_name());
    let part = format!("{name}{}", crate::PART_SUFFIX);
    let bytes = crate::tests::zip_bytes();
    let progress = Progress::default();
    let (net, assets) = (net(), release.assets);
    let fetch = || fetch_with(&net, &assets, &name, dir.path(), &progress, &*signed);
    let lost = || Reply::ok(bytes.clone()).cut(200_000, Cut::Close);

    server.route(&path, lost());
    let err = fetch().await.unwrap_err();
    assert!(matches!(err, Error::Http(_)), "{err:?}");
    assert!(crate::say::said(&err).todo.contains("goes on"), "{err:?}");
    let had = std::fs::read(dir.path().join(&part)).unwrap();
    assert_eq!(had, bytes[..had.len()]);
    assert!(!had.is_empty());
    assert_eq!(server.parts(), [0; 0]);

    server.route(&path, Reply::ok(bytes.clone()));
    let file = fetch().await.unwrap();
    assert_eq!(server.parts(), [had.len()], "only the rest");
    assert_eq!(std::fs::read(file.path()).unwrap(), bytes);
    assert_eq!(left(dir.path()), [name.as_str()]);
    drop(file);

    // Whole and checked already: nothing is asked for again but the list.
    let asked = server.paths().iter().filter(|p| **p == path).count();
    fetch().await.unwrap();
    let now = server.paths().iter().filter(|p| **p == path).count();
    assert_eq!(now, asked);

    // A server that can't send a part sends the whole file: it is taken from the start.
    let restart = |part_is: &[u8]| {
        std::fs::remove_file(dir.path().join(&name)).unwrap();
        std::fs::write(dir.path().join(&part), part_is).unwrap();
    };
    restart(&bytes[..1000]);
    server.route(&path, Reply::ok(bytes.clone()).without_ranges());
    assert_eq!(std::fs::read(fetch().await.unwrap().path()).unwrap(), bytes);

    // What was there is damaged, or longer than the file: once more from the start.
    server.route(&path, Reply::ok(bytes.clone()));
    for damaged in [vec![0; 1000], vec![0; bytes.len() + 5]] {
        restart(&damaged);
        assert_eq!(std::fs::read(fetch().await.unwrap().path()).unwrap(), bytes);
    }

    // All of it was there, only not renamed yet.
    restart(&bytes);
    let asked = server.paths().iter().filter(|p| **p == path).count();
    fetch().await.unwrap();
    let now = server.paths().iter().filter(|p| **p == path).count();
    assert_eq!(now, asked);
}

/// Cancel stops a download that hangs, and what has arrived goes. An app that closes keeps it.
#[tokio::test]
async fn cancel_removes_what_has_arrived_and_closing_keeps_it() {
    let key = TestKey::ed25519();
    let dir = tempfile::tempdir().unwrap();
    program_in(&dir.path().join("program"));
    let (fake, zip) = release_of_a_program(&key, dir.path());
    let server = fake.serve();
    server.route(
        &object_path(&zip_name()),
        Reply::ok(zip).cut(100, Cut::Hold),
    );
    let part = format!("{}{}", zip_name(), crate::PART_SUFFIX);
    for (cancel, stays) in [(false, vec![part]), (true, vec![])] {
        let (woken, wakes) = channel();
        let want = wanted(&server, dir.path()).await;
        let job = Job::start_with(want, Net::new, signed_by(&key), move || {
            woken.send(()).unwrap();
        });
        let until = std::time::Instant::now() + WAIT;
        while job.progress.got.load(std::sync::atomic::Ordering::Relaxed) < 100 {
            assert!(std::time::Instant::now() < until, "nothing arrives");
            assert!(job.poll().is_none());
            std::thread::sleep(Duration::from_millis(5));
        }
        if cancel {
            job.cancel();
        } else {
            drop(job);
        }
        wakes.recv_timeout(WAIT).expect("it never stopped");
        assert_eq!(left(&dir.path().join("updates")), stays, "{cancel}");
        assert_eq!(state(&dir.path().join("program")), State::None);
    }
}

/// The disk fills up at any step, in the download or beside the program: said as such, and
/// what the update wrote gives its room back.
#[tokio::test]
async fn a_full_disk_at_any_step_leaves_the_program_as_it_was() {
    let key = TestKey::ed25519();
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("program");
    program_in(&program);
    let before = left(&program);
    let (fake, _) = release_of_a_program(&key, dir.path());
    let server = fake.serve();
    let release = found(&server).await;
    let (name, updates) = (zip_name(), dir.path().join("updates"));
    let signed = signed_by(&key);
    // The n-th step that needs room fails, until none does.
    let mut full_at = 0;
    loop {
        full_at += 1;
        let mut left_to_go = full_at;
        disk::BEFORE.set(Some(Box::new(move |step, _| {
            if ["remove", "remove folder"].contains(&step) {
                return Ok(());
            }
            left_to_go -= 1;
            if left_to_go == 0 {
                return Err(std::io::ErrorKind::StorageFull.into());
            }
            Ok(())
        })));
        let file = fetch_with(
            &net(),
            &release.assets,
            &name,
            &updates,
            &Progress::default(),
            &*signed,
        )
        .await;
        let done = file.and_then(|file| exchange::prepare(file.file(), &program));
        disk::BEFORE.set(None);
        let Err(e) = done else { break };
        assert!(e.disk_full(), "step {full_at}: {e:?}");
        assert!(crate::say::said(&e).what.contains("full"));
        assert_eq!(left(&program), before, "step {full_at}");
        let part = updates.join(format!("{name}{}", crate::PART_SUFFIX));
        assert!(!part.exists(), "step {full_at}");
        crate::fetch::discard(&updates, &name);
    }
    assert!(full_at > 8, "only {full_at} steps");
    assert_eq!(state(&program), State::Waiting);
}

/// Nothing listens at the address; the proxy asks who it is, or has nothing behind it.
#[tokio::test]
async fn no_network_and_a_refusing_proxy_are_said_as_such() {
    let key = TestKey::ed25519();
    let dir = tempfile::tempdir().unwrap();
    let signed = signed_by(&key);
    let assets = |base: &str| {
        [SUMS, SUMS_SIG, zip_name().as_str()].map(|n| (n.to_owned(), format!("{base}/{n}")))
    };
    let said = async |net: &Net, base: &str| {
        let progress = Progress::default();
        let assets = assets(base);
        let got = fetch_with(net, &assets, &zip_name(), dir.path(), &progress, &*signed).await;
        crate::say::said(&got.unwrap_err()).what
    };
    // A port that was this test's, and is closed.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let nobody = format!("http://{}", closed.local_addr().unwrap());
    drop(closed);
    let words = said(&net(), &nobody).await;
    assert!(words.contains("no connection"), "{words}");

    let away = "http://example.invalid";
    let proxy = Server::start();
    let through = net_through(&proxy);
    proxy.route(&format!("{away}/{SUMS}"), Reply::status(407));
    let words = said(&through, away).await;
    assert!(words.contains("proxy asks"), "{words}");
    proxy.route(&format!("{away}/{SUMS}"), Reply::status(502));
    let words = said(&through, away).await;
    assert!(words.contains("502"), "{words}");
    assert_eq!(proxy.paths().len(), 2);
    assert!(left(dir.path()).is_empty());
}

/// A release goes through a proxy as it does without one.
#[tokio::test]
async fn an_update_comes_through_a_proxy() {
    let key = TestKey::ed25519();
    let dir = tempfile::tempdir().unwrap();
    let (away, zip) = ("http://example.invalid", b"a zip".as_slice());
    let sums = sums_of(&[(&zip_name(), zip)]);
    let proxy = Server::start();
    let files = [
        (SUMS.to_owned(), sums.clone()),
        (SUMS_SIG.to_owned(), key.sign(&sums)),
        (zip_name(), zip.to_vec()),
    ];
    let assets = files
        .clone()
        .map(|(n, _)| (n.clone(), format!("{away}/{n}")));
    for (name, body) in files {
        proxy.route(&format!("{away}/{name}"), Reply::ok(body));
    }
    let progress = Progress::default();
    let signed = signed_by(&key);
    let through = net_through(&proxy);
    let file = fetch_with(
        &through,
        &assets,
        &zip_name(),
        dir.path(),
        &progress,
        &*signed,
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(file.path()).unwrap(), zip);
}

#[test]
fn only_release_files_no_copy_needs_any_more_are_tidied_away() {
    let dir = tempfile::tempdir().unwrap();
    let keep = [
        "MisterCleaner-2.0.0-x64.zip",
        "MisterCleaner-2.0.0-x64.zip.download",
        "MisterCleaner-notes.zip",
        "holiday.zip",
    ];
    let go = [
        "MisterCleaner-1.0.0-setup.exe",
        "MisterCleaner-0.9.0-portable.zip.download",
    ];
    for name in keep.iter().chain(&go) {
        std::fs::write(dir.path().join(name), "x").unwrap();
    }
    crate::fetch::tidy(dir.path(), "1.0.0");
    assert_eq!(left(dir.path()), keep);
    crate::fetch::tidy(&dir.path().join("none"), "1.0.0");
}
