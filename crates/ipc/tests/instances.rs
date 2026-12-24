//! Two instances for real: this test program started again as separate processes, each with the
//! data folder a test gives it (`MCL_DATA_DIR`, a temporary folder) or a portable `data` folder
//! beside a copy of it. The first takes the instance lock and opens the channel; a second launch
//! finds the lock taken and hands its command line over on 127.0.0.1; `/exit` ends the first,
//! and the lock is free again.

use std::cell::RefCell;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Which part a started copy plays (none: the test run itself).
const ROLE: &str = "MCL_IPC_TEST_ROLE";
/// A second launch's command line, its arguments separated by `|`.
const ARGS: &str = "MCL_IPC_TEST_ARGS";
/// Set: a second launch has no time limit of its own, so only the app's end or its answer ends it.
const NO_LIMIT: &str = "MCL_IPC_TEST_NO_LIMIT";
/// The Windows session a started copy says it runs in; not set: it doesn't say.
const SESSION: &str = "MCL_IPC_TEST_SESSION";

/// The part a started copy plays; nothing in the test run itself.
#[test]
fn child() {
    let Ok(role) = std::env::var(ROLE) else {
        return;
    };
    // Its first words: a failure then tells a copy that never got going from one that stopped later.
    println!("@@STARTED:{role}");
    if let Ok(session) = std::env::var(SESSION) {
        assert!(mcl_ipc::set_session(session.parse().unwrap()));
    }
    match role.as_str() {
        "first" => first(),
        "second" => second(),
        "ends-first" => ends_first(),
        "lock" => {
            let how = match mcl_ipc::instance_lock() {
                Ok(_) => "true",
                Err(mcl_ipc::LockError::Held) => "held",
                Err(mcl_ipc::LockError::Denied(_)) => "denied",
                Err(mcl_ipc::LockError::Failed(_)) => "failed",
            };
            println!("@@LOCK:{how}");
        }
        "where" => {
            let shown = |p: Option<PathBuf>| p.map_or("-".into(), |p| p.display().to_string());
            println!("@@DATA:{}", shown(mcl_ipc::data_dir()));
            println!("@@READONLY:{}", shown(mcl_ipc::portable_read_only()));
        }
        "places" => {
            let shown = mcl_ipc::data_dir().map_or("-".into(), |p| p.display().to_string());
            println!("@@DATA:{shown}");
            println!("@@PLACES:{}", mcl_ipc::writable::app_places("tools").len());
        }
        "send" => {
            let started = Instant::now();
            let cmd = mcl_ipc::Command {
                show: Some("custom".into()),
                ..Default::default()
            };
            let how = match mcl_ipc::send(&cmd) {
                Ok(()) => "ok",
                Err(mcl_ipc::SendError::NotRunning(_)) => "not-running",
                Err(mcl_ipc::SendError::Refused(_)) => "refused",
                Err(mcl_ipc::SendError::OtherSession) => "other-session",
            };
            println!("@@SEND:{how} {}", started.elapsed().as_millis());
        }
        other => panic!("unknown role {other}"),
    }
}

/// The running app: holds the lock, listens, says what it was given, ends on `/exit`.
fn first() {
    let _lock = mcl_ipc::instance_lock().expect("the first instance takes the lock");
    let (tx, rx) = channel();
    mcl_ipc::serve(tx, || {}).expect("the channel opens");
    println!("@@READY:{}", std::process::id());
    loop {
        let inc = rx
            .recv_timeout(Duration::from_secs(60))
            .expect("a command within a minute");
        println!(
            "@@GOT:show={} exit={}",
            inc.cmd.show.as_deref().unwrap_or("-"),
            inc.cmd.exit
        );
        if inc.cmd.exit {
            println!("@@BYE:");
            return;
        }
    }
}

/// A running app that quits on a command before its answer is out: holds the lock, listens, reads
/// one request, and ends with the connection still open and no answer written. The real one can
/// end like this on `/exit`, since the command reaches the app before the answer is sent.
fn ends_first() {
    let _lock = mcl_ipc::instance_lock().expect("the first instance takes the lock");
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let ipc = serde_json::json!({
        "port": listener.local_addr().unwrap().port(),
        "token": mcl_ipc::random_token(),
        "pid": std::process::id(),
    });
    let path = mcl_ipc::endpoint_path().expect("a data folder");
    std::fs::write(path, ipc.to_string()).unwrap();
    println!("@@READY:{}", std::process::id());
    let (conn, _) = listener.accept().unwrap();
    let mut line = String::new();
    BufReader::new(&conn).read_line(&mut line).unwrap();
    let asked: serde_json::Value = serde_json::from_str(&line).unwrap();
    println!("@@GOT:exit={}", asked["exit"]);
}

/// A second launch: finds the lock taken, hands its command line over (or, for `/exit`, sees
/// that the app has ended), ends.
fn second() {
    assert_eq!(
        mcl_ipc::instance_lock().unwrap_err(),
        mcl_ipc::LockError::Held,
        "the lock is the first's"
    );
    println!("@@LOCKED-OUT:");
    let args: Vec<String> = std::env::var(ARGS)
        .unwrap()
        .split('|')
        .map(String::from)
        .collect();
    let cmd = mcl_ipc::parse_args(&args).expect("a command for the running app");
    let exit = cmd.exit;
    let running = || matches!(mcl_ipc::instance_lock(), Err(mcl_ipc::LockError::Held));
    let limit = match std::env::var_os(NO_LIMIT) {
        Some(_) => Duration::MAX,
        None => Duration::from_secs(10),
    };
    match mcl_ipc::Handover::new(cmd).send_while(limit, || !exit || running()) {
        Ok(taken) => {
            println!("@@PID:{}", taken.pid.unwrap_or(0));
            println!("@@SENT:taken");
        }
        // `/exit` only, as the app's own launch does (`instance.rs`, `settle`): the app is given
        // the command before the launch gets its answer, so it may have quit already. No app
        // holds the lock then, and there is nothing left to ask.
        Err(_) if exit && !running() => println!("@@SENT:ended"),
        Err(why) if why == mcl_ipc::SendError::OtherSession.to_string() => {
            println!("@@SENT:other-session");
        }
        Err(why) => panic!("not handed over: {why}"),
    }
}

/// A started copy, ended (by its own process id) if the test stops before it does.
struct Copy {
    child: Child,
    lines: Receiver<String>,
    heard: Arc<Heard>,
}

/// What a started copy has said so far, for a failure's message.
struct Heard {
    /// The part it plays, with its command line if it has one, and its process id.
    name: String,
    started: Instant,
    /// Each line with how long after the start it came.
    lines: Mutex<Vec<(Duration, String)>>,
}

thread_local! {
    /// The copies this test (each runs on its own thread) has started and not dropped yet.
    static STARTED: RefCell<Vec<Arc<Heard>>> = const { RefCell::new(Vec::new()) };
}

/// Every copy of this test that is still held, and all it has said.
fn all_said() -> String {
    STARTED.with_borrow(|all| {
        all.iter()
            .map(|h| {
                let lines = h.lines.lock().unwrap();
                format!(
                    "\n  {}, started {:.1?} ago, said: {lines:.1?}",
                    h.name,
                    h.started.elapsed()
                )
            })
            .collect()
    })
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        STARTED.with_borrow_mut(|all| all.retain(|h| !Arc::ptr_eq(h, &self.heard)));
    }
}

impl Copy {
    /// `program` (this test program, or a copy of it) playing `role`, with `env` set.
    fn start(program: &Path, role: &str, env: &[(&str, &str)], data: Option<&Path>) -> Copy {
        let mut cmd = Command::new(program);
        cmd.args(["child", "--exact", "--nocapture", "--test-threads=1"])
            .env(ROLE, role)
            .env_remove(mcl_ipc::DATA_DIR_VAR)
            .env_remove(mcl_ipc::PROFILE_DIR_VAR)
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit());
        if let Some(data) = data {
            cmd.env(mcl_ipc::DATA_DIR_VAR, data);
        }
        for (k, v) in env {
            cmd.env(k, v);
        }
        let started = Instant::now();
        let mut child = cmd.spawn().expect("started");
        let args = env.iter().find(|(k, _)| *k == ARGS).map_or("", |(_, v)| v);
        let heard = Arc::new(Heard {
            name: format!("{role:?} {args} (process {})", child.id()),
            started,
            lines: Mutex::default(),
        });
        STARTED.with_borrow_mut(|all| all.push(heard.clone()));
        let hears = heard.clone();
        let out = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                let at = hears.started.elapsed();
                // Its own words only, not the test harness's around them.
                if let Some(i) = line.find("@@") {
                    hears.lines.lock().unwrap().push((at, line[i..].to_owned()));
                }
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Copy {
            child,
            lines,
            heard,
        }
    }

    /// The rest of the first line starting with `mark`, within `wait`.
    #[track_caller]
    fn said(&self, mark: &str, wait: Duration) -> String {
        let asked = Instant::now();
        loop {
            let left = wait.saturating_sub(asked.elapsed());
            match self.lines.recv_timeout(left) {
                // The test harness may have written its own words before ours on the line.
                Ok(line) => {
                    if let Some((_, rest)) = line.split_once(&format!("@@{mark}:")) {
                        return rest.trim().to_owned();
                    }
                }
                Err(e) => panic!(
                    "no {mark:?} line from {} in {:.1?}: {}{}",
                    self.heard.name,
                    asked.elapsed(),
                    match e {
                        RecvTimeoutError::Timeout => "its output is still open",
                        RecvTimeoutError::Disconnected => "its output has closed",
                    },
                    all_said()
                ),
            }
        }
    }

    /// Its exit, within `wait`: whether it ended well.
    #[track_caller]
    fn ended_well(&mut self, wait: Duration) -> bool {
        let asked = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                return status.success();
            }
            assert!(
                asked.elapsed() < wait,
                "{} is still running after {:.1?}{}",
                self.heard.name,
                asked.elapsed(),
                all_said()
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn me() -> PathBuf {
    std::env::current_exe().unwrap()
}

const WAIT: Duration = Duration::from_secs(30);

#[test]
fn a_second_launch_hands_show_over_and_exit_ends_the_first() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data dir");
    let mut first = Copy::start(&me(), "first", &[], Some(&data));
    let pid = first.said("READY", WAIT);
    assert_eq!(pid, first.child.id().to_string());
    // The channel's file is in the data folder given, with the first's process id.
    let ipc: serde_json::Value =
        serde_json::from_slice(&std::fs::read(data.join("ipc.json")).unwrap()).unwrap();
    assert_eq!(ipc["pid"].as_u64(), Some(u64::from(first.child.id())));
    assert!(ipc["port"].as_u64().is_some_and(|p| p > 0));
    assert_eq!(ipc["token"].as_str().map(str::len), Some(64));
    assert!(data.join("instance.lock").is_file());

    // A second launch with `/show Registry`.
    let mut second = Copy::start(&me(), "second", &[(ARGS, "/show|Registry")], Some(&data));
    second.said("LOCKED-OUT", WAIT);
    assert_eq!(
        second.said("PID", WAIT),
        pid,
        "the app that took it is known by its process"
    );
    assert_eq!(second.said("SENT", WAIT), "taken");
    assert!(second.ended_well(WAIT), "the second launch ends");
    assert_eq!(first.said("GOT", WAIT), "show=registry exit=false");

    // The app's own `--section` switch is handed over the same way.
    let mut third = Copy::start(
        &me(),
        "second",
        &[(ARGS, "--section|tools/startup")],
        Some(&data),
    );
    assert_eq!(third.said("SENT", WAIT), "taken");
    assert!(third.ended_well(WAIT));
    assert_eq!(first.said("GOT", WAIT), "show=tools/startup exit=false");

    // `/exit`: the first ends, and the lock is free for the next start.
    let mut exit = Copy::start(&me(), "second", &[(ARGS, "/exit")], Some(&data));
    // "taken", or "ended" when the first was quicker to end than to answer: right either way.
    exit.said("SENT", WAIT);
    assert!(exit.ended_well(WAIT));
    assert_eq!(first.said("GOT", WAIT), "show=- exit=true");
    first.said("BYE", WAIT);
    assert!(first.ended_well(WAIT), "the first instance ends");
    let next = Copy::start(&me(), "lock", &[], Some(&data));
    assert_eq!(next.said("LOCK", WAIT), "true");
}

/// The app quits on `/exit` before its answer reaches the launch that asked (#98): the launch
/// sees that no app is there any more and ends, instead of asking a closed port until it gives up.
/// The launch has no time limit here, so that it ends at all shows that it saw the app's end.
#[test]
fn an_exit_whose_answer_never_comes_ends_with_the_app() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let mut first = Copy::start(&me(), "ends-first", &[], Some(&data));
    first.said("READY", WAIT);
    let env = [(ARGS, "/exit"), (NO_LIMIT, "1")];
    let mut exit = Copy::start(&me(), "second", &env, Some(&data));
    assert_eq!(exit.said("SENT", WAIT), "ended");
    assert!(exit.ended_well(WAIT), "the launch ends");
    assert_eq!(first.said("GOT", WAIT), "exit=true");
    assert!(first.ended_well(WAIT), "the app ended by itself");
}

/// The same account signed in twice (#178), its two copies on one data folder: a launch in the
/// other session is told so at once, and the app isn't given its command. `/exit` is taken from
/// there too, and a launch in the app's own session is taken as ever. No launch has a time limit of
/// its own: a machine that stands still changes nothing.
#[test]
fn a_launch_in_another_session_is_told_so() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let mut first = Copy::start(&me(), "first", &[(SESSION, "1")], Some(&data));
    first.said("READY", WAIT);
    let launch = |args: &str, session: &str| {
        let env = [(ARGS, args), (SESSION, session), (NO_LIMIT, "1")];
        let mut launch = Copy::start(&me(), "second", &env, Some(&data));
        let said = launch.said("SENT", WAIT);
        assert!(launch.ended_well(WAIT));
        said
    };
    assert_eq!(launch("/show|registry", "2"), "other-session");
    assert_eq!(launch("/show|custom", "1"), "taken");
    // "taken", or "ended" when the first was quicker to end than to answer.
    assert_ne!(launch("/exit", "2"), "other-session");
    // Its first command is the one from its own session: the other never reached it.
    assert_eq!(first.said("GOT", WAIT), "show=custom exit=false");
    assert_eq!(first.said("GOT", WAIT), "show=- exit=true");
    assert!(first.ended_well(WAIT));
}

/// Another data folder is another instance: its own lock, its own channel.
#[test]
fn another_data_folder_is_another_instance() {
    let tmp = tempfile::tempdir().unwrap();
    let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
    let first = Copy::start(&me(), "first", &[], Some(&a));
    first.said("READY", WAIT);
    let other = Copy::start(&me(), "lock", &[], Some(&b));
    assert_eq!(other.said("LOCK", WAIT), "true");
    let same = Copy::start(&me(), "lock", &[], Some(&a));
    assert_eq!(same.said("LOCK", WAIT), "held");
}

/// The data folder of a copy started for real: `MCL_DATA_DIR`, else the `data` folder of a
/// portable copy (the marker file beside the program), else the profile's (only worked out here:
/// nothing is made there).
#[test]
fn the_data_folder_of_a_real_copy() {
    let tmp = tempfile::tempdir().unwrap();
    let bin = tmp.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let program = bin.join(me().file_name().unwrap());
    std::fs::copy(me(), &program).unwrap();
    let portable = bin.join("data");
    let shown = |p: &Path| p.display().to_string();

    // Not portable: the profile's folder.
    let copy = Copy::start(&program, "where", &[], None);
    let profile = copy.said("DATA", WAIT);
    assert!(profile.ends_with("MisterCleaner"), "{profile}");
    assert!(!profile.starts_with(&shown(tmp.path())), "{profile}");
    assert_eq!(copy.said("READONLY", WAIT), "-");

    // A `data` folder alone doesn't make a copy portable (an elevated app can write one in
    // Program Files too): still the profile's folder.
    std::fs::create_dir(&portable).unwrap();
    let copy = Copy::start(&program, "where", &[], None);
    assert_eq!(copy.said("DATA", WAIT), profile);
    assert_eq!(copy.said("READONLY", WAIT), "-");

    // Portable: the marker beside the program, and its `data` folder is used.
    std::fs::write(bin.join(mcl_ipc::PORTABLE_MARKER), b"").unwrap();
    let copy = Copy::start(&program, "where", &[], None);
    assert_eq!(copy.said("DATA", WAIT), shown(&portable));
    assert_eq!(copy.said("READONLY", WAIT), "-");

    // `MCL_DATA_DIR` first (this test program is a debug build), even for a portable copy.
    let chosen = tmp.path().join("chosen");
    let copy = Copy::start(&program, "where", &[], Some(&chosen));
    assert_eq!(copy.said("DATA", WAIT), shown(&chosen));
    assert_eq!(copy.said("READONLY", WAIT), "-");

    // A `data` folder that can't be written: the profile's folder, and the app can say why.
    #[cfg(windows)]
    {
        let _deny = DenyWrite::on(&portable);
        let copy = Copy::start(&program, "where", &[], None);
        assert_eq!(copy.said("DATA", WAIT), profile);
        assert_eq!(copy.said("READONLY", WAIT), shown(&portable));
    }
}

/// A junction given as the data folder (planted, as any program of the user could): the copy has
/// no data folder, takes no lock, and nothing is written where the junction points.
#[cfg(windows)]
#[test]
fn a_junction_as_the_data_folder_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let target = tmp.path().join("target");
    std::fs::create_dir(&target).unwrap();
    let link = tmp.path().join("link");
    let ok = Command::new("cmd")
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(&link)
        .arg(&target)
        .stdout(Stdio::null())
        .status()
        .expect("cmd runs")
        .success();
    assert!(ok, "the junction was made");
    let copy = Copy::start(&me(), "where", &[], Some(&link));
    assert_eq!(copy.said("DATA", WAIT), "-");
    let copy = Copy::start(&me(), "lock", &[], Some(&link));
    assert_eq!(copy.said("LOCK", WAIT), "failed", "no data folder");
    assert_eq!(std::fs::read_dir(&target).unwrap().count(), 0);
}

/// Writing into a folder denied to everyone (an access rule), for as long as it lives.
#[cfg(windows)]
struct DenyWrite(PathBuf);

/// Windows' tool for access rules, with no console window.
#[cfg(windows)]
fn icacls() -> Command {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let mut icacls = Command::new("icacls");
    icacls.creation_flags(CREATE_NO_WINDOW);
    icacls
}

#[cfg(windows)]
impl DenyWrite {
    /// Everyone (S-1-1-0) may not add files to `dir`.
    fn on(dir: &Path) -> DenyWrite {
        let ok = icacls()
            .arg(dir)
            .args(["/deny", "*S-1-1-0:(W)"])
            .stdout(Stdio::null())
            .status()
            .expect("icacls runs")
            .success();
        assert!(ok, "the access rule was set");
        let guard = DenyWrite(dir.to_owned());
        assert!(
            std::fs::write(dir.join("x"), b"").is_err(),
            "the folder takes no file now"
        );
        guard
    }
}

#[cfg(windows)]
impl Drop for DenyWrite {
    fn drop(&mut self) {
        let _ = icacls()
            .arg(&self.0)
            .args(["/remove:d", "*S-1-1-0"])
            .stdout(Stdio::null())
            .status();
    }
}

/// A data folder this account may only read, as an elevated copy leaves it to the others (#177): no
/// lock, and why is told apart from a folder nobody can take one in. Nothing is left in it.
#[cfg(windows)]
#[test]
fn a_folder_that_may_only_be_read_denies_the_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    std::fs::create_dir(&data).unwrap();
    {
        let _deny = DenyWrite::on(&data);
        let copy = Copy::start(&me(), "lock", &[], Some(&data));
        assert_eq!(copy.said("LOCK", WAIT), "denied");
    }
    assert_eq!(std::fs::read_dir(&data).unwrap().count(), 0);
    let copy = Copy::start(&me(), "lock", &[], Some(&data));
    assert_eq!(copy.said("LOCK", WAIT), "true");
}

/// A first instance that crashes (killed, no `/exit`): the system frees its lock, so the next
/// start becomes the instance; its `ipc.json` stays behind, and a second launch reading it is
/// told at once that nothing runs (no port listens), never left waiting.
#[test]
fn a_crashed_first_instance_leaves_the_lock_free_and_its_channel_says_not_running() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let mut first = Copy::start(&me(), "first", &[], Some(&data));
    first.said("READY", WAIT);
    let held = Copy::start(&me(), "lock", &[], Some(&data));
    assert_eq!(held.said("LOCK", WAIT), "held", "held while it runs");
    first.child.kill().unwrap();
    first.child.wait().unwrap();
    assert!(data.join("ipc.json").is_file(), "left behind by the crash");
    let send = Copy::start(&me(), "send", &[], Some(&data));
    let said = send.said("SEND", WAIT);
    let (how, ms) = said.split_once(' ').unwrap();
    assert_eq!(how, "not-running", "{said}");
    let ms: u64 = ms.parse().unwrap();
    // The connection is refused at once on loopback; its own limit is half a second.
    assert!(ms < 2000, "{ms} ms");
    let next = Copy::start(&me(), "lock", &[], Some(&data));
    assert_eq!(next.said("LOCK", WAIT), "true", "free after the crash");
}

/// An empty `MCL_DATA_DIR` is no folder chosen, the same way everywhere: the data folder is the
/// usual one, and the places to fall back to include the per-user ones.
#[test]
fn an_empty_data_dir_variable_is_unset() {
    let empty = Copy::start(&me(), "places", &[(mcl_ipc::DATA_DIR_VAR, "")], None);
    let data = empty.said("DATA", WAIT);
    let places: usize = empty.said("PLACES", WAIT).parse().unwrap();
    let unset = Copy::start(&me(), "places", &[], None);
    assert_eq!(unset.said("DATA", WAIT), data);
    assert_eq!(unset.said("PLACES", WAIT).parse::<usize>().unwrap(), places);
    assert!(places > 1, "the per-user places too: {places}");
    let tmp = tempfile::tempdir().unwrap();
    let chosen = Copy::start(&me(), "places", &[], Some(tmp.path()));
    assert_eq!(
        chosen.said("PLACES", WAIT),
        "1",
        "the temporary folder only"
    );
}

/// The profile's data folder is a fixed place in the profile, whatever the account's settings
/// say about its application data (#83): a copy whose settings point AppData at a folder outside
/// the profile (here through `USERPROFILE`, which the system's AppData path is written with)
/// still uses `<profile>\AppData\Roaming\MisterCleaner`. The profile is a test folder, given with
/// `MCL_PROFILE_DIR` (read by test builds only); nothing is made in either.
#[cfg(windows)]
#[test]
fn a_redirected_appdata_outside_the_profile_is_not_used() {
    let tmp = tempfile::tempdir().unwrap();
    let profile = tmp.path().join("profile");
    let outside = tmp.path().join("outside");
    let shown = |p: &Path| p.display().to_string();
    // The folders the redirection leads to (the system gives a folder only when it is there).
    for sub in ["Roaming", "Local"] {
        std::fs::create_dir_all(outside.join("AppData").join(sub)).unwrap();
    }
    // The redirection alone: followed by a copy that asks the system (no profile given).
    let asked = Copy::start(&me(), "where", &[("USERPROFILE", &shown(&outside))], None);
    let followed = asked.said("DATA", WAIT);
    assert!(followed.starts_with(&shown(&outside)), "{followed}");
    // With the profile given: its own place, not the redirected one.
    let copy = Copy::start(
        &me(),
        "where",
        &[
            ("USERPROFILE", &shown(&outside)),
            (mcl_ipc::PROFILE_DIR_VAR, &shown(&profile)),
        ],
        None,
    );
    let data = copy.said("DATA", WAIT);
    let roaming = profile
        .join("AppData")
        .join("Roaming")
        .join("MisterCleaner");
    assert_eq!(data, shown(&roaming));
    assert!(!profile.exists(), "nothing made");
    assert!(
        !outside
            .join("AppData")
            .join("Roaming")
            .join("MisterCleaner")
            .exists()
    );
}
