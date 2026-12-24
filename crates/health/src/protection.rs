//! Whether Windows' protections are on, as Windows itself reports them: the antivirus, the
//! firewall, Windows' updates and User Account Control.
//!
//! The facts are System Info's (`mcl_sysinfo::os_more`) and a few settings more, which [`uac`],
//! [`updates`] and [`firewall_programs`] take from what the app read. Each judgement keeps one
//! rule: a protection is on only when Windows said so. No answer, or half of one, is
//! [`Standing::Unknown`] with the reason, never on.
//!
//! Mister Cleaner changes none of them: [`page`] names Windows' own page for it.

use mcl_sysinfo::cpu::RegValue;
use mcl_sysinfo::os::{Uac, Wmi, WmiError, WmiRow, uac_text};
use mcl_sysinfo::os_more::{
    Antivirus, Defender, Firewall, PROFILES, UpdateTimes, age, antivirus_text, security_program,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Antivirus,
    Firewall,
    Updates,
    Uac,
}

impl Kind {
    pub const ALL: [Kind; 4] = [Kind::Antivirus, Kind::Firewall, Kind::Updates, Kind::Uac];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Antivirus => "Antivirus",
            Kind::Firewall => "Firewall",
            Kind::Updates => "Windows updates",
            Kind::Uac => "User Account Control",
        }
    }

    /// What it is for, in a sentence.
    pub fn means(self) -> &'static str {
        match self {
            Kind::Antivirus => "Looks for harmful programs",
            Kind::Firewall => "Decides which programs other computers may reach",
            Kind::Updates => "Brings Windows' own repairs",
            Kind::Uac => "Asks before a program may change the whole PC",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    On,
    /// Off, or on with something missing.
    Attention,
    /// Windows didn't say.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Protection {
    pub kind: Kind,
    pub standing: Standing,
    /// What Windows says of it, in words.
    pub says: String,
    /// The program that does it, when Windows names one, for its icon.
    pub program: Option<String>,
}

impl Protection {
    fn new(kind: Kind, standing: Standing, says: impl Into<String>) -> Protection {
        Protection {
            kind,
            standing,
            says: says.into(),
            program: None,
        }
    }

    fn by(mut self, program: Option<String>) -> Protection {
        self.program = program;
        self
    }

    /// One Windows gave no answer about before the page stopped waiting.
    pub fn unanswered(kind: Kind) -> Protection {
        Protection::new(kind, Standing::Unknown, "Windows didn't answer in time")
    }
}

/// Security Center's word on whether a product is on, from its state number.
fn is_on(state: i64) -> Option<bool> {
    match (state >> 12) & 0xF {
        1 => Some(true),
        0 | 2 | 3 => Some(false),
        _ => None,
    }
}

fn is_up_to_date(state: i64) -> bool {
    (state >> 4) & 0xF == 0
}

/// What Defender says of itself.
enum Word {
    On,
    /// On, without a word on how old its signatures are.
    AgeUntold,
    /// Off, or on with old signatures: which.
    Look(String),
    /// It is there, or may be, and doesn't say.
    Silent,
    /// Windows 7 and servers without it.
    Absent,
}

/// Signatures older than this are out of date, as Windows counts them unless a policy says other.
const OLD: i64 = 7 * 86_400;

fn defenders_word(defender: &Result<Option<Defender>, WmiError>, now: i64) -> Word {
    let d = match defender {
        Ok(Some(d)) => d,
        Ok(None) | Err(WmiError::Missing) => return Word::Absent,
        Err(_) => return Word::Silent,
    };
    if d.service == Some(false) || d.antivirus == Some(false) {
        return Word::Look("its antivirus is off".into());
    }
    match (d.realtime, d.updated) {
        (Some(false), _) => Word::Look("real-time protection is off".into()),
        (None, _) => Word::Silent,
        (Some(true), None) => Word::AgeUntold,
        (Some(true), Some(t)) if now - t > OLD => {
            Word::Look(format!("on, but its signatures are {} old", age(now - t)))
        }
        (Some(true), Some(_)) => Word::On,
    }
}

/// Defender in Security Center's list: it names its page in Windows Security, on Windows 8.1 and
/// the first Windows 10 its old window.
fn is_defender(p: &Antivirus) -> bool {
    p.exe.as_deref().is_some_and(|exe| {
        let exe = exe.trim_matches('"').to_ascii_lowercase();
        exe == security_program("windowsdefender:").to_ascii_lowercase()
            || exe.ends_with(r"\windows defender\msascui.exe")
    })
}

/// The antivirus at `now`: Security Center's `products`, whether its service (`wscsvc`) runs, and
/// Defender's own word on itself.
pub fn antivirus(
    products: &Result<Vec<Antivirus>, WmiError>,
    defender: &Result<Option<Defender>, WmiError>,
    center: Option<bool>,
    now: i64,
) -> Protection {
    let new = |standing, says: String| Protection::new(Kind::Antivirus, standing, says);
    let defenders = |standing, says: String| {
        new(standing, format!("Microsoft Defender: {says}"))
            .by(Some(security_program("windowsdefender:")))
    };
    const UNTOLD: &str = "on, but it doesn't say how old its signatures are";
    let word = defenders_word(defender, now);
    let products = match products {
        Ok(products) if !products.is_empty() => products,
        // An empty list says something only while the Security Center runs: it starts late.
        Ok(_) => {
            let empty = "Windows' list of antivirus programs is empty";
            let runs = center == Some(true);
            return match word {
                Word::On => defenders(Standing::On, format!("on, as it says itself. {empty}")),
                Word::AgeUntold => defenders(Standing::Unknown, format!("{UNTOLD}. {empty}")),
                Word::Look(why) if runs => defenders(
                    Standing::Attention,
                    format!("{why}. Windows knows of no other antivirus on this PC"),
                ),
                Word::Look(why) => defenders(
                    Standing::Unknown,
                    format!("{why}. {empty}, and its Security Center isn't known to run"),
                ),
                Word::Absent if runs => new(
                    Standing::Attention,
                    "Windows knows of no antivirus on this PC".into(),
                ),
                Word::Silent if runs => new(
                    Standing::Unknown,
                    format!("{empty}, and Microsoft Defender doesn't say whether it is on"),
                ),
                Word::Absent | Word::Silent => new(
                    Standing::Unknown,
                    format!("{empty}, and its Security Center isn't known to run"),
                ),
            };
        }
        // No Security Center (Windows Server), or no answer: Defender may still tell.
        Err(why) => {
            return match word {
                Word::On => defenders(Standing::On, "on".into()),
                Word::AgeUntold => defenders(Standing::Unknown, UNTOLD.into()),
                Word::Look(look) if *why == WmiError::Missing => {
                    defenders(Standing::Attention, look)
                }
                _ => new(
                    Standing::Unknown,
                    format!("Windows' list of antivirus programs: {}", why.why()),
                ),
            };
        }
    };

    let said = |p: &Antivirus| match p.state {
        Some(state) => format!("{}: {}", p.name, antivirus_text(state)),
        None => format!("{}: its state isn't told", p.name),
    };
    let of = |p: &Antivirus, standing| new(standing, said(p)).by(p.exe.clone());
    let fresh = |p: &Antivirus| p.state.is_some_and(is_up_to_date);
    let on: Vec<&Antivirus> = products
        .iter()
        .filter(|p| p.state.and_then(is_on) == Some(true))
        .collect();
    // One that is on and up to date is enough. Defender may be called on while it says otherwise.
    let doubted = |p: &Antivirus| match &word {
        Word::Look(why) if is_defender(p) => Some(why),
        _ => None,
    };
    if let Some(p) = on.iter().find(|p| fresh(p) && doubted(p).is_none()) {
        return of(p, Standing::On);
    }
    let own = products.iter().find(|p| is_defender(p));
    let listed = |p: &Antivirus| format!("In Windows' list, {}", said(p));
    let judged = if let Some((p, why)) = on.iter().find_map(|p| Some((*p, doubted(p)?))) {
        new(Standing::Attention, format!("{}: {why}", p.name)).by(p.exe.clone())
    } else if let Some(p) = on.first() {
        of(p, Standing::Attention)
    } else {
        // None in the list is on: Defender may be, by its own word. Its age may be the list's.
        let itself = |p| format!("on, as it says itself. {}", listed(p));
        match (&word, own) {
            (Word::On | Word::AgeUntold, Some(p)) if fresh(p) => {
                return defenders(Standing::On, itself(p));
            }
            (Word::On, None) => return defenders(Standing::On, itself(&products[0])),
            (Word::On | Word::AgeUntold, Some(p)) => defenders(Standing::Attention, itself(p)),
            (Word::AgeUntold, None) => {
                let says = format!("{UNTOLD}. {}", listed(&products[0]));
                return defenders(Standing::Unknown, says);
            }
            _ => of(&products[0], Standing::Attention),
        }
    };
    // None is surely on: one whose state Windows doesn't tell may be.
    match products.iter().find(|p| p.state.and_then(is_on).is_none()) {
        Some(p) if judged.says == said(p) => of(p, Standing::Unknown),
        Some(p) => {
            new(Standing::Unknown, format!("{}. {}", judged.says, said(p))).by(judged.program)
        }
        None => judged,
    }
}

/// Security Center's firewall programs (`root\SecurityCenter2`), Windows' own not among them.
pub const FIREWALLS: (&str, &str) = (
    r"root\SecurityCenter2",
    "SELECT displayName, productState, pathToSignedProductExe FROM FirewallProduct",
);

/// The firewall programs in the answer to [`FIREWALLS`]: name, state and program, as an
/// antivirus's.
pub fn firewall_programs(rows: &[WmiRow]) -> Vec<Antivirus> {
    rows.iter()
        .take(16)
        .filter_map(|r| {
            Some(Antivirus {
                name: r.get("displayName").and_then(Wmi::text)?,
                state: r.get("productState").and_then(Wmi::int),
                exe: r
                    .get("pathToSignedProductExe")
                    .and_then(Wmi::text)
                    .map(|p| security_program(&p)),
            })
        })
        .collect()
}

/// The firewall: Windows' own (`profiles` in the order of [`PROFILES`], and whether its `service`
/// runs), or another program's.
pub fn firewall(
    profiles: &[Firewall],
    service: Option<bool>,
    others: &Result<Vec<Antivirus>, WmiError>,
) -> Protection {
    let new = |standing, says: String| Protection::new(Kind::Firewall, standing, says);
    let state = |want: Option<bool>| {
        PROFILES
            .iter()
            .enumerate()
            .filter(move |(i, _)| profiles.get(*i).and_then(|p| p.on) == want)
            .map(|(_, (name, ..))| name.to_lowercase())
            .collect::<Vec<_>>()
    };
    let (off, untold) = (state(Some(false)), state(None));
    if service == Some(true) && off.is_empty() && untold.is_empty() {
        return new(
            Standing::On,
            "Windows' firewall: on for every kind of network".into(),
        );
    }
    // Another firewall switches Windows' own off when it takes over.
    let other = others
        .iter()
        .flatten()
        .find(|p| p.state.and_then(is_on) == Some(true));
    if let Some(p) = other {
        return new(Standing::On, format!("{}: on", p.name)).by(p.exe.clone());
    }
    let by_policy = profiles.iter().any(|p| p.on == Some(false) && p.by_policy);
    let says = if service == Some(false) {
        "Windows' firewall: off, its service is stopped".to_string()
    } else if !off.is_empty() {
        let set = if by_policy { " (set by a policy)" } else { "" };
        if off.len() == PROFILES.len() {
            format!("Windows' firewall: off{set}")
        } else {
            format!(
                "Windows' firewall: off for the {}{set}",
                off.join(" and the ")
            )
        }
    } else if service.is_none() {
        return new(
            Standing::Unknown,
            "Windows doesn't say whether its firewall runs".into(),
        );
    } else {
        return new(
            Standing::Unknown,
            format!(
                "Windows doesn't say whether its firewall is on for the {}",
                untold.join(" and the ")
            ),
        );
    };
    // Off is what Windows said; that nothing else does the job isn't known then.
    let says = match others {
        Ok(_) | Err(WmiError::Missing) => says,
        Err(_) => format!("{says}. Whether another firewall is on couldn't be read"),
    };
    new(Standing::Attention, says)
}

/// Gives a value under HKEY_LOCAL_MACHINE, by its key and name.
pub type Reg<'a> = &'a dyn Fn(&str, &str) -> Option<RegValue>;

fn number(reg: Reg, key: &str, value: &str) -> Option<u32> {
    match reg(key, value)? {
        RegValue::Dword(n) => Some(n),
        _ => None,
    }
}

/// How Windows' updates are set.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateSettings {
    /// The update service's start type (4: switched off); none when it couldn't be read.
    pub service: Option<u32>,
    /// A policy switches automatic updates off.
    pub off_by_policy: bool,
    /// What is done by itself, as the policy says, else as Windows 7 and 8.1 are set (1 nothing,
    /// 2 told, 3 downloaded, 4 installed).
    pub how: Option<u32>,
    /// Paused until then (seconds since 1970), Windows 10 and 11.
    pub paused_until: Option<i64>,
}

/// Windows 10's first build.
const WINDOWS_10: u32 = 10240;

/// Reads [`UpdateSettings`] on the Windows of `build`.
pub fn update_settings(reg: Reg, build: u32) -> UpdateSettings {
    let policy = r"SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU";
    let own = r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update";
    let settings = r"SOFTWARE\Microsoft\WindowsUpdate\UX\Settings";
    let ten = build >= WINDOWS_10;
    UpdateSettings {
        service: number(reg, r"SYSTEM\CurrentControlSet\Services\wuauserv", "Start"),
        off_by_policy: number(reg, policy, "NoAutoUpdate") == Some(1),
        how: number(reg, policy, "AUOptions").or_else(|| {
            // Windows 10 and 11 have no such setting of their own; an upgrade can leave one.
            (!ten).then(|| number(reg, own, "AUOptions")).flatten()
        }),
        paused_until: match reg(settings, "PauseUpdatesExpiryTime") {
            Some(RegValue::Str(s)) if ten => moment(&s),
            _ => None,
        },
    }
}

/// "2026-12-31T09:15:00Z" in seconds since 1970.
fn moment(s: &str) -> Option<i64> {
    let digits: String = s.trim().strip_suffix('Z')?.replace(['-', 'T', ':'], "");
    // WMI's form of a moment, in UTC: `wmi_time` checks each part.
    (digits.len() == 14).then_some(())?;
    mcl_sysinfo::os_more::wmi_time(&digits)
}

/// Windows' updates, as they are `set`, at `now`; `times` says when Windows last looked for some,
/// once that is known: it is told, not judged.
pub fn updates(
    set: &UpdateSettings,
    build: u32,
    now: i64,
    times: Option<&UpdateTimes>,
) -> Protection {
    let (standing, says) = match set {
        UpdateSettings { service: None, .. } => (
            Standing::Unknown,
            "Windows doesn't say whether its updates are on".to_string(),
        ),
        UpdateSettings {
            service: Some(4), ..
        } => (
            Standing::Attention,
            "Off: the update service is switched off".into(),
        ),
        UpdateSettings {
            off_by_policy: true,
            ..
        } => (Standing::Attention, "Off (set by a policy)".into()),
        UpdateSettings { how: Some(1), .. } => (Standing::Attention, "Off".into()),
        UpdateSettings {
            paused_until: Some(until),
            ..
        } if *until > now => (
            Standing::Attention,
            format!("Paused for {} more", age(until - now)),
        ),
        UpdateSettings { how: Some(2), .. } => (
            Standing::On,
            "On: Windows asks before it downloads them".into(),
        ),
        UpdateSettings { how: Some(3), .. } => (
            Standing::On,
            "On: Windows asks before it installs them".into(),
        ),
        // Nobody has answered Windows 7's first question about updates.
        UpdateSettings { how: None, .. } if build < WINDOWS_10 => (
            Standing::Unknown,
            "Windows doesn't say how its updates are set".into(),
        ),
        _ => (Standing::On, "On".into()),
    };
    let looked = times.and_then(|t| t.checked).filter(|t| *t <= now);
    let says = match looked {
        Some(t) => format!("{says}. Windows last looked for some {} ago", age(now - t)),
        None => says,
    };
    Protection::new(Kind::Updates, standing, says)
}

/// Reads the settings of User Account Control.
pub fn uac_settings(reg: Reg) -> Uac {
    let key = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
    Uac {
        enabled: number(reg, key, "EnableLUA"),
        consent: number(reg, key, "ConsentPromptBehaviorAdmin"),
        secure_desktop: number(reg, key, "PromptOnSecureDesktop"),
    }
}

/// User Account Control: on, and asking.
pub fn uac(set: &Uac) -> Protection {
    let new = |standing, says: &str| Protection::new(Kind::Uac, standing, says);
    match (set.enabled, set.consent) {
        (None, _) => new(Standing::Unknown, "Windows doesn't say whether it is on"),
        (Some(0), _) => new(Standing::Attention, "Off"),
        (Some(_), Some(0)) => new(
            Standing::Attention,
            "On, but it never asks: programs get their rights without a question",
        ),
        (Some(_), None) => new(
            Standing::Unknown,
            "On, but Windows doesn't say when it asks",
        ),
        (Some(_), Some(_)) => {
            let how = uac_text(set).map_or_else(String::new, |how| format!(": {how}"));
            new(Standing::On, &format!("On{how}"))
        }
    }
}

/// Where Windows lets the person change `kind`: a page of Settings, or a file in the system folder
/// (`%SystemRoot%\System32`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Address(&'static str),
    System32(&'static str),
}

/// Windows' own page for `kind`, on the Windows of `build`.
pub fn page(kind: Kind, build: u32) -> Page {
    let ten = build >= WINDOWS_10;
    match kind {
        Kind::Antivirus if ten => Page::Address("ms-settings:windowsdefender"),
        // Action Center.
        Kind::Antivirus => Page::System32("wscui.cpl"),
        Kind::Firewall => Page::System32("firewall.cpl"),
        Kind::Updates if ten => Page::Address("ms-settings:windowsupdate"),
        Kind::Updates => Page::System32("wuapp.exe"),
        Kind::Uac => Page::System32("UserAccountControlSettings.exe"),
    }
}

#[cfg(test)]
mod tests;
