use mcl_changes::fake::{FakeSystem, Op, SID};
use mcl_changes::{
    Change, Config, Engine, ErrorKind, RegKey, RegRoot, RegValue, Side, StartType, SysError, System,
};

use super::*;

/// One right entry, to break in one place at a time.
const RIGHT: &str = r#"
area = "privacy"

[[tweak]]
id = "boat-reports"
name = "Turn off boat reports"
does = "Windows no longer sends a report about your boats."
loses = "The Boats app can't suggest a harbour any more."
page = "privacy"
group = "Diagnostic data"
words = ["telemetry"]
level = "careful"
after = "sign-out"
admin = true
windows = [
    { from = 10240, to = 19045, proof = "https://learn.microsoft.com/example" },
    { from = 22000, editions = ["pro"], proof = "tried: Windows 11 Pro 24H2" },
    { from = 22000, editions = ["home"], proof = "to check: Home" },
]
source = [{ url = "https://learn.microsoft.com/example", licence = "facts" }]
decided-by = [{ key = 'HKLM\SOFTWARE\Policies\Example\Boats', name = "AllowReports" }]

[[tweak.registry]]
key = 'HKCU\Software\Example\Boats'
name = "SendReports"
kind = "dword"
on = 0
off = "not there"
also-off = [1]

[[tweak.registry]]
key = 'HKCU\Software\Policies\Example\Harbour'
name = "DisableSuggestions"
kind = "dword"
on = 1
off = "not there"
policy = true

[[tweak.service]]
name = "BoatSvc"
on = "disabled"
off = "automatic-delayed"

[[tweak.task]]
path = '\Example\Boats\Send report'
on = "disabled"
off = "enabled"
"#;

fn one(text: &str) -> Tweak {
    read(&[("privacy", text)]).unwrap().tweaks.remove(0)
}

/// What the reader says about the right entry with `from` written as `to`.
fn said(from: &str, to: &str) -> String {
    assert!(RIGHT.contains(from), "{from}");
    match read(&[("privacy", &RIGHT.replacen(from, to, 1))]) {
        Ok(_) => String::new(),
        Err(p) => p.iter().map(|p| format!("{p}\n")).collect(),
    }
}

#[test]
fn what_ships_is_right() {
    let catalog = Catalog::shipped().unwrap_or_else(|p| {
        let lines: Vec<String> = p.iter().map(ToString::to_string).collect();
        panic!("{} problems:\n{}", lines.len(), lines.join("\n"))
    });
    assert!(!catalog.tweaks.is_empty());
}

/// Whoever took data from a project named it in ATTRIBUTION.md.
#[test]
fn an_adapted_source_is_attributed() {
    let named = include_str!("../../../ATTRIBUTION.md").to_lowercase();
    for t in Catalog::shipped().unwrap().tweaks {
        for s in t.sources {
            if let Licence::Adapted(licence) = s.licence {
                // https://host/owner/project
                let project: Vec<&str> = s.url.split('/').take(5).collect();
                let project = project.join("/").to_lowercase();
                assert!(
                    named.contains(&project),
                    "{}: {project} ({licence}) has no row in ATTRIBUTION.md",
                    t.id
                );
            }
        }
    }
}

/// The guide's list of groups is the code's, and its example is right.
#[test]
fn the_guide_says_what_the_reader_does() {
    let guide = include_str!("../data/README.md");
    for page in PAGES {
        let row = format!("| `{}` | {} |", page.id, page.groups.join("; "));
        assert!(guide.contains(&row), "{row}");
    }
    let example = guide.split("```").nth(1).unwrap();
    let text = example.replacen("toml", "area = \"privacy\"", 1);
    let t = one(&text);
    assert_eq!(t.steps.len(), 4);
    assert_eq!(t.kind, Kind::Confirm);
}

#[test]
fn a_right_entry_is_read_whole() {
    let t = one(RIGHT);
    assert_eq!(t.steps.len(), 4);
    assert!(t.admin);
    assert_eq!(t.windows[1].editions, [Edition::Pro]);
    let What::Value { on, off, .. } = &t.steps[0].what else {
        panic!()
    };
    assert_eq!(*on, Set::Value(RegValue::dword(0)));
    assert_eq!(*off, Set::NoValue);
}

#[test]
fn a_broken_entry_is_refused_with_its_reason() {
    for (from, to, reason) in [
        ("level = \"careful\"", "", "missing field `level`"),
        ("level = \"careful\"", "levels = \"safe\"", "unknown field"),
        ("area = \"privacy\"", "area = \"look\"", "its area is"),
        ("id = \"boat-reports\"", "id = \"Boat reports\"", "an id is"),
        ("boat reports\"", "boat reports.\"", "no full stop"),
        ("your boats.\"", "your boats\"", "ends with a full stop"),
        ("page = \"privacy\"", "page = \"apps\"", "no page"),
        (
            "page = \"privacy\"",
            "page = \"components\"",
            "holds no tweak",
        ),
        // decided-by: policies only, MDM's too, and none of its own.
        (
            "'HKLM\\SOFTWARE\\Policies\\Example\\Boats', name = \"AllowReports\"",
            "'HKCU\\software\\Policies\\Example\\Harbour', name = \"disablesuggestions\"",
            "is what the tweak sets itself",
        ),
        (
            "HKCU\\Software\\Example\\Boats'",
            "HKLM\\SOFTWARE\\Microsoft\\PolicyManager\\current\\device\\Boats'",
            "only read",
        ),
        ("Diagnostic data", "Diagnostics", "has no group"),
        ("admin = true", "admin = false", "admin has to be true"),
        ("from = 10240", "from = 7600", "7601 is Windows 7 SP1"),
        ("to = 19045", "to = 22000", "two ranges both hold"),
        ("[\"pro\"]", "[\"ultimate\"]", "no edition"),
        ("tried: Windows 11 Pro 24H2", "I think so", "is none"),
        (
            "licence = \"facts\"",
            "licence = \"AGPL-3.0\"",
            "the licence",
        ),
        (
            "HKCU\\Software\\Example",
            "HKCR\\Software\\Example",
            "doesn't start with",
        ),
        (
            "Software\\Example\\Boats",
            "Software\\WOW6432Node\\Boats",
            "view32",
        ),
        ("on = 0", "on = \"0\"", "isn't a value of kind"),
        ("on = 0", "on = 4294967296", "isn't a value of kind"),
        ("on = 0", "on = 1", "the same"),
        (
            "off = \"not there\"",
            "off = \"key not there\"",
            "only for a class",
        ),
        ("kind = \"dword\"", "kind = \"word\"", "no kind"),
        ("policy = true", "", "policy has to be true"),
        (
            "on = \"disabled\"\noff = \"automatic-delayed\"",
            "on = \"disabled\"\noff = \"disabled\"",
            "the same",
        ),
        (
            "'\\Example\\Boats\\Send report'",
            "'Send report'",
            "full path",
        ),
        (
            "policy = true",
            "policy = true\nto = 9600",
            "is for no Windows",
        ),
        (
            "Policies\\Example\\Boats'",
            "Example\\Boats'",
            "isn't under a policy key",
        ),
        (
            "page = \"privacy\"",
            "page = \"privacy\"\nkind = \"confirm\"",
            "needs its warning",
        ),
        // Protections.
        ("BoatSvc", "WinDefend", "never turns a protection off"),
        ("BoatSvc", "wuauserv", "never turns a protection off"),
        ("SendReports", "EnableLUA", "never turns a protection off"),
        ("SendReports", "SaveZoneInformation", "never turns a"),
        ("SendReports", "AlwaysInstallElevated", "never turns a"),
        ("SendReports", "UseLogonCredential", "never turns a"),
        (
            "SendReports",
            "VulnerableDriverBlocklistEnable",
            "never turns a",
        ),
        (
            "'\\Example\\Boats\\Send report'",
            "'\\Microsoft\\Windows\\PI\\Secure-Boot-Update'",
            "never turns a protection off",
        ),
        (
            "'\\Example\\Boats\\Send report'",
            "'\\Microsoft\\Windows\\UpdateOrchestrator\\Schedule Scan'",
            "never turns a protection off",
        ),
        (
            "Software\\Policies\\Example\\Harbour",
            "Software\\Policies\\Microsoft\\Windows Defender\\Spynet",
            "needs a warning",
        ),
    ] {
        let said = said(from, to);
        assert!(said.contains(reason), "{from:?} as {to:?}: {said:?}");
    }
}

/// What an organisation set over the internet can decide too.
#[test]
fn a_policy_set_over_the_internet_can_be_named() {
    let said = said(
        r"HKLM\SOFTWARE\Policies\Example\Boats",
        r"HKLM\SOFTWARE\Microsoft\PolicyManager\current\device\Boats",
    );
    assert_eq!(said, "");
}

/// One owner for each setting, however it is spelled, across the files.
#[test]
fn two_tweaks_never_share_a_setting() {
    let other = RIGHT
        .replace("area = \"privacy\"", "area = \"look\"")
        .replace("boat-reports", "ship-reports")
        .replace("BoatSvc", "boatsvc")
        .replace("Example\\Boats\\Send", "Other\\Send")
        .replace("DisableSuggestions", "Other")
        .replace("SendReports", "OtherReports");
    let problems = read(&[("privacy", RIGHT), ("look", &other)]).unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].what.contains("already set by boat-reports"));
    let twice = read(&[("privacy", RIGHT), ("privacy", RIGHT)]).unwrap_err();
    assert!(twice.iter().any(|p| p.what.contains("id is already used")));
}

fn windows(build: u32, edition: Edition) -> Windows {
    Windows {
        build,
        edition: Some(edition),
        managed: Some(false),
    }
}

const BOATS: &str = r"Software\Example\Boats";
const HARBOUR: &str = r"Software\Policies\Example\Harbour";
const TASK: &str = r"\Example\Boats\Send report";

/// Windows as it is by default.
fn fresh() -> FakeSystem {
    let sys = FakeSystem::new();
    sys.ensure_key(&RegKey::new(RegRoot::CurrentUser, BOATS));
    sys.put_service("BoatSvc", StartType::AutomaticDelayed);
    sys.put_task(TASK, true);
    sys
}

/// What a reader does, on the in-memory Windows.
fn look(sys: &FakeSystem, t: &Tweak, windows: Windows) -> Facts {
    let mut facts = Facts::new(windows, Some(SID.to_owned()));
    for ask in asks([t], &facts.windows.clone()) {
        let fact = match &ask {
            Ask::Value(p) => match sys.value(&p.key, &p.name) {
                Some(v) => Fact::Value(v),
                None if sys.key_exists(&p.key) => Fact::NoValue,
                None => Fact::NoKey,
            },
            Ask::Service(s) => sys.service(s).map_or(Fact::Missing, Fact::Start),
            Ask::Task(t) => sys.task(t).map_or(Fact::Missing, Fact::Enabled),
            Ask::Contents(k) => match sys.reg_key(k).unwrap() {
                Some(k) => Fact::Holds {
                    values: k.values,
                    keys: k.subkeys,
                },
                None => Fact::NoKey,
            },
        };
        facts.put(&ask, fact);
    }
    facts
}

#[test]
fn each_state() {
    let t = one(RIGHT);
    let pro = || windows(19045, Edition::Pro);
    let user = |path: &str| RegKey::new(RegRoot::CurrentUser, path);
    let sys = fresh();
    let now = |sys: &FakeSystem| state(&t, &look(sys, &t, pro()));
    assert_eq!(now(&sys), State::Off);
    // The 1 Windows' own page writes is off too.
    sys.put_value(&user(BOATS), "SendReports", RegValue::dword(1));
    assert_eq!(now(&sys), State::Off);
    sys.put_value(&user(BOATS), "SendReports", RegValue::dword(0));
    assert_eq!(now(&sys), State::Partly);
    sys.put_value(&user(HARBOUR), "DisableSuggestions", RegValue::dword(1));
    sys.put_service("BoatSvc", StartType::Disabled);
    sys.put_task(TASK, false);
    assert_eq!(now(&sys), State::On);
    sys.put_service("BoatSvc", StartType::Manual);
    assert_eq!(now(&sys), State::Changed);
    // The right number as text isn't the value.
    sys.put_service("BoatSvc", StartType::Disabled);
    sys.put_value(&user(BOATS), "SendReports", RegValue::sz("0"));
    assert_eq!(now(&sys), State::Changed);
    // A policy that decides, whoever set it.
    let decides = RegKey::new(RegRoot::LocalMachine, r"SOFTWARE\Policies\Example\Boats");
    sys.put_value(&decides, "AllowReports", RegValue::dword(0));
    assert_eq!(now(&sys), State::Organisation);
    // A value of its own under a policy key is an organisation's on a managed PC only.
    let sys = fresh();
    sys.put_value(&user(HARBOUR), "DisableSuggestions", RegValue::dword(1));
    assert_eq!(now(&sys), State::Partly);
    let managed = Windows {
        managed: Some(true),
        ..pro()
    };
    assert_eq!(state(&t, &look(&sys, &t, managed)), State::Organisation);
    // Whose it is isn't known: neither is claimed. Without a value there it doesn't matter.
    let unknown = || Windows {
        managed: None,
        ..pro()
    };
    let now = state(&t, &look(&sys, &t, unknown()));
    assert!(matches!(now, State::Unread(_)), "{now:?}");
    assert_eq!(state(&t, &look(&fresh(), &t, unknown())), State::Off);
}

#[test]
fn what_couldnt_be_read_is_never_off() {
    let t = one(RIGHT);
    let mut facts = look(&fresh(), &t, windows(19045, Edition::Pro));
    let ask = Ask::Service("BOATSVC".into());
    facts.put(&ask, Fact::Unread("access denied".into()));
    assert_eq!(state(&t, &facts), State::Unread("access denied".into()));
    assert!(matches!(plan(&t, &facts, Want::On), Err(NoPlan::Unread(_))));
    // Nothing read at all.
    let none = Facts::new(windows(19045, Edition::Pro), None);
    assert!(matches!(state(&t, &none), State::Unread(_)));
}

#[test]
fn a_tweak_for_another_windows_says_why() {
    let t = one(RIGHT);
    let why = |build, edition| match state(&t, &Facts::new(windows(build, edition), None)) {
        State::NotForThis(why) => why,
        s => panic!("{s:?}"),
    };
    assert_eq!(why(7601, Edition::Pro), "From Windows 10 on.");
    assert_eq!(why(26100, Edition::Home), "Only for these editions: Pro.");
    assert!(why(20348, Edition::Pro).starts_with("Not for"));
    // Nothing is asked for it.
    assert!(asks([&t], &windows(7601, Edition::Pro)).is_empty());
}

/// "Not for this PC" is only said when it is known which Windows this is.
#[test]
fn an_unread_windows_is_no_other_windows() {
    let t = one(RIGHT);
    let none = Facts::default();
    assert!(matches!(state(&t, &none), State::Unread(_)));
    assert!(asks([&t], &none.windows).is_empty());
    assert_eq!(details(&t, &none).len(), 4);
    let no_edition = |build| {
        let windows = Windows {
            edition: None,
            ..windows(build, Edition::Pro)
        };
        state(&t, &look(&fresh(), &t, windows))
    };
    // Every edition of Windows 10 is fine; on 11 it matters which.
    assert_eq!(no_edition(19045), State::Off);
    assert!(matches!(no_edition(26100), State::Unread(_)));
    assert!(matches!(no_edition(7601), State::NotForThis(_)));
    let other = state(&t, &Facts::new(windows(26100, Edition::Other), None));
    assert!(matches!(other, State::NotForThis(_)));
}

/// A service or a task that isn't there is passed over; with nothing left it isn't for this PC.
#[test]
fn what_isnt_on_this_pc_is_passed_over() {
    let t = one(RIGHT);
    let sys = FakeSystem::new();
    let facts = look(&sys, &t, windows(19045, Edition::Pro));
    assert_eq!(state(&t, &facts), State::Off);
    let p = plan(&t, &facts, Want::On).unwrap();
    assert!(
        p.parts
            .iter()
            .flat_map(|p| &p.changes)
            .all(|c| matches!(c, Change::SetValue { .. }))
    );
    let mut only = t.clone();
    only.steps.retain(|s| !matches!(s.what, What::Value { .. }));
    assert!(matches!(state(&only, &facts), State::NotForThis(_)));
}

/// An engine for each side, on one Windows.
struct Two {
    admin: Engine<FakeSystem>,
    own: Engine<FakeSystem>,
}

impl Two {
    fn on(sys: &FakeSystem, dir: &std::path::Path) -> Two {
        let open = |side: Side, name: &str| {
            let config = Config {
                side,
                dir: dir.join(name),
                protected_paths: Vec::new(),
                protected_keys: Vec::new(),
            };
            Engine::open(sys.clone(), config).unwrap().0
        };
        let person = Side::Person {
            places: Vec::new(),
            personal: Vec::new(),
        };
        Two {
            admin: open(Side::Windows, "admin"),
            own: open(person, "own"),
        }
    }
}

impl act::Engines for Two {
    type System = FakeSystem;
    fn engine(&mut self, admin: bool) -> Result<&mut Engine<FakeSystem>, String> {
        Ok(if admin {
            &mut self.admin
        } else {
            &mut self.own
        })
    }
}

fn go_on(_: &SysError) -> bool {
    true
}

/// Everything the tweak touches, as it is.
fn all(sys: &FakeSystem) -> String {
    let user = |path: &str| sys.export(&RegKey::new(RegRoot::CurrentUser, path));
    format!(
        "{:?} {:?} {:?} {:?}",
        user("Software\\Example"),
        user("Software\\Policies"),
        sys.service("BoatSvc"),
        sys.task(TASK)
    )
}

/// The whole way: on through the engine, then its undo leaves everything as it was.
#[test]
fn on_and_back_through_the_engine() {
    let t = one(RIGHT);
    let sys = fresh();
    let user = |path: &str| RegKey::new(RegRoot::CurrentUser, path);
    // Not Windows' default, so what comes back is what was there and not the default.
    sys.put_value(&user(BOATS), "SendReports", RegValue::dword(7));
    let before = all(&sys);
    let dir = tempfile::tempdir().unwrap();
    let mut engines = Two::on(&sys, dir.path());
    let look = |sys: &FakeSystem| look(sys, &t, windows(19045, Edition::Pro));

    let p = plan(&t, &look(&sys), Want::On).unwrap();
    assert_eq!(p.after, After::SignOut);
    // The administrator's part first; the person's own value apart from it.
    let sizes: Vec<_> = p.parts.iter().map(|p| (p.admin, p.changes.len())).collect();
    assert_eq!(sizes, [(true, 3), (false, 1)]);
    // An administrator's process writes into the person's hive, not its own.
    let Change::SetValue { key, .. } = &p.parts[0].changes[0] else {
        panic!()
    };
    assert_eq!(key.to_string(), format!(r"HKU\{SID}\{HARBOUR}"));

    let made = act::make(&p, &mut engines, &mut go_on).unwrap();
    assert_eq!(made.batches.len(), 2);
    assert_eq!(state(&t, &look(&sys)), State::On);
    assert_eq!(plan(&t, &look(&sys), Want::On), Err(NoPlan::Already));

    act::take_back(&made, &mut engines).unwrap();
    assert_eq!(all(&sys), before);
}

/// Switched off later, also by a program started anew: what was there before comes back, not
/// Windows' default. One that something else turned on goes to the default.
#[test]
fn off_gives_back_what_was_there_before() {
    let t = one(RIGHT);
    let sys = fresh();
    let boats = RegKey::new(RegRoot::CurrentUser, BOATS);
    sys.put_value(&boats, "SendReports", RegValue::dword(7));
    sys.put_service("BoatSvc", StartType::Manual);
    let before = all(&sys);
    let dir = tempfile::tempdir().unwrap();
    let look = |sys: &FakeSystem| look(sys, &t, windows(19045, Edition::Pro));
    {
        let mut engines = Two::on(&sys, dir.path());
        assert_eq!(act::made_before(&t, &mut engines), Ok(act::Made::default()));
        let p = plan(&t, &look(&sys), Want::On).unwrap();
        act::make(&p, &mut engines, &mut go_on).unwrap();
    }
    let mut engines = Two::on(&sys, dir.path());
    act::turn_off(&t, &look(&sys), &mut engines, &mut go_on).unwrap();
    assert_eq!(all(&sys), before);
    // Undone, it counts no longer: turned on by something else, off is the default.
    assert_eq!(act::made_before(&t, &mut engines), Ok(act::Made::default()));
    sys.put_value(&boats, "SendReports", RegValue::dword(0));
    act::turn_off(&t, &look(&sys), &mut engines, &mut go_on).unwrap();
    assert_eq!(state(&t, &look(&sys)), State::Off);
    assert_eq!(sys.value(&boats, "SendReports"), None);
}

/// The last change fails: what was made before it, on the other side too, is taken back.
#[test]
fn one_that_fails_leaves_nothing_changed() {
    let t = one(RIGHT);
    let sys = fresh();
    let before = all(&sys);
    let dir = tempfile::tempdir().unwrap();
    let mut engines = Two::on(&sys, dir.path());
    let facts = look(&sys, &t, windows(19045, Edition::Pro));
    let p = plan(&t, &facts, Want::On).unwrap();
    // The first value is the administrator's, the second the person's own.
    let no = SysError::new(ErrorKind::AccessDenied, "refused");
    sys.fail(Op::SetValue, 1, no);
    match act::make(&p, &mut engines, &mut go_on) {
        Err(act::Stopped::Failed { left, .. }) => assert!(left.is_empty(), "{left:?}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(all(&sys), before);
}

/// What the preview refuses stops the whole switch before its first change.
#[test]
fn one_that_is_refused_changes_nothing() {
    let t = one(RIGHT);
    let sys = fresh();
    let dir = tempfile::tempdir().unwrap();
    let mut engines = Two::on(&sys, dir.path());
    let facts = look(&sys, &t, windows(19045, Edition::Pro));
    let mut p = plan(&t, &facts, Want::On).unwrap();
    // A service is never the person's own to change.
    let all_own: Vec<Change> = p.parts.iter().flat_map(|p| p.changes.clone()).collect();
    p.parts = vec![Part {
        admin: false,
        changes: all_own,
    }];
    let before = all(&sys);
    let stopped = act::make(&p, &mut engines, &mut go_on);
    assert!(
        matches!(stopped, Err(act::Stopped::Refused(_))),
        "{stopped:?}"
    );
    assert_eq!(all(&sys), before);
}

/// Something else turned it on: off is Windows' default, whatever was there before.
#[test]
fn off_is_what_windows_has_by_default() {
    let t = one(RIGHT);
    let sys = fresh();
    let boats = RegKey::new(RegRoot::CurrentUser, BOATS);
    sys.put_value(&boats, "SendReports", RegValue::dword(0));
    sys.put_service("BoatSvc", StartType::Manual);
    let pro = || windows(19045, Edition::Pro);
    let p = plan(&t, &look(&sys, &t, pro()), Want::Off).unwrap();
    let mut other = sys.clone();
    for c in p.parts.iter().flat_map(|p| &p.changes) {
        match c {
            Change::DeleteValue { key, name } => other.reg_delete_value(key, name).unwrap(),
            Change::ServiceStart { service, start } => sys.put_service(service, *start),
            c => panic!("{c:?}"),
        }
    }
    assert_eq!(state(&t, &look(&sys, &t, pro())), State::Off);
}

/// A protection as it is written: on is the protection being on.
const SHIELD: &str = r#"
area = "security"

[[tweak]]
id = "shield-on"
name = "Keep the shield on"
does = "Windows asks before a program changes the PC."
loses = "Nothing you would notice."
page = "security"
group = "Protections"
kind = "protection"
level = "safe"
after = "restart"
admin = true
windows = [{ from = 10240, proof = "tried: Windows 11 Pro 24H2" }]
source = [{ url = "https://learn.microsoft.com/example", licence = "facts" }]

[[tweak.registry]]
key = 'HKLM\SOFTWARE\Policies\Example'
name = "EnableLUA"
kind = "dword"
on = 1
off = 0
policy = true

[[tweak.registry]]
key = 'HKLM\SOFTWARE\Policies\Example'
name = "DisableAntiSpyware"
kind = "dword"
on = "not there"
off = 1
also-on = [0]
policy = true

[[tweak.service]]
name = "WinDefend"
on = "automatic"
off = "disabled"
"#;

#[test]
fn a_protection_is_only_turned_on() {
    let t = read(&[("security", SHIELD)]).unwrap().tweaks.remove(0);
    let sys = FakeSystem::new();
    let key = RegKey::new(RegRoot::LocalMachine, r"SOFTWARE\Policies\Example");
    sys.put_value(&key, "EnableLUA", RegValue::dword(0));
    sys.put_service("WinDefend", StartType::Automatic);
    let facts = look(&sys, &t, windows(19045, Edition::Pro));
    assert_eq!(state(&t, &facts), State::Partly);
    assert_eq!(plan(&t, &facts, Want::Off), Err(NoPlan::Protection));
    let on = plan(&t, &facts, Want::On).unwrap();
    assert_eq!(
        on.parts[0].changes,
        [Change::SetValue {
            key,
            name: "EnableLUA".into(),
            value: RegValue::dword(1)
        }]
    );
    let dir = tempfile::tempdir().unwrap();
    let mut engines = Two::on(&sys, dir.path());
    let off = act::turn_off(&t, &facts, &mut engines, &mut go_on);
    assert!(matches!(off, Err(act::Stopped::Refused(_))), "{off:?}");
}

/// Calling an entry a protection is no way round the rule: one whose "on" turns the protection off,
/// makes it weaker, or isn't known to protect is refused.
#[test]
fn a_protection_turned_the_wrong_way_is_refused() {
    let service = "on = \"automatic\"\noff = \"disabled\"";
    for (from, to, reason) in [
        ("on = 1\noff = 0", "on = 0\noff = 1", "would turn"),
        ("on = 1\noff = 0", "on = 2\noff = 0", "would turn"),
        (
            "on = 1\noff = 0",
            "on = \"not there\"\noff = 0",
            "would turn",
        ),
        (
            "on = 1\noff = 0",
            "on = 1\noff = 2\nalso-on = [0]",
            "would turn",
        ),
        (
            "on = \"not there\"\noff = 1\nalso-on = [0]",
            "on = 1\noff = \"not there\"\nalso-off = [0]",
            "would turn",
        ),
        ("also-on = [0]\n", "", "protects at DWORD 0 too"),
        ("EnableLUA", "Shield", "isn't a protection's value"),
        ("EnableLUA", "SmartScreenEnabled", "would turn"),
        (
            service,
            "on = \"disabled\"\noff = \"automatic\"",
            "would turn",
        ),
        (
            service,
            "on = \"manual\"\noff = \"disabled\"",
            "starts sooner",
        ),
        (
            service,
            "on = \"automatic\"\noff = \"manual\"\nalso-on = [\"disabled\"]",
            "would turn",
        ),
        ("WinDefend", "BoatSvc", "isn't a protection's service"),
        (
            "[[tweak.service]]\nname = \"WinDefend\"\non = \"automatic\"\noff = \"disabled\"",
            "[[tweak.task]]\npath = '\\Microsoft\\Windows\\Windows Defender\\Scan'\non = \"disabled\"\noff = \"enabled\"",
            "would turn",
        ),
    ] {
        assert!(SHIELD.contains(from), "{from}");
        let problems = read(&[("security", &SHIELD.replacen(from, to, 1))]);
        let said = format!("{:?}", problems.map(|_| ()));
        assert!(said.contains(reason), "{from:?} as {to:?}: {said}");
    }
}

/// Without the account, the person's policy key can't be written by another process.
#[test]
fn whose_account_has_to_be_known() {
    let t = one(RIGHT);
    let mut facts = look(&fresh(), &t, windows(19045, Edition::Pro));
    facts.person = None;
    assert_eq!(plan(&t, &facts, Want::On), Err(NoPlan::WhoseAccount));
}

/// A class of the person's own that only the tweak puts there: off takes the key away.
#[test]
fn a_key_that_was_added_goes_as_a_key() {
    let text = RIGHT
        .replace(
            "Software\\Example\\Boats'",
            "Software\\Classes\\CLSID\\{1}\\InprocServer32'",
        )
        .replace(
            "kind = \"dword\"\non = 0\noff = \"not there\"\nalso-off = [1]",
            "kind = \"text\"\non = \"\"\noff = \"key not there\"",
        );
    let t = one(&text);
    let sys = fresh();
    let pro = || windows(19045, Edition::Pro);
    let What::Value { place, .. } = &t.steps[0].what else {
        panic!()
    };
    assert_eq!(stand_of(&t, &sys), state::Stand::Off);
    sys.put_value(&place.key, "SendReports", RegValue::sz(""));
    assert_eq!(stand_of(&t, &sys), state::Stand::On);
    let p = plan(&t, &look(&sys, &t, pro()), Want::Off).unwrap();
    let own = p.parts.iter().find(|p| !p.admin).unwrap();
    assert_eq!(
        own.changes,
        [Change::DeleteKey {
            key: place.key.clone()
        }]
    );
    // Something else is in it by now, a value or a key: it stays, and so does everything else.
    let in_use = |sys: &FakeSystem| {
        let off = plan(&t, &look(sys, &t, pro()), Want::Off);
        assert!(matches!(off, Err(NoPlan::KeyInUse(_))), "{off:?}");
    };
    sys.put_value(&place.key, "ThreadingModel", RegValue::sz("Both"));
    in_use(&sys);
    let sys = fresh();
    sys.put_value(&place.key, "SendReports", RegValue::sz(""));
    sys.ensure_key(&place.key.child("More"));
    in_use(&sys);
    // The value isn't the tweak's.
    let sys = fresh();
    sys.put_value(&place.key, "SendReports", RegValue::sz("their.dll"));
    in_use(&sys);

    // Another tweak's value under that key would go with it.
    let other = RIGHT
        .replace("area = \"privacy\"", "area = \"look\"")
        .replace("boat-reports", "ship-reports")
        .replace("BoatSvc", "ShipSvc")
        .replace("Example\\Boats\\Send", "Other\\Send")
        .replace("DisableSuggestions", "Other")
        .replace(
            "Software\\Example\\Boats'",
            "software\\classes\\CLSID\\{1}\\InprocServer32\\More'",
        );
    let problems = read(&[("privacy", &text), ("look", &other)]).unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].area, "look");
    assert!(problems[0].what.contains("boat-reports takes away"));

    fn stand_of(t: &Tweak, sys: &FakeSystem) -> state::Stand {
        let facts = look(sys, t, windows(19045, Edition::Pro));
        state::stand(&t.steps[0].what, &facts.get(&t.steps[0].what.ask()))
    }
}

#[test]
fn the_details_name_each_value() {
    let t = one(RIGHT);
    let d = details(&t, &look(&fresh(), &t, windows(19045, Edition::Pro)));
    let row = |d: &Detail| [d.place.clone(), d.now.clone(), d.on.clone(), d.off.clone()];
    assert_eq!(
        row(&d[0]),
        [
            r"HKCU\Software\Example\Boats, SendReports",
            "not there",
            "DWORD 0",
            "not there"
        ]
    );
    assert!(d[1].policy);
    assert_eq!(
        row(&d[2]),
        [
            "Service BoatSvc",
            "Automatic (delayed start)",
            "Disabled",
            "Automatic (delayed start)"
        ]
    );
    assert_eq!(d[3].on, "disabled");
}

#[test]
fn the_search_finds_words_and_values() {
    let t = one(RIGHT);
    for s in [
        "",
        "BOAT",
        "reports telemetry",
        "sendreports",
        "BoatSvc",
        "harbour",
    ] {
        assert!(t.found(s), "{s}");
    }
    assert!(!t.found("boat ship"));
}

/// A page shows only what is known to work somewhere, by group in the agreed order.
#[test]
fn a_page_leaves_out_what_is_still_to_check() {
    let mut a = one(RIGHT);
    a.group = "Ads and tips".into();
    let mut b = one(RIGHT);
    b.id = "second".into();
    let mut c = one(RIGHT);
    c.windows = vec![c.windows.remove(2)];
    let catalog = Catalog {
        tweaks: vec![a, b, c],
    };
    let ids: Vec<_> = catalog
        .page("privacy")
        .iter()
        .map(|t| t.id.as_str())
        .collect();
    assert_eq!(ids, ["second", "boat-reports"]);
    assert!(catalog.page("network").is_empty());
}

#[test]
fn editions_by_windows_own_names() {
    for (id, edition) in [
        ("Core", Edition::Home),
        ("CoreSingleLanguage", Edition::Home),
        ("HomePremium", Edition::Home),
        ("Professional", Edition::Pro),
        ("ProfessionalWorkstation", Edition::Pro),
        ("EnterpriseS", Edition::Enterprise),
        ("IoTEnterprise", Edition::Enterprise),
        ("Ultimate", Edition::Enterprise),
        ("Education", Edition::Education),
        ("ServerStandard", Edition::Other),
        ("Something", Edition::Other),
    ] {
        assert_eq!(Edition::from_id(id), edition, "{id}");
    }
}
