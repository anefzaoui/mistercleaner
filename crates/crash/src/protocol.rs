//! What the app tells its monitor (minidumper messages: a kind and a JSON body), and the monitor's
//! own record of a session. Adapted from Mister Download Manager's `crates/crash/src/protocol.rs`.

use serde::{Deserialize, Serialize};

/// Message kinds (minidumper's `send_message(kind, …)`).
pub mod kind {
    /// [`super::Session`]: once, after connecting.
    pub const SESSION: u32 = 1;
    /// [`super::Panic`]: Rust code panicked; a dump follows.
    pub const PANIC: u32 = 2;
    /// [`super::Freeze`]: the window stopped answering; a dump follows.
    pub const FREEZE: u32 = 3;
    /// The window answers again after a freeze (empty body).
    pub const RECOVERED: u32 = 4;
    /// The app is closing normally (empty body): its disconnecting is no crash.
    pub const CLEAN: u32 = 5;
    /// [`super::AppState`]: what is open and running, sent when it changes.
    pub const STATE: u32 = 6;
    /// The last lines the app logged (a JSON list of them), kept in its memory: sent with a
    /// panic or a freeze, for a report made while the disk holds the log file's end.
    pub const LOG: u32 = 7;
    /// Windows is ending the session (logging off, shutting down: the app's window heard
    /// WM_QUERYENDSESSION): `true`; it was called off after all (WM_ENDSESSION said no): `false`.
    /// The app may be ended without its clean mark meanwhile; that is no unexplained exit.
    pub const ENDING: u32 = 8;
}

/// What the app says over the monitor's standard input, after its key: a byte each time, the last
/// one counts. What it sent over its connection is lost when it is ended before the monitor has
/// read it; a pipe keeps what is in it for the monitor to read, however late.
pub mod pipe {
    /// Windows is ending the session, as [`super::kind::ENDING`] says.
    pub const ENDING: u8 = b'E';
    /// It was called off.
    pub const GOES_ON: u8 = b'G';
}

/// The app and the system it runs on, sent when the session starts.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Session {
    pub version: String,
    pub commit: String,
    /// How it was installed, as the issue form words it ("The installer (setup.exe)").
    pub install: String,
    /// "Windows".
    pub os: String,
    /// The system's own version text ("Windows 11 Pro 24H2 (26100)").
    pub os_version: String,
    pub arch: String,
    pub language: String,
    /// The theme; None when the monitor describes an app that never said it.
    #[serde(default)]
    pub dark: Option<bool>,
    pub pid: u32,
    /// The program's path (shown with the home folder as ~).
    pub exe: String,
    /// Seconds since the Unix epoch.
    pub started: i64,
    /// What draws the windows ("OpenGL on …"), once known.
    #[serde(default)]
    pub renderer: String,
}

/// A panic: its message, where, on which thread, and Rust's own backtrace of it.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Panic {
    pub message: String,
    pub location: String,
    pub thread: String,
    pub backtrace: String,
}

/// The window stopped answering: the thread that draws it and how long one frame has run.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Freeze {
    /// The window thread's id as Windows knows it (the dump's thread list uses the same); 0 when
    /// it isn't known.
    pub ui_thread: u32,
    /// The window thread is the process's main thread: the dump's first.
    #[serde(default)]
    pub main: bool,
    pub seconds: u64,
    /// How much the window thread ran while the frame went on (None: not measured). It tells a
    /// loop from a wait from a computer too busy to run Mister Cleaner.
    #[serde(default)]
    pub busy: Option<Busy>,
    /// What the frame was doing when the watchdog saw it stop ("the registry scan's list"; empty:
    /// not known). It names the wait even when the dump comes too late to show it, as on a
    /// computer slow to wake (Mister Download Manager #574).
    #[serde(default)]
    pub step: String,
}

/// The window thread's use of the processor over a stretch of a frozen frame.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Busy {
    /// The stretch measured, in ms of real time.
    pub wall_ms: u64,
    /// The processor time the window thread got in it (user + kernel), in ms.
    pub cpu_ms: u64,
    /// Page faults in it (the whole process's, soft ones included). None where unknown.
    #[serde(default)]
    pub faults: Option<u64>,
}

/// What Mister Cleaner had open and running: ids and counts only, never what it found (no paths,
/// file names, URLs or registry values: a cleaner's findings are what people keep private).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct AppState {
    /// The section open, by its id ("custom", "registry", "tools/startup"…).
    pub section: String,
    /// What runs, by its id ("analyze", "clean", "registry-scan"…); empty: nothing.
    pub task: String,
    /// How many items the last analysis or scan found.
    pub found: usize,
    /// The ids of the windows open ("main", "options"…).
    pub windows: Vec<String>,
    pub scale: f32,
}

/// The kind of report.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A native crash (an access violation, an illegal instruction…).
    Crash,
    /// A Rust panic.
    Panic,
    /// The window stopped answering.
    Freeze,
    /// The app ended without saying so and without a crash being caught.
    Exit,
}

impl Kind {
    /// The word used in file names and the issue form.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Crash => "crash",
            Kind::Panic => "panic",
            Kind::Freeze => "freeze",
            Kind::Exit => "exit",
        }
    }
}

/// Everything the monitor learnt about one session, for the report.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Notes {
    pub session: Option<Session>,
    pub panic: Option<Panic>,
    pub freeze: Option<Freeze>,
    pub state: Option<AppState>,
    pub recovered: bool,
    pub clean: bool,
    /// A freeze was announced and its dump hasn't arrived yet: every freeze is followed by its
    /// own dump, however long the window took to answer meanwhile (Mister Download Manager #420).
    pub freeze_dump_due: bool,
    /// The last lines the app logged, as it sent them with its panic or freeze (empty when it
    /// sent none; the log file stands for them then).
    #[serde(default)]
    pub log: Vec<String>,
    /// Windows is ending the session: the app leaving now is no unexplained exit.
    #[serde(default)]
    pub ending: bool,
    /// Why the dump this report was to have couldn't be written (the monitor's own note, for that
    /// report only; the app never says it).
    #[serde(default)]
    pub no_dump: Option<String>,
    /// What the computer itself says of `no_dump`, for whoever looks into it: Windows' own words, in
    /// its language, with their number.
    #[serde(default)]
    pub no_dump_details: Option<String>,
    /// The thread that asked for this report's dump, when the crash's own record couldn't be read
    /// and isn't in it: the dump doesn't say which thread it was for then (the monitor's own note,
    /// as `no_dump`).
    #[serde(default)]
    pub exception_lost: Option<u32>,
}

impl Notes {
    /// Take in one message from the app; unknown kinds and bad bodies are ignored (an older or
    /// newer app may send others): a body that doesn't read keeps what the last good one said.
    /// A freeze is the exception: its dump is due whatever its body says, and an earlier freeze's
    /// details would be wrong for it.
    pub fn take(&mut self, kind: u32, body: &[u8]) {
        fn keep<T: serde::de::DeserializeOwned>(old: &mut T, body: &[u8]) {
            if let Ok(new) = serde_json::from_slice(body) {
                *old = new;
            }
        }
        /// [`keep`] for what may not have been said yet: a `null` body says nothing either.
        fn keep_some<T: serde::de::DeserializeOwned>(old: &mut Option<T>, body: &[u8]) {
            if let Ok(new) = serde_json::from_slice::<T>(body) {
                *old = Some(new);
            }
        }
        match kind {
            kind::SESSION => keep_some(&mut self.session, body),
            kind::PANIC => keep_some(&mut self.panic, body),
            kind::FREEZE => {
                self.freeze = serde_json::from_slice(body).ok();
                self.recovered = false;
                self.freeze_dump_due = true;
            }
            kind::RECOVERED => self.recovered = true,
            kind::CLEAN => self.clean = true,
            kind::STATE => keep_some(&mut self.state, body),
            kind::LOG => keep(&mut self.log, body),
            kind::ENDING => keep(&mut self.ending, body),
            _ => {}
        }
    }

    /// The kind of a dump that just arrived: a panic or a freeze said so first (a freeze's dump
    /// is the freeze's even when the window recovered before the dump was taken: it was reported
    /// as a crash in the watchdog then); else a native crash.
    pub fn dump_kind(&self) -> Kind {
        if self.panic.is_some() {
            Kind::Panic
        } else if self.freeze_dump_due || (self.freeze.is_some() && !self.recovered) {
            Kind::Freeze
        } else {
            Kind::Crash
        }
    }

    /// A dump was written, or failed: a freeze's dump isn't owed any more.
    pub fn dump_done(&mut self) {
        self.freeze_dump_due = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A freeze's dump is the freeze's even if the window recovered before the dump was taken;
    /// only a later dump counts as a crash.
    #[test]
    fn a_freeze_dump_taken_after_recovery_is_still_the_freeze() {
        let mut n = Notes::default();
        n.take(kind::FREEZE, br#"{"ui_thread":7,"seconds":8}"#);
        n.take(kind::RECOVERED, b"");
        assert_eq!(n.dump_kind(), Kind::Freeze);
        n.dump_done();
        assert_eq!(n.dump_kind(), Kind::Crash, "a later dump is a real crash");
    }

    #[test]
    fn notes_follow_the_messages() {
        let mut n = Notes::default();
        n.take(
            kind::STATE,
            br#"{"section":"custom","task":"analyze","found":312,"windows":["main"],"scale":1.5}"#,
        );
        assert_eq!(n.state.as_ref().unwrap().found, 312);
        assert_eq!(n.dump_kind(), Kind::Crash);
        n.take(kind::FREEZE, br#"{"ui_thread":7,"seconds":9}"#);
        assert_eq!(n.dump_kind(), Kind::Freeze);
        n.take(kind::RECOVERED, b"");
        // Its dump is still due: it's the freeze's (see the test below).
        assert_eq!(n.dump_kind(), Kind::Freeze);
        n.dump_done();
        assert_eq!(n.dump_kind(), Kind::Crash);
        n.take(
            kind::PANIC,
            br#"{"message":"boom","location":"a.rs:1:2","thread":"main","backtrace":""}"#,
        );
        assert_eq!(n.dump_kind(), Kind::Panic);
        n.take(kind::LOG, br#"["a line","the last line"]"#);
        assert_eq!(n.log, ["a line", "the last line"]);
        // Unknown kinds and broken bodies change nothing: a good session stays as it was.
        let good = Session {
            version: "0.1.0".into(),
            pid: 42,
            ..Default::default()
        };
        n.take(kind::SESSION, &serde_json::to_vec(&good).unwrap());
        assert_eq!(n.session.as_ref(), Some(&good));
        let before = n.clone();
        n.take(99, b"{}");
        n.take(kind::SESSION, b"not json");
        n.take(kind::STATE, b"[1, 2]");
        n.take(kind::LOG, b"{");
        assert_eq!(n, before, "a broken body changed the notes");
    }

    /// A `null` body is a broken one: it takes away neither the session, nor the state, nor the
    /// panic told before it.
    #[test]
    fn a_null_body_clears_nothing() {
        let mut n = Notes::default();
        let session = serde_json::to_vec(&Session::default()).unwrap();
        n.take(kind::SESSION, &session);
        n.take(
            kind::STATE,
            &serde_json::to_vec(&AppState::default()).unwrap(),
        );
        n.take(kind::PANIC, &serde_json::to_vec(&Panic::default()).unwrap());
        let before = n.clone();
        for k in [kind::SESSION, kind::STATE, kind::PANIC] {
            n.take(k, b"null");
        }
        assert_eq!(n, before);
    }
}
