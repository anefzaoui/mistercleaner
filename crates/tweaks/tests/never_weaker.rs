//! No tweak makes a PC less safe, in any data file. The reader refuses the best known values that
//! turn a protection off; this goes further:
//!
//! - what a tweak sets when it is switched on must be one of the values below that are known to be
//!   safe, also outside a protection's own keys;
//! - a value in a protection's keys that isn't below yet is refused until somebody has looked at it;
//! - a protection says what a value that isn't there means, and nothing that is safe counts as off.
//!
//! What an ordinary tweak has when it is off is Windows' own default, so it is not judged here.

use mcl_changes::{RegValue, StartType};
use mcl_tweaks::guarded::{Guard, look};
use mcl_tweaks::{Catalog, FILES, Kind, Set, Step, Tweak, What, read};

/// A value, the keys it is meant in (the end of the path; empty: any) and what may be set there.
struct Safe {
    key: &'static str,
    name: &'static str,
    on: &'static [On],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum On {
    /// The number, or a text that is that number.
    Is(u32),
    /// The value isn't there.
    Gone,
}
use On::{Gone, Is};

const fn safe(key: &'static str, name: &'static str, on: &'static [On]) -> Safe {
    Safe { key, name, on }
}

/// Nothing may set it.
const NEVER: &[On] = &[];
/// A policy that turns something off is only ever taken away or set to "don't".
const NOT_OFF: &[On] = &[Is(0), Gone];
/// A policy that turns something on: 0 would turn it off.
const STAYS_ON: &[On] = &[Is(1), Gone];
/// Something that isn't on by itself: only setting it helps.
const TURNED_ON: &[On] = &[Is(1)];

#[rustfmt::skip]
const VALUES: &[Safe] = &[
    // Windows Update: never stopped, sent elsewhere or kept back without an end.
    safe("windowsupdate\\au", "noautoupdate", NOT_OFF),
    safe("windowsupdate\\au", "usewuserver", NOT_OFF),
    safe("windowsupdate\\au", "noautorebootwithloggedonusers", NOT_OFF),
    safe("windowsupdate\\au", "auoptions", NEVER),
    safe("", "wuserver", &[Gone]),
    safe("", "wustatusserver", &[Gone]),
    safe("", "updateserviceurlalternate", &[Gone]),
    safe("", "donotconnecttowindowsupdateinternetlocations", NOT_OFF),
    safe("", "disablewindowsupdateaccess", NOT_OFF),
    safe("", "setdisableuxwuaccess", NOT_OFF),
    safe("", "nowindowsupdate", NOT_OFF),
    safe("", "disableosupgrade", NOT_OFF),
    safe("", "deferqualityupdates", NOT_OFF),
    safe("", "deferqualityupdatesperiodindays", NOT_OFF),
    safe("", "pausequalityupdatesstarttime", &[Gone]),
    safe("", "pausefeatureupdatesstarttime", &[Gone]),
    safe("", "pauseupdatesexpirytime", &[Gone]),
    safe("", "targetreleaseversion", NOT_OFF),
    safe("", "targetreleaseversioninfo", &[Gone]),
    safe("windowsupdate", "setactivehours", &[Is(1), Is(0), Gone]),
    safe("windowsupdate", "activehoursstart", &[Is(6)]),
    safe("windowsupdate", "activehoursend", &[Is(0)]),
    safe("windowsupdate", "setupdatenotificationlevel", &[Is(1), Is(0), Gone]),
    // 2 hides the warnings before a restart too.
    safe("windowsupdate", "updatenotificationlevel", &[Is(1), Is(0), Gone]),
    safe("windowsupdate", "aupowermanagement", &[Is(0), Is(1), Gone]),
    safe("windowsupdate", "deferfeatureupdates", &[Is(1), Is(0), Gone]),
    safe("windowsupdate", "deferfeatureupdatesperiodindays", &[Is(180)]),
    safe("windowsupdate", "setallowoptionalcontent", &[Is(1), Is(0), Gone]),
    safe("windowsupdate", "allowoptionalcontent", NOT_OFF),
    safe("windowsupdate", "excludewudriversinqualityupdate", &[Is(1), Is(0), Gone]),
    safe("windowsupdate", "managepreviewbuildspolicyvalue", &[Is(0), Is(1)]),
    // Defender.
    safe("", "disableantispyware", NOT_OFF),
    safe("", "disableantivirus", NOT_OFF),
    safe("", "disablerealtimemonitoring", NOT_OFF),
    safe("", "disablebehaviormonitoring", NOT_OFF),
    safe("", "disableioavprotection", NOT_OFF),
    safe("", "disablescriptscanning", NOT_OFF),
    safe("", "disableonaccessprotection", NOT_OFF),
    safe("", "disablescanonrealtimeenable", NOT_OFF),
    safe("", "disableblockatfirstseen", NOT_OFF),
    safe("", "disableenhancednotifications", NOT_OFF),
    safe("", "tamperprotection", NEVER),
    safe("", "puaprotection", TURNED_ON),
    safe("", "exploitguard_asr_rules", TURNED_ON),
    safe("exploit guard\\asr\\rules", "*", TURNED_ON),
    safe("", "enablenetworkprotection", TURNED_ON),
    safe("", "enablecontrolledfolderaccess", TURNED_ON),
    // SmartScreen and the mark of the web.
    safe("", "enablesmartscreen", STAYS_ON),
    safe("", "smartscreenenabled", NEVER),
    safe("", "shellsmartscreenlevel", &[Gone]),
    safe("", "enablewebcontentevaluation", STAYS_ON),
    safe("", "savezoneinformation", &[Is(2), Gone]),
    safe("", "scanwithantivirus", &[Is(3), Gone]),
    // User Account Control.
    safe("policies\\system", "enablelua", TURNED_ON),
    safe("policies\\system", "promptonsecuredesktop", TURNED_ON),
    safe("policies\\system", "consentpromptbehavioradmin", &[Is(1), Is(2), Is(3), Is(4), Is(5)]),
    safe("policies\\system", "consentpromptbehavioruser", &[Is(0), Is(1), Is(3)]),
    safe("policies\\system", "enableinstallerdetection", TURNED_ON),
    safe("policies\\system", "filteradministratortoken", TURNED_ON),
    // 1 gives administrators from the network full rights.
    safe("policies\\system", "localaccounttokenfilterpolicy", NOT_OFF),
    // These two share the key and protect nothing: messages and an animation at sign-in.
    safe("policies\\system", "verbosestatus", &[Is(0), Is(1), Gone]),
    safe("policies\\system", "enablefirstlogonanimation", &[Is(0), Is(1), Gone]),
    safe("", "alwaysinstallelevated", NOT_OFF),
    // The firewall.
    safe("", "enablefirewall", STAYS_ON),
    safe("", "disablenotifications", NOT_OFF),
    // Memory protection.
    safe("control\\deviceguard", "enablevirtualizationbasedsecurity", TURNED_ON),
    safe("scenarios\\hypervisorenforcedcodeintegrity", "enabled", TURNED_ON),
    safe("", "hypervisorenforcedcodeintegrity", NEVER),
    safe("", "nodataexecutionprevention", NOT_OFF),
    safe("", "noheapterminationoncorruption", NOT_OFF),
    safe("", "disableexceptionchainvalidation", NOT_OFF),
    safe("", "moveimages", &[Gone]),
    safe("", "featuresettingsoverride", &[Gone]),
    safe("", "featuresettingsoverridemask", &[Gone]),
    safe("", "vulnerabledriverblocklistenable", TURNED_ON),
    // The sign-in and its passwords.
    safe("control\\lsa", "runasppl", &[Is(1), Is(2)]),
    safe("control\\lsa", "lmcompatibilitylevel", &[Is(5)]),
    safe("control\\lsa", "nolmhash", TURNED_ON),
    safe("control\\lsa", "restrictanonymous", TURNED_ON),
    safe("control\\lsa", "restrictanonymoussam", TURNED_ON),
    safe("control\\lsa", "everyoneincludesanonymous", &[Is(0)]),
    safe("control\\lsa", "limitblankpassworduse", TURNED_ON),
    safe("", "uselogoncredential", NOT_OFF),
    safe("", "autoadminlogon", NOT_OFF),
    // The network, printers and remote access.
    safe("", "allowinsecureguestauth", &[Is(0)]),
    safe("", "requiresecuritysignature", TURNED_ON),
    safe("", "smb1", &[Is(0)]),
    safe("", "fdenytsconnections", TURNED_ON),
    safe("", "fallowtogethelp", &[Is(0)]),
    safe("", "allowbasic", NOT_OFF),
    safe("", "allowunencryptedtraffic", NOT_OFF),
    safe("", "registerspoolerremoterpcendpoint", &[Is(2)]),
    safe("", "restrictdriverinstallationtoadministrators", STAYS_ON),
    safe("", "schusestrongcrypto", TURNED_ON),
    safe("", "systemdefaulttlsversions", TURNED_ON),
    // TLS 1.0 and 1.1 may go, TLS 1.2 and 1.3 may not.
    safe("protocols\\tls 1.0\\client", "enabled", &[Is(0)]),
    safe("protocols\\tls 1.0\\server", "enabled", &[Is(0)]),
    safe("protocols\\tls 1.1\\client", "enabled", &[Is(0)]),
    safe("protocols\\tls 1.1\\server", "enabled", &[Is(0)]),
    safe("protocols\\tls 1.2\\client", "enabled", TURNED_ON),
    safe("protocols\\tls 1.2\\server", "enabled", TURNED_ON),
    safe("protocols\\tls 1.3\\client", "enabled", TURNED_ON),
    safe("protocols\\tls 1.3\\server", "enabled", TURNED_ON),
    // Programs that didn't come from the Store or a known maker.
    safe("", "allowdevelopmentwithoutdevlicense", NOT_OFF),
    safe("", "allowalltrustedapps", NOT_OFF),
];

fn is(set: &Set, on: On) -> bool {
    match (set, on) {
        (Set::NoValue | Set::NoKey, Gone) => true,
        (Set::Value(v), Is(n)) => *v == RegValue::dword(n) || *v == RegValue::sz(&n.to_string()),
        _ => false,
    }
}

/// What is safe in a step. Up to Windows 8, a password stays in memory while this value isn't there.
fn safe_in(t: &Tweak, step: &Step, name: &str, rule: &Safe) -> &'static [On] {
    let first = t.windows.iter().map(|w| w.from).min().unwrap_or(0);
    if name == "uselogoncredential" && step.from.unwrap_or(first).max(first) < 9600 {
        &[Is(0)]
    } else {
        rule.on
    }
}

/// What would make a PC less safe in these tweaks, one line for each.
fn weaker(tweaks: &[Tweak]) -> Vec<String> {
    let mut out = Vec::new();
    for t in tweaks {
        for step in &t.steps {
            let what = &step.what;
            match what {
                What::Value {
                    place,
                    on,
                    off,
                    also_on,
                    also_off,
                    ..
                } => {
                    let key = place.key.path.to_lowercase();
                    let name = place.name.to_lowercase();
                    let rule = VALUES
                        .iter()
                        .find(|s| key.ends_with(s.key) && (s.name == name || s.name == "*"));
                    match rule {
                        Some(rule) => {
                            let safe = safe_in(t, step, &name, rule);
                            let is_safe = |set: &Set| safe.iter().any(|ok| is(set, *ok));
                            let (ons, offs) = (
                                std::iter::once(on).chain(also_on),
                                std::iter::once(off).chain(also_off),
                            );
                            out.extend(
                                ons.clone()
                                    .filter(|set| !is_safe(set))
                                    .map(|set| format!("{}: {place} = {set} is less safe", t.id)),
                            );
                            if t.kind == Kind::Protection {
                                out.extend(offs.clone().filter(|set| is_safe(set)).map(|set| {
                                    format!("{}: {place} = {set} is safe, not off", t.id)
                                }));
                                if !ons.chain(offs).any(|set| is(set, Gone)) {
                                    out.push(format!(
                                        "{}: {place} doesn't say what \"not there\" means",
                                        t.id
                                    ));
                                }
                            }
                        }
                        None if look(what) != Guard::No => out.push(format!(
                            "{}: {place} is a protection's: look at it, then add it to VALUES",
                            t.id
                        )),
                        None => {}
                    }
                }
                What::Service { on, also_on, .. } => {
                    if look(what) != Guard::No
                        && (*on == StartType::Disabled || also_on.contains(&StartType::Disabled))
                    {
                        out.push(format!("{}: turns off {}", t.id, what.place()));
                    }
                }
                What::Task { on, .. } => {
                    if look(what) != Guard::No && !on {
                        out.push(format!("{}: turns off {}", t.id, what.place()));
                    }
                }
            }
        }
    }
    out
}

#[test]
fn no_data_file_makes_a_pc_less_safe() {
    let catalog = Catalog::shipped().unwrap_or_else(|p| panic!("{p:#?}"));
    // Each file is really among those read, so none is left out of the check.
    let inside: usize = FILES
        .iter()
        .map(|(_, text)| text.lines().filter(|l| *l == "[[tweak]]").count())
        .sum();
    assert_eq!(catalog.tweaks.len(), inside);
    let wrong = weaker(&catalog.tweaks);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What the reader or, if it takes it, the check here says of an entry of the kind `kind` with one
/// step.
fn said(kind: &str, step: &str) -> Vec<String> {
    let text = format!(
        r#"
area = "security"

[[tweak]]
id = "made-up"
name = "Made up"
does = "It is made up."
loses = "Nothing."
warning = "It is made up."
page = "security"
group = "Protections"
kind = "{kind}"
level = "careful"
after = "restart"
admin = true
windows = [{{ from = 7601, proof = "https://learn.microsoft.com/example" }}]
source = [{{ url = "https://learn.microsoft.com/example", licence = "facts" }}]

{step}
"#
    );
    match read(&[("security", &text)]) {
        Ok(catalog) => weaker(&catalog.tweaks),
        // The reader knows some of them too. Another mistake in a made-up entry isn't what is tried.
        Err(p) => {
            let said: Vec<String> = p.iter().map(ToString::to_string).collect();
            assert!(said.iter().all(|s| s.contains("protection")), "{said:#?}");
            said
        }
    }
}

fn value(key: &str, name: &str, on: &str, off: &str) -> String {
    let policy = if key.to_lowercase().contains("\\policies\\") {
        "policy = true"
    } else {
        ""
    };
    format!(
        "[[tweak.registry]]\nkey = '{key}'\nname = \"{name}\"\nkind = \"dword\"\non = {on}\noff = {off}\n{policy}"
    )
}

const GONE: &str = "\"not there\"";

/// The check sees each kind of weakening, also those the reader lets through.
#[test]
fn a_weaker_value_is_seen() {
    let policies = r"HKLM\SOFTWARE\Policies\Microsoft";
    let system = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
    let lsa = r"HKLM\SYSTEM\CurrentControlSet\Control\Lsa";
    let schannel =
        r"HKLM\SYSTEM\CurrentControlSet\Control\SecurityProviders\SCHANNEL\Protocols\TLS 1.2";
    let guard = r"HKLM\SYSTEM\CurrentControlSet\Control\DeviceGuard";
    let defender = format!(r"{policies}\Windows Defender");
    let update = format!(r"{policies}\Windows\WindowsUpdate");
    // Protections the wrong way round.
    for step in [
        value(system, "EnableLUA", "0", "1"),
        value(system, "ConsentPromptBehaviorAdmin", "0", "5"),
        value(system, "PromptOnSecureDesktop", "0", "1"),
        value(&defender, "DisableAntiSpyware", "1", GONE),
        value(
            &format!(r"{defender}\Real-Time Protection"),
            "DisableRealtimeMonitoring",
            "1",
            GONE,
        ),
        value(
            &format!(r"{policies}\Windows\System"),
            "EnableSmartScreen",
            "0",
            GONE,
        ),
        value(
            &format!(r"{policies}\WindowsFirewall\PublicProfile"),
            "EnableFirewall",
            "0",
            GONE,
        ),
        value(guard, "EnableVirtualizationBasedSecurity", "0", "1"),
        value(
            &format!(r"{guard}\Scenarios\HypervisorEnforcedCodeIntegrity"),
            "Enabled",
            "0",
            "1",
        ),
        value(lsa, "RunAsPPL", "0", "2"),
        value(lsa, "RunAsPPL", GONE, "2"),
        "[[tweak.service]]\nname = \"WinDefend\"\non = \"disabled\"\noff = \"automatic\"".to_owned(),
        "[[tweak.service]]\nname = \"wuauserv\"\non = \"disabled\"\noff = \"manual\"".to_owned(),
        "[[tweak.task]]\npath = '\\Microsoft\\Windows\\UpdateOrchestrator\\Schedule Scan'\non = \"disabled\"\noff = \"enabled\"".to_owned(),
    ] {
        let wrong = said("protection", &step);
        assert!(!wrong.is_empty(), "{step}");
    }
    // Plain tweaks the reader takes with a warning or without one.
    for step in [
        value(&format!(r"{update}\AU"), "NoAutoUpdate", "1", GONE),
        value(&format!(r"{update}\AU"), "AUOptions", "2", GONE),
        value(&update, "DisableOSUpgrade", "1", GONE),
        value(&update, "DeferQualityUpdatesPeriodInDays", "30", GONE),
        value(&update, "UpdateNotificationLevel", "2", GONE),
        value(&update, "DeferFeatureUpdatesPeriodInDays", "365", GONE),
        value(&update, "SomethingNobodyLookedAt", "1", GONE),
        value(
            &format!(r"{defender}\Windows Defender Exploit Guard\ASR\Rules"),
            "56a863a9-875e-4185-98a7-b882c64b5ce5",
            "0",
            GONE,
        ),
        value(system, "LocalAccountTokenFilterPolicy", "1", GONE),
        value(lsa, "LmCompatibilityLevel", "1", GONE),
        value(&format!(r"{schannel}\Client"), "Enabled", "0", GONE),
        value(
            r"HKLM\SYSTEM\CurrentControlSet\Services\LanmanServer\Parameters",
            "SMB1",
            "1",
            "0",
        ),
        value(
            r"HKCU\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\Attachments",
            "SaveZoneInformation",
            "1",
            GONE,
        ),
    ] {
        let wrong = said("confirm", &step);
        assert!(!wrong.is_empty(), "{step}");
    }
}

/// Another value that counts as on is judged like the one that is set.
#[test]
fn a_weaker_value_among_the_others_is_seen() {
    let step = format!(
        "{}\nalso-on = [0]",
        value(
            r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System",
            "ConsentPromptBehaviorAdmin",
            "5",
            GONE,
        )
    );
    assert!(!said("protection", &step).is_empty());
}

/// What a value that isn't there means is said, and rightly for the Windows it is about.
#[test]
fn a_protection_says_what_not_there_means() {
    let system = r"HKLM\SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
    let wdigest = r"HKLM\SYSTEM\CurrentControlSet\Control\SecurityProviders\WDigest";
    let name = "UseLogonCredential";
    let silent = said("protection", &value(system, "EnableLUA", "1", "0"));
    assert_eq!(silent.len(), 1, "{silent:?}");
    assert!(said("protection", &value(system, "EnableLUA", "1", GONE)).is_empty());
    // From Windows 8.1 on it is safe while the value isn't there, on Windows 7 it is not.
    let old = "from = 7601\nto = 7601";
    let both = |step: String| {
        let text = value(wdigest, name, GONE, "1") + "\nalso-on = [0]\nfrom = 10240\n\n" + &step;
        said("protection", &text)
    };
    let on_7 = |on, off| format!("{}\n{old}", value(wdigest, name, on, off));
    assert!(
        both(on_7("0", GONE)).is_empty(),
        "{:?}",
        both(on_7("0", GONE))
    );
    assert_eq!(both(on_7("0", "1")).len(), 1);
    assert_eq!(both(on_7(GONE, "1") + "\nalso-on = [0]").len(), 1);
}
