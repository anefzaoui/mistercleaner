//! The app's start and end around its window (#41): the folders it makes get their own access
//! rule, the log starts once this copy is the running one, and its last lines are written at the
//! end. The data folder itself is mcl-ipc's (`data_dir`: never through a link an administrator
//! doesn't keep, and held for the run, #13).

use std::sync::OnceLock;
use std::thread::JoinHandle;
use std::time::Duration;

use crate::prefs::{Carried, Prefs};

/// How long the end waits for the log's last lines (a disk that holds them longer loses them).
pub const LOG_AT_THE_END: Duration = Duration::from_secs(2);

/// First of all, this program is held for the run (`win32::own`, #124). Then, before anything asks
/// for the data folder: every folder mcl-ipc makes from now on (the data
/// folder, a portable copy's `data` folder, the log's folder) gets the access rule of
/// `win32::make_private_dir` (the Administrators and the system; this account, to read only when
/// elevated); a link on the way is passed when an administrator made it and keeps it
/// (`win32::link_kept_by_admin`: a profile moved to another disk); and the data folder is held
/// for the run once taken (`win32::hold_dir`: it can't be moved away and replaced, and an
/// elevated copy takes only a folder the user's unelevated programs neither made nor can change).
/// An elevated copy sets aside a profile's folder refused only for that
/// (`win32::set_aside_dir`), and makes the place new. The profile's places are fixed places in the
/// profile folder the machine's list of profiles gives (`win32::profile_dir`), not the account's
/// known folders, which its unelevated programs can point anywhere (#83).
pub fn harden() {
    #[cfg(windows)]
    {
        crate::win32::own::settle();
        mcl_ipc::set_profile_folder(crate::win32::profile_dir);
        mcl_ipc::set_folder_maker(crate::win32::make_private_dir);
        mcl_ipc::trust::set_link_check(crate::win32::link_kept_by_admin);
        mcl_ipc::set_folder_hold(crate::win32::hold_dir);
        if crate::win32::is_elevated() == Some(true) {
            mcl_ipc::set_folder_set_aside(crate::win32::set_aside_dir);
        }
    }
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
/// the data folder, and a folder set aside;
/// where it is (the home folder shows as `~`, by its real path too) and whether it was made now;
/// why this copy runs without single instance (`alone`), if it does.
///
/// With no data folder, or none the log can go in, this run's log goes to a folder of its own in
/// the temporary folder ([`fallback_dir`]), and its first lines say why: a windowed program has no
/// console to say it on. With no log at all, the app runs on without one.
///
/// The log's file, for a message that names it; None when there is no log.
fn begin_log(alone: Option<&str>) -> Option<std::path::PathBuf> {
    let data = mcl_ipc::data_dir();
    let started = match &data {
        Some(data) => {
            start_in(data).map_err(|e| format!("the log can't go in {} ({e})", data.display()))
        }
        None => Err("no data folder".to_owned()),
    };
    let without = match started {
        Ok(()) => None,
        Err(why) => {
            let fallback = fallback_dir();
            let started = mcl_ipc::take_dir(&fallback)
                .and_then(|held| start_in(&held).map(|()| held).map_err(|e| e.to_string()));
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
    let set_aside = mcl_ipc::data_dir_set_aside();
    for s in &set_aside {
        tracing::warn!(
            "data folder: {} set aside as {}: it wasn't Mister Cleaner's own (made, or open to \
             change, by a program that wasn't elevated); a new one is made in its place",
            s.was.display(),
            s.now.display()
        );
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
    } else {
        "this copy's"
    };
    let made = made_now(mcl_ipc::data_dir_made(), &data, &set_aside);
    tracing::info!("data folder ({kind}): {}{made}", data.display());
    log
}

/// The app's log in the data folder `data`.
fn log_file(data: &std::path::Path) -> std::path::PathBuf {
    mcl_crash::logs::dir(data).join(format!("{}.log", mcl_crash::logs::APP))
}

/// The options this start begins with: the saved ones ([`Prefs::open`]), or those of a folder set
/// aside ([`carry_over`]), and the note a set-aside left, in the bar.
pub fn options(instance: &crate::instance::Instance) -> Prefs {
    let mut prefs = Prefs::open(instance);
    carry_over(&mut prefs);
    // Not where it couldn't be closed for good: a copy that may write in the folder shows it.
    if let Some(text) = note_to_show().filter(|_| !instance.denied()) {
        prefs.bar.put(crate::notice::Notice {
            about: crate::notice::About::DataFolder,
            text,
            hint: None,
            act: None,
        });
    }
    prefs
}

/// The settings of the folders this start set aside, what does no harm of them taken over by
/// `prefs` (#177); and the note that says so, left in the new data folder for the window.
fn carry_over(prefs: &mut Prefs) {
    let set_aside = mcl_ipc::data_dir_set_aside();
    let (false, Some(data)) = (set_aside.is_empty(), mcl_ipc::data_dir()) else {
        return;
    };
    let note: String = set_aside
        .iter()
        .map(|s| {
            let carried = prefs.carry_over(&s.settings);
            tracing::info!("settings of {}: {carried:?}", s.now.display());
            set_aside_note(s, &carried)
        })
        .collect();
    if let Err(e) = leave_note(&data, &note) {
        tracing::warn!("the note for the window can't be written ({e})");
    }
}

/// The note a set-aside leaves in the new data folder for the window to show (#73), as text.
const NOTE: &str = "set-aside.txt";

/// What the person is told when a profile's folder was set aside: why, what became of its settings
/// (`carried`), where it is now, and that nothing else of it is used.
fn set_aside_note(s: &mcl_ipc::SetAside, carried: &Carried) -> String {
    let mut settings = String::new();
    match carried {
        Carried::None => {}
        Carried::Kept => settings = " The options already in the new one are in use.".to_owned(),
        Carried::Left(why) => {
            settings = format!(
                " Your options couldn't be carried over ({why}), so they are back to their defaults."
            );
        }
        Carried::Over {
            what,
            updates_on,
            others,
        } => {
            if let Some((last, first)) = what.split_last() {
                let (list, were) = match first {
                    [] => (last.to_string(), "was"),
                    _ => (format!("{} and {last}", first.join(", ")), "were"),
                };
                settings = format!(" Your {list} {were} carried over.");
            }
            if *updates_on {
                settings.push_str(" Checking for updates is on again.");
            }
            if *others {
                settings.push_str(" Your other options are back to their defaults.");
            }
        }
    }
    format!(
        "Programs without administrator rights could change Mister Cleaner's folder {}, so a new one \
         took its place.{settings} The old folder is now {}, and nothing else in it is used: remove \
         it once you no longer need it.\r\n",
        s.was.display(),
        s.now.display()
    )
}

/// `note` left in the data folder `data` ([`NOTE`]), for the window to show.
fn leave_note(data: &std::path::Path, note: &str) -> std::io::Result<()> {
    mcl_ipc::private_write(&data.join(NOTE), note.as_bytes())
}

/// The note a set-aside left in the data folder for the window, if one waits: shown in the bar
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

/// What the log adds to the data folder's line when this run made it (`made`): why there was
/// none before, the old one set aside when it stood at `data` (the folder as it was taken: its
/// final path, while the place may be written another way). Nothing when it was there.
fn made_now(made: bool, data: &std::path::Path, set_aside: &[mcl_ipc::SetAside]) -> &'static str {
    let real = |p: &std::path::Path| std::fs::canonicalize(p).ok();
    let here =
        |was: &std::path::Path| was == data || real(was).is_some_and(|w| Some(w) == real(data));
    if !made {
        ""
    } else if set_aside.iter().any(|s| here(&s.was)) {
        ", made new now: the old one was set aside (see above)"
    } else {
        ", made now (there was none: a first start, or it was renamed or removed since the last run)"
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
                let own = crate::cleaning::account::own_folders().unwrap();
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
        if std::env::var_os(MADE_UP).is_some() {
            made_up_folder_rules();
        }
        harden();
        let Claim::Runs(instance) = claim() else {
            panic!("another copy runs in a folder of this test's own");
        };
        let Begun { data, sweep, .. } = begin(instance.alone());
        let mut prefs = options(&instance);
        let (report, crashed) = crate::crash_report(&instance, data.as_deref());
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
    /// A folder with this file in it is refused by them, and set aside.
    #[cfg(windows)]
    const THEIRS: &str = "made-by-another-program";

    /// Rules for the data folder that don't look at who runs the test, in place of [`harden`]'s
    /// (the first set counts): one with [`THEIRS`] in it is refused and set aside, as an elevated
    /// copy does with a folder other programs could change; any other is taken.
    #[cfg(windows)]
    fn made_up_folder_rules() {
        assert!(mcl_ipc::set_folder_hold(|dir| {
            if dir.join(THEIRS).exists() {
                return Err("another program made it".to_owned().into());
            }
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            Ok(dir.to_owned())
        }));
        assert!(mcl_ipc::set_folder_set_aside(|dir| {
            let now = dir.with_extension("refused-1");
            std::fs::rename(dir, &now).map_err(|e| e.to_string())?;
            let old = std::fs::read(now.join("settings.json")).map_err(|e| e.to_string())?;
            let settings = mcl_ipc::OldFile::Read(old.into());
            Ok(mcl_ipc::Aside { now, settings })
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

    const SAVED: &str = r#"{ "version": 1, "theme": "dark", "last_section": "registry", "check_updates_at_start": false }"#;
    const SET_ASIDE: &str = "@@BAR:Programs without administrator rights";

    /// The start takes the options over from the folder it sets aside, and says so. With made-up
    /// rules for the folder, so that this runs without an administrator's rights too.
    #[cfg(windows)]
    #[test]
    fn a_start_carries_the_options_over_from_a_folder_it_sets_aside() {
        let tmp = tempfile::tempdir().unwrap();
        let profile = tmp.path().join("profile");
        let data = profile.join(r"AppData\Roaming").join(mcl_ipc::FOLDER);
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("settings.json"), SAVED).unwrap();
        std::fs::write(data.join(THEIRS), b"").unwrap();
        let rules = std::path::Path::new("1");
        for start in 1..=2 {
            let said = start_with_settings(
                tmp.path(),
                &[("MCL_PROFILE_DIR", &profile), (MADE_UP, rules)],
            );
            assert!(said.contains("@@THEME:Some(Dark)"), "start {start}: {said}");
            assert!(said.contains(r#"@@SECTION:Some("registry")"#), "{said}");
            assert!(said.contains(SET_ASIDE), "until it is closed: {said}");
            assert!(said.contains("were carried over"), "{said}");
        }
    }

    /// A start in a folder it may only read, as an elevated copy leaves it to the others: the
    /// options saved there are used and the bar says how to keep changes; the set-aside note and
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
        std::fs::write(data.join(NOTE), "Programs without administrator rights").unwrap();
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

        let elevated = crate::win32::is_elevated() == Some(true);
        tell(match elevated {
            true => "a read-only folder: elevated, the options' part not checked",
            false => "a read-only folder: not elevated, all of it checked",
        });
        if elevated {
            // Not this copy's case: an administrator's copy that can't write has another reason.
            assert!(
                said.contains("@@BAR:Mister Cleaner can't use its data"),
                "{said}"
            );
        } else {
            assert!(said.contains("@@THEME:Some(Dark)"), "{said}");
            assert!(said.contains(r#"@@SECTION:Some("registry")"#), "{said}");
            let developers = cfg!(any(debug_assertions, feature = "dev"));
            assert_eq!(said.contains("with MCL_DATA_DIR"), developers, "{said}");
            assert_eq!(said.contains("Run as administrator"), !developers, "{said}");
        }
        assert_eq!(said.matches("@@BAR:").count(), 1, "{said}");
        assert!(!said.contains(SET_ASIDE), "{said}");
        assert!(said.contains("@@REPORT:false true"), "one waits: {said}");
        let names = |dir: &std::path::Path| {
            let entries = std::fs::read_dir(dir).unwrap();
            let mut names: Vec<_> = entries.map(|e| e.unwrap().file_name()).collect();
            names.sort();
            names
        };
        // Asked of Windows, not assumed: where the rule keeps folders out too, nothing is added; where
        // it doesn't, the log goes in its folder there, as at any start, and nothing else.
        let kept_as_it_was = ["crashes", "set-aside.txt", "settings.json"];
        let with_the_log = ["crashes", "logs", "set-aside.txt", "settings.json"];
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

    /// The whole way (#177), in a made-up profile: a data folder a normal start made, then two more
    /// starts. An elevated run (CI's) sets it aside once and carries the options over; one that
    /// isn't uses the folder as it is. Either way the options are the person's, at both starts.
    #[cfg(windows)]
    #[test]
    fn an_elevated_start_keeps_the_options_of_a_normal_one() {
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
            true => "a real set-aside ran: elevated, the options carried over",
            false => "no real set-aside ran: not elevated, the folder used as it is",
        });
        let aside = roaming.join(format!("{}.refused-1", mcl_ipc::FOLDER));
        for start in 1..=2 {
            let said = start_with_settings(tmp.path(), &[("MCL_PROFILE_DIR", &profile)]);
            assert!(said.contains("@@THEME:Some(Dark)"), "start {start}: {said}");
            assert!(said.contains(r#"@@SECTION:Some("registry")"#), "{said}");
            assert_eq!(said.contains(SET_ASIDE), elevated, "{said}");
            let updates = "Checking for updates is on again";
            assert_eq!(said.contains(updates), elevated, "{said}");
            assert_eq!(aside.is_dir(), elevated);
            let left = std::fs::read_to_string(match elevated {
                true => aside.join("settings.json"),
                false => data.join("settings.json"),
            });
            assert_eq!(left.unwrap(), SAVED, "the old file is as it was");
            let folders = std::fs::read_dir(&roaming).unwrap().count();
            assert_eq!(folders, if elevated { 2 } else { 1 });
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

    /// A set-aside leaves the window a note in the new data folder: where the old folder is now,
    /// and what became of its settings; none waits when nothing was set aside.
    #[test]
    fn a_set_aside_leaves_a_note_for_the_window() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(note_in(tmp.path()), None);
        let was = tmp.path().join("MisterCleaner");
        let now = tmp.path().join("MisterCleaner.refused-1");
        let set_aside = mcl_ipc::SetAside {
            was: was.clone(),
            now: now.clone(),
            settings: mcl_ipc::OldFile::None,
        };
        let over = |what: &[&'static str], updates_on, others| Carried::Over {
            what: what.to_vec(),
            updates_on,
            others,
        };
        let updates = "Checking for updates is on again.";
        let others = "other options are back to their defaults";
        for (carried, says, never) in [
            (
                over(&["theme", "language", "last section"], true, true),
                &[
                    "Your theme, language and last section were carried over.",
                    updates,
                    others,
                ][..],
                &[][..],
            ),
            (
                over(&["theme", "last section"], false, false),
                &["Your theme and last section were carried over."],
                &[updates, others],
            ),
            (
                over(&["theme"], false, false),
                &["Your theme was carried over."],
                &[updates, others],
            ),
            (
                over(&[], true, false),
                &[updates],
                &["carried over", others],
            ),
            (
                over(&[], false, true),
                &[others],
                &["carried over", updates],
            ),
            (
                Carried::Left("the file is damaged".into()),
                &["couldn't be carried over (the file is damaged)", "defaults"],
                &[updates],
            ),
            (
                Carried::Kept,
                &["The options already in the new one are in use."],
                &["carried over", "defaults", updates],
            ),
            (Carried::None, &[], &["carried over", "defaults", updates]),
        ] {
            leave_note(tmp.path(), &set_aside_note(&set_aside, &carried)).unwrap();
            let note = note_in(tmp.path()).unwrap();
            let paths = [&was, &now].map(|p| p.display().to_string());
            let used = ["nothing else in it is used".to_owned()];
            let says = says.iter().map(|s| s.to_string());
            for s in says.chain(paths).chain(used) {
                assert!(note.contains(&s), "{s}: {note}");
            }
            for s in never {
                assert!(!note.contains(s), "{s}: {note}");
            }
        }
        // Closed in the window: not shown at the next start.
        remove_note(tmp.path());
        assert_eq!(note_in(tmp.path()), None);
    }

    /// A data folder made in place of one set aside says so, not that there was none; one made
    /// with nothing set aside (or set aside elsewhere) says there was none; one found says nothing.
    #[test]
    fn a_folder_made_after_a_set_aside_says_why() {
        let data = std::path::Path::new(r"E:\x\MisterCleaner");
        let aside = |was: &str| mcl_ipc::SetAside {
            was: was.into(),
            now: r"E:\x\MisterCleaner.refused-1".into(),
            settings: mcl_ipc::OldFile::None,
        };
        let here = made_now(true, data, &[aside(r"E:\x\MisterCleaner")]);
        assert!(here.contains("the old one was set aside"), "{here}");
        assert!(!here.contains("there was none"), "{here}");
        for set_aside in [vec![], vec![aside(r"E:\y\MisterCleaner")]] {
            let none = made_now(true, data, &set_aside);
            assert!(none.contains("there was none"), "{none}");
        }
        assert_eq!(made_now(false, data, &[aside(r"E:\x\MisterCleaner")]), "");
    }

    /// The data folder as it was taken (its final path, `\\?\` and all) is told to be the place
    /// set aside however that place was written.
    #[test]
    fn a_set_aside_place_is_known_by_its_held_path() {
        let tmp = tempfile::tempdir().unwrap();
        let was = tmp.path().join("MisterCleaner");
        std::fs::create_dir(&was).unwrap();
        let held = std::fs::canonicalize(&was).unwrap();
        assert_ne!(held, was);
        let set_aside = [mcl_ipc::SetAside {
            was,
            now: tmp.path().join("MisterCleaner.refused-1"),
            settings: mcl_ipc::OldFile::None,
        }];
        let made = made_now(true, &held, &set_aside);
        assert!(made.contains("the old one was set aside"), "{made}");
    }
}
