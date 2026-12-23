//! The built program with `--admin-job`, as any program can start it: it is never the app, whatever
//! follows the switch, and without administrator rights it does nothing.
#![cfg(windows)]

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Its codes for "no administrator rights" and, when the tests run as administrator, for words that
/// are no job.
const ENDS: [i32; 2] = [42, 41];

/// Ended when dropped, by its own handle.
struct Started(Child);

impl Drop for Started {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn the_switch_is_never_the_app() {
    let lines: [Vec<OsString>; 4] = [
        vec![],
        vec!["unknown".into(), "--section".into(), "custom".into()],
        vec!["startup-off".into(), "1".into()],
        vec![OsString::from_wide(&[0xd800])],
    ];
    let data = std::env::temp_dir().join(format!("mcl-admin-job-{}", std::process::id()));
    for words in lines {
        let mut helper = Started(
            Command::new(env!("CARGO_BIN_EXE_mistercleaner"))
                .arg("--admin-job")
                .args(&words)
                // The helper reads neither.
                .env("MCL_DATA_DIR", &data)
                .env("MCL_NO_FOREGROUND", "1")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .unwrap(),
        );
        let limit = Instant::now() + Duration::from_secs(60);
        let status = loop {
            if let Some(status) = helper.0.try_wait().unwrap() {
                break status;
            }
            assert!(Instant::now() < limit, "{words:?}: it still runs");
            std::thread::sleep(Duration::from_millis(20));
        };
        let code = status.code().unwrap();
        assert!(ENDS.contains(&code), "{words:?}: {code}");
        assert!(!data.exists(), "{words:?}: it made its data folder");
    }
}
