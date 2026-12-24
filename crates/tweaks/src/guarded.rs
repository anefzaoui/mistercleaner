//! Windows' protections and what they live in. Defender, the firewall, updates and the like are
//! never weakened in silence: a tweak that sets something of theirs carries a warning, and one
//! that would turn them off isn't offered at all (docs/debloat.md, "Protections are never turned
//! off"); it can only be the other way round, a protection turned back on.

use mcl_changes::{RegValue, StartType};

use crate::model::{Place, Set, What};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Guard {
    No,
    /// Part of a protection: a tweak that sets it has a warning.
    Warn(&'static str),
    /// Turning it is turning a protection off.
    Never(&'static str),
}

/// Services that are protections, or that security updates come through.
const SERVICES: &[&str] = &[
    "bfe",
    "bits",
    "cryptsvc",
    "dosvc",
    "eventlog",
    "mdcoresvc",
    "mpssvc",
    "securityhealthservice",
    "sense",
    "sgrmbroker",
    "trustedinstaller",
    "uhssvc",
    "usosvc",
    "vaultsvc",
    "waasmedicsvc",
    "wdboot",
    "wdfilter",
    "wdnisdrv",
    "wdnissvc",
    "webthreatdefsvc",
    "windefend",
    "wscsvc",
    "wuauserv",
];

/// A value that can turn a protection off by itself, and what it is while the protection is on.
struct Switch {
    /// The end of its key's path, where the name alone says too little; empty: any key.
    key: &'static str,
    name: &'static str,
    /// The numbers (DWORD) that keep the protection on. None: which ones do isn't known well
    /// enough, or it isn't a number, so nobody sets one.
    on: &'static [u32],
    /// Whether the protection is on while the value isn't there.
    absent: bool,
}

const fn v(key: &'static str, name: &'static str, on: &'static [u32], absent: bool) -> Switch {
    Switch {
        key,
        name,
        on,
        absent,
    }
}

#[rustfmt::skip]
const VALUES: &[Switch] = &[
    v("", "alwaysinstallelevated", &[0], true),
    v("", "consentpromptbehavioradmin", &[1, 2, 3, 4, 5], false),
    v("", "disableantispyware", &[0], true),
    v("", "disableantivirus", &[0], true),
    v("", "disablebehaviormonitoring", &[0], true),
    v("", "disableblockatfirstseen", &[0], true),
    v("", "disableioavprotection", &[0], true),
    v("", "disablerealtimemonitoring", &[0], true),
    v("", "disablescriptscanning", &[0], true),
    v("", "disablewindowsupdateaccess", &[0], true),
    v("", "donotconnecttowindowsupdateinternetlocations", &[0], true),
    v("", "enablefirewall", &[1], true),
    v("", "enablelua", &[1], false),
    v("", "enablesmartscreen", &[1], true),
    v("", "enablevirtualizationbasedsecurity", &[1], false),
    v("scenarios\\hypervisorenforcedcodeintegrity", "enabled", &[1], false),
    v("", "fdenytsconnections", &[1], false),
    v("", "hypervisorenforcedcodeintegrity", &[], false),
    v("", "noautoupdate", &[0], true),
    v("", "nodataexecutionprevention", &[0], true),
    v("", "promptonsecuredesktop", &[1], false),
    v("", "restrictdriverinstallationtoadministrators", &[1], true),
    v("", "runasppl", &[1, 2], false),
    v("", "savezoneinformation", &[2], true),
    v("", "scanwithantivirus", &[3], true),
    v("", "setdisableuxwuaccess", &[0], true),
    v("", "smartscreenenabled", &[], false),
    v("", "tamperprotection", &[], false),
    v("", "uselogoncredential", &[0], true),
    v("", "usewuserver", &[0], true),
    v("", "vulnerabledriverblocklistenable", &[1], false),
    v("", "wuserver", &[], true),
    v("", "wustatusserver", &[], true),
];

fn switch(place: &Place) -> Option<&'static Switch> {
    let path = place.key.path.to_ascii_lowercase();
    let name = place.name.to_ascii_lowercase();
    VALUES
        .iter()
        .find(|s| s.name == name && path.ends_with(s.key))
}

/// Keys that belong to a protection, with everything under them.
const KEYS: &[(&str, &str)] = &[
    (
        "software\\policies\\microsoft\\windows defender",
        "belongs to Defender",
    ),
    (
        "software\\microsoft\\windows defender",
        "belongs to Defender",
    ),
    (
        "software\\policies\\microsoft\\microsoft defender",
        "belongs to Defender",
    ),
    (
        "software\\policies\\microsoft\\windowsfirewall",
        "belongs to the firewall",
    ),
    (
        "system\\currentcontrolset\\services\\sharedaccess\\parameters\\firewallpolicy",
        "belongs to the firewall",
    ),
    (
        "software\\policies\\microsoft\\windows\\windowsupdate",
        "belongs to Windows Update",
    ),
    (
        "software\\microsoft\\windowsupdate",
        "belongs to Windows Update",
    ),
    (
        "software\\microsoft\\windows\\currentversion\\windowsupdate",
        "belongs to Windows Update",
    ),
    (
        "system\\currentcontrolset\\control\\deviceguard",
        "belongs to memory integrity",
    ),
    (
        "system\\currentcontrolset\\control\\ci",
        "belongs to the check of drivers",
    ),
    (
        "system\\currentcontrolset\\control\\lsa",
        "belongs to the sign-in's protection",
    ),
    (
        "software\\microsoft\\windows\\currentversion\\policies\\system",
        "belongs to User Account Control",
    ),
];

/// Scheduled tasks a protection or an update runs from: their folders, or how one starts.
const TASKS: &[&str] = &[
    "\\microsoft\\windows\\exploitguard\\",
    "\\microsoft\\windows\\pi\\secure-boot-update",
    "\\microsoft\\windows\\updateorchestrator\\",
    "\\microsoft\\windows\\waasmedic\\",
    "\\microsoft\\windows\\windows defender\\",
    "\\microsoft\\windows\\windowsupdate\\",
];

/// What an ordinary tweak has to have for a step.
pub fn look(what: &What) -> Guard {
    match what {
        What::Service { name, .. } => {
            if SERVICES.contains(&name.to_ascii_lowercase().as_str()) {
                Guard::Never("is a protection's service, or one updates need")
            } else {
                Guard::No
            }
        }
        What::Task { path, .. } => {
            let path = path.to_ascii_lowercase();
            if TASKS.iter().any(|t| path.starts_with(t)) {
                Guard::Never("is a protection's task, or one updates need")
            } else {
                Guard::No
            }
        }
        What::Value { place, .. } => {
            if switch(place).is_some() {
                return Guard::Never("turns a protection off");
            }
            let path = format!("{}\\", place.key.path.to_ascii_lowercase());
            // A protected service's own key: whatever is set in it.
            if let Some(rest) = path.strip_prefix("system\\currentcontrolset\\services\\")
                && let Some((service, _)) = rest.split_once('\\')
                && SERVICES.contains(&service)
            {
                return Guard::Never("is in the key of a protection's service");
            }
            KEYS.iter()
                .find(|(k, _)| path.starts_with(&format!("{k}\\")))
                .map_or(Guard::No, |(_, why)| Guard::Warn(why))
        }
    }
}

/// Whether a step of a tweak of the kind "protection" does turn that protection on, and never makes
/// it weaker: "on" is a state known here to protect, and so is each stronger one, so that a PC that
/// has more isn't brought down to it. Anything else is refused, with why.
pub fn turns_on(what: &What) -> Result<(), String> {
    match what {
        What::Service {
            name, on, also_on, ..
        } => {
            if !SERVICES.contains(&name.to_ascii_lowercase().as_str()) {
                return Err("isn't a protection's service that is known here".to_owned());
            }
            let counts = |s: StartType| *on == s || also_on.contains(&s);
            if counts(StartType::Disabled) {
                return Err("would turn the protection off: on can't be disabled".to_owned());
            }
            // From the strongest down: a hole above the weakest one that counts would be lowered.
            let order = [
                StartType::Automatic,
                StartType::AutomaticDelayed,
                StartType::Manual,
            ];
            let weakest = order.iter().rposition(|s| counts(*s)).unwrap_or(0);
            if !order[..=weakest].iter().all(|s| counts(*s)) {
                return Err("starts sooner on some PCs: name that in also-on".to_owned());
            }
            Ok(())
        }
        What::Task { path, on } => {
            let path = path.to_ascii_lowercase();
            if !TASKS.iter().any(|t| path.starts_with(t)) {
                Err("isn't a protection's task that is known here".to_owned())
            } else if !on {
                Err("would turn the protection off: on can't be disabled".to_owned())
            } else {
                Ok(())
            }
        }
        What::Value {
            place, on, also_on, ..
        } => {
            let Some(switch) = switch(place) else {
                return Err(
                    "isn't a protection's value whose safe side is known here (guarded.rs)"
                        .to_owned(),
                );
            };
            let safe: Vec<Set> = (switch.on.iter())
                .map(|n| Set::Value(RegValue::dword(*n)))
                .collect();
            let protects =
                |set: &Set| safe.contains(set) || (switch.absent && *set == Set::NoValue);
            if let Some(set) = std::iter::once(on).chain(also_on).find(|s| !protects(s)) {
                return Err(format!(
                    "would turn the protection off, or isn't known not to: {set}"
                ));
            }
            match safe.iter().find(|s| *on != **s && !also_on.contains(s)) {
                Some(set) => Err(format!("protects at {set} too: name that in also-on")),
                None => Ok(()),
            }
        }
    }
}
