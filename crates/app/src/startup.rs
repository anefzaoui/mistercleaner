//! The app's start and end around its window (#41): the folders it makes get their own access
//! rule, the log starts once this copy is the running one, and its last lines are written at the
//! end. The data folder itself is mcl-ipc's (`data_dir`: never through a link an administrator
//! doesn't keep, and held for the run, #13).

use std::sync::OnceLock;
use std::thread::JoinHandle;
use std::time::Duration;

#[cfg(windows)]
use crate::prefs::PersonsFile;
use crate::prefs::Prefs;

/// How long the end waits for the log's last lines (a disk that holds them longer loses them).
pub const LOG_AT_THE_END: Duration = Duration::from_secs(2);

/// First of all, this program is held for the run (`win32::own`, #124). Then, before anything asks
/// for the data folder: every folder mcl-ipc makes from now on (the data
/// folder, a portable copy's `data` folder, the log's folder) gets the access rule of
/// `win32::make_private_dir` (the Administrators and the system; this account too, unless this copy
/// is elevated); a link on the way is passed when an administrator made it and keeps it
/// (`win32::link_kept_by_admin`: a profile moved to another disk); and the data folder is held
/// for the run once taken (`win32::hold_dir`: it can't be moved away and replaced, and an
/// elevated copy takes only a folder the user's unelevated programs neither made nor can change).
/// An elevated copy keeps its data in the administrators' folder ([`elevated_place`]). The profile's
/// places are fixed places in the
/// profile folder the machine's list of profiles gives (`win32::profile_dir`), not the account's
/// known folders, which its unelevated programs can point anywhere (#83).
pub fn harden() {
    #[cfg(windows)]
    harden_as(crate::win32::is_elevated() == Some(true));
}

/// [`harden`] for a copy that is `elevated` or not.
#[cfg(windows)]
fn harden_as(elevated: bool) {
    crate::win32::own::settle();
    mcl_ipc::set_file_limit(|what, step| within(what, step));
    mcl_ipc::set_profile_folder(crate::win32::profile_dir);
    mcl_ipc::set_folder_maker(crate::win32::make_private_dir);
    mcl_ipc::trust::set_link_check(crate::win32::link_kept_by_admin);
    mcl_ipc::set_folder_hold(crate::win32::hold_dir);
    if elevated {
        mcl_ipc::set_elevated_place(elevated_place);
    }
}

/// A step of the start on files, within the one time limit they have together
/// (`win32/limit.rs`): a program that holds one of them keeps no start waiting (#184). The step then
/// fails, as it does when a file can't be opened.
pub fn within<T>(what: &'static str, step: impl FnOnce() -> T) -> T {
    #[cfg(windows)]
    return crate::win32::limit::within(what, step);
    #[cfg(not(windows))]
    {
        let _ = what;
        step()
    }
}

/// Says in the log which steps [`within`] cut short. Who holds the file isn't known.
pub fn tell_cut_short() {
    #[cfg(windows)]
    for what in crate::win32::limit::cut_short() {
        tracing::warn!(
            "{what}: took too long (another program may hold it, or the disk is slow), so the start \
             went on without it"
        );
    }
}

/// Where a copy started as administrator keeps this account's settings, log and crash reports
/// (#177): its folder in the administrators' folder, which no other program can read or change. A
/// test copy with a profile folder of its own (`MCL_PROFILE_DIR`) has it there, and leaves this
/// computer's alone.
#[cfg(windows)]
fn elevated_place() -> Result<std::path::PathBuf, String> {
    if let Some(profile) = mcl_ipc::test_profile_dir() {
        return Ok(profile.join("Administrator"));
    }
    let home = crate::win32::admin_home::of_this_run()?;
    let sid = crate::win32::user_sid().ok_or("this account's SID wasn't given")?;
    Ok(home.account(&sid))
}

/// What [`begin`] gives the rest of the start.
pub struct Begun {
    /// The data folder.
    pub data: Option<std::path::PathBuf>,
    /// The log's file, for a message that names it; None when there is no log.
    pub log: Option<std::path::PathBuf>,
    /// The sweep's thread: the app doesn't wait for it, a test does.
    pub sweep: Option<JoinHandle<()>>,
}

/// What a run that keeps the window starts with: its log ([`begin_log`]), and the staging files of
/// saves cut short removed ([`sweep_left_behind`]).
pub fn begin(alone: Option<&str>) -> Begun {
    let log = begin_log(alone);
    let sweep = sweep_left_behind();
    Begun {
        data: mcl_ipc::data_dir(),
        log,
        sweep,
    }
}

/// The log, `<data>\logs\mcl.log`, started by the running copy (a second launch that hands its
/// command over writes none). Its folder is made and checked as the data folder is, never through
/// a link. Then the first lines: the version, Windows, elevation; why places were passed over for
/// the data folder;
/// where it is (the home folder shows as `~`, by its real path too) and whether it was made now;
/// why this copy runs without single instance (`alone`), if it does.
///
/// With no data folder, or none the log can go in, this run's log goes to a folder of its own in
/// the temporary folder ([`fallback_dir`]), and its first lines say why: a windowed program has no
/// console to say it on. With no log at all, the app runs on without one; so does a copy started as
/// administrator, whose log goes nowhere else (with no folder at all, the bar says so:
/// `Prefs::open`).
///
/// The log's file, for a message that names it; None when there is no log.
fn begin_log(alone: Option<&str>) -> Option<std::path::PathBuf> {
    let data = mcl_ipc::data_dir();
    let started = match &data {
        Some(data) => within("the log", || start_in(data))
            .map_err(|e| format!("the log can't go in {} ({e})", data.display())),
        None => Err("no data folder".to_owned()),
    };
    let without = match started {
        Ok(()) => None,
        Err(why) if mcl_ipc::in_elevated_place() => {
            eprintln!("no log: {why}");
            return None;
        }
        Err(why) => {
            let fallback = fallback_dir();
            let started = mcl_ipc::take_dir(&fallback).and_then(|held| {
                within("the log", || start_in(&held))
                    .map(|()| held)
                    .map_err(|e| e.to_string())
            });
            match started {
                Ok(held) => {
                    let _ = LOG_ELSEWHERE.set(held.clone());
                    Some((why, held))
                }
                Err(e) => {
                    eprintln!("no log: {why}; {} ({e})", fallback.display());
                    return None;
                }
            }
        }
    };
    let log = without
        .as_ref()
        .map(|(_, fallback)| fallback)
        .or(data.as_ref());
    let log = log.map(|dir| log_file(dir));
    tracing::info!("{}", start_line());
    for why in mcl_ipc::data_dir_refused() {
        tracing::warn!("data folder: {why}");
    }
    if let Some((why, fallback)) = &without {
        tracing::warn!("{why}: this run's log is in {} instead", fallback.display());
    }
    if let Some(why) = alone {
        tracing::warn!("single instance is off for this run: {why}");
    }
    // Where the data folder is, when it is one.
    let (Some(data), None) = (data, without) else {
        return log;
    };
    if let Some(dir) = mcl_ipc::portable_read_only() {
        tracing::warn!(
            "portable copy: {} can't be used: the profile's folder is used instead",
            dir.display()
        );
    }
    let kind = if mcl_ipc::portable_dir().is_some() {
        "portable"
    } else if mcl_ipc::in_elevated_place() {
        "the administrators'"
    } else {
        "this copy's"
    };
    let made = made_now(mcl_ipc::data_dir_made());
    tracing::info!("data folder ({kind}): {}{made}", data.display());
    log
}

/// The app's log in the data folder `data`.
fn log_file(data: &std::path::Path) -> std::path::PathBuf {
    mcl_crash::logs::dir(data).join(format!("{}.log", mcl_crash::logs::APP))
}

/// The options this start begins with: the saved ones ([`Prefs::open`]), and in a copy started as
/// administrator the person's for those it has none of ([`Prefs::follow`]); and the note its first
/// start leaves, in the bar.
pub fn options(instance: &crate::instance::Instance) -> Prefs {
    let mut prefs = within("the options", || Prefs::open(instance));
    #[cfg(windows)]
    if mcl_ipc::in_elevated_place() {
        let (from, file) = within("the person's options", persons_settings);
        let from = from.map_or(String::new(), |dir| format!(" in {}", dir.display()));
        // Not in the log line itself: without a log its arguments are never looked at.
        let found = prefs.follow(&file);
        tracing::info!("the person's own options{from}: {found}");
        if mcl_ipc::data_dir_made()
            && let Some(data) = mcl_ipc::data_dir()
            && let Err(e) = within("the note", || leave_note(&data, &elevated_note(&data)))
        {
            tracing::warn!("the note for the window can't be written ({e})");
        }
    }
    // Not where it couldn't be closed for good: a copy that may write in the folder shows it.
    if let Some(text) = within("the note", note_to_show).filter(|_| !instance.denied()) {
        prefs.bar.put(crate::notice::Notice {
            about: crate::notice::About::DataFolder,
            text,
            hint: None,
            act: None,
        });
    }
    prefs
}

/// The person's settings file, from the first of their own copy's places that has one, and that
/// place. One that is there and can't be used ends the search: the next place's would be older.
#[cfg(windows)]
fn persons_settings() -> (Option<std::path::PathBuf>, PersonsFile) {
    let name = <mcl_settings::Settings as mcl_settings::Document>::FILE;
    mcl_ipc::person_places()
        .into_iter()
        .map(|dir| {
            let file = crate::win32::persons_file(&dir, name);
            (Some(dir), file)
        })
        .find(|(_, file)| *file != PersonsFile::None)
        .unwrap_or((None, PersonsFile::None))
}

/// A note for the window, in the data folder: shown at each start until the person closes it.
const NOTE: &str = "note.txt";

/// What the person is told at the first start as administrator, whose folder is `data`.
#[cfg(windows)]
fn elevated_note(data: &std::path::Path) -> String {
    let left = match mcl_ipc::test_profile_dir() {
        None => crate::win32::admin_home::of_this_run()
            .ok()
            .and_then(|home| home.refused()),
        Some(_) => None,
    };
    note_text(
        data,
        left.map(|(dir, _)| dir.as_path()),
        mcl_ipc::is_portable(),
    )
}

/// What a copy started as administrator keeps in its own folder, as its note is saved: without the
/// crash reports, since a later run may make none. In a run that makes them the bar says the second
/// ([`tell_crash_reports`]).
#[cfg(windows)]
const KEPT: &str = "keeps its options and log in";
#[cfg(windows)]
const KEPT_WITH_REPORTS: &str = "keeps its options, log and crash reports in";

/// [`elevated_note`]'s text: `left`, the folder that isn't used any more; and whether this is a
/// `portable` copy.
#[cfg(windows)]
fn note_text(data: &std::path::Path, left: Option<&std::path::Path>, portable: bool) -> String {
    let mut text = String::new();
    if let Some(left) = left {
        text = format!(
            "Other programs could change the folder Mister Cleaner used as administrator until now, {}. \
             Nothing in it is used any more, options changed there included. ",
            left.display()
        );
    }
    text += "Mister Cleaner runs as administrator. It then ";
    text += KEPT;
    text += " a folder only administrators can open";
    if portable {
        text += ", not beside this portable copy";
    }
    text + &format!(
        ": {}. The theme, language and last section of this account's normal copy are used until you \
         change them here. The ticks set there on Custom Clean are not.\r\n",
        data.display()
    )
}

/// `note` left in the data folder `data` ([`NOTE`]), for the window to show.
fn leave_note(data: &std::path::Path, note: &str) -> std::io::Result<()> {
    mcl_ipc::private_write(&data.join(NOTE), note.as_bytes())
}

/// The note left in the data folder for the window, if one waits: shown in the bar
/// above the section (notice.rs) at each start until the person closes it ([`note_shown`]).
fn note_to_show() -> Option<String> {
    note_in(&mcl_ipc::data_dir()?)
}

/// [`note_to_show`] in the data folder `data`.
fn note_in(data: &std::path::Path) -> Option<String> {
    std::fs::read_to_string(data.join(NOTE)).ok()
}

/// The person closed the note: it is removed, off the window's thread.
pub fn note_shown() {
    let Some(data) = mcl_ipc::data_dir() else {
        return;
    };
    let removed = std::thread::Builder::new()
        .name("note shown".into())
        .spawn(move || remove_note(&data));
    if let Err(e) = removed {
        tracing::warn!("the data folder's note stays, and is shown again: no thread ({e})");
    }
}

/// [`note_shown`] in the data folder `data`.
fn remove_note(data: &std::path::Path) {
    if let Err(e) = std::fs::remove_file(data.join(NOTE)) {
        tracing::warn!("the data folder's note stays, and is shown again ({e})");
    }
}

/// The notice about crash reports the person closed last, in the data folder: it isn't shown again
/// while it would say the same.
#[cfg(windows)]
const CRASH_NOTE: &str = "crash-note.txt";

/// The bar about crash reports, once it is known whether this run makes any (`started`; else why
/// not): the note of a start as administrator promises them only then, and a run without them says
/// so, with the reason, until the person closes it. `closable`: this copy may write in its data
/// folder `data`, so that closing it is kept.
#[cfg(windows)]
pub fn tell_crash_reports(
    bar: &mut crate::notice::Bar,
    data: &std::path::Path,
    started: &Result<(), String>,
    closable: bool,
) {
    use crate::notice::{About, Notice};
    const CLOSED: &str = "the closed notice about crash reports";
    let closed = data.join(CRASH_NOTE);
    let why = match started {
        Ok(()) => {
            bar.reword(About::DataFolder, KEPT, KEPT_WITH_REPORTS);
            // On again: the next time they are off is said, whatever the reason.
            if closable
                && let Err(e) = within(CLOSED, || std::fs::remove_file(&closed))
                && e.kind() != std::io::ErrorKind::NotFound
            {
                tracing::warn!("the closed notice about crash reports stays ({e})");
            }
            return;
        }
        Err(why) => why,
    };
    let text = format!(
        "Crash reports are off in this run: {why}. If Mister Cleaner crashes now, there will be no \
         report of it."
    );
    let said = || within(CLOSED, || std::fs::read_to_string(&closed));
    if closable && said().ok().as_deref() != Some(&*text) {
        bar.put(Notice {
            about: About::CrashReports,
            text,
            hint: None,
            act: None,
        });
    }
}

/// The person closed the notice `text` about crash reports: kept, off the window's thread.
#[cfg(windows)]
pub fn crash_note_shown(text: String) {
    let Some(data) = mcl_ipc::data_dir() else {
        return;
    };
    let kept = std::thread::Builder::new()
        .name("crash note shown".into())
        .spawn(move || keep_crash_note(&data, &text));
    if let Err(e) = kept {
        tracing::warn!("the notice about crash reports is shown again: no thread ({e})");
    }
}

/// [`crash_note_shown`] in the data folder `data`.
#[cfg(windows)]
fn keep_crash_note(data: &std::path::Path, text: &str) {
    if let Err(e) = mcl_ipc::private_write(&data.join(CRASH_NOTE), text.as_bytes()) {
        tracing::warn!("the notice about crash reports is shown again ({e})");
    }
}

/// The log started in `data`'s `logs` folder, both made and checked as the data folder is.
fn start_in(data: &std::path::Path) -> std::io::Result<()> {
    mcl_ipc::private_dir(data)?;
    mcl_ipc::private_dir(&mcl_crash::logs::dir(data))?;
    if mcl_crash::logs::init(data, mcl_crash::logs::APP) {
        Ok(())
    } else {
        Err(std::io::Error::other("the log didn't start"))
    }
}

/// Where a run with no data folder logs: a new folder in the temporary folder, under a name no
/// other program can guess beforehand (`MisterCleaner-` and 16 random hex digits), made with the
/// access rule of the app's folders and held as the data folder is (`mcl_ipc::take_dir`).
fn fallback_dir() -> std::path::PathBuf {
    let token = mcl_ipc::random_token();
    std::env::temp_dir().join(format!("{}-{}", mcl_ipc::FOLDER, &token[..16]))
}

/// The folder this run's log went to because it couldn't go in the data folder ([`fallback_dir`]).
static LOG_ELSEWHERE: OnceLock<std::path::PathBuf> = OnceLock::new();

/// [`LOG_ELSEWHERE`], if the log had to: Mister Cleaner's own too, though it is in the temporary
/// folder (#48).
pub fn log_elsewhere() -> Option<std::path::PathBuf> {
    LOG_ELSEWHERE.get().cloned()
}

/// Removes the staging files that saves cut short (a crash, a power cut) left in the data folder
/// (#48), on a thread of its own: the window never waits for the disk.
fn sweep_left_behind() -> Option<JoinHandle<()>> {
    let data = mcl_ipc::data_dir()?;
    let spawned = std::thread::Builder::new()
        .name("mcl-sweep".into())
        .spawn(move || {
            #[cfg(windows)]
            crate::win32::quiet_thread_errors();
            match sweep(&data) {
                Ok(0) => {}
                Ok(n) => tracing::info!("staging files left by saves cut short, removed: {n}"),
                Err(e) => tracing::warn!("staging files left behind weren't looked for: {e}"),
            }
        });
    spawned
        .inspect_err(|e| {
            tracing::warn!("staging files left behind weren't looked for: no thread ({e})");
        })
        .ok()
}

/// The staging files left behind in `data` and its crash reports' folder, the two folders saves
/// are made in ([`mcl_ipc::private_write`], the settings), removed; and how many. A crash reports'
/// folder that is a link isn't entered.
fn sweep(data: &std::path::Path) -> std::io::Result<usize> {
    let crashes = mcl_crash::report::crashes_dir(data);
    let mut removed = mcl_ipc::sweep_left_behind(data)?;
    if std::fs::symlink_metadata(&crashes).is_ok_and(|m| m.is_dir()) {
        removed += mcl_ipc::sweep_left_behind(&crashes)?;
    }
    Ok(removed)
}

/// "Mister Cleaner 0.1.0 (64-bit) starting on Windows 11 Pro 64-bit (24H2, build 26100),
/// elevated, process 1234".
fn start_line() -> String {
    let bits = if cfg!(target_pointer_width = "64") {
        "64-bit"
    } else {
        "32-bit"
    };
    #[cfg(windows)]
    let (os, elevation) = (
        crate::win32::windows_version(),
        match crate::win32::is_elevated() {
            Some(true) => "elevated",
            Some(false) => "not elevated",
            None => "elevation unknown",
        },
    );
    // Mister Cleaner is Windows-only for now.
    #[cfg(not(windows))]
    let (os, elevation) = (std::env::consts::OS.to_string(), "elevation unknown");
    format!(
        "Mister Cleaner {} ({bits}) starting on {os}, {elevation}, process {}",
        mcl_version::Version::current().display(),
        std::process::id()
    )
}

/// The log of second launches, `<data>\logs\launch.log`: the running copy's own, `mcl.log`, is
/// written by it alone.
const LAUNCH_LOG: &str = "launch";

/// A second launch that gave up handing its command over (`why`): says so in the launch log,
/// where a person can find it (a windowed program has no console), with the start line. Nothing
/// when there is no data folder or its log can't be written.
pub fn launch_gave_up(why: &str) {
    let Some(data) = mcl_ipc::data_dir() else {
        return;
    };
    if mcl_ipc::private_dir(&mcl_crash::logs::dir(&data)).is_err()
        || !mcl_crash::logs::init(&data, LAUNCH_LOG)
    {
        return;
    }
    tracing::info!("{}", start_line());
    tracing::warn!("this launch ends without its command handed over: {why}");
    mcl_crash::logs::flush(LOG_AT_THE_END);
}

/// The end of the run: its last line, and every line on its way written (for at most
/// [`LOG_AT_THE_END`]). Nothing to do when no log started.
pub fn end() {
    tracing::info!("Mister Cleaner ends");
    mcl_crash::logs::flush(LOG_AT_THE_END);
}

/// What the log adds to the data folder's line when this run made it (`made`).
fn made_now(made: bool) -> &'static str {
    match made {
        true => {
            ", made now (there was none: a first start, or it was renamed or removed since the last run)"
        }
        false => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A start of the app up to its window, as a process of its own: the log and the data folder
    /// are once per process. `data` is its `MCL_DATA_DIR`, `temp` its temporary folder. Gives where
    /// its log went, as it said: [`IN_DATA`] or [`ELSEWHERE`], and the folder.
    #[cfg(windows)]
    fn start_child(data: &std::path::Path, temp: &std::path::Path) -> (String, String) {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "startup::tests::a_start", "--ignored"])
            .arg("--nocapture")
            .env("MCL_DATA_DIR", data)
            .env("TEMP", temp)
            .env("TMP", temp)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        assert!(out.status.success(), "{said}");
        let went = [IN_DATA, ELSEWHERE].into_iter().find_map(|place| {
            let (_, folder) = said.split_once(place)?;
            Some((place.to_owned(), folder.lines().next()?.to_owned()))
        });
        went.unwrap_or_else(|| panic!("it didn't say where its log went: {said}"))
    }

    const IN_DATA: &str = "the log is in the data folder: ";
    const ELSEWHERE: &str = "the log went elsewhere: ";

    /// [`start_child`]'s side: as `app()` begins, until the sweep is done. It says where the log
    /// went, and whoever started it says where it had to go.
    #[test]
    #[ignore = "the start's tests run it as a process of their own"]
    fn a_start() {
        harden();
        let Begun { data, log, sweep } = begin(None);
        if let Some(sweep) = sweep {
            sweep.join().unwrap();
        }
        match (log_elsewhere(), data) {
            (Some(log), _) => {
                let own = crate::own_places::own_places().unwrap();
                assert!(own.paths().contains(&log), "{own:?}");
                println!("{ELSEWHERE}{}", log.display());
            }
            (None, Some(data)) => println!("{IN_DATA}{}", data.display()),
            (None, None) => panic!("no data folder and no log"),
        }
        let log = log.expect("a log's file");
        let folder = log_elsewhere().or(mcl_ipc::data_dir()).unwrap();
        assert!(
            log.is_file() && log.starts_with(&folder),
            "{log:?} not in {folder:?}"
        );
        end();
    }

    /// The side of the tests below: a start as `app()` makes it, up to its window. It says what the
    /// window would show.
    #[test]
    #[ignore = "the tests below run it as a process of its own"]
    fn a_start_with_settings() {
        use crate::instance::{Claim, claim};
        #[cfg(windows)]
        match std::env::var_os(MADE_UP) {
            Some(start) => {
                made_up_folder_rules();
                harden_as(start == ELEVATED);
            }
            None => harden(),
        }
        #[cfg(not(windows))]
        harden();
        let start = std::time::Instant::now();
        let Claim::Runs(instance) = claim() else {
            panic!("another copy runs in a folder of this test's own");
        };
        let Begun { data, sweep, .. } = begin(instance.alone());
        #[cfg(windows)]
        if mcl_ipc::in_elevated_place() {
            println!("the person's options: {:?}", persons_settings());
        }
        let mut prefs = options(&instance);
        #[cfg(windows)]
        if let (Some(reports), Some(data)) = (std::env::var_os(REPORTS), &data) {
            let started = match reports == *"off" {
                true => Err("a made-up reason".to_owned()),
                false => Ok(()),
            };
            tell_crash_reports(&mut prefs.bar, data, &started, !instance.denied());
        }
        let _inbox = instance.serve();
        tell_cut_short();
        let (report, crashed) = within("the crash reports", || {
            crate::crash_report(&instance, data.as_deref())
        });
        tell_cut_short();
        println!("@@UP:{}", start.elapsed().as_millis());
        println!("@@THEME:{:?}", prefs.theme());
        println!("@@SECTION:{:?}", prefs.section(false).map(|(s, _)| s.id()));
        println!("@@REPORT:{} {crashed}", report.is_some());
        for notice in prefs.bar.waiting() {
            println!("@@BAR:{}", notice.text.trim_end());
        }
        prefs.finish();
        if let Some(sweep) = sweep {
            sweep.join().unwrap();
        }
        end();
    }

    /// Says which half of a test ran, in the log of a run that passes too: a test's `println!` is
    /// shown only when it fails.
    #[cfg(windows)]
    fn tell(what: &str) {
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), "note: {what}");
    }

    /// Set for [`a_start_with_settings`]: the folder's rules are [`made_up_folder_rules`].
    #[cfg(windows)]
    const MADE_UP: &str = "MCL_TEST_FOLDER_RULES";

    /// Set for [`a_start_with_settings`]: whether it makes crash reports, `on` or `off`. (None is started
    /// for real.)
    #[cfg(windows)]
    const REPORTS: &str = "MCL_TEST_CRASH_REPORTS";

    /// What such a start is taken for: `1` a normal one, or this, whoever runs the test.
    #[cfg(windows)]
    const ELEVATED: &str = "elevated";

    /// Rules for the data folder that don't look at who runs the test, in place of [`harden`]'s
    /// (the first set counts): any folder is taken, unless a file is in its place.
    #[cfg(windows)]
    fn made_up_folder_rules() {
        assert!(mcl_ipc::set_folder_hold(|dir| {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            Ok(dir.to_owned())
        }));
    }

    /// [`a_start_with_settings`] run with `env`, its temporary folder `temp`: what it said.
    #[cfg(windows)]
    fn start_with_settings(temp: &std::path::Path, env: &[(&str, &std::path::Path)]) -> String {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "startup::tests::a_start_with_settings"])
            .args(["--ignored", "--nocapture"])
            .env_remove("MCL_DATA_DIR")
            .env_remove("MCL_PROFILE_DIR")
            .envs(env.iter().copied())
            .env("TEMP", temp)
            .env("TMP", temp)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        assert!(out.status.success(), "{said}");
        said
    }

    /// A program that holds one of the start's files and never answers keeps no window waiting (#184),
    /// at a normal start or an elevated one.
    #[cfg(windows)]
    #[test]
    fn a_held_file_keeps_no_start_waiting() {
        let mut waited = Vec::new();
        for rules in ["1", ELEVATED] {
            // One that keeps no writing: the file is read, then replacing it waits.
            for held in ["ipc.json", r"crashes\offered.txt"] {
                if std::panic::catch_unwind(|| start_without(held, rules, 1 | 2, "on")).is_err() {
                    waited.push((rules, held, "replaced"));
                }
            }
            // Read when there are no crash reports, removed when there are.
            for reports in ["off", "on"] {
                let start = || start_without(CRASH_NOTE, rules, 1 | 2 | 4, reports);
                if std::panic::catch_unwind(start).is_err() {
                    waited.push((rules, CRASH_NOTE, reports));
                }
            }
            for held in [
                "instance.lock",
                "ipc.json",
                r"logs\mcl.log",
                NOTE,
                "settings.json",
                BACKUP,
                r"crashes\offered.txt",
                REPORT,
            ] {
                if std::panic::catch_unwind(|| start_without(held, rules, 1 | 2 | 4, "on")).is_err()
                {
                    waited.push((rules, held, "read"));
                }
            }
        }
        assert!(waited.is_empty(), "{waited:?}");
    }

    /// Read when the settings themselves are missing.
    #[cfg(windows)]
    const BACKUP: &str = "settings.json.bak";

    #[cfg(windows)]
    const REPORT: &str = r"crashes\2026-12-16_08-00-00-crash.txt";

    /// A start while a program holds the file `held` of the data folder: it goes on without that
    /// file, and leaves it as it was. Options that couldn't be read are not taken for none. `level`:
    /// what the program keeps ([`Oplock::on`](crate::win32::tests::Oplock::on)). `reports`: [`REPORTS`].
    #[cfg(windows)]
    fn start_without(held: &str, rules: &str, level: u32, reports: &str) {
        use crate::win32::tests::{ALL, Oplock, READING};
        let reports = std::path::Path::new(reports);
        let rules = std::path::Path::new(rules);
        let elevated = rules == std::path::Path::new(ELEVATED);
        let tmp = tempfile::tempdir().unwrap();
        let temp = tmp.path().join("temp");
        std::fs::create_dir(&temp).unwrap();
        let (var, data) = match elevated {
            true => ("MCL_PROFILE_DIR", tmp.path().join("Administrator")),
            false => ("MCL_DATA_DIR", tmp.path().to_owned()),
        };
        for (file, text) in [
            ("instance.lock", ""),
            ("ipc.json", "{}"),
            (r"logs\mcl.log", "earlier\r\n"),
            (NOTE, "a note"),
            (CRASH_NOTE, "an earlier notice"),
            (
                match held {
                    BACKUP => BACKUP,
                    _ => "settings.json",
                },
                SAVED,
            ),
            (r"crashes\offered.txt", "2026-12-15_08-00-00-crash.txt"),
            (REPORT, "Mister Cleaner crash report"),
        ] {
            let file = data.join(file);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, text).unwrap();
        }
        let file = data.join(held);
        let was = std::fs::read(&file).unwrap();
        let env = [(MADE_UP, rules), (REPORTS, reports), (var, tmp.path())];
        let oplock = Oplock::on(&file, READING, ALL, level);
        let said = oplock.held_while(held, || start_with_settings(&temp, &env));
        let what = format!("{held}, {}: {said}", rules.display());
        let up = said.split_once("@@UP:").unwrap().1.lines().next().unwrap();
        let up: u32 = up.parse().unwrap();
        assert!((4900..9000).contains(&up), "{up} ms: {what}");
        assert_eq!(std::fs::read(&file).unwrap(), was, "{what}");

        let used = !["instance.lock", "settings.json", BACKUP].contains(&held);
        assert_eq!(said.contains("@@THEME:Some(Dark)"), used, "{what}");
        assert_eq!(said.contains("@@BAR:a note"), held != NOTE, "{what}");
        // A report is offered once its list could be read; when the list can't be written then, it is
        // offered at the next start again.
        let list_read = held != r"crashes\offered.txt" || level & 4 == 0;
        let new = held != REPORT && list_read;
        assert_eq!(said.contains("@@REPORT:true true"), new, "{what}");
        assert_eq!(said.contains("@@REPORT:false false"), !new, "{what}");
        if held == "settings.json" || held == BACKUP {
            for word in [
                "couldn't be read",
                "another program may have the file open",
                "aren't kept",
            ] {
                assert!(said.contains(word), "{word}: {what}");
            }
        }
        // Said in the log, where there is one.
        let log = data.join(r"logs\mcl.log");
        if held != r"logs\mcl.log" {
            let log = std::fs::read_to_string(log).unwrap();
            assert!(
                log.contains("took too long (another program may hold it"),
                "{log}"
            );
        }
    }

    const SAVED: &str = r#"{ "version": 1, "theme": "dark", "last_section": "registry", "check_updates_at_start": false }"#;
    const NOTED: &str = "@@BAR:Mister Cleaner runs as administrator. It then keeps";

    /// Every file under `dir`, and what is in it.
    #[cfg(windows)]
    fn all(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
        let mut all = Vec::new();
        for e in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
            match e.is_dir() {
                true => all.extend(self::all(&e)),
                false => all.push((e.clone(), std::fs::read(&e).unwrap())),
            }
        }
        all.sort();
        all
    }

    /// Starts as administrator beside a person's own copy: their options are used, changed ones too,
    /// nothing of theirs is touched, and the note is shown until it is closed. With made-up rules
    /// for the folder, so that this runs without an administrator's rights too.
    #[cfg(windows)]
    #[test]
    fn a_start_as_administrator_uses_the_persons_options_and_touches_nothing_of_theirs() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("profile");
        let roaming = profile.join(r"AppData\Roaming");
        let theirs = roaming.join(mcl_ipc::FOLDER);
        let own = profile.join("Administrator");
        std::fs::create_dir_all(&theirs).unwrap();
        let start = || {
            let env = [
                ("MCL_PROFILE_DIR", &*profile),
                (MADE_UP, std::path::Path::new(ELEVATED)),
            ];
            let before = all(&roaming);
            let said = start_with_settings(tmp.path(), &env);
            assert_eq!(all(&roaming), before, "{said}");
            said
        };
        let said = start();
        assert!(said.contains("@@THEME:None"), "none saved yet: {said}");
        assert!(said.contains(NOTED), "{said}");
        std::fs::write(theirs.join("settings.json"), SAVED).unwrap();
        let said = start();
        assert!(said.contains("@@THEME:Some(Dark)"), "{said}");
        assert!(said.contains(r#"@@SECTION:Some("registry")"#), "{said}");
        assert!(said.contains(NOTED), "until it is closed: {said}");
        std::fs::write(theirs.join("settings.json"), SAVED.replace("dark", "light")).unwrap();
        remove_note(&own);
        let said = start();
        assert!(said.contains("@@THEME:Some(Light)"), "{said}");
        assert!(!said.contains("@@BAR:"), "{said}");
        assert!(own.join(r"logs\mcl.log").is_file());
        assert!(!own.join("settings.json").exists(), "nothing picked here");
    }

    /// Normal, as administrator, normal again (#177): the person's options are in use each time, and
    /// their folder is still theirs to write in, with nothing to tell them. (The real rules:
    /// [`an_elevated_start_uses_the_options_of_a_normal_one`].)
    #[cfg(windows)]
    #[test]
    fn a_normal_start_after_one_as_administrator_is_as_before() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("profile");
        let theirs = profile.join(r"AppData\Roaming").join(mcl_ipc::FOLDER);
        std::fs::create_dir_all(theirs.parent().unwrap()).unwrap();
        let start = |rules: &str| {
            let env = [
                ("MCL_PROFILE_DIR", &*profile),
                (MADE_UP, std::path::Path::new(rules)),
            ];
            start_with_settings(tmp.path(), &env)
        };
        let said = start("1");
        assert!(said.contains("@@THEME:None"), "{said}");
        std::fs::write(theirs.join("settings.json"), SAVED).unwrap();
        for rules in ["1", ELEVATED, "1"] {
            let said = start(rules);
            assert!(said.contains("@@THEME:Some(Dark)"), "{rules}: {said}");
            assert!(said.contains(r#"@@SECTION:Some("registry")"#), "{said}");
            assert_eq!(said.contains("@@BAR:"), rules == ELEVATED, "{said}");
            let left = std::fs::read_to_string(theirs.join("settings.json"));
            assert_eq!(left.unwrap(), SAVED);
        }
        let folders = std::fs::read_dir(theirs.parent().unwrap()).unwrap();
        assert_eq!(folders.count(), 1, "none set aside or made beside it");
    }

    /// A start as administrator that can't have its place: no other is used, not the person's
    /// folder nor the temporary one, their options are (there is no log then: nothing may hang on a
    /// log line being written), and the bar says it.
    #[cfg(windows)]
    #[test]
    fn a_start_as_administrator_without_its_place_uses_no_other() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("profile");
        let theirs = profile.join(r"AppData\Roaming").join(mcl_ipc::FOLDER);
        std::fs::create_dir_all(&theirs).unwrap();
        std::fs::write(theirs.join("settings.json"), SAVED).unwrap();
        std::fs::write(profile.join("Administrator"), "in its place").unwrap();
        let before = all(tmp.path());
        let env = [
            ("MCL_PROFILE_DIR", &*profile),
            (MADE_UP, std::path::Path::new(ELEVATED)),
        ];
        let said = start_with_settings(tmp.path(), &env);
        assert!(said.contains("@@THEME:Some(Dark)"), "{said}");
        assert!(said.contains("can't have the folder"), "{said}");
        assert_eq!(said.matches("@@BAR:").count(), 1, "{said}");
        assert_eq!(all(tmp.path()), before);
    }

    /// A start in a folder it may only read: the
    /// options saved there are used and the bar says how to keep changes; the note and
    /// the crash report wait for a copy that can close them for good. Nothing in it changes.
    #[cfg(windows)]
    #[test]
    fn a_start_in_a_folder_it_may_only_read_uses_the_options_and_leaves_the_rest() {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let icacls = |dir: &std::path::Path, args: &[&str]| {
            let done = std::process::Command::new("icacls")
                .arg(dir)
                .args(args)
                .creation_flags(CREATE_NO_WINDOW)
                .output()
                .unwrap();
            assert!(done.status.success(), "{done:?}");
        };
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let crashes = mcl_crash::report::crashes_dir(&data);
        std::fs::create_dir_all(&crashes).unwrap();
        std::fs::write(data.join("settings.json"), SAVED).unwrap();
        std::fs::write(data.join(NOTE), &NOTED[6..]).unwrap();
        let report = "2026-12-17_09-41-07-panic.txt";
        std::fs::write(crashes.join(report), "Description: x\n").unwrap();
        // No file and no folder may be added (Everyone, S-1-1-0): an administrator's copy neither.
        icacls(&data, &["/deny", "*S-1-1-0:(WD,AD)"]);
        let kept = std::fs::write(data.join("x"), b"").is_err();
        // Windows makes a folder with backup intent, and a file without: a process with the right
        // to restore turned on (a build server's shell, not a start from the desktop) may add one
        // where the rule lets nobody.
        let folders = std::fs::create_dir(data.join("x")).is_ok();
        if folders {
            std::fs::remove_dir(data.join("x")).unwrap();
        }
        let said = start_with_settings(
            tmp.path(),
            &[
                ("MCL_DATA_DIR", &data),
                (MADE_UP, std::path::Path::new("1")),
            ],
        );
        icacls(&data, &["/remove:d", "*S-1-1-0"]);
        assert!(kept, "the folder takes no file");

        assert!(said.contains("@@THEME:Some(Dark)"), "{said}");
        assert!(said.contains(r#"@@SECTION:Some("registry")"#), "{said}");
        assert!(said.contains("may only read its folder"), "{said}");
        assert_eq!(said.matches("@@BAR:").count(), 1, "{said}");
        assert!(!said.contains(NOTED), "{said}");
        assert!(said.contains("@@REPORT:false true"), "one waits: {said}");
        let names = |dir: &std::path::Path| {
            let entries = std::fs::read_dir(dir).unwrap();
            let mut names: Vec<_> = entries.map(|e| e.unwrap().file_name()).collect();
            names.sort();
            names
        };
        // Asked of Windows, not assumed: where the rule keeps folders out too, nothing is added; where
        // it doesn't, the log goes in its folder there, as at any start, and nothing else.
        let kept_as_it_was = ["crashes", "note.txt", "settings.json"];
        let with_the_log = ["crashes", "logs", "note.txt", "settings.json"];
        tell(match folders {
            true => "a read-only folder: NOT CHECKED here, this process may add folders to it",
            false => "a read-only folder: checked, nothing can be added and nothing was",
        });
        match folders {
            true => assert_eq!(names(&data), with_the_log),
            false => assert_eq!(names(&data), kept_as_it_was),
        }
        assert_eq!(names(&crashes), [report]);
        let left = std::fs::read_to_string(data.join("settings.json")).unwrap();
        assert_eq!(left, SAVED);
    }

    /// The same with the real rules (#177): a data folder a normal start made, then two more starts.
    /// An elevated run (CI's) has its own place, which the account's programs can't open, and leaves
    /// theirs as it is; one that isn't uses theirs. Either way the options are the person's.
    #[cfg(windows)]
    #[test]
    fn an_elevated_start_uses_the_options_of_a_normal_one() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("profile");
        let roaming = profile.join(r"AppData\Roaming");
        let data = roaming.join(mcl_ipc::FOLDER);
        std::fs::create_dir_all(&roaming).unwrap();
        crate::win32::as_unelevated(|| {
            std::fs::create_dir(&data).unwrap();
            std::fs::write(data.join("settings.json"), SAVED).unwrap();
        });
        let elevated = crate::win32::is_elevated() == Some(true);
        tell(match elevated {
            true => "a real start as administrator ran, in a place of its own",
            false => "no real start as administrator ran: not elevated, the folder used as it is",
        });
        let own = profile.join("Administrator");
        for start in 1..=2 {
            let said = start_with_settings(tmp.path(), &[("MCL_PROFILE_DIR", &profile)]);
            assert!(said.contains("@@THEME:Some(Dark)"), "start {start}: {said}");
            assert!(said.contains(r#"@@SECTION:Some("registry")"#), "{said}");
            assert_eq!(said.contains(NOTED), elevated, "{said}");
            assert_eq!(own.is_dir(), elevated);
            let left = std::fs::read_to_string(data.join("settings.json"));
            assert_eq!(left.unwrap(), SAVED, "theirs is as it was");
            assert_eq!(std::fs::read_dir(&roaming).unwrap().count(), 1);
            if elevated {
                assert_eq!(std::fs::read_dir(&data).unwrap().count(), 1);
                // A normal start goes on as before: its folder is the account's to write in, not
                // one of the Administrators' in its place.
                crate::win32::as_unelevated(|| {
                    std::fs::write(data.join("settings.json"), SAVED).expect("theirs to save in");
                    std::fs::write(data.join("instance.lock"), "").expect("theirs to lock");
                    std::fs::remove_file(data.join("instance.lock")).unwrap();
                });
                let log = own.join(r"logs\mcl.log");
                assert!(log.is_file());
                crate::win32::as_unelevated(|| {
                    assert!(std::fs::read_dir(&own).is_err() && std::fs::read(&log).is_err());
                });
            }
        }
    }

    /// Whether both are the same folder, however each is written.
    #[cfg(windows)]
    fn same(a: &str, b: &std::path::Path) -> bool {
        std::fs::canonicalize(a).unwrap() == std::fs::canonicalize(b).unwrap()
    }

    /// The data folder is made by a first start, as the app's own is: an elevated copy (CI's
    /// runner) refuses one that another program made, and then there is nothing of it to sweep.
    #[cfg(windows)]
    #[test]
    fn a_start_sweeps_what_a_cut_off_save_left() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let (place, folder) = start_child(&data, tmp.path());
        assert_eq!(place, IN_DATA, "{folder}");
        assert!(same(&folder, &data), "{folder}");

        let old = data.join(".settings.json.4711-0.craft_tmp");
        let fresh = data.join(".settings.json.4711-1.craft_tmp");
        std::fs::write(&fresh, b"x").unwrap();
        std::fs::write(&old, b"x").unwrap();
        let file = std::fs::File::options().write(true).open(&old).unwrap();
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(7200))
            .unwrap();
        drop(file);
        let (place, folder) = start_child(&data, tmp.path());
        assert_eq!(place, IN_DATA, "{folder}");
        assert!(same(&folder, &data), "{folder}");
        assert!(!old.exists());
        assert!(fresh.exists());
        let log = std::fs::read_to_string(data.join(r"logs\mcl.log")).unwrap();
        assert!(
            log.contains("staging files left by saves cut short, removed: 1"),
            "{log}"
        );
    }

    /// A log that couldn't go in the data folder: the folder it went to is Mister Cleaner's own,
    /// though it is in the temporary folder.
    #[cfg(windows)]
    #[test]
    fn a_log_that_went_elsewhere_is_protected_too() {
        let tmp = tempfile::tempdir().unwrap();
        // A data folder no run can have: a file is in its place.
        let data = tmp.path().join("data");
        std::fs::write(&data, b"x").unwrap();
        let (place, folder) = start_child(&data, tmp.path());
        assert_eq!(place, ELSEWHERE, "{folder}");
        let folder = std::path::Path::new(&folder);
        assert!(same(
            &folder.parent().unwrap().to_string_lossy(),
            tmp.path()
        ));
        assert!(folder.join(r"logs\mcl.log").is_file());
    }

    /// What a cut-off save left is removed after an hour; everything else stays: a save that may
    /// be running, a date ahead of the clock, names that aren't a staging file's, folders, and
    /// whatever a link leads to.
    #[test]
    fn only_staging_files_older_than_an_hour_are_swept() {
        use std::time::SystemTime;
        let tmp = tempfile::tempdir().unwrap();
        let (data, outside) = (tmp.path().join("data"), tmp.path().join("outside"));
        for d in [&data, &outside, &data.join("crashes"), &data.join("logs")] {
            std::fs::create_dir(d).unwrap();
        }
        let now = SystemTime::now();
        let min = |n: u64| Duration::from_secs(n * 60);
        let file = |dir: &std::path::Path, name: &str, at: SystemTime| {
            let p = dir.join(name);
            std::fs::write(&p, b"x").unwrap();
            let f = std::fs::File::options().write(true).open(&p).unwrap();
            f.set_modified(at).unwrap();
            p
        };
        let old = now - min(61);
        let gone = [
            // The very name a save of ours gives.
            file(&data, &mcl_ipc::staging_name("ipc.json"), old),
            file(&data, ".settings.json.4711-0.craft_tmp", old),
            file(&data.join("crashes"), ".offered.txt.4711-3.craft_tmp", old),
        ];
        let mut stay = vec![
            file(&data, ".settings.json.4711-1.craft_tmp", now - min(58)),
            file(&data, ".settings.json.4711-2.craft_tmp", now + min(600)),
            file(&data, "settings.json", old),
            file(&data, "settings.json.bak", old),
            file(&data, "notes.craft_tmp", old),
            file(&data, ".settings.json.craft_tmp", old),
            file(&data.join("logs"), ".mcl.log.4711-0.craft_tmp", old),
            file(&outside, ".settings.json.4711-0.craft_tmp", old),
        ];
        let folder = data.join(".folder.4711-0.craft_tmp");
        std::fs::create_dir(&folder).unwrap();
        stay.push(folder);
        assert_eq!(sweep(&data).unwrap(), gone.len());
        for p in &gone {
            assert!(!p.exists(), "{}", p.display());
        }
        for p in &stay {
            assert!(p.exists(), "{}", p.display());
        }
    }

    /// A crash reports' folder that is a junction isn't entered.
    #[cfg(windows)]
    #[test]
    fn the_sweep_follows_no_link() {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let tmp = tempfile::tempdir().unwrap();
        let (data, outside) = (tmp.path().join("data"), tmp.path().join("outside"));
        std::fs::create_dir(&data).unwrap();
        std::fs::create_dir(&outside).unwrap();
        let there = outside.join(".a.4711-0.craft_tmp");
        std::fs::write(&there, b"x").unwrap();
        let f = std::fs::File::options().write(true).open(&there).unwrap();
        f.set_modified(std::time::SystemTime::now() - Duration::from_secs(7200))
            .unwrap();
        for link in [data.join("crashes"), data.join(".b.4711-0.craft_tmp")] {
            let made = std::process::Command::new("cmd")
                .creation_flags(CREATE_NO_WINDOW)
                .raw_arg(format!(
                    "/C mklink /J \"{}\" \"{}\"",
                    link.display(),
                    outside.display()
                ))
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        }
        assert_eq!(sweep(&data).unwrap(), 0);
        assert!(there.exists());
        assert!(data.join(".b.4711-0.craft_tmp").exists());
    }

    /// The note says where the folder is and whose options are used; a portable copy's that it isn't
    /// beside it; and which folder was left. Closed, it is gone.
    #[cfg(windows)]
    #[test]
    fn the_note_of_a_first_start_as_administrator() {
        let tmp = tempfile::tempdir().unwrap();
        let old = std::path::Path::new(r"C:\x\old");
        let beside = "not beside this portable copy";
        for (left, portable) in [(None, false), (None, true), (Some(old), false)] {
            let text = note_text(tmp.path(), left, portable);
            assert!(text.contains(&tmp.path().display().to_string()), "{text}");
            // What is followed, by name, and whose: the account's it runs as, which isn't the
            // person's at the screen when another account's password started it.
            let used =
                "The theme, language and last section of this account's normal copy are used";
            assert!(text.contains(used), "{text}");
            let not_used = "The ticks set there on Custom Clean are not.";
            assert!(text.contains(not_used), "{text}");
            assert!(!text.to_lowercase().contains("your own"), "{text}");
            assert_eq!(text.contains(beside), portable, "{text}");
            assert_eq!(text.contains(r"C:\x\old"), left.is_some(), "{text}");
            leave_note(tmp.path(), &text).unwrap();
            assert_eq!(note_in(tmp.path()).unwrap(), text);
        }
        remove_note(tmp.path());
        assert_eq!(note_in(tmp.path()), None);
    }

    /// The bar says that crash reports are kept only in a run that makes them. In one that doesn't,
    /// it says so and why, until it is closed; then again only for another reason, or once they
    /// were on in between.
    #[cfg(windows)]
    #[test]
    fn the_bar_promises_crash_reports_only_in_a_run_that_makes_them() {
        use crate::notice::{About, Bar, Notice};
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        let start = |started: &Result<(), String>, closable: bool| {
            let mut bar = Bar::default();
            bar.put(Notice {
                about: About::DataFolder,
                text: note_text(data, None, true),
                hint: None,
                act: None,
            });
            tell_crash_reports(&mut bar, data, started, closable);
            let text = |about| bar.close(about);
            [About::DataFolder, About::CrashReports].map(text)
        };
        let on = Ok(());
        let off = Err("the first reason: do this".to_owned());
        let other = Err("another reason".to_owned());
        let promised = "keeps its options, log and crash reports in a folder";

        let [folder, told] = start(&on, true);
        assert!(folder.unwrap().contains(promised));
        assert_eq!(told, None);

        let [folder, told] = start(&off, true);
        let folder = folder.unwrap();
        assert!(!folder.contains("crash reports"), "{folder}");
        assert!(
            folder.contains("keeps its options and log in a folder"),
            "{folder}"
        );
        let told = told.expect("says that they are off");
        assert!(told.contains("Crash reports are off"), "{told}");
        assert!(told.contains("the first reason: do this"), "{told}");
        assert_eq!(start(&off, true)[1].as_ref(), Some(&told), "until closed");

        keep_crash_note(data, &told);
        assert_eq!(start(&off, true)[1], None, "closed, the same reason");
        let told = start(&other, true)[1].clone().expect("another reason");
        assert!(told.contains("another reason"), "{told}");
        keep_crash_note(data, &told);
        assert_eq!(start(&on, true)[1], None);
        assert!(start(&other, true)[1].is_some(), "they were on in between");
        assert_eq!(
            start(&other, false)[1],
            None,
            "where closing it couldn't be kept"
        );
    }
}
