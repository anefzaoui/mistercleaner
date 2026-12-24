use super::*;

fn feature(name: &str, state: i64) -> Feature {
    Feature {
        name: name.into(),
        caption: Some(format!("{name} shown")),
        state: Some(state),
    }
}

fn package(name: &str, state: u32) -> Package {
    Package {
        name: format!("{name}~31bf3856ad364e35~amd64~~10.0.1.1"),
        state: Some(state),
    }
}

fn found(build: u32, features: Vec<Feature>, packages: Vec<Package>) -> Components {
    Components::new(Found {
        build,
        edition: None,
        restart: false,
        features: Ok(features),
        packages: Ok(packages),
    })
}

fn item<'a>(c: &'a Components, id: &str) -> &'a Item {
    let mut fit = c.items.iter().filter(|i| i.id == id);
    let one = fit.next().unwrap_or_else(|| panic!("{id} isn't listed"));
    assert!(fit.next().is_none(), "{id} is listed twice");
    one
}

const WIN10: u32 = 19045;
const WIN11: u32 = 26100;

#[test]
fn a_features_state_is_what_windows_says_and_never_off_by_default() {
    assert_eq!(State::of_feature(Some(1)), State::On);
    assert_eq!(State::of_feature(Some(2)), State::Off);
    assert_eq!(State::of_feature(Some(3)), State::Removed);
    for other in [Some(4), Some(0), Some(5), Some(-1), None] {
        assert_eq!(State::of_feature(other), State::NotKnown, "{other:?}");
    }
}

#[test]
fn a_packages_state_follows_microsofts_chart() {
    let one = |s: u32| State::of_packages(&[Some(s)]);
    assert_eq!(one(0x70), State::On);
    assert_eq!(one(0x80), State::On);
    assert_eq!(one(0x60), State::OnAfterRestart);
    assert_eq!(one(0x65), State::Partly);
    assert_eq!(one(0x05), State::OffAfterRestart);
    assert_eq!(one(0x40), State::Off);
    assert_eq!(one(0), State::NotAdded);
    // On its way, two meanings, or none.
    for s in [0x10, 0x20, 0x30, 0x50, 0x71, u32::MAX] {
        assert_eq!(one(s), State::NotKnown, "{s:#x}");
    }
    assert_eq!(State::of_packages(&[]), State::NotAdded);
    assert_eq!(State::of_packages(&[None]), State::NotKnown);
}

/// An update leaves the version before it beside the new one.
#[test]
fn several_versions_of_a_package_make_one_state() {
    let of = |s: &[Option<u32>]| State::of_packages(s);
    assert_eq!(of(&[Some(0x50), Some(0x70)]), State::On);
    assert_eq!(of(&[Some(0x05), Some(0x70)]), State::On);
    assert_eq!(of(&[Some(0x40), Some(0x60)]), State::OnAfterRestart);
    assert_eq!(of(&[Some(0x40), Some(0)]), State::Off);
    // One that couldn't be read may be the one that is on.
    assert_eq!(of(&[Some(0x40), None]), State::NotKnown);
    assert_eq!(of(&[None, Some(0x70)]), State::On);
}

#[test]
fn a_package_belongs_to_a_capability_by_its_whole_name() {
    let system = "Microsoft-Windows-Notepad-System-FoD-Package";
    assert!(wanted(&package(system, 0).name));
    assert!(wanted(&package(&system.to_uppercase(), 0).name));
    assert!(!wanted("Microsoft-Windows-Notepad"));
    assert!(!wanted("X-OpenSSH-Client-Package~a"));
    assert!(!wanted("Package_for_KB5000001~31bf3856ad364e35~amd64~~1.0"));
    assert!(!wanted(""));
    assert!(!wanted("-~31bf3856ad364e35"));
    // Windows 11 has the system's one; the older isn't for it.
    let c = found(WIN11, vec![], vec![package(system, 0x70)]);
    assert_eq!(
        item(&c, "Microsoft.Windows.Notepad.System").state,
        State::On
    );
    assert_eq!(item(&c, "Microsoft.Windows.Notepad").state, State::NotHere);
}

#[test]
fn features_are_grouped_and_an_unknown_one_keeps_windows_name() {
    let c = found(
        WIN11,
        vec![
            feature("TelnetClient", 2),
            feature("smb1protocol-client", 3),
            feature("Printing-Something-New", 1),
            feature("Microsoft-Hyper-V-All", 1),
            feature("Brand-New-Feature", 1),
            Feature {
                name: "No-Caption".into(),
                caption: Some("  ".into()),
                state: None,
            },
        ],
        vec![],
    );
    let group = |id: &str| item(&c, id).group;
    assert_eq!(group("TelnetClient"), Group::Optional);
    assert_eq!(group("smb1protocol-client"), Group::Old);
    assert_eq!(group("Printing-Something-New"), Group::Print);
    assert_eq!(group("Microsoft-Hyper-V-All"), Group::Virtual);
    assert_eq!(group("Brand-New-Feature"), Group::Other);
    assert_eq!(item(&c, "TelnetClient").name, "TelnetClient shown");
    assert!(item(&c, "TelnetClient").what.is_some());
    assert_eq!(item(&c, "Printing-Something-New").what, None);
    let bare = item(&c, "No-Caption");
    assert_eq!(
        (bare.name.as_str(), bare.state),
        ("No-Caption", State::NotKnown)
    );
}

#[test]
fn a_feature_windows_gives_twice_or_without_a_name_is_not_a_row_more() {
    let c = found(
        7601,
        vec![feature("TFTP", 1), feature("TFTP", 1), feature(" ", 1)],
        vec![],
    );
    assert_eq!(c.items.len(), 1);
}

#[test]
fn before_windows_10_there_are_no_capabilities() {
    for build in [7601, 9600] {
        let c = Components::new(Found {
            build,
            edition: None,
            restart: false,
            features: Ok(vec![feature("TelnetClient", 2)]),
            packages: Err(Why::Missing),
        });
        assert!(c.items.iter().all(|i| i.kind == Kind::Feature));
        // Not a failure: there was nothing to ask.
        assert_eq!(c.no_packages, None);
    }
}

#[test]
fn a_capability_of_another_windows_says_which() {
    let c = found(WIN11, vec![], vec![]);
    let pad = item(&c, "Microsoft.Windows.WordPad");
    assert_eq!((pad.state, pad.group), (State::NotHere, Group::NotHere));
    assert_eq!(
        pad.why.as_deref(),
        Some("Windows no longer has it from Windows 11 version 24H2 on.")
    );
    let old = found(17763, vec![], vec![]);
    let pad = item(&old, "Microsoft.Windows.WordPad");
    assert_eq!(
        pad.why.as_deref(),
        Some("Windows has it as a part of its own from Windows 10 version 2004 on.")
    );
    // In its range and not there: not added.
    let ten = found(WIN10, vec![], vec![]);
    let pad = item(&ten, "Microsoft.Windows.WordPad");
    assert_eq!((pad.state, pad.group), (State::NotAdded, Group::Old));
}

/// Its files are there though Microsoft's list says it isn't for this Windows: Windows is right.
#[test]
fn a_capability_that_is_there_is_never_not_for_this_windows() {
    let pad = "Microsoft-Windows-WordPad-FoD-Package";
    let c = found(WIN11, vec![], vec![package(pad, 0x70)]);
    let pad = item(&c, "Microsoft.Windows.WordPad");
    assert_eq!((pad.state, pad.group), (State::On, Group::Old));
}

#[test]
fn a_capability_without_a_version_in_the_list_shows_only_when_there() {
    let id = "Tpm.TpmDiagnostics";
    let c = found(WIN11, vec![], vec![]);
    assert!(c.items.iter().all(|i| i.id != id));
    let there = package("Microsoft-Windows-TPM-Diagnostics-FOD-Package", 0x70);
    let c = found(WIN11, vec![], vec![there]);
    assert_eq!(item(&c, id).state, State::On);
}

#[test]
fn a_capability_windows_doesnt_tell_about_is_not_known_with_the_reason() {
    let c = found(WIN10, vec![], vec![]);
    let quick = item(&c, "App.Support.QuickAssist");
    assert_eq!(quick.state, State::NotKnown);
    let why = quick.why.as_deref().unwrap();
    assert!(
        why.starts_with("Microsoft's list doesn't name its package"),
        "{why}"
    );
}

#[test]
fn needed_is_only_what_microsoft_or_windows_says() {
    let c = found(
        WIN10,
        vec![],
        vec![
            package("Microsoft-Windows-UserExperience-Desktop-Package", 0x70),
            package("OpenSSH-Client-Package", 0x70),
            package("Microsoft-Windows-WordPad-FoD-Package", 0x80),
        ],
    );
    let needed: Vec<_> = (c.items.iter())
        .filter(|i| i.group == Group::Needed)
        .map(|i| i.id.as_str())
        .collect();
    assert_eq!(
        needed,
        [
            "Windows.Client.ShellComponents",
            "Microsoft.Windows.WordPad"
        ]
    );
    assert!(
        c.items
            .iter()
            .all(|i| i.group != Group::Needed || i.why.is_some())
    );
    // On Windows 11 the protection can't be removed, whether or not it can be seen.
    let c = found(WIN11, vec![], vec![]);
    let sense = item(&c, "Microsoft.Windows.Sense.Client");
    assert_eq!((sense.group, sense.state), (Group::Needed, State::NotKnown));
}

#[test]
fn one_list_that_fails_leaves_the_other_and_nothing_becomes_off() {
    let c = Components::new(Found {
        build: WIN11,
        edition: None,
        restart: false,
        features: Ok(vec![feature("TelnetClient", 1)]),
        packages: Err(Why::Denied),
    });
    assert_eq!(item(&c, "TelnetClient").state, State::On);
    assert_eq!((c.no_features, c.no_packages), (None, Some(Why::Denied)));
    let capabilities = c.items.iter().filter(|i| i.kind == Kind::Capability);
    let states: Vec<_> = capabilities.map(|i| i.state).collect();
    assert!(states.len() > 40);
    assert!(
        states
            .iter()
            .all(|s| matches!(s, State::NotKnown | State::NotHere)),
        "{states:?}"
    );
    let c = Components::new(Found {
        build: WIN11,
        edition: None,
        restart: false,
        features: Err(Why::TimedOut),
        packages: Ok(vec![package("OpenSSH-Client-Package", 0x70)]),
    });
    assert_eq!(c.no_features, Some(Why::TimedOut));
    assert_eq!(item(&c, "OpenSSH.Client").state, State::On);
}

/// A management service that hides its rows gives an empty answer and no error.
#[test]
fn an_empty_list_of_features_is_one_that_couldnt_be_read() {
    let c = found(7601, vec![], vec![]);
    assert_eq!(c.no_features, Some(Why::Empty));
    let nameless = found(7601, vec![feature(" ", 1)], vec![]);
    assert_eq!(nameless.no_features, Some(Why::Empty));
    let one = found(7601, vec![feature("TFTP", 2)], vec![]);
    assert_eq!(one.no_features, None);
}

/// Without the version nobody knows whether this Windows has capabilities: the page says so, and
/// sorts none by a version it doesn't have.
#[test]
fn without_windows_version_the_capabilities_couldnt_be_read() {
    let c = found(0, vec![feature("TFTP", 2)], vec![]);
    assert_eq!(c.no_packages, Some(Why::NoVersion));
    assert!(c.items.iter().all(|i| i.kind == Kind::Feature));
}

/// What went from Windows may have stayed on a PC that was upgraded: only the packages tell.
#[test]
fn what_went_from_windows_is_gone_only_when_the_packages_were_read() {
    let unread = |build| {
        Components::new(Found {
            build,
            edition: None,
            restart: false,
            features: Ok(vec![feature("TFTP", 2)]),
            packages: Err(Why::Denied),
        })
    };
    let c = unread(WIN11);
    let pad = item(&c, "Microsoft.Windows.WordPad");
    assert_eq!((pad.state, pad.group), (State::NotKnown, Group::Old));
    assert_eq!(
        pad.why.as_deref(),
        Some(
            "Its state couldn't be read. Microsoft's list has it for Windows before \
             Windows 11 version 24H2."
        )
    );
    // Listed only when it is there: whether it is can't be told, and that is said.
    assert_eq!(item(&c, "Tpm.TpmDiagnostics").state, State::NotKnown);
    // One that came with a later Windows can't be here, read or not.
    let old = unread(17763);
    let pad = item(&old, "Microsoft.Windows.WordPad");
    assert_eq!((pad.state, pad.group), (State::NotHere, Group::NotHere));
    let snip = "Microsoft.Windows.SnippingTool";
    assert!(old.items.iter().all(|i| i.id != snip));
    // The one Windows tells only administrators about, on a Windows after its end.
    let c = found(WIN11, vec![], vec![]);
    let quick = item(&c, "App.Support.QuickAssist");
    assert_eq!(
        (quick.state, quick.group),
        (State::NotKnown, Group::Optional)
    );
}

/// "Not added" rests on a name that isn't in Windows' list: the row says which.
#[test]
fn a_capability_that_isnt_added_says_what_was_looked_for() {
    let c = found(WIN11, vec![], vec![]);
    let ssh = item(&c, "OpenSSH.Client");
    assert_eq!(ssh.state, State::NotAdded);
    assert_eq!(
        ssh.why.as_deref(),
        Some("Windows' list of packages has no OpenSSH-Client-Package.")
    );
    let absent = found(WIN11, vec![], vec![package("OpenSSH-Client-Package", 0)]);
    assert_eq!(item(&absent, "OpenSSH.Client").why, None);
}

/// The client of Defender for Endpoint isn't for Home, and never "not for this Windows" elsewhere.
#[test]
fn the_home_editions_dont_have_the_endpoint_client() {
    let of = |edition: Option<&str>, build| {
        let c = Components::new(Found {
            build,
            edition: edition.map(str::to_owned),
            restart: false,
            features: Ok(vec![feature("TFTP", 2)]),
            packages: Ok(vec![]),
        });
        let sense = item(&c, "Microsoft.Windows.Sense.Client");
        (sense.state, sense.group, sense.why.clone().unwrap())
    };
    for home in ["Core", "CoreSingleLanguage", "CoreCountrySpecific", "CoreN"] {
        let (state, group, why) = of(Some(home), WIN11);
        assert_eq!((state, group), (State::NotHere, Group::NotHere), "{home}");
        assert!(why.contains("above Home"), "{why}");
    }
    for other in [Some("Professional"), Some("Enterprise"), None] {
        let (state, group, _) = of(other, WIN11);
        assert_eq!((state, group), (State::NotKnown, Group::Needed));
    }
    // On an older Windows the version is the reason.
    assert!(of(Some("Core"), WIN10).2.contains("24H2"));
}

/// A part Windows got after this list was made isn't passed over in silence.
#[test]
fn an_on_demand_package_nobody_knows_is_listed_by_windows_name() {
    let new = "Microsoft-Windows-Brand-New-FoD-Package";
    let gone = "Microsoft-Windows-Never-Here-FoD-Package";
    let left_out = [
        "Microsoft-Windows-LanguageFeatures-Basic-de-de-FoD-Package",
        "Microsoft-Windows-Wifi-Client-Maker-Driver-FOD-Package",
        "Microsoft-Windows-Ethernet-Client-Maker-Driver-FOD-Package",
        "Microsoft-Windows-Client-Desktop-Required-Package",
    ];
    assert!(wanted(&package(new, 0).name));
    for name in left_out {
        assert!(!wanted(&package(name, 0).name), "{name}");
    }
    let mut all = vec![package(new, 0x50), package(new, 0x70), package(gone, 0)];
    all.extend(left_out.map(|name| package(name, 0x70)));
    let c = found(WIN11, vec![], all);
    let row = item(&c, new);
    assert_eq!((row.state, row.group), (State::On, Group::Other));
    assert!(c.items.iter().all(|i| i.id != gone));
    assert!(left_out.iter().all(|n| c.items.iter().all(|i| i.id != *n)));
    // Known ones are one row, by the capability's name.
    let c = found(
        WIN11,
        vec![],
        vec![package("Microsoft-Windows-VBSCRIPT-FoD-Package", 0x70)],
    );
    assert_eq!(item(&c, "VBSCRIPT").state, State::On);
    assert!(c.items.iter().all(|i| !i.id.ends_with("-FoD-Package")));
}

#[test]
fn a_part_says_what_it_needs() {
    let c = found(WIN11, vec![], vec![]);
    let needs = |id: &str| item(&c, id).needs.clone();
    assert_eq!(
        needs("Rsat.RemoteAccess.Management.Tools").as_deref(),
        Some("Server Manager and Group Policy Management tools")
    );
    assert_eq!(needs("Rsat.ServerManager.Tools"), None);
}

#[test]
fn the_rows_are_in_order_and_the_search_finds_them() {
    let c = found(WIN10, vec![feature("TelnetClient", 2)], vec![]);
    let keys: Vec<_> = (c.items.iter())
        .map(|i| (i.group, i.name.to_lowercase()))
        .collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted);
    let telnet = item(&c, "TelnetClient");
    for words in ["", "TELNET", "shown telnetclient", "command window"] {
        assert!(telnet.found(words), "{words}");
    }
    assert!(!telnet.found("telnet printer"));
}

/// Every line of both files reads, once each, with a range that makes sense.
#[test]
fn the_data_files_are_whole() {
    let caps = capabilities();
    assert_eq!(caps.len(), 63);
    let mut ids: Vec<_> = caps.iter().map(|c| c.id.to_lowercase()).collect();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), caps.len());
    for c in caps {
        assert!(c.first >= FIRST_WITH_CAPABILITIES, "{}", c.id);
        assert!(c.end.is_none_or(|e| e > c.first), "{}", c.id);
        assert!(c.package.is_none_or(|p| !p.contains('~')), "{}", c.id);
        assert!(!c.id.contains('~') && !c.what.is_empty(), "{}", c.id);
        // A build no version is known for would give a reason nobody can read.
        for b in [Some(c.first), c.end].into_iter().flatten() {
            assert!(!version(b).contains("build 1"), "{}: {b}", c.id);
        }
    }
    for id in caps.iter().flat_map(|c| &c.needs) {
        assert!(
            caps.iter().any(|c| c.id == *id),
            "{id} is needed and not listed"
        );
    }
    assert!(known_features().len() >= 35);
    assert!(parse_capabilities("only\ttwo").is_err());
    assert!(parse_features("a*b\told\t-\t-").is_err());
    assert!(parse_features("a\tnogroup\t-\t-").is_err());
}
