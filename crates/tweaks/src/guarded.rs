//! Windows' protections and what they live in. Defender, the firewall, updates and the like are
//! never weakened in silence: a tweak that sets something of theirs carries a warning, and one
//! that would turn them off isn't offered at all (docs/debloat.md, "Protections are never turned
//! off"); it can only be the other way round, a protection turned back on.

use crate::model::What;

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

/// Values that turn a protection off by themselves, by name, whatever policy or key they are in.
const VALUES: &[&str] = &[
    "consentpromptbehavioradmin",
    "disableantispyware",
    "disableantivirus",
    "disablebehaviormonitoring",
    "disableblockatfirstseen",
    "disableioavprotection",
    "disablerealtimemonitoring",
    "disablescriptscanning",
    "disablewindowsupdateaccess",
    "donotconnecttowindowsupdateinternetlocations",
    "enablefirewall",
    "enablelua",
    "enablesmartscreen",
    "enablevirtualizationbasedsecurity",
    "hypervisorenforcedcodeintegrity",
    "promptonsecuredesktop",
    "runasppl",
    "smartscreenenabled",
    "tamperprotection",
    "usewuserver",
    "wuserver",
    "wustatusserver",
];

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
        "system\\currentcontrolset\\control\\lsa",
        "belongs to the sign-in's protection",
    ),
    (
        "software\\microsoft\\windows\\currentversion\\policies\\system",
        "belongs to User Account Control",
    ),
];

/// Folders of scheduled tasks a protection or an update runs from.
const TASKS: &[&str] = &[
    "\\microsoft\\windows\\exploitguard\\",
    "\\microsoft\\windows\\updateorchestrator\\",
    "\\microsoft\\windows\\waasmedic\\",
    "\\microsoft\\windows\\windows defender\\",
    "\\microsoft\\windows\\windowsupdate\\",
];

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
            if VALUES.contains(&place.name.to_ascii_lowercase().as_str()) {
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
