use super::*;

const ON: i64 = 0x61100;
const ON_OLD: i64 = 0x61110;
const OFF: i64 = 0x60100;
const SNOOZED: i64 = 0x63100;
const ODD: i64 = 0x6F100;

fn product(name: &str, state: Option<i64>) -> Antivirus {
    Antivirus {
        name: name.into(),
        state,
        exe: Some(format!(r"C:\Program Files\{name}\av.exe")),
    }
}

fn defender_product(state: i64) -> Antivirus {
    Antivirus {
        name: "Microsoft Defender Antivirus".into(),
        state: Some(state),
        exe: Some(security_program("windowsdefender://")),
    }
}

/// A moment for these tests, and a day.
const NOW: i64 = 1_800_000_000;
const DAY: i64 = 86_400;

/// The judgement with the Security Center running.
fn antivirus(
    products: &Result<Vec<Antivirus>, WmiError>,
    defender: &Result<Option<Defender>, WmiError>,
) -> Protection {
    super::antivirus(products, defender, Some(true), NOW)
}

/// Defender by its own word, its signatures of yesterday.
fn defender(realtime: Option<bool>) -> Result<Option<Defender>, WmiError> {
    Ok(Some(Defender {
        realtime,
        updated: Some(NOW - DAY),
        ..Defender::default()
    }))
}

#[test]
fn one_antivirus_that_is_on_and_up_to_date_is_enough() {
    let p = antivirus(
        &Ok(vec![
            defender_product(OFF),
            product("Example Shield", Some(ON)),
        ]),
        &defender(Some(false)),
    );
    assert_eq!(p.standing, Standing::On);
    assert_eq!(p.says, "Example Shield: on, up to date");
    assert_eq!(
        p.program.as_deref(),
        Some(r"C:\Program Files\Example Shield\av.exe")
    );
}

#[test]
fn an_antivirus_is_on_only_when_windows_says_so() {
    let judged = |state| antivirus(&Ok(vec![product("A", state)]), &Err(WmiError::Missing));
    for (state, standing, says) in [
        (Some(ON), Standing::On, "A: on, up to date"),
        (Some(ON_OLD), Standing::Attention, "A: on, out of date"),
        (Some(OFF), Standing::Attention, "A: off, up to date"),
        (Some(SNOOZED), Standing::Attention, "A: snoozed, up to date"),
        (Some(ODD), Standing::Unknown, "A: state unknown, up to date"),
        (None, Standing::Unknown, "A: its state isn't told"),
    ] {
        let p = judged(state);
        assert_eq!((p.standing, p.says.as_str()), (standing, says), "{state:?}");
    }
}

/// Security Center can still call Defender on while its watch is off.
#[test]
fn defender_with_its_watch_off_isnt_on() {
    let on = Ok(vec![defender_product(ON)]);
    assert_eq!(antivirus(&on, &defender(Some(true))).standing, Standing::On);
    let p = antivirus(&on, &defender(Some(false)));
    assert_eq!(p.standing, Standing::Attention);
    assert_eq!(
        p.says,
        "Microsoft Defender Antivirus: real-time protection is off"
    );
}

#[test]
fn no_antivirus_is_said_and_no_answer_is_not_the_same() {
    let none = antivirus(&Ok(vec![]), &Ok(None));
    assert_eq!(none.standing, Standing::Attention);
    for why in [
        WmiError::Missing,
        WmiError::Denied,
        WmiError::TimedOut,
        WmiError::Failed(5),
    ] {
        let p = antivirus(&Err(why), &Err(why));
        assert_eq!(p.standing, Standing::Unknown, "{why:?}");
        assert!(p.says.contains(&why.why()), "{}", p.says);
        // Defender's own word is enough to call it on.
        let p = antivirus(&Err(why), &defender(Some(true)));
        assert_eq!(p.standing, Standing::On, "{why:?}");
    }
    // Off by its own word is only the whole story where there is no other list to ask (a server):
    // with a list that couldn't be read, another antivirus may be on.
    let off = defender(Some(false));
    let server = antivirus(&Err(WmiError::Missing), &off);
    assert_eq!(server.standing, Standing::Attention);
    let unread = antivirus(&Err(WmiError::TimedOut), &off);
    assert_eq!(unread.standing, Standing::Unknown);
}

/// Security Center's list can be empty, or name only a product that is off, while Defender runs.
#[test]
fn defenders_own_word_counts_where_the_list_has_none_that_is_on() {
    let on = defender(Some(true));
    for (listed, says) in [
        (vec![], "Windows' list of antivirus programs is empty"),
        (vec![product("A", Some(OFF))], "A: off, up to date"),
        (vec![product("A", None)], "A: its state isn't told"),
        (
            vec![defender_product(OFF)],
            "Microsoft Defender Antivirus: off, up to date",
        ),
    ] {
        let p = antivirus(&Ok(listed), &on);
        assert_eq!(p.standing, Standing::On, "{}", p.says);
        // Both sources are told, so nobody has to wonder which one was left out.
        assert!(p.says.starts_with("Microsoft Defender: on"), "{}", p.says);
        assert!(p.says.contains(says), "{}", p.says);
        assert!(p.program.is_some());
    }
}

/// An empty list is "no antivirus" only when Defender isn't there, or says that it is off.
#[test]
fn an_empty_list_without_defenders_word_isnt_known() {
    let judged = |d| antivirus(&Ok(vec![]), &d).standing;
    assert_eq!(judged(Ok(None)), Standing::Attention);
    assert_eq!(judged(Err(WmiError::Missing)), Standing::Attention);
    assert_eq!(judged(defender(Some(false))), Standing::Attention);
    assert_eq!(judged(defender(None)), Standing::Unknown);
    assert_eq!(judged(Err(WmiError::TimedOut)), Standing::Unknown);
    assert_eq!(judged(Err(WmiError::Denied)), Standing::Unknown);
}

/// Windows 8.1 and the first Windows 10 name Defender by its old window.
#[test]
fn defender_is_known_by_its_old_program_too() {
    let old = Antivirus {
        exe: Some(r"%ProgramFiles%\Windows Defender\MSASCui.exe".into()),
        ..defender_product(ON)
    };
    let p = antivirus(&Ok(vec![old]), &defender(Some(false)));
    assert_eq!(p.standing, Standing::Attention, "{}", p.says);
}

/// Its watch on isn't all: its antivirus may be off, or its signatures old or of unknown age.
#[test]
fn defenders_word_is_more_than_its_watch() {
    let word = |antivirus, updated| {
        Ok(Some(Defender {
            realtime: Some(true),
            antivirus,
            updated,
            ..Defender::default()
        }))
    };
    let lists = || {
        [
            Ok(vec![]),
            Ok(vec![defender_product(ON)]),
            Err(WmiError::Missing),
        ]
    };
    for list in lists() {
        let judged = |a, u| antivirus(&list, &word(a, u)).standing;
        assert_eq!(judged(Some(true), Some(NOW - DAY)), Standing::On);
        assert_eq!(judged(Some(false), Some(NOW - DAY)), Standing::Attention);
        assert_eq!(
            judged(Some(true), Some(NOW - 30 * DAY)),
            Standing::Attention
        );
    }
    let old = antivirus(&Ok(vec![]), &word(Some(true), Some(NOW - 30 * DAY)));
    assert!(old.says.contains("30 days old"), "{}", old.says);
    // Of unknown age: not known, unless Windows' list calls Defender up to date.
    let untold = |list| antivirus(&list, &word(Some(true), None)).standing;
    assert_eq!(untold(Ok(vec![])), Standing::Unknown);
    assert_eq!(untold(Err(WmiError::Missing)), Standing::Unknown);
    let stale = Some(0x60110);
    assert_eq!(untold(Ok(vec![product("A", stale)])), Standing::Unknown);
    assert_eq!(untold(Ok(vec![defender_product(OFF)])), Standing::On);
}

/// Windows' list calls Defender off and out of date, Defender itself says it is on: not fine.
#[test]
fn defender_out_of_date_in_the_list_isnt_on() {
    let list = Ok(vec![defender_product(0x60110)]);
    let p = antivirus(&list, &defender(Some(true)));
    assert_eq!(p.standing, Standing::Attention, "{}", p.says);
    assert!(p.says.contains("out of date"), "{}", p.says);
    // Another product that ran out says nothing against Defender.
    let list = Ok(vec![product("A", Some(0x60110))]);
    assert_eq!(
        antivirus(&list, &defender(Some(true))).standing,
        Standing::On
    );
}

/// The Security Center starts late, and can be stopped: its list is empty then, whatever runs.
#[test]
fn an_empty_list_of_a_stopped_security_center_isnt_known() {
    for running in [Some(false), None] {
        let judged = |d| super::antivirus(&Ok(vec![]), &d, running, NOW);
        for d in [Ok(None), Err(WmiError::Missing), defender(Some(false))] {
            let p = judged(d);
            assert_eq!(p.standing, Standing::Unknown, "{}", p.says);
            assert!(!p.says.contains("knows of no"), "{}", p.says);
        }
        assert_eq!(judged(defender(Some(true))).standing, Standing::On);
    }
}

/// One that is surely not on, beside one whose state isn't told: that one may be.
#[test]
fn a_second_product_of_unknown_state_isnt_known() {
    for first in [defender_product(ON), product("A", Some(OFF))] {
        let list = Ok(vec![first, product("B", None)]);
        let p = antivirus(&list, &defender(Some(false)));
        assert_eq!(p.standing, Standing::Unknown, "{}", p.says);
        assert!(p.says.contains("B: its state isn't told"), "{}", p.says);
    }
}

fn nets(on: [Option<bool>; 3]) -> Vec<Firewall> {
    on.map(|on| Firewall {
        on,
        by_policy: false,
    })
    .to_vec()
}

const ALL_ON: [Option<bool>; 3] = [Some(true); 3];

#[test]
fn windows_firewall_is_on_only_for_every_network_with_its_service() {
    let none = Ok(vec![]);
    let p = firewall(&nets(ALL_ON), Some(true), &none);
    assert_eq!(p.standing, Standing::On);
    let p = firewall(
        &nets([Some(true), Some(true), Some(false)]),
        Some(true),
        &none,
    );
    assert_eq!(p.standing, Standing::Attention);
    assert_eq!(p.says, "Windows' firewall: off for the public network");
    let p = firewall(&nets([Some(false); 3]), Some(true), &none);
    assert_eq!(p.says, "Windows' firewall: off");
    let p = firewall(&nets(ALL_ON), Some(false), &none);
    assert_eq!(p.standing, Standing::Attention);
    assert!(p.says.contains("its service is stopped"));
}

#[test]
fn a_firewall_windows_doesnt_tell_about_is_unknown() {
    let none = Ok(vec![]);
    for (profiles, service) in [
        (nets(ALL_ON), None),
        (nets([Some(true), None, Some(true)]), Some(true)),
        (nets([None; 3]), Some(true)),
        (vec![], Some(true)),
        (vec![], None),
    ] {
        let p = firewall(&profiles, service, &none);
        assert_eq!(p.standing, Standing::Unknown, "{profiles:?} {service:?}");
    }
}

#[test]
fn another_firewall_that_is_on_counts() {
    let off = nets([Some(false); 3]);
    let other = |state| Ok(vec![product("Example Wall", Some(state))]);
    let p = firewall(&off, Some(true), &other(ON));
    assert_eq!(
        (p.standing, p.says.as_str()),
        (Standing::On, "Example Wall: on")
    );
    let p = firewall(&off, Some(true), &other(OFF));
    assert_eq!(p.standing, Standing::Attention);
    let p = firewall(&off, Some(true), &Err(WmiError::TimedOut));
    assert_eq!(p.standing, Standing::Attention);
    assert!(p.says.ends_with("couldn't be read"), "{}", p.says);
    // A server has no Security Center, and so no other firewall in it.
    let p = firewall(&off, Some(true), &Err(WmiError::Missing));
    assert_eq!(p.says, "Windows' firewall: off");
}

#[test]
fn a_policy_that_switches_the_firewall_off_is_named() {
    let off = [Firewall {
        on: Some(false),
        by_policy: true,
    }; 3];
    let p = firewall(&off, Some(true), &Ok(vec![]));
    assert_eq!(p.says, "Windows' firewall: off (set by a policy)");
}

#[test]
fn the_firewall_programs_are_read_from_windows_answer() {
    let row = |name: Wmi| {
        WmiRow::from([
            ("displayName".to_string(), name),
            ("productState".to_string(), Wmi::Int(ON)),
            ("pathToSignedProductExe".to_string(), Wmi::Null),
        ])
    };
    let got = firewall_programs(&[row(Wmi::Text("Example Wall".into())), row(Wmi::Null)]);
    assert_eq!(
        got,
        [Antivirus {
            name: "Example Wall".into(),
            state: Some(ON),
            exe: None
        }]
    );
}

const WIN7: u32 = 7601;
const WIN81: u32 = 9600;
const WIN11: u32 = 26100;
const DAY: i64 = 86400;
const NOW: i64 = 1_798_000_000;

fn set(how: Option<u32>) -> UpdateSettings {
    UpdateSettings {
        service: Some(3),
        how,
        ..UpdateSettings::default()
    }
}

#[test]
fn updates_are_on_unless_something_switches_them_off() {
    let judged = |s: &UpdateSettings, build| {
        let p = updates(s, build, NOW, None);
        (p.standing, p.says)
    };
    for (settings, build, standing, says) in [
        (set(None), WIN11, Standing::On, "On"),
        (set(Some(4)), WIN7, Standing::On, "On"),
        (
            set(Some(3)),
            WIN81,
            Standing::On,
            "On: Windows asks before it installs them",
        ),
        (
            set(Some(2)),
            WIN11,
            Standing::On,
            "On: Windows asks before it downloads them",
        ),
        (set(Some(1)), WIN7, Standing::Attention, "Off"),
        (
            UpdateSettings {
                service: Some(4),
                ..set(Some(4))
            },
            WIN11,
            Standing::Attention,
            "Off: the update service is switched off",
        ),
        (
            UpdateSettings {
                off_by_policy: true,
                ..set(None)
            },
            WIN11,
            Standing::Attention,
            "Off (set by a policy)",
        ),
        (
            UpdateSettings {
                paused_until: Some(NOW + 3 * DAY),
                ..set(None)
            },
            WIN11,
            Standing::Attention,
            "Paused for 3 days more",
        ),
        // A pause that is over.
        (
            UpdateSettings {
                paused_until: Some(NOW - 1),
                ..set(None)
            },
            WIN11,
            Standing::On,
            "On",
        ),
        (
            set(None),
            WIN7,
            Standing::Unknown,
            "Windows doesn't say how its updates are set",
        ),
        (
            UpdateSettings::default(),
            WIN11,
            Standing::Unknown,
            "Windows doesn't say whether its updates are on",
        ),
    ] {
        assert_eq!(
            judged(&settings, build),
            (standing, says.to_string()),
            "{settings:?}"
        );
    }
}

/// How long ago is told, whatever it is; it changes no judgement.
#[test]
fn when_windows_last_looked_is_told_and_not_judged() {
    let at = |checked| UpdateTimes {
        checked,
        ..UpdateTimes::default()
    };
    let p = updates(&set(None), WIN11, NOW, Some(&at(Some(NOW - 200 * DAY))));
    assert_eq!(p.standing, Standing::On);
    assert_eq!(p.says, "On. Windows last looked for some 200 days ago");
    // None, or a moment that hasn't come: nothing is said.
    for t in [None, Some(NOW + DAY)] {
        assert_eq!(updates(&set(None), WIN11, NOW, Some(&at(t))).says, "On");
    }
}

fn registry(
    values: &'static [(&'static str, &'static str, RegValue)],
) -> impl Fn(&str, &str) -> Option<RegValue> {
    move |key, name| {
        values
            .iter()
            .find(|(k, n, _)| *k == key && *n == name)
            .map(|(_, _, v)| v.clone())
    }
}

#[test]
fn update_settings_are_read_for_each_windows() {
    static VALUES: &[(&str, &str, RegValue)] = &[
        (
            r"SYSTEM\CurrentControlSet\Services\wuauserv",
            "Start",
            RegValue::Dword(3),
        ),
        (
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update",
            "AUOptions",
            RegValue::Dword(1),
        ),
    ];
    let reg = registry(VALUES);
    assert_eq!(update_settings(&reg, WIN7), set(Some(1)));
    // What an upgrade from Windows 7 left behind isn't Windows 11's setting.
    assert_eq!(update_settings(&reg, WIN11), set(None));
    assert_eq!(
        update_settings(&|_, _| None, WIN11),
        UpdateSettings::default()
    );
}

#[test]
fn a_policy_comes_before_windows_own_setting() {
    let policy = r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU";
    let reg = |key: &str, name: &str| match name {
        "AUOptions" if key == policy => Some(RegValue::Dword(4)),
        "AUOptions" => Some(RegValue::Dword(1)),
        "NoAutoUpdate" if key == policy => Some(RegValue::Dword(1)),
        _ => None,
    };
    let got = update_settings(&reg, WIN7);
    assert_eq!((got.how, got.off_by_policy), (Some(4), true));
}

#[test]
fn a_pause_is_read_as_a_moment() {
    let pause = |s: &'static str| {
        move |_: &str, name: &str| {
            (name == "PauseUpdatesExpiryTime").then(|| RegValue::Str(s.into()))
        }
    };
    let read = |s| update_settings(&pause(s), WIN11).paused_until;
    assert_eq!(read("1970-01-02T00:00:01Z"), Some(DAY + 1));
    assert_eq!(read("2026-12-23T04:26:40Z"), Some(NOW));
    for bad in ["", "Z", "soon", "2026-13-01T00:00:00Z", "2026-12-23", "é-Z"] {
        assert_eq!(read(bad), None, "{bad}");
    }
}

#[test]
fn user_account_control_is_on_when_it_asks() {
    let judged = |enabled, consent| {
        uac(&Uac {
            enabled,
            consent,
            secure_desktop: Some(1),
        })
    };
    assert_eq!(judged(Some(1), Some(5)).standing, Standing::On);
    assert_eq!(judged(Some(1), Some(2)).says, "On: always notify");
    assert_eq!(judged(Some(0), Some(5)).says, "Off");
    assert_eq!(judged(Some(1), Some(0)).standing, Standing::Attention);
    assert_eq!(judged(Some(1), None).standing, Standing::Unknown);
    assert_eq!(judged(None, Some(5)).standing, Standing::Unknown);
    assert_eq!(uac_settings(&|_, _| None), Uac::default());
}

/// Settings came with Windows 10; the others have Control Panel's pages.
#[test]
fn each_windows_has_a_page_for_each_protection() {
    for kind in Kind::ALL {
        for build in [WIN7, WIN81] {
            assert!(matches!(page(kind, build), Page::System32(_)), "{kind:?}");
        }
    }
    let ten = |kind| page(kind, WINDOWS_10);
    assert_eq!(
        ten(Kind::Updates),
        Page::Address("ms-settings:windowsupdate")
    );
    assert_eq!(
        ten(Kind::Antivirus),
        Page::Address("ms-settings:windowsdefender")
    );
}
