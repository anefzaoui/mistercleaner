//! The app's start and end around its window (#41): the folders it makes get their own access
//! rule, the log starts once this copy is the running one, and its last lines are written at the
//! end. The data folder itself is mcl-ipc's (`data_dir`: never through a link an administrator
//! didn't make, #13).

use std::time::Duration;

/// How long the end waits for the log's last lines (a disk that holds them longer loses them).
pub const LOG_AT_THE_END: Duration = Duration::from_secs(2);

/// Before anything asks for the data folder: every folder mcl-ipc makes from now on (the data
/// folder, a portable copy's `data` folder, the log's folder) gets the access rule of
/// `win32::make_private_dir` (the Administrators and the system; this account, to read only when
/// elevated), and a link on the way is passed when an administrator made it
/// (`win32::link_kept_by_admin`: a profile moved to another disk).
pub fn harden() {
    #[cfg(windows)]
    {
        mcl_ipc::set_folder_maker(crate::win32::make_private_dir);
        mcl_ipc::trust::set_link_check(crate::win32::link_kept_by_admin);
    }
}

/// The log, `<data>\logs\mcl.log`, started by the running copy (a second launch that hands its
/// command over writes none). Its folder is made and checked as the data folder is, never through
/// a link. Then the first lines: the version, Windows, elevation; why places were passed over for
/// the data folder; where it is (the home folder shows as `~`); why this copy runs without single
/// instance (`alone`), if it does.
///
/// With no data folder, or none the log can go in, this run's log goes to a folder of its own in
/// the temporary folder ([`fallback_dir`]), and its first lines say why: a windowed program has no
/// console to say it on. With no log at all, the app runs on without one.
pub fn begin_log(alone: Option<&str>) {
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
            if let Err(e) = start_in(&fallback) {
                eprintln!("no log: {why}; {} ({e})", fallback.display());
                return;
            }
            Some((why, fallback))
        }
    };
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
        return;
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
    tracing::info!("data folder ({kind}): {}", data.display());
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
/// access rule of the app's folders.
fn fallback_dir() -> std::path::PathBuf {
    let token = mcl_ipc::random_token();
    std::env::temp_dir().join(format!("{}-{}", mcl_ipc::FOLDER, &token[..16]))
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
