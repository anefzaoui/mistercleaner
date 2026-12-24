//! Windows services, from what the service manager gives of each. Drivers aren't asked for.

use crate::classes::Unread;
use crate::names::{self, Name, Texts};
use crate::{Listed, Row, Rule, Runs};

/// The most services read.
pub const MOST_SERVICES: usize = 5000;

/// Windows' number for a start type (`dwStartType`).
const AUTOMATIC: u32 = 2;
const MANUAL: u32 = 3;
const DISABLED: u32 = 4;

/// The bit of a service's type that marks the copy Windows makes of it for one signed-in account.
const ACCOUNTS_COPY: u32 = 0x80;

/// A service as the service manager gives it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Given {
    /// Its key name, which stays the same in every language.
    pub key: String,
    /// The name people see: loaded by Windows, or as written when it couldn't be.
    pub display: Option<String>,
    /// `dwServiceType`.
    pub kind: u32,
    pub running: bool,
    pub settings: Settings,
    /// Whether it is marked for deletion: it goes when nothing uses it any more, at the next
    /// restart at the latest. None: that couldn't be read.
    pub deleted: Option<bool>,
    /// The texts in its `Parameters`, without the library's; none when they couldn't be read.
    pub parameters: Option<Vec<String>>,
}

/// How a service's settings were answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Settings {
    Are {
        /// `dwStartType`.
        start: u32,
        /// Automatic, but a while after the start. None, here and below: Windows didn't say.
        delayed: Option<bool>,
        /// Something else than the clock or a person starts it (a device, a network...).
        triggered: Option<bool>,
        /// Its command line, as stored.
        path: String,
        /// The library that `svchost` loads for it.
        library: Result<Option<String>, Unread>,
    },
    /// This account may not see them.
    Refused,
    /// It went between the list and the question.
    Gone,
    #[default]
    Unread,
}

/// What the service manager gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub services: Vec<Given>,
    /// There are more than [`MOST_SERVICES`].
    pub cut: bool,
}

/// The rows of `found`.
pub fn list(found: Found, texts: &dyn Texts) -> Listed {
    let templates: Vec<String> = found
        .services
        .iter()
        .filter(|s| s.kind & ACCOUNTS_COPY == 0)
        .map(|s| s.key.to_lowercase())
        .collect();
    let rows = found
        .services
        .iter()
        .filter(|s| s.settings != Settings::Gone && !is_copy(s, &templates))
        .map(|s| row(s, texts))
        .collect();
    Listed {
        rows,
        cut: found.cut,
        ..Listed::default()
    }
    .finish()
}

/// Whether `s` is an account's copy (`Example_1a2b3`) of a service that is listed itself.
fn is_copy(s: &Given, templates: &[String]) -> bool {
    s.kind & ACCOUNTS_COPY != 0
        && s.key
            .rsplit_once('_')
            .is_some_and(|(of, _)| templates.contains(&of.to_lowercase()))
}

fn row(s: &Given, texts: &dyn Texts) -> Row {
    let mut row = Row::new(s.key.to_lowercase(), s.key.clone(), Rule::Service);
    row.running = Some(s.running);
    match names::name(s.display.as_deref(), texts) {
        Name::Is(name) => {
            if name != s.key {
                row.notes.push(format!("Its key is {}.", s.key));
            }
            row.name = name;
        }
        Name::Unloaded => row
            .notes
            .push("Its name couldn't be loaded, so this is its key.".into()),
        Name::None => {}
    }
    match s.deleted {
        Some(true) => row
            .notes
            .push("It is marked for deletion, and goes at the next restart.".into()),
        Some(false) => {}
        None => row
            .notes
            .push("Whether it is marked for deletion couldn't be read.".into()),
    }
    row.given = s.parameters.clone();
    if row.given.is_none() {
        row.notes.push("Its parameters couldn't be read.".into());
    }
    let (start, delays, signals, path, library) = match &s.settings {
        Settings::Are {
            start,
            delayed,
            triggered,
            path,
            library,
        } => (*start, *delayed, *triggered, path, library),
        other => {
            row.on = None;
            row.starts = "Unknown".into();
            row.runs = vec![Runs::Nothing(match other {
                Settings::Refused => "Windows didn't let its settings be read",
                _ => "its settings couldn't be read",
            })];
            return row;
        }
    };
    // What Windows refused to say isn't a "no".
    let mut unsaid = |what: &str| row.notes.push(format!("{what} couldn't be read."));
    if start == AUTOMATIC && delays.is_none() {
        unsaid("Whether it waits a while after the start");
    }
    if start != DISABLED && signals.is_none() {
        unsaid("Whether a signal starts it too");
    }
    row.on = Some(start != DISABLED);
    row.starts = match (start, delays == Some(true), signals == Some(true)) {
        (AUTOMATIC, false, false) => "When Windows starts",
        (AUTOMATIC, true, false) => "A while after Windows starts",
        (AUTOMATIC, false, true) => "When Windows starts, or on a signal",
        (AUTOMATIC, true, true) => "A while after Windows starts, or on a signal",
        (MANUAL, _, false) => "When a program asks for it",
        (MANUAL, _, true) => "On a signal, or when a program asks for it",
        (DISABLED, ..) => "Never",
        _ => "Unknown",
    }
    .into();
    if s.running && start == DISABLED {
        row.notes
            .push("It is switched off, but still runs until the next restart.".into());
    }
    let command = command(path);
    row.runs = vec![if command.is_empty() {
        Runs::Nothing("names no file")
    } else if !is_host(&command) {
        Runs::Command(command)
    } else {
        match library.as_ref().map(|l| l.as_deref().map(str::trim)) {
            Ok(Some(library)) if !library.is_empty() => Runs::Library(library.into()),
            // The host itself: whose service it is isn't known.
            Ok(_) => Runs::Command(command),
            Err(Unread) => Runs::Nothing("its library couldn't be read"),
        }
    }];
    row
}

/// A service's command line in the form other commands have. Windows itself reads paths from its
/// own folder here (`System32\x.exe`, `\SystemRoot\...`), and the kernel's `\??\C:\...`.
fn command(path: &str) -> String {
    let path = path.trim();
    let starts = |with: &str| {
        path.get(..with.len())
            .is_some_and(|p| p.eq_ignore_ascii_case(with))
    };
    if starts(r"\??\") {
        path[4..].trim_start().into()
    } else if starts(r"\SystemRoot\") {
        format!(r"%SystemRoot%\{}", &path[12..])
    } else if starts(r"System32\") || starts(r"SysWOW64\") {
        format!(r"%SystemRoot%\{path}")
    } else {
        path.into()
    }
}

/// Whether a command line starts `svchost`, which loads the service's library.
fn is_host(command: &str) -> bool {
    let command = command.to_lowercase();
    let program = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or_default(),
        None => command.split_whitespace().next().unwrap_or_default(),
    };
    let name = program.rsplit(['\\', '/']).next().unwrap_or_default();
    matches!(name, "svchost.exe" | "svchost")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::tests::Made;

    fn given(key: &str, start: u32, path: &str) -> Given {
        Given {
            key: key.into(),
            display: Some(format!("{key} Service")),
            kind: 0x10,
            running: false,
            settings: Settings::Are {
                start,
                delayed: Some(false),
                triggered: Some(false),
                path: path.into(),
                library: Ok(None),
            },
            deleted: Some(false),
            parameters: Some(Vec::new()),
        }
    }

    fn rows(services: Vec<Given>) -> Vec<Row> {
        let found = Found {
            services,
            cut: false,
        };
        list(found, &Made(&[("good.dll", 1, "Good Name")])).rows
    }

    fn one(s: Given) -> Row {
        rows(vec![s]).remove(0)
    }

    #[test]
    fn a_service_says_how_it_starts() {
        let set = |start, delayed, triggered| {
            let mut s = given("a", start, r"C:\a.exe");
            s.settings = Settings::Are {
                start,
                delayed: Some(delayed),
                triggered: Some(triggered),
                path: r"C:\a.exe".into(),
                library: Ok(None),
            };
            let row = one(s);
            (row.on, row.starts)
        };
        for (of, on, want) in [
            ((2, false, false), true, "When Windows starts"),
            ((2, true, false), true, "A while after Windows starts"),
            ((3, false, false), true, "When a program asks for it"),
            // The mark for "delayed" means nothing for a manual one.
            (
                (3, true, true),
                true,
                "On a signal, or when a program asks for it",
            ),
            ((4, true, true), false, "Never"),
            ((77, false, false), true, "Unknown"),
        ] {
            assert_eq!(set(of.0, of.1, of.2), (Some(on), want.to_string()));
        }
    }

    #[test]
    fn the_library_behind_the_host_is_the_services_file() {
        let host = r"%SystemRoot%\system32\svchost.exe -k netsvcs -p";
        let mut s = given("a", 2, host);
        let Settings::Are { library, .. } = &mut s.settings else {
            unreachable!()
        };
        *library = Ok(Some(r"C:\App\service.dll".into()));
        let mut other = s.clone();
        assert_eq!(one(s).runs, [Runs::Library(r"C:\App\service.dll".into())]);
        // One that isn't hosted keeps its own program, whatever it writes there.
        let Settings::Are { path, .. } = &mut other.settings else {
            unreachable!()
        };
        *path = r"C:\App\mysvchost.exe".into();
        assert_eq!(
            one(other).runs,
            [Runs::Command(r"C:\App\mysvchost.exe".into())]
        );
        assert_eq!(
            one(given("a", 2, host)).runs,
            [Runs::Command(host.into())],
            "a host without a library isn't taken for the service"
        );
    }

    #[test]
    fn windows_own_spellings_of_a_path() {
        for (path, want) in [
            (
                r"\SystemRoot\System32\x.exe -a",
                r"%SystemRoot%\System32\x.exe -a",
            ),
            (r"system32\x.exe", r"%SystemRoot%\system32\x.exe"),
            (r"\??\C:\App\x.exe", r"C:\App\x.exe"),
            (r#""C:\My App\x.exe" /s"#, r#""C:\My App\x.exe" /s"#),
            ("é", "é"),
        ] {
            assert_eq!(command(path), want);
        }
        assert_eq!(
            one(given("a", 2, "  ")).runs,
            [Runs::Nothing("names no file")]
        );
    }

    #[test]
    fn a_name_that_cant_be_loaded_is_the_key() {
        let mut s = given("ExampleSvc", 2, r"C:\a.exe");
        s.display = Some("@gone.dll,-1".into());
        let row = one(s.clone());
        assert_eq!(row.name, "ExampleSvc");
        assert!(row.notes[0].contains("couldn't be loaded"), "{row:?}");
        s.display = Some("@good.dll,-1".into());
        let row = one(s.clone());
        assert_eq!(row.name, "Good Name");
        assert_eq!(row.notes, ["Its key is ExampleSvc."]);
        s.display = None;
        let row = one(s);
        assert_eq!((row.name.as_str(), row.notes.len()), ("ExampleSvc", 0));
    }

    #[test]
    fn what_goes_or_may_not_be_read_says_so() {
        let mut s = given("a", 4, r"C:\a.exe");
        (s.deleted, s.running) = (Some(true), true);
        let row = one(s);
        assert_eq!((row.on, row.running), (Some(false), Some(true)));
        assert!(row.notes.iter().any(|n| n.contains("marked for deletion")));
        assert!(row.notes.iter().any(|n| n.contains("still runs")));

        for (settings, want) in [
            (Settings::Refused, "Windows didn't let its settings be read"),
            (Settings::Unread, "its settings couldn't be read"),
        ] {
            let mut s = given("a", 2, "");
            s.settings = settings;
            let row = one(s);
            assert_eq!((row.on, row.starts.as_str()), (None, "Unknown"));
            assert_eq!(row.runs, [Runs::Nothing(want)]);
        }
        let mut gone = given("a", 2, "");
        gone.settings = Settings::Gone;
        assert_eq!(rows(vec![gone]), []);
    }

    /// An answer that Windows refused is said, never taken for a "no".
    #[test]
    fn a_refused_answer_is_said() {
        let mut s = given("a", 2, r"%SystemRoot%\system32\svchost.exe -k a");
        s.settings = Settings::Are {
            start: 2,
            delayed: None,
            triggered: None,
            path: r"%SystemRoot%\system32\svchost.exe -k a".into(),
            library: Err(Unread),
        };
        (s.deleted, s.parameters) = (None, None);
        let row = one(s);
        assert_eq!(row.runs, [Runs::Nothing("its library couldn't be read")]);
        assert_eq!(row.given, None);
        for want in [
            "Whether it waits a while after the start couldn't be read.",
            "Whether a signal starts it too couldn't be read.",
            "Whether it is marked for deletion couldn't be read.",
        ] {
            assert!(row.notes.iter().any(|n| n == want), "{want}: {row:?}");
        }
        // For a manual one the wait means nothing.
        let mut manual = given("a", 3, r"C:\a.exe");
        let Settings::Are { delayed, .. } = &mut manual.settings else {
            unreachable!()
        };
        *delayed = None;
        assert!(!one(manual).notes.iter().any(|n| n.contains("waits")));
    }

    #[test]
    fn a_services_parameters_are_handed_on() {
        let mut s = given("a", 2, r"C:\a.exe");
        s.parameters = Some(vec![r"C:\App\real.exe".into()]);
        assert_eq!(one(s).given, Some(vec![r"C:\App\real.exe".into()]));
    }

    #[test]
    fn an_accounts_copy_isnt_listed_beside_its_service() {
        let mut template = given("Sync", 2, r"C:\s.exe");
        template.kind = 0x60;
        let mut copy = given("Sync_3fa21", 2, r"C:\s.exe");
        copy.kind = 0xE0;
        let mut alone = given("Other_3fa21", 2, r"C:\o.exe");
        alone.kind = 0xE0;
        // A name with a line in it isn't a copy.
        let named = given("Sync_Helper", 2, r"C:\h.exe");
        let keys: Vec<String> = rows(vec![template, copy, alone, named])
            .into_iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(keys, ["other_3fa21", "sync", "sync_helper"]);
    }
}
