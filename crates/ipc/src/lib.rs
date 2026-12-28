//! Mister Cleaner's data folder, single instance and command channel.
//!
//! The data folder ([`data_dir`]) is `MCL_DATA_DIR` when it is set (development and test builds
//! only), else the `data` folder beside a portable copy (one with [`PORTABLE_MARKER`] beside the
//! program), else the profile's `AppData\Roaming\MisterCleaner`, else its
//! `AppData\Local\MisterCleaner` (fixed places in the profile the app finds,
//! [`set_profile_folder`]). A copy started as administrator has a place of its own
//! ([`set_elevated_place`]). A place that is or passes
//! through a link (junction, symbolic link, mount point) an administrator doesn't keep is refused
//! ([`trust`]), and the app holds the folder it takes for the run ([`take_dir`]). The running app holds
//! `instance.lock` there ([`instance_lock`]) and listens on a loopback port ([`serve`]), written
//! with a random token to `ipc.json`; a second launch sends its command line ([`parse_args`])
//! there as one JSON line carrying the token ([`Handover`]), and ends. Only connections from
//! 127.0.0.1 with the right token are taken.

pub mod trust;
pub mod writable;

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::mpsc::Sender;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Gives a copy of Mister Cleaner a data folder of its own (tests, screenshots, a second copy):
/// its own settings, lock and channel. Read in development and test builds only
/// ([`DATA_DIR_VAR_READ`]).
pub const DATA_DIR_VAR: &str = "MCL_DATA_DIR";

/// Whether [`DATA_DIR_VAR`] is read: in debug builds (tests, `cargo run`, tools/dev/shot.ps1)
/// and builds with the `dev` feature, never in a release. Mister Cleaner always runs as
/// administrator, and a variable any program of the user can set must not choose where it
/// writes (#13).
pub const DATA_DIR_VAR_READ: bool = cfg!(any(debug_assertions, feature = "dev"));

/// The file beside the program that makes a copy portable: its data goes to the `data` folder
/// beside it (made when missing), and nothing to the profile. Only the marker counts, not a
/// `data` folder alone: an elevated app can write a `data` folder anywhere, Program Files
/// included, so a folder that happens to be there says nothing (#13). Whoever can put the
/// marker beside the program can replace the program itself.
pub const PORTABLE_MARKER: &str = "mistercleaner.portable";

/// The name of Mister Cleaner's folder in the profile's application data (and in the other
/// places [`writable::app_places`] lists).
pub const FOLDER: &str = "MisterCleaner";

/// A command for the running app, from a second launch's command line ([`parse_args`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Command {
    /// `/show <section>` (or the app's own `--section <section>`): the running app comes forward
    /// on this section (`health`, `custom`, `registry`, `tools`, `tools/startup`, `sysinfo`,
    /// `options`), named in lowercase; for scripted checks and screenshots too.
    pub show: Option<String>,
    /// `/exit`: the running app saves and quits (the installer, before an upgrade or an
    /// uninstall). Starts nothing when no app runs.
    pub exit: bool,
}

/// A command as the app receives it.
#[derive(Debug)]
pub struct Incoming {
    pub cmd: Command,
    /// The program that sent it; none from one older than this field (#270).
    pub from: Option<Program>,
}

/// Which Mister Cleaner a program is, as two of them tell each other (#270): the one that is open
/// takes the command of any other, so what a person started may not be what they see. Only told to
/// the person: nothing is allowed or refused by it, not even one this program can't read (a later
/// version may write it otherwise), which counts as another program with no version.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Program {
    /// Its version as Cargo.toml has it.
    pub version: String,
    /// 64 or 32.
    pub bits: u32,
}

impl Program {
    /// This program.
    pub fn this() -> Program {
        Program {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            bits: usize::BITS,
        }
    }
}

/// A [`Program`] as another one wrote it: never an error, which would lose what is beside it.
fn any_program<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<Program>, D::Error> {
    let value = serde_json::Value::deserialize(from)?;
    Ok((!value.is_null()).then(|| serde_json::from_value(value).unwrap_or_default()))
}

/// A session's number as another program wrote it; none when it isn't one.
fn any_session<'de, D: serde::Deserializer<'de>>(from: D) -> Result<Option<u32>, D::Error> {
    let value = serde_json::Value::deserialize(from)?;
    Ok(value.as_u64().and_then(|n| n.try_into().ok()))
}

static SESSION: OnceLock<u32> = OnceLock::new();

/// The session given to [`set_session`].
pub fn session() -> Option<u32> {
    SESSION.get().copied()
}

/// The Windows session this program runs in: set once, by the app at its start. A command from
/// another session is then answered `other-session` and not taken (#178), except `/exit`: the
/// window would come up where the person who started it isn't looking. Unset (tests, tools, or
/// Windows doesn't say): commands are taken from any. False when one was set already.
pub fn set_session(id: u32) -> bool {
    SESSION.set(id).is_ok()
}

/// What `ipc.json` holds: where the running app listens.
#[derive(Serialize, Deserialize)]
struct Endpoint {
    port: u16,
    token: String,
    /// The app's process id, so a second launch, which may bring windows to the front, can let
    /// the app do it (`AllowSetForegroundWindow`) once the app took its command ([`Taken`]).
    #[serde(default)]
    pid: u32,
    /// The app's version; none in the file of one older than this field.
    #[serde(default, deserialize_with = "any_program")]
    program: Option<Program>,
}

/// A command the running app took: who took it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Taken {
    /// The app's process id, as the `ipc.json` the command went by says (read with its port and
    /// token, in one read). Known only once an app with that file's token answered `ok`: a stale
    /// file names no app that answers.
    pub pid: Option<u32>,
    /// Which program it is, from the same file. None: one older than [`Program`], which can't tell
    /// the person that another version was started.
    pub program: Option<Program>,
}

/// One request line: the token from ipc.json and the command's fields.
#[derive(Serialize, Deserialize)]
struct Envelope {
    /// The `token` from ipc.json (it changes at every start of the app).
    token: String,
    /// The hand-over's own id, random, made by the one sending it: a command sent again with the
    /// same id, because its answer never came (lost on the way, or later than the sender
    /// waited), is answered `ok` and not given to the app twice. Letters, digits and `-`, at most
    /// 64; none: taken as it comes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    /// The program that sends it.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "any_program"
    )]
    from: Option<Program>,
    /// The Windows session it is sent from ([`set_session`]).
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "any_session"
    )]
    session: Option<u32>,
    #[serde(flatten)]
    cmd: Command,
}

impl Envelope {
    /// Whether it comes from another session than `ours`, and has to be taken there. `/exit` is
    /// taken from anywhere: whoever may write in the data folder may close the app. Not known on
    /// either side: no.
    fn belongs_elsewhere(&self, ours: Option<u32>) -> bool {
        !self.cmd.exit && self.session.is_some() && ours.is_some() && self.session != ours
    }
}

/// A command for the running app, sent until it is known to have it (a second launch's): every
/// attempt carries the same id (in its request line), so the app takes it once however many
/// attempts reach it, and an attempt whose answer was lost can be made again safely.
pub struct Handover {
    cmd: Command,
    id: String,
}

impl Handover {
    pub fn new(cmd: Command) -> Handover {
        Handover {
            cmd,
            id: random_token(),
        }
    }

    /// One attempt (see [`send`]).
    pub fn send(&self) -> Result<Taken, SendError> {
        let (answer, by) = exchange(&self.cmd, Some(&self.id), ANSWER_WAIT)?;
        ack(Ok(answer)).map(|()| by)
    }

    /// Attempts until the app has it or `wait` passes: an app that is starting opens its
    /// channel within it, and one whose answer didn't come is asked again (it takes the
    /// command once: the same id).
    pub fn send_waiting(&self, wait: Duration) -> Result<Taken, String> {
        self.send_while(wait, || true)
    }

    /// [`Handover::send_waiting`], given up as soon as `running` says no app is there any more
    /// (asked after each failed attempt): `/exit`'s, whose app may quit before its answer comes.
    pub fn send_while(&self, wait: Duration, running: impl Fn() -> bool) -> Result<Taken, String> {
        let start = std::time::Instant::now();
        loop {
            match self.send() {
                Ok(taken) => return Ok(taken),
                // It won't answer otherwise a moment later.
                Err(e @ SendError::OtherSession) => return Err(e.to_string()),
                Err(e) if start.elapsed() >= wait || !running() => return Err(e.to_string()),
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    }
}

/// `dir` as a full path: the app may change its working folder, and others are given paths in
/// the data folder.
fn full(dir: PathBuf) -> PathBuf {
    std::path::absolute(&dir).unwrap_or(dir)
}

/// The app's data folder (settings, lock, channel, crash log), the first of these places that
/// can be taken ([`take_dir`]: neither it nor a folder above it is a link an administrator
/// doesn't keep, and, in the app, it is held for the run as a folder of its own):
///
/// 1. `MCL_DATA_DIR` (development and test builds only, [`DATA_DIR_VAR_READ`]): a separate copy
///    with its own settings and channel (tests, screenshots). Refused, there is no data folder:
///    a test copy never falls back on the installed copy's;
/// 2. the `data` folder beside a portable copy ([`PORTABLE_MARKER`]), when it can be written;
/// 3. the profile's `AppData\Roaming\MisterCleaner`, then its `AppData\Local\MisterCleaner`:
///    fixed places in the profile folder the app finds ([`set_profile_folder`]), not where the
///    account's own settings say (#83). One busy only for a moment (another program has it open)
///    is waited for, up to a second (#84).
///
/// A copy started as administrator has a place of its own instead of 2 and 3
/// ([`set_elevated_place`]), and no other when that can't be used: the person's folder is theirs, and
/// what an elevated copy goes by isn't kept where their programs can change it (#177). It reads the
/// person's options at [`person_places`].
///
/// Why a place was passed over is kept for the app's log ([`data_dir_refused`]), and so is whether
/// the folder was made now ([`data_dir_made`]); `None` when no place can be used (the app runs on without settings, log or
/// single instance).
///
/// Worked out once per run and kept: the window may ask for it often, and the portable check
/// writes to the disk, which a slow disk would make the window wait for.
pub fn data_dir() -> Option<PathBuf> {
    resolved().dir
}

/// Why each place before the data folder was passed over (a link on the way, a portable `data`
/// folder that can't be written), in order: [`data_dir`] is worked out before the log starts,
/// so the app logs these once it does. Empty when the first place was taken.
pub fn data_dir_refused() -> Vec<String> {
    resolved().refused
}

/// What [`data_dir`] worked out: the folder, and why the places before it were passed over.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Resolved {
    dir: Option<PathBuf>,
    refused: Vec<String>,
    /// The folder is a portable copy's `data` folder (its path may be written otherwise than
    /// the program's: the path the hold gives, links resolved).
    portable: bool,
    /// The folder wasn't there before it was taken: made now.
    made: bool,
}

/// Whether the data folder wasn't there before this run took it, and was made now: a first start,
/// or one renamed or removed since the last run (by one of the account's own programs, as likely as
/// by the person), which the log says.
pub fn data_dir_made() -> bool {
    resolved().made
}

fn resolved() -> Resolved {
    static RESOLVED: OnceLock<Resolved> = OnceLock::new();
    once(&RESOLVED, || {
        if chosen_dir().is_none()
            && let Some(place) = ELEVATED.get()
        {
            return elevated_place(place(), take);
        }
        let profile = profile();
        // The profile's places were looked for, and there was no profile to look in.
        let lost = std::cell::Cell::new(None);
        let mut resolved = choose_waiting(
            chosen_dir(),
            || portable_folder(&program_dir()?),
            || {
                if let Profile::Unknown(why) = &profile {
                    lost.set(Some(why.clone()));
                }
                profile_places(&profile)
            },
            take,
            writable::probe,
            pause_while_busy(BUSY_WAIT),
        );
        if let Some(why) = lost.take() {
            resolved.refused.push(format!(
                "the account's profile folder can't be found ({why}): its places aren't used"
            ));
        }
        resolved
    })
}

/// The data folder of a copy started as administrator: `place` (or why there is none), or none.
fn elevated_place(
    place: Result<PathBuf, String>,
    take: impl Fn(&Path) -> Result<PathBuf, Refused>,
) -> Resolved {
    let made = place.as_ref().is_ok_and(|dir| missing(dir));
    match place.and_then(|dir| take(&dir).map_err(|refused| refused.why)) {
        Ok(dir) => Resolved {
            dir: Some(dir),
            made,
            ..Resolved::default()
        },
        Err(why) => Resolved {
            refused: vec![why],
            ..Resolved::default()
        },
    }
}

/// Whether nothing is at `dir`.
fn missing(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_err()
}

/// Where a copy started as administrator keeps its data ([`set_elevated_place`]).
type ElevatedPlace = fn() -> Result<PathBuf, String>;

static ELEVATED: OnceLock<ElevatedPlace> = OnceLock::new();

/// This copy was started as administrator, and keeps its data in the folder `place` gives from now
/// on, or nowhere when it gives none ([`data_dir`]): set once, by the app at its start. Unset (a
/// normal copy, tests, tools): the usual places. False when one was set already.
pub fn set_elevated_place(place: ElevatedPlace) -> bool {
    ELEVATED.set(place).is_ok()
}

/// Whether this copy keeps its data in a place of its own as it was started as administrator
/// ([`set_elevated_place`]): not with `MCL_DATA_DIR`.
pub fn in_elevated_place() -> bool {
    ELEVATED.get().is_some() && chosen_dir().is_none()
}

/// Where the person's own copy, one not started as administrator, keeps its data, in order: a
/// portable copy's `data` folder, then the profile's places. Nothing is looked at or made there.
pub fn person_places() -> Vec<PathBuf> {
    let portable = program_dir().and_then(|dir| portable_folder(&dir));
    portable
        .into_iter()
        .chain(profile_places(&profile()))
        .collect()
}

/// `MCL_PROFILE_DIR`'s folder, in a build that reads it: a test copy's stand-in for the account's
/// profile, and for the computer's places too.
pub fn test_profile_dir() -> Option<PathBuf> {
    chosen_from(std::env::var_os(PROFILE_DIR_VAR), DATA_DIR_VAR_READ).map(full)
}

/// How long a copy waits, in all, for a profile's place that another program holds without
/// sharing it, before it passes over to the next place (#84).
const BUSY_WAIT: Duration = Duration::from_secs(1);

/// A pause between two tries of a busy place ([`choose_waiting`]): a short sleep, as long as
/// `wait` hasn't passed since the first; false once it has.
fn pause_while_busy(wait: Duration) -> impl FnMut() -> bool {
    let mut until = None;
    move || {
        let until = *until.get_or_insert_with(|| std::time::Instant::now() + wait);
        if std::time::Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
        true
    }
}

/// `MCL_DATA_DIR`, when it is read in this build ([`DATA_DIR_VAR_READ`]), set and not empty.
fn chosen_dir() -> Option<PathBuf> {
    chosen_from(std::env::var_os(DATA_DIR_VAR), DATA_DIR_VAR_READ)
}

/// [`chosen_dir`] for the variable's value `var`, in a build that reads it (`read`) or not.
fn chosen_from(var: Option<std::ffi::OsString>, read: bool) -> Option<PathBuf> {
    var.filter(|d| read && !d.is_empty()).map(PathBuf::from)
}

/// Read like [`DATA_DIR_VAR`] (development and test builds only): a folder that stands for the
/// account's profile in a test copy, so the profile's places (`<it>\AppData\Roaming\MisterCleaner`
/// and the others) can be checked without touching the account's own.
pub const PROFILE_DIR_VAR: &str = "MCL_PROFILE_DIR";

/// How the account's profile folder is found ([`set_profile_folder`]): the folder, or why not.
type ProfileFolder = fn() -> Result<PathBuf, String>;

static PROFILE: OnceLock<ProfileFolder> = OnceLock::new();

/// How the account's profile folder is found from now on: set once, by the app at its start
/// (Windows: from the machine's list of profiles, which only administrators can change). The
/// profile's places ([`data_dir`]'s and [`writable::app_places`]'s) are then fixed folders in it
/// (`AppData\Roaming`, `AppData\Local`), whatever the account's own settings say: those can be
/// pointed anywhere by any of its programs, unelevated, and Mister Cleaner runs as administrator
/// (#83). Unset (tests, tools): the folders the system gives for the account. False when one was
/// set already.
pub fn set_profile_folder(find: ProfileFolder) -> bool {
    PROFILE.set(find).is_ok()
}

/// Where the profile's places are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Profile {
    /// In this profile folder, at fixed places.
    In(PathBuf),
    /// Nowhere: the profile folder can't be found (why, for the log).
    Unknown(String),
    /// Where the system says for the account (tests, tools).
    Known,
}

/// Where the profile's places are in this copy: [`PROFILE_DIR_VAR`] when read and set, else the
/// app's way of finding the profile ([`set_profile_folder`]), else the system's folders.
pub(crate) fn profile() -> Profile {
    if let Some(dir) = test_profile_dir() {
        return Profile::In(dir);
    }
    match PROFILE.get() {
        Some(find) => find().map_or_else(Profile::Unknown, Profile::In),
        None => Profile::Known,
    }
}

/// The profile's application data folders, Roaming then Local: under `profile`'s folder at the
/// places Windows makes them (`AppData\Roaming`, `AppData\Local`), none when it is unknown, or
/// `known()` (the system's, tests and tools).
pub(crate) fn app_data(profile: &Profile, known: impl FnOnce() -> Vec<PathBuf>) -> Vec<PathBuf> {
    match profile {
        Profile::In(dir) => vec![
            dir.join("AppData").join("Roaming"),
            dir.join("AppData").join("Local"),
        ],
        Profile::Unknown(_) => Vec::new(),
        Profile::Known => known(),
    }
}

/// The account's application data folders as the system gives them, Roaming then Local.
pub(crate) fn known_app_data() -> Vec<PathBuf> {
    [dirs::data_dir(), dirs::data_local_dir()]
        .into_iter()
        .flatten()
        .collect()
}

/// Mister Cleaner's folder in the profile's application data, Roaming then Local ([`app_data`]).
fn profile_places(profile: &Profile) -> Vec<PathBuf> {
    let mut places: Vec<PathBuf> = app_data(profile, known_app_data)
        .into_iter()
        .map(|d| d.join(FOLDER))
        .collect();
    places.dedup();
    places
}

/// [`choose_waiting`] that never waits for a busy place (the order's own tests).
#[cfg(test)]
fn choose_data_dir<E: Into<Refused>>(
    chosen: Option<PathBuf>,
    portable: impl FnOnce() -> Option<PathBuf>,
    profile: impl FnOnce() -> Vec<PathBuf>,
    take: impl Fn(&Path) -> Result<PathBuf, E>,
    probe: impl Fn(&Path) -> Result<(), String>,
) -> Resolved {
    choose_waiting(chosen, portable, profile, take, probe, || false)
}

/// [`data_dir`]'s order: the folder chosen with `MCL_DATA_DIR`, else the portable one, else the
/// first of the profile's places, each used only when `take` accepts it (and, the portable one,
/// when `probe` can write in it), by the path `take` gives. Each later place is looked for only
/// when the earlier ones aren't there or were refused.
///
/// A profile's place refused only for being busy ([`Refused::busy`]) is tried again for as long as
/// `pause` says yes (it waits a moment each time), so that two copies don't end up in different
/// folders (#84); then it is refused as any other.
fn choose_waiting<E: Into<Refused>>(
    chosen: Option<PathBuf>,
    portable: impl FnOnce() -> Option<PathBuf>,
    profile: impl FnOnce() -> Vec<PathBuf>,
    take: impl Fn(&Path) -> Result<PathBuf, E>,
    probe: impl Fn(&Path) -> Result<(), String>,
    mut pause: impl FnMut() -> bool,
) -> Resolved {
    let mut refused = Vec::new();
    let found = |(dir, made), refused, portable| Resolved {
        dir: Some(dir),
        refused,
        portable,
        made,
    };
    // Taken, and whether it was made now (it wasn't there before).
    let take = |dir: &Path| {
        let made = missing(dir);
        take(dir).map(|held| (held, made)).map_err(Into::into)
    };
    // A profile's place, tried again while it is busy and `pause` says to.
    let mut take_waiting = |dir: &Path| loop {
        match take(dir) {
            Err(refused) if refused.busy && pause() => {}
            taken => break taken.map_err(|refused| refused.why),
        }
    };
    let take = |dir: &Path| take(dir).map_err(|refused| refused.why);
    if let Some(dir) = chosen {
        return match take(&full(dir)) {
            Ok(dir) => found(dir, refused, false),
            Err(why) => {
                refused.push(format!("{DATA_DIR_VAR}: {why}"));
                Resolved {
                    refused,
                    ..Resolved::default()
                }
            }
        };
    }
    if let Some(dir) = portable() {
        match take(&dir).and_then(|dir| probe(&dir.0).map(|()| dir)) {
            Ok(dir) => return found(dir, refused, true),
            Err(why) => refused.push(format!("portable copy: {why}")),
        }
    }
    for dir in profile() {
        match take_waiting(&dir) {
            Ok(dir) => return found(dir, refused, false),
            Err(why) => refused.push(why),
        }
    }
    Resolved {
        refused,
        ..Resolved::default()
    }
}

/// `cell`'s value, worked out by `make` the first time only.
fn once<T: Clone>(cell: &OnceLock<T>, make: impl FnOnce() -> T) -> T {
    cell.get_or_init(make).clone()
}

/// How a folder of Mister Cleaner's own is made when it isn't there ([`set_folder_maker`]).
type FolderMaker = fn(&Path) -> std::io::Result<()>;

static MAKER: OnceLock<FolderMaker> = OnceLock::new();

/// How the folders Mister Cleaner makes are made from now on (the data folder, a portable
/// `data` folder, the places of [`writable`]): set once, by the app at its start, to make each
/// with its own access rule (Windows, #13). Unset (tests, tools): `create_dir_all`. False when
/// one was set already.
pub fn set_folder_maker(make: FolderMaker) -> bool {
    MAKER.set(make).is_ok()
}

/// Why a folder wasn't taken ([`take_dir`]), in words for the log; `busy` when it was only because
/// another program had it open without sharing it (Windows' sharing violation), which passes once
/// that program lets go of it (#84). `cause`: which reason it is, for a text a person reads (`why`
/// can hold Windows' own words, in the language of the computer).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub why: String,
    pub busy: bool,
    pub cause: Cause,
}

/// The reasons a folder isn't taken ([`Refused::cause`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// It is a link, or is reached through one, that an administrator doesn't keep.
    Link,
    /// It is reached through a link that can't be followed, or through too many.
    LinkNotFollowed,
    /// A folder on the way was changed while it was walked.
    Changed,
    /// A file is where it, or a folder above it, should be.
    NotAFolder,
    /// Its owner isn't the Administrators or the system.
    Owner,
    /// Programs that aren't elevated can change it.
    Rights,
    /// It, or a folder above it, is open in another program that doesn't share it.
    Busy,
    /// It can't be opened, or a folder above it can't.
    NotReached,
    /// What it is, or who can change it, can't be told.
    NotChecked,
    /// It isn't there and can't be made.
    NotMade,
    /// Its path isn't one to use (not a full one, `..` in it).
    Path,
    /// None of these is known.
    Other,
}

impl Refused {
    /// Refused for `cause`: `why`, in words for the log.
    pub fn new(cause: Cause, why: impl Into<String>) -> Refused {
        Refused {
            why: why.into(),
            busy: cause == Cause::Busy,
            cause,
        }
    }
}

impl From<String> for Refused {
    fn from(why: String) -> Refused {
        Refused::new(Cause::Other, why)
    }
}

impl std::error::Error for Refused {}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.why)
    }
}

/// How a folder of Mister Cleaner's own is made and held for the run ([`set_folder_hold`]):
/// reached and checked through handles, kept from being moved, its path to use from then on given
/// back, or why it is refused.
type FolderHold = fn(&Path) -> Result<PathBuf, Refused>;

static HOLD: OnceLock<FolderHold> = OnceLock::new();

/// How the data folder is made and held from now on ([`take_dir`]): set once, by the app at its
/// start (Windows: reached from its drive through held handles, each folder on the way judged
/// through its own handle, never through a link an administrator doesn't keep, whenever it was put
/// there, and made where it is missing, #83; then opened so that it can't be renamed, removed or
/// replaced while the app runs, and checked through that handle: a folder, not a link and, when
/// elevated, one the user's unelevated programs neither made nor can change). Unset (tests,
/// tools): a folder is taken as it is, and not made. False when one was set already.
pub fn set_folder_hold(hold: FolderHold) -> bool {
    HOLD.set(hold).is_ok()
}

/// The folder `dir` taken as a data folder: `Ok` with the path to use for it, or why not (in
/// words for the log). It must be trusted ([`trust::trusted`]: the path's text, a first look);
/// in the app ([`set_folder_hold`]) it is then made and held for the rest of the run by the hold,
/// which judges what it really opens, and the path the hold gives is the one to use (links
/// resolved). Without a hold, `dir` is given back as it is.
pub fn take_dir(dir: &Path) -> Result<PathBuf, String> {
    take(dir).map_err(|refused| refused.why)
}

/// [`take_dir`], saying which reason a refusal has, and whether it passes ([`Refused`]).
pub fn take(dir: &Path) -> Result<PathBuf, Refused> {
    trust::trusted(dir)?;
    let Some(hold) = HOLD.get() else {
        return Ok(dir.to_owned());
    };
    hold(dir)
}

/// Make the folder `dir` when it isn't there (as [`set_folder_maker`] says), checking before and
/// after that neither it nor a folder above it is a link an administrator doesn't keep
/// ([`trust::trusted`]): checked again here, after [`data_dir`] chose it, because a link could
/// have been put in its place since. Refused: nothing is made. A file in its place is an error.
pub fn private_dir(dir: &Path) -> std::io::Result<()> {
    let trusted = || {
        trust::trusted(dir)
            .map_err(|why| std::io::Error::new(std::io::ErrorKind::PermissionDenied, why))
    };
    // Something else in its place (a file): said as such, not left for a write to stumble on.
    let not_a_folder = || {
        std::io::Error::new(
            std::io::ErrorKind::NotADirectory,
            Refused::new(
                Cause::NotAFolder,
                format!("{} is not a folder", dir.display()),
            ),
        )
    };
    trusted()?;
    if !dir.is_dir() {
        if dir.exists() {
            return Err(not_a_folder());
        }
        match MAKER.get() {
            Some(make) => make(dir)?,
            None => std::fs::create_dir_all(dir)?,
        }
    }
    trusted()?;
    if dir.is_dir() {
        Ok(())
    } else {
        Err(not_a_folder())
    }
}

/// Write `bytes` to `path` atomically (a reader sees the old file or the new one, never half of
/// one), readable by its owner only where the system has such modes (Windows: the folder's
/// access rules, [`set_folder_maker`]).
pub fn private_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    craft_atomic::WriteOptions::default()
        .with_new_file_permissions(craft_atomic::NewFilePermissions::Private)
        .atomic_write(path, bytes)
}

/// How old a staging file is before it counts as left behind: a save takes milliseconds, so none
/// is still being written.
const LEFT_BEHIND: Duration = Duration::from_secs(60 * 60);

/// Removes the staging files that saves cut short (a crash, a power cut) left straight in `dir`,
/// one of Mister Cleaner's own folders, and says how many (#48). craft-atomic, which makes them,
/// knows its own names ([`staging_name`]): only a plain file named so goes, last written more than
/// [`LEFT_BEHIND`] ago. A date that can't be read or is ahead of the clock keeps it; a link named
/// so stays.
pub fn sweep_left_behind(dir: &Path) -> std::io::Result<usize> {
    craft_atomic::sweep_temp_files(dir, LEFT_BEHIND)
}

/// The name a save of `file` stages under, beside it: `.<file>.<process>-<n>.craft_tmp`.
pub fn staging_name(file: &str) -> String {
    craft_atomic::temp_name(file)
}

/// Portable mode: the `data` folder beside the program, when the program is a portable copy
/// ([`PORTABLE_MARKER`]) and that folder is the data folder ([`data_dir`]: it can be trusted and
/// written). Nothing is written to the registry in this mode.
pub fn portable_dir() -> Option<PathBuf> {
    let resolved = resolved();
    resolved.dir.filter(|_| resolved.portable)
}

/// Whether the program is a portable copy ([`PORTABLE_MARKER`]), wherever its data is.
pub fn is_portable() -> bool {
    program_dir().is_some_and(|dir| portable_folder(&dir).is_some())
}

/// The folder the program is in.
fn program_dir() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_owned())
}

/// The `data` folder of a portable copy in `program_dir` (one with [`PORTABLE_MARKER`] beside
/// it), there or not yet. None for a copy without the marker.
fn portable_folder(program_dir: &Path) -> Option<PathBuf> {
    program_dir
        .join(PORTABLE_MARKER)
        .is_file()
        .then(|| program_dir.join("data"))
}

/// A portable copy whose `data` folder can't be used (a write-protected USB stick, a link): that
/// folder, while the profile's is used instead ([`data_dir`]), so the app can say so. `None` for
/// an installed copy, a working portable one, one started as administrator, or `MCL_DATA_DIR`.
pub fn portable_read_only() -> Option<PathBuf> {
    if chosen_dir().is_some() || in_elevated_place() || portable_dir().is_some() {
        return None;
    }
    portable_folder(&program_dir()?)
}

/// Become the one running instance: an OS lock on `instance.lock` in the data folder, held for
/// as long as the returned file lives. [`LockError::Held`] when another instance holds it (or is
/// starting, or ending); [`LockError::Denied`] when this copy may not write in the data folder;
/// [`LockError::Failed`] when there is no lock to take (no data folder, or
/// the file can't be made or locked): no instance can hold it either.
pub fn instance_lock() -> Result<std::fs::File, LockError> {
    let dir = data_dir().ok_or_else(|| LockError::Failed("no data folder".into()))?;
    lock_in(&dir)
}

/// Why [`instance_lock`] gave no lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LockError {
    /// Another instance holds it.
    Held,
    /// The data folder is there, and this copy may not write in it (in words, for the log): one
    /// that ran as administrator made it (#177). Such a copy may hold the lock, unseen.
    Denied(String),
    /// It can't be taken by anyone (in words, for the log): no data folder, a file where it
    /// should be, an access rule that refuses, a disk error.
    Failed(String),
}

impl std::fmt::Display for LockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LockError::Held => write!(f, "another instance holds the lock"),
            LockError::Denied(why) | LockError::Failed(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for LockError {}

/// Whether `e`, the lock file's, is because this account may not write in `dir` at all: Windows also
/// gives "access denied" for a folder, or a file marked read-only, in that file's place.
fn only_read(dir: &Path, e: &std::io::Error) -> bool {
    let denied = |e: &std::io::Error| e.kind() == std::io::ErrorKind::PermissionDenied;
    denied(e) && writable::try_write(dir).is_err_and(|(_, e)| denied(&e))
}

/// [`instance_lock`] in the data folder `dir`.
fn lock_in(dir: &Path) -> Result<std::fs::File, LockError> {
    let path = dir.join("instance.lock");
    let failed = |what: &str, e: &dyn std::fmt::Display| {
        LockError::Failed(format!("{} {what} ({e})", path.display()))
    };
    private_dir(dir).map_err(|e| failed("has no folder to go in", &e))?;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(|e| match failed("can't be opened", &e) {
            LockError::Failed(why) if only_read(dir, &e) => LockError::Denied(why),
            failed => failed,
        })?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(LockError::Held),
        Err(std::fs::TryLockError::Error(e)) => Err(failed("can't be locked", &e)),
    }
}

/// Where the running app says it listens: `ipc.json` in the data folder.
pub fn endpoint_path() -> Option<PathBuf> {
    data_dir().map(|d| d.join("ipc.json"))
}

/// How long a sender reads for the app's answer.
const ANSWER_WAIT: Duration = Duration::from_secs(2);

/// How long the app may take to be reached at its port. Longer in this crate's tests, so that a computer
/// that stops for a few seconds fails none of them.
const CONNECT_WITHIN: Duration = if cfg!(test) {
    Duration::from_secs(60)
} else {
    Duration::from_millis(500)
};

/// Why a command didn't reach the app.
#[derive(Debug)]
pub enum SendError {
    /// No app listens (no channel file, or nothing at its port): starting one may help.
    NotRunning(String),
    /// An app answered but didn't take it (`too-large`, `busy`, `gone` while it quits, …), or
    /// stopped answering: starting another can't help.
    Refused(String),
    /// The app runs in another Windows session and didn't take it
    /// ([`set_session`]): asking again can't help.
    OtherSession,
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SendError::NotRunning(e) => write!(f, "not running: {e}"),
            SendError::Refused(e) => write!(f, "refused: {e}"),
            SendError::OtherSession => write!(f, "it runs in another Windows session"),
        }
    }
}

impl std::error::Error for SendError {}

/// Send `cmd` to a running Mister Cleaner, once (its own id: a [`Handover`] sent once).
pub fn send(cmd: &Command) -> Result<(), SendError> {
    Handover::new(cmd.clone()).send().map(|_| ())
}

/// The answer to a command from another session.
const OTHER_SESSION: &str = "other-session";

/// A command's answer: `ok`, or why it wasn't taken.
fn ack(answer: Result<String, SendError>) -> Result<(), SendError> {
    let ack = answer?;
    match ack.trim() {
        "ok" => Ok(()),
        OTHER_SESSION => Err(SendError::OtherSession),
        "" => Err(SendError::Refused("no answer".into())),
        _ => Err(SendError::Refused(ack)),
    }
}

/// One request line out, one answer line back (read for up to `wait`), to the app ipc.json names;
/// with who that is, as the same file says.
fn exchange(cmd: &Command, id: Option<&str>, wait: Duration) -> Result<(String, Taken), SendError> {
    let not_running = |e: String| SendError::NotRunning(e);
    let path = endpoint_path().ok_or_else(|| not_running("no data folder".into()))?;
    let ep: Endpoint =
        serde_json::from_slice(&std::fs::read(&path).map_err(|e| not_running(e.to_string()))?)
            .map_err(|e| not_running(e.to_string()))?;
    let by = Taken {
        pid: (ep.pid != 0).then_some(ep.pid),
        program: ep.program,
    };
    Ok((exchange_at(ep.port, ep.token, cmd, id, wait)?, by))
}

/// [`exchange`] with the app listening on `port`.
fn exchange_at(
    port: u16,
    token: String,
    cmd: &Command,
    id: Option<&str>,
    wait: Duration,
) -> Result<String, SendError> {
    let not_running = |e: String| SendError::NotRunning(e);
    let refused = |e: std::io::Error| SendError::Refused(e.to_string());
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut s = TcpStream::connect_timeout(&addr, CONNECT_WITHIN)
        .map_err(|e| not_running(e.to_string()))?;
    s.set_read_timeout(Some(wait)).ok();
    let line = serde_json::to_string(&Envelope {
        token,
        id: id.map(str::to_owned),
        from: Some(Program::this()),
        session: session(),
        cmd: cmd.clone(),
    })
    .map_err(|e| SendError::Refused(e.to_string()))?;
    s.write_all(format!("{line}\n").as_bytes())
        .map_err(refused)?;
    let mut ack = String::new();
    BufReader::new(s).read_line(&mut ack).map_err(refused)?;
    Ok(ack.trim_end().to_owned())
}

/// Start listening on 127.0.0.1 (a port the system picks; `ipc.json` says which, with a new
/// token); commands arrive on `tx` and `wake` is called for each (to repaint the window, which
/// reads them). The [`Gate`] closes the channel for good or for a moment.
pub fn serve(
    tx: Sender<Incoming>,
    wake: impl Fn() + Send + Sync + 'static,
) -> std::io::Result<Gate> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    let token = random_token();
    if let Some(path) = endpoint_path() {
        if let Some(dir) = path.parent() {
            private_dir(dir)?;
        }
        let json = serde_json::to_vec(&Endpoint {
            port,
            token: token.clone(),
            pid: std::process::id(),
            program: Some(Program::this()),
        })
        .map_err(std::io::Error::other)?;
        private_write(&path, &json)?;
    }
    let delivered = std::sync::Arc::new(std::sync::Mutex::new(Delivered::default()));
    let gate = Gate(delivered.clone());
    std::thread::Builder::new()
        .name("mcl-ipc".into())
        .spawn(move || accept_loop(listener, token, tx, delivered, wake))?;
    Ok(gate)
}

/// The app's hold on its channel ([`serve`]): closed, a command is answered `gone`, as by an app
/// that is quitting, and its sender waits for the lock to start a copy of its own. Closed and
/// opened under the lock commands are given under: once [`Gate::close`] returns, nothing more
/// reaches the app's receiver, so what it drains then is all it was told it has.
#[derive(Clone)]
pub struct Gate(std::sync::Arc<std::sync::Mutex<Delivered>>);

impl Gate {
    /// No command is taken from now on.
    pub fn close(&self) {
        self.set(true);
    }

    /// Commands are taken again (the window stayed open after all).
    pub fn open(&self) {
        self.set(false);
    }

    fn set(&self, closed: bool) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .closed = closed;
    }
}

/// Connections handled at once; more are answered `busy` (nothing taken: sent again, it goes
/// through once one is done).
const MAX_IN_FLIGHT: usize = 8;

/// The ids of the hand-overs the app was given lately ([`Envelope::id`]), the oldest forgotten
/// first: one sent again (its `ok` lost, or later than its sender waited) isn't given twice.
#[derive(Default)]
struct Delivered {
    order: std::collections::VecDeque<String>,
    ids: std::collections::HashSet<String>,
    /// The app closed its channel ([`Gate`]).
    closed: bool,
}

/// Hand-over ids remembered: far more than are sent again within a sender's wait (35 s).
const REMEMBERED: usize = 4096;

impl Delivered {
    fn has(&self, id: &str) -> bool {
        self.ids.contains(id)
    }

    fn add(&mut self, id: String) {
        if self.ids.insert(id.clone()) {
            self.order.push_back(id);
        }
        while self.order.len() > REMEMBERED {
            if let Some(old) = self.order.pop_front() {
                self.ids.remove(&old);
            }
        }
    }
}

/// An id [`Envelope::id`] may be.
fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// Each loopback connection on its own thread (a slow or hostile client can't hold up a real
/// command), at most `MAX_IN_FLIGHT` at a time.
fn accept_loop(
    listener: TcpListener,
    token: String,
    tx: Sender<Incoming>,
    delivered: std::sync::Arc<std::sync::Mutex<Delivered>>,
    wake: impl Fn() + Send + Sync + 'static,
) {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let (token, wake) = (Arc::new(token), Arc::new(wake));
    let in_flight = Arc::new(AtomicUsize::new(0));
    for conn in listener.incoming().flatten() {
        if !conn.peer_addr().is_ok_and(|a| a.ip().is_loopback()) {
            continue;
        }
        if in_flight.fetch_add(1, Ordering::SeqCst) >= MAX_IN_FLIGHT {
            in_flight.fetch_sub(1, Ordering::SeqCst);
            // Said, not just closed: a closed line looks like an app that took the command and
            // gave no answer, and a second launch's `/exit` would be dropped then.
            let _ = (&conn).write_all(b"busy\n");
            let _ = conn.shutdown(std::net::Shutdown::Write);
            continue;
        }
        let (token, wake, tx, slot) = (token.clone(), wake.clone(), tx.clone(), in_flight.clone());
        let delivered = delivered.clone();
        let spawned = std::thread::Builder::new()
            .name("mcl-ipc-conn".into())
            .spawn(move || {
                handle(&conn, &token, &tx, &delivered, &*wake);
                slot.fetch_sub(1, Ordering::SeqCst);
            });
        if spawned.is_err() {
            in_flight.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

fn handle(
    conn: &TcpStream,
    token: &str,
    tx: &Sender<Incoming>,
    delivered: &std::sync::Mutex<Delivered>,
    wake: &dyn Fn(),
) {
    let line = match read_request(conn, REQUEST_HERE) {
        Ok(line) => line,
        // Said so, so the sender doesn't take silence for an app that isn't there.
        Err(Some(TooLarge)) => {
            let _ = (&*conn).write_all(b"too-large\n");
            linger_close(conn);
            return;
        }
        Err(None) => return,
    };
    // A web page reaching the port (fetch / form post): no answer at all.
    if looks_like_http(&line) {
        return;
    }
    let env = match serde_json::from_str::<Envelope>(&line) {
        Ok(env) if same_secret(&env.token, token) => env,
        _ => {
            let _ = (&*conn).write_all(b"denied\n");
            return;
        }
    };
    let elsewhere = env.belongs_elsewhere(session());
    let id = env.id.filter(|id| valid_id(id));
    // Taken or not, under the lock: two attempts of one hand-over arriving together (the first
    // slow to answer) give it to the app once.
    let given = {
        let mut delivered = delivered
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if id.as_deref().is_some_and(|id| delivered.has(id)) {
            Given::Before
        } else if elsewhere && !delivered.closed {
            Given::Elsewhere
        } else if delivered.closed
            || tx
                .send(Incoming {
                    cmd: env.cmd,
                    from: env.from,
                })
                .is_err()
        {
            // The app is quitting (its channel closed, or its receiver gone): the command would be
            // lost.
            Given::Gone
        } else {
            if let Some(id) = id {
                delivered.add(id);
            }
            Given::Now
        }
    };
    // Answered first, then the app woken: the answer doesn't wait on the window.
    let answer = match given {
        Given::Now | Given::Before => "ok",
        Given::Gone => "gone",
        Given::Elsewhere => OTHER_SESSION,
    };
    let _ = (&*conn).write_all(format!("{answer}\n").as_bytes());
    if given == Given::Now {
        wake();
    }
}

/// What became of a command.
#[derive(PartialEq)]
enum Given {
    /// Given to the app now.
    Now,
    /// An attempt of the same hand-over had given it already.
    Before,
    /// The app is quitting.
    Gone,
    /// It came from another session: not given.
    Elsewhere,
}

/// Close after an answer given before the request was read to its end: no more writing, then
/// what the client still sends is read and dropped (up to a limit, for a second at most).
/// Closing with it unread makes the system reset the connection, and a reset can lose the answer
/// before the client reads it.
fn linger_close(conn: &TcpStream) {
    use std::io::Read;
    let _ = conn.shutdown(std::net::Shutdown::Write);
    let _ = conn.set_read_timeout(Some(Duration::from_millis(250)));
    let start = std::time::Instant::now();
    let mut drained = 0;
    let mut chunk = vec![0u8; 64 << 10];
    while drained < 4 * MAX_REQUEST && start.elapsed() < Duration::from_secs(1) {
        match (&*conn).read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => drained += n,
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => break,
        }
    }
}

/// An HTTP request line (`POST / HTTP/1.1`) instead of our JSON.
fn looks_like_http(line: &str) -> bool {
    let line = line.trim_end_matches('\r');
    line.rsplit(' ')
        .next()
        .is_some_and(|v| v.starts_with("HTTP/"))
}

/// Token comparison in time independent of where the first difference is.
fn same_secret(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// Largest request line accepted (a command is a section's name or a switch: far less), and the
/// time a client gets to send it.
const MAX_REQUEST: usize = 64 << 10;
const REQUEST_DEADLINE: Duration = Duration::from_secs(3);
/// The time that is used: in this crate's tests a silent client is waited for until it leaves, so that
/// a computer that stops for a few seconds doesn't free its place.
const REQUEST_HERE: Duration = if cfg!(test) {
    Duration::from_secs(600)
} else {
    REQUEST_DEADLINE
};

/// A request line over `MAX_REQUEST`.
struct TooLarge;

/// One request line, read with a size cap checked as bytes arrive and an overall deadline (`within`), so a
/// client trickling bytes (or a web page probing the port) can't hold the listener. `Err(None)`:
/// nothing usable (closed, too slow, not UTF-8).
fn read_request(conn: &TcpStream, within: Duration) -> Result<String, Option<TooLarge>> {
    use std::io::Read;
    let start = std::time::Instant::now();
    conn.set_read_timeout(Some(Duration::from_millis(250)))
        .map_err(|_| None)?;
    let mut buf = Vec::new();
    let mut chunk = vec![0u8; 64 << 10];
    loop {
        if buf.len() > MAX_REQUEST {
            return Err(Some(TooLarge));
        }
        if start.elapsed() > within {
            return Err(None);
        }
        match (&*conn).read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if let Some(i) = buf.iter().position(|&b| b == b'\n') {
                    buf.truncate(i);
                    break;
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return Err(None),
        }
    }
    if buf.len() > MAX_REQUEST {
        return Err(Some(TooLarge));
    }
    String::from_utf8(buf).map_err(|_| None)
}

/// 128 random bits from the OS, as 64 hex digits (no extra crate): the channel's token, and each
/// hand-over's id.
///
/// The bits are the standard library's hash keys: each thread's first `RandomState` takes 128
/// bits from the system's random source, and each later one adds 1 to the first key. The four
/// 64-bit parts are SipHash of known words under those keys, so the token is as unpredictable as
/// the keys, and no two in a thread are alike. A test can't measure where bits came from;
/// `tests::tokens_are_random` checks what would differ from a fixed seed: fresh threads, which
/// take fresh keys, never make the same token.
pub fn random_token() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    (0..4)
        .map(|i| {
            let mut h = RandomState::new().build_hasher();
            h.write_u64(i ^ std::process::id() as u64);
            format!("{:016x}", h.finish())
        })
        .collect()
}

/// Read the command line: `/show <section>` (also `--section <section>`) and `/exit`,
/// case-insensitive, with `/`, `-` or `--`. Returns None when there is nothing for a running app
/// (other switches are the app's own, read elsewhere).
pub fn parse_args(args: &[String]) -> Option<Command> {
    let mut cmd = Command::default();
    let mut it = args.iter();
    let mut any = false;
    while let Some(a) = it.next() {
        let flag = a.trim_start_matches(['/', '-']).to_ascii_lowercase();
        match flag.as_str() {
            "exit" => cmd.exit = true,
            "show" | "section" => cmd.show = it.next().map(|w| w.to_ascii_lowercase()),
            _ => continue,
        }
        any = true;
    }
    any.then_some(cmd)
}

#[cfg(test)]
mod tests;
