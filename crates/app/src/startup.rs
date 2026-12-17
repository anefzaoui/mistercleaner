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
/// (`win32::link_made_by_admin`: a profile moved to another disk).
pub fn harden() {
    #[cfg(windows)]
    {
        mcl_ipc::set_folder_maker(crate::win32::make_private_dir);
        mcl_ipc::trust::set_link_check(crate::win32::link_made_by_admin);
    }
}

/// The log, `<data>\logs\mcl.log`, started by the running copy (a second launch that hands its
/// command over writes none). Its folder is made and checked as the data folder is, never through
/// a link. Then the first lines: the version, Windows, elevation; why places were passed over for
/// the data folder; where it is (the home folder shows as `~`); why this copy runs without single
/// instance (`alone`), if it does. No data folder or no log: the app runs on without one.
pub fn begin_log(alone: Option<&str>) {
    let Some(data) = mcl_ipc::data_dir() else {
        eprintln!("no data folder: {:?}", mcl_ipc::data_dir_refused());
        return;
    };
    let logs = mcl_crash::logs::dir(&data);
    if let Err(e) = mcl_ipc::private_dir(&data).and_then(|()| mcl_ipc::private_dir(&logs)) {
        eprintln!("no log: {e}");
        return;
    }
    if !mcl_crash::logs::init(&data, mcl_crash::logs::APP) {
        eprintln!("no log: it didn't start");
        return;
    }
    tracing::info!("{}", start_line());
    for why in mcl_ipc::data_dir_refused() {
        tracing::warn!("data folder: {why}");
    }
    if let Some(why) = alone {
        tracing::warn!("single instance is off for this run: {why}");
    }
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

/// The end of the run: its last line, and every line on its way written (for at most
/// [`LOG_AT_THE_END`]). Nothing to do when no log started.
pub fn end() {
    tracing::info!("Mister Cleaner ends");
    mcl_crash::logs::flush(LOG_AT_THE_END);
}
