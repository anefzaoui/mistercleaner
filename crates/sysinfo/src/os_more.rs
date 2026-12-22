//! The rest of what Windows says about itself on the Operating System page (#77): the
//! licence's time left and its KMS server, a key in the firmware, the HAL, the antivirus,
//! Defender, the firewall and SmartScreen, Windows Update's last check and install and the
//! servicing stack, the languages installed, code pages and region, DirectX, WSL, Hyper-V and
//! the Windows Subsystem for Android, hibernation, the power plan, crash dumps and System
//! Restore.
//!
//! The quick facts ([`More`]) come from the registry and a few calls, with the rest of
//! [`OsFacts`](crate::os::OsFacts); the slow ones (WMI's antivirus and Defender, Windows
//! Update's COM object) with [`OsSlow`](crate::os::OsSlow).
//!
//! # Windows 7
//!
//! Windows 7 has no SmartScreen for programs, no Defender WMI (only its antispyware, from the
//! registry), no WSL and no Hyper-V on client editions: each says so. Its Windows Update keeps
//! its last check and install in the registry, which Windows 10 dropped; the COM object
//! answers on both.

use crate::cpu::RegValue;
use crate::os::{OsSystem, View, Wmi, WmiError, WmiRow};

/// A string value under HKLM, cleaned; none when empty.
fn text(sys: &impl OsSystem, view: View, key: &str, value: &str) -> Option<String> {
    match sys.reg(view, key, value)? {
        RegValue::Str(s) => Some(crate::board::clean(&s)).filter(|s| !s.is_empty()),
        _ => None,
    }
}

fn dword(sys: &impl OsSystem, view: View, key: &str, value: &str) -> Option<u32> {
    match sys.reg(view, key, value)? {
        RegValue::Dword(d) => Some(d),
        _ => None,
    }
}

const N: View = View::Native;

/// The firewall's three profiles, as Windows names them in its settings.
pub const PROFILES: [(&str, &str, &str); 3] = [
    ("Domain network", "DomainProfile", "DomainProfile"),
    ("Private network", "StandardProfile", "PrivateProfile"),
    ("Public network", "PublicProfile", "PublicProfile"),
];

/// A firewall profile: on or off, and whether a policy sets it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Firewall {
    pub on: Option<bool>,
    pub by_policy: bool,
}

/// Defender from the registry (Windows 7's antispyware, and a fallback where WMI can't tell).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DefenderReg {
    /// Turned off by a policy.
    pub off_by_policy: bool,
    pub realtime_off: Option<bool>,
    pub signatures: Option<String>,
    pub engine: Option<String>,
    /// When its signatures were last updated (seconds since 1970).
    pub updated: Option<i64>,
}

/// Crash dumps (`CrashControl`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CrashDump {
    pub kind: Option<u32>,
    pub filter_pages: Option<u32>,
    pub file: Option<String>,
    /// Where small dumps go.
    pub minidump_dir: Option<String>,
    pub restart: Option<u32>,
}

/// A WSL distribution of the signed-in user.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Distro {
    pub name: String,
    /// 1 or 2.
    pub version: Option<u32>,
    pub default: bool,
}

/// Everything quick the rest of the page needs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct More {
    /// The firmware holds a Windows key (the ACPI `MSDM` table); the key is never read.
    pub firmware_key: Option<bool>,
    /// hal.dll's version.
    pub hal: Option<String>,
    pub firewall: Vec<Firewall>,
    /// Whether the firewall's service (`mpssvc`) runs: stopped, no profile filters anything.
    pub firewall_service: Option<bool>,
    /// Explorer's setting ("RequireAdmin", "Warn", "Off"...) and the policy's (0 off, 1 on).
    pub smartscreen: Option<String>,
    pub smartscreen_policy: Option<u32>,
    pub defender: DefenderReg,
    /// The servicing stack's version: the newest under `Component Based Servicing\Version`.
    pub servicing_stack: Option<String>,
    /// Windows Update's last successful check and install (Windows 7 and 8's registry, UTC
    /// "2016-03-04 05:06:07").
    pub update_checked: Option<String>,
    pub update_installed: Option<String>,
    /// The display languages installed (`en-US`...).
    pub ui_languages: Vec<String>,
    /// The signed-in user's input languages (`Keyboard Layout\Preload`), by name.
    pub input_languages: Vec<String>,
    /// The ANSI and OEM code pages.
    pub code_pages: (u32, u32),
    pub region: Option<String>,
    /// `SOFTWARE\Microsoft\DirectX`'s version (the DirectX 9 runtime's number).
    pub directx_runtime: Option<String>,
    /// WSL: the Store or MSI package's version, Windows' own wsl.exe, the distributions.
    pub wsl_package: Option<String>,
    pub wsl_inbox: bool,
    pub distros: Vec<Distro>,
    /// Hyper-V's management service and the virtual machine platform's compute service.
    pub hyperv: bool,
    pub vm_platform: bool,
    /// The Windows Subsystem for Android's package version.
    pub wsa: Option<String>,
    pub hibernation: Option<bool>,
    /// What the power manager says.
    pub hibernation_now: Option<Hibernation>,
    pub power_plan: Option<String>,
    pub crash: CrashDump,
    /// The drives System Restore protects (`C:`), and whether a policy turns it off.
    pub restore_drives: Vec<String>,
    pub restore_off_by_policy: bool,
    /// When the page read this (seconds since 1970), for ages.
    pub read_at: i64,
}

/// The newest of version-like names ("10.0.19041.3990").
pub fn newest_version(names: &[String]) -> Option<String> {
    let key = |v: &str| -> Vec<u64> {
        v.split('.')
            .map(|p| p.trim().parse::<u64>().unwrap_or(0))
            .collect()
    };
    names
        .iter()
        .filter(|n| n.chars().next().is_some_and(|c| c.is_ascii_digit()) && n.contains('.'))
        .max_by_key(|n| key(n))
        .map(|n| crate::board::clean(n))
}

/// A system file's version with Windows' true major and minor numbers: a program without a
/// manifest is told 6.2 for a newer Windows' files ("6.2.26100.2605"); the rest is right.
pub fn true_version(file: &str, (major, minor, _): (u32, u32, u32)) -> String {
    match file
        .split_once('.')
        .and_then(|(a, rest)| Some((a, rest.split_once('.')?)))
    {
        Some(("6", ("2", rest))) if (major, minor) > (6, 2) => format!("{major}.{minor}.{rest}"),
        _ => file.to_string(),
    }
}

/// The drive letters in System Restore's list of protected volumes: each entry ends in
/// "(C%3A)" (an escaped "C:").
pub fn restore_drives(entries: &[String]) -> Vec<String> {
    let mut out: Vec<String> = entries
        .iter()
        .filter_map(|e| {
            let at = e.rfind('(')?;
            let inner = e.get(at + 1..)?.strip_suffix(')')?;
            let letter = inner.chars().next().filter(char::is_ascii_alphabetic)?;
            inner[letter.len_utf8()..]
                .eq_ignore_ascii_case("%3A")
                .then(|| format!("{}:", letter.to_ascii_uppercase()))
        })
        .collect();
    out.sort();
    out.dedup();
    out
}

/// A FILETIME kept as 8 little-endian bytes (Defender's `SignaturesLastUpdated`), in seconds
/// since 1970.
pub fn filetime_bytes(b: &[u8]) -> Option<i64> {
    let b: [u8; 8] = b.get(..8)?.try_into().ok()?;
    crate::os::filetime_unix(u64::from_le_bytes(b))
}

/// The WSA package's version from its folder name
/// ("MicrosoftCorporationII.WindowsSubsystemForAndroid_2407.40000.4.0_x64__8wekyb3d8bbwe").
pub fn package_version(name: &str, family: &str) -> Option<String> {
    let rest = name.strip_prefix(family)?.strip_prefix('_')?;
    let v = rest.split('_').next()?;
    (!v.is_empty() && v.chars().all(|c| c.is_ascii_digit() || c == '.')).then(|| v.to_string())
}

const WSA: &str = "MicrosoftCorporationII.WindowsSubsystemForAndroid";
/// Its package family: `Repository\Families\<family>`'s subkeys are its installed packages.
const WSA_FAMILY: &str = "MicrosoftCorporationII.WindowsSubsystemForAndroid_8wekyb3d8bbwe";

/// Hibernation as the power manager has it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Hibernation {
    /// This PC can't hibernate.
    NotAvailable,
    Off,
    /// Only a reduced hibernation file is there (`powercfg /h /type reduced`): Fast Startup uses
    /// it, and Windows can't hibernate with it.
    FastStartupOnly,
    On,
}

impl Hibernation {
    /// From the power manager's answer (`SYSTEM_POWER_CAPABILITIES`): hibernation possible
    /// (`SystemS4`), its file there (`HiberFilePresent`), and the file's type (`HiberFileType`).
    pub fn of(possible: bool, file: bool, file_type: u8) -> Hibernation {
        /// winnt.h's `HIBERFILE_TYPE_REDUCED` (none is 0, full 2). A spare byte before Windows 10.
        const REDUCED: u8 = 1;
        match (possible, file) {
            (_, true) if file_type == REDUCED => Hibernation::FastStartupOnly,
            (false, _) => Hibernation::NotAvailable,
            (true, true) => Hibernation::On,
            (true, false) => Hibernation::Off,
        }
    }

    /// As its row says it.
    fn text(self) -> &'static str {
        match self {
            Hibernation::NotAvailable => "not available on this PC",
            Hibernation::Off => "off",
            Hibernation::FastStartupOnly => "off; only Fast Startup's reduced file is there",
            Hibernation::On => "on",
        }
    }
}

/// The firewall of each network profile, in the order of [`PROFILES`]: as a policy sets it, else
/// as its own settings do.
pub fn firewall(sys: &impl OsSystem) -> Vec<Firewall> {
    let fw_local = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy";
    let fw_policy = r"SOFTWARE\Policies\Microsoft\WindowsFirewall";
    PROFILES
        .iter()
        .map(|(_, local, policy)| {
            match dword(sys, N, &format!(r"{fw_policy}\{policy}"), "EnableFirewall") {
                Some(p) => Firewall {
                    on: Some(p != 0),
                    by_policy: true,
                },
                None => Firewall {
                    on: dword(sys, N, &format!(r"{fw_local}\{local}"), "EnableFirewall")
                        .map(|d| d != 0),
                    by_policy: false,
                },
            }
        })
        .collect()
}

/// Reads every quick fact of [`More`].
pub fn read(sys: &impl OsSystem) -> More {
    let def = r"SOFTWARE\Microsoft\Windows Defender";
    let sig = format!(r"{def}\Signature Updates");
    let defender = DefenderReg {
        off_by_policy: dword(
            sys,
            N,
            r"SOFTWARE\Policies\Microsoft\Windows Defender",
            "DisableAntiSpyware",
        ) == Some(1),
        realtime_off: dword(
            sys,
            N,
            &format!(r"{def}\Real-Time Protection"),
            "DisableRealtimeMonitoring",
        )
        .map(|d| d != 0),
        signatures: text(sys, N, &sig, "AVSignatureVersion")
            .or_else(|| text(sys, N, &sig, "ASSignatureVersion")),
        engine: text(sys, N, &sig, "EngineVersion"),
        updated: match sys.reg(N, &sig, "SignaturesLastUpdated") {
            Some(RegValue::Binary(b)) => filetime_bytes(&b),
            Some(RegValue::Qword(q)) => crate::os::filetime_unix(q),
            _ => None,
        },
    };
    let au = r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\Results";
    let layouts = r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts";
    let input_languages = {
        let mut names: Vec<(u32, String)> = sys
            .value_names(View::User, r"Keyboard Layout\Preload")
            .into_iter()
            .take(64)
            .filter_map(|n| {
                let order: u32 = n.trim().parse().ok()?;
                let id = text(sys, View::User, r"Keyboard Layout\Preload", &n)?;
                // A substitute ("d0010409") names the layout under `Substitutes`.
                let id = text(sys, View::User, r"Keyboard Layout\Substitutes", &id).unwrap_or(id);
                let name = text(sys, N, &format!(r"{layouts}\{id}"), "Layout Text")
                    .map_or(id.clone(), |t| format!("{t} ({id})"));
                Some((order, name))
            })
            .collect();
        names.sort();
        names.into_iter().map(|(_, n)| n).collect()
    };
    let lxss = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
    let default_distro = text(sys, View::User, lxss, "DefaultDistribution");
    let distros = sys
        .subkeys(View::User, lxss)
        .into_iter()
        .take(64)
        .filter_map(|k| {
            let at = format!(r"{lxss}\{k}");
            Some(Distro {
                name: text(sys, View::User, &at, "DistributionName")?,
                version: dword(sys, View::User, &at, "Version"),
                default: default_distro.as_deref() == Some(k.as_str()),
            })
        })
        .collect();
    let program_files = text(
        sys,
        N,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion",
        "ProgramFilesDir",
    );
    let system_dir = sys.system_dir();
    let repository = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository";
    let packages = format!(r"{repository}\Packages");
    let crash = r"SYSTEM\CurrentControlSet\Control\CrashControl";
    let spp = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SPP\Clients";
    let restore_list = match sys.reg(N, spp, "{09F7EDC5-294E-4180-AF6A-FB0E6A0E9513}") {
        Some(RegValue::Multi(l)) => l,
        Some(RegValue::Str(s)) => vec![s],
        _ => Vec::new(),
    };
    let service = |name: &str| {
        sys.reg(
            N,
            &format!(r"SYSTEM\CurrentControlSet\Services\{name}"),
            "Start",
        )
        .is_some()
    };
    More {
        firmware_key: sys.acpi_table(*b"MSDM"),
        hal: system_dir
            .as_deref()
            .and_then(|d| sys.file_version(&format!(r"{d}\hal.dll")))
            .map(|v| true_version(&v, sys.version())),
        firewall: firewall(sys),
        firewall_service: sys.service_running("mpssvc"),
        smartscreen: text(
            sys,
            N,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer",
            "SmartScreenEnabled",
        ),
        smartscreen_policy: dword(
            sys,
            N,
            r"SOFTWARE\Policies\Microsoft\Windows\System",
            "EnableSmartScreen",
        ),
        defender,
        servicing_stack: newest_version(&sys.value_names(
            N,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\Version",
        )),
        update_checked: text(sys, N, &format!(r"{au}\Detect"), "LastSuccessTime"),
        update_installed: text(sys, N, &format!(r"{au}\Install"), "LastSuccessTime"),
        ui_languages: {
            let mut v = sys.subkeys(N, r"SYSTEM\CurrentControlSet\Control\MUI\UILanguages");
            v.truncate(64);
            v.sort();
            v
        },
        input_languages,
        code_pages: sys.code_pages(),
        region: sys.region(),
        directx_runtime: text(sys, N, r"SOFTWARE\Microsoft\DirectX", "Version"),
        wsl_package: program_files
            .as_deref()
            .and_then(|p| sys.file_version(&format!(r"{p}\WSL\wsl.exe"))),
        wsl_inbox: system_dir
            .as_deref()
            .is_some_and(|d| sys.file_version(&format!(r"{d}\wsl.exe")).is_some()),
        distros,
        hyperv: service("vmms"),
        vm_platform: service("vmcompute"),
        // The family's own key names its packages; the list of every package (thousands on
        // some PCs) is read only when that key isn't there.
        wsa: sys
            .subkeys(View::User, &format!(r"{repository}\Families\{WSA_FAMILY}"))
            .iter()
            .find_map(|k| package_version(k, WSA))
            .or_else(|| {
                sys.subkeys(View::User, &packages)
                    .iter()
                    .take(4096)
                    .find_map(|k| package_version(k, WSA))
            }),
        hibernation: dword(
            sys,
            N,
            r"SYSTEM\CurrentControlSet\Control\Power",
            "HibernateEnabled",
        )
        .map(|d| d != 0),
        hibernation_now: sys.hibernation(),
        power_plan: sys.power_plan(),
        crash: CrashDump {
            kind: dword(sys, N, crash, "CrashDumpEnabled"),
            filter_pages: dword(sys, N, crash, "FilterPages"),
            file: text(sys, N, crash, "DumpFile"),
            minidump_dir: text(sys, N, crash, "MinidumpDir"),
            restart: dword(sys, N, crash, "AutoReboot"),
        },
        restore_drives: restore_drives(&restore_list),
        restore_off_by_policy: dword(
            sys,
            N,
            r"SOFTWARE\Policies\Microsoft\Windows NT\SystemRestore",
            "DisableSR",
        ) == Some(1),
        read_at: sys.now(),
    }
}

// ---- The slow facts ----

/// An antivirus Windows' Security Center knows (`root\SecurityCenter2`, client editions).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Antivirus {
    pub name: String,
    /// Security Center's `productState`.
    pub state: Option<i64>,
    /// Its signed program (`pathToSignedProductExe`), for its own icon; for Defender, which
    /// names a link there, Windows Security's program.
    pub exe: Option<String>,
}

/// Defender's status (`MSFT_MpComputerStatus`, Windows 8 on).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Defender {
    pub service: Option<bool>,
    pub antivirus: Option<bool>,
    pub realtime: Option<bool>,
    pub tamper: Option<bool>,
    pub signatures: Option<String>,
    /// When its signatures were last updated (seconds since 1970).
    pub updated: Option<i64>,
    pub engine: Option<String>,
    pub product: Option<String>,
}

/// Windows Update's last successful check and install (its COM object), in seconds since
/// 1970.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UpdateTimes {
    pub checked: Option<i64>,
    pub installed: Option<i64>,
    /// The same in local time (filled where the facts are read).
    pub checked_local: Option<crate::os::Stamp>,
    pub installed_local: Option<crate::os::Stamp>,
}

/// The WMI queries this module makes, each only reads.
pub const ANTIVIRUS: (&str, &str) = (
    r"root\SecurityCenter2",
    "SELECT displayName, productState, pathToSignedProductExe FROM AntiVirusProduct",
);
pub const DEFENDER: (&str, &str) = (
    r"root\Microsoft\Windows\Defender",
    "SELECT AMServiceEnabled, AntivirusEnabled, RealTimeProtectionEnabled, IsTamperProtected, AntivirusSignatureVersion, AntivirusSignatureLastUpdated, AMEngineVersion, AMProductVersion FROM MSFT_MpComputerStatus",
);

fn get<'a>(r: &'a WmiRow, k: &str) -> Option<&'a Wmi> {
    r.get(k).filter(|v| **v != Wmi::Null)
}

pub fn read_antivirus(sys: &impl OsSystem) -> Result<Vec<Antivirus>, WmiError> {
    sys.wmi(ANTIVIRUS.0, ANTIVIRUS.1).map(|rows| {
        rows.iter()
            .take(16)
            .filter_map(|r| {
                Some(Antivirus {
                    name: get(r, "displayName").and_then(Wmi::text)?,
                    state: get(r, "productState").and_then(Wmi::int),
                    exe: get(r, "pathToSignedProductExe")
                        .and_then(Wmi::text)
                        .map(|p| security_program(&p)),
                })
            })
            .collect()
    })
}

/// A product's program as Security Center names it; Defender names a link
/// (`windowsdefender://`), its program being Windows Security's own (in the notification area).
pub fn security_program(path: &str) -> String {
    if path.to_ascii_lowercase().starts_with("windowsdefender:") {
        r"%SystemRoot%\System32\SecurityHealthSystray.exe".into()
    } else {
        path.to_string()
    }
}

pub fn read_defender(sys: &impl OsSystem) -> Result<Option<Defender>, WmiError> {
    sys.wmi(DEFENDER.0, DEFENDER.1).map(|rows| {
        rows.first().map(|r| Defender {
            service: get(r, "AMServiceEnabled").and_then(Wmi::bool),
            antivirus: get(r, "AntivirusEnabled").and_then(Wmi::bool),
            realtime: get(r, "RealTimeProtectionEnabled").and_then(Wmi::bool),
            tamper: get(r, "IsTamperProtected").and_then(Wmi::bool),
            signatures: get(r, "AntivirusSignatureVersion").and_then(Wmi::text),
            updated: get(r, "AntivirusSignatureLastUpdated")
                .and_then(Wmi::text)
                .and_then(|t| wmi_time(&t)),
            engine: get(r, "AMEngineVersion").and_then(Wmi::text),
            product: get(r, "AMProductVersion").and_then(Wmi::text),
        })
    })
}

/// Days since 1970 of a date in the Gregorian calendar.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// A WMI date and time ("20270315093000.000000+060": local time and its minutes from UTC) in
/// seconds since 1970. None for the empty dates WMI gives (year 1601 or 0) and for text that
/// isn't one.
pub fn wmi_time(s: &str) -> Option<i64> {
    let s = s.trim();
    let digits = s.get(..14)?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = |a: usize, b: usize| digits[a..b].parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (
        n(0, 4)?,
        n(4, 6)?,
        n(6, 8)?,
        n(8, 10)?,
        n(10, 12)?,
        n(12, 14)?,
    );
    if y <= 1601
        || !(1..=12).contains(&mo)
        || !(1..=31).contains(&d)
        || h > 23
        || mi > 59
        || se > 60
    {
        return None;
    }
    // "+060" or "-300" after the fraction: the local time's minutes from UTC.
    let offset = s
        .get(21..25)
        .and_then(|o| {
            let sign = match o.as_bytes().first()? {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            o[1..].parse::<i64>().ok().map(|m| sign * m)
        })
        .unwrap_or(0);
    Some(days_from_civil(y, mo, d) * 86400 + h * 3600 + mi * 60 + se - offset * 60)
}

/// An OLE date (days since 1899-12-30, as Windows Update gives its times) in seconds since
/// 1970; none for zero or a date out of range.
pub fn ole_date(days: f64) -> Option<i64> {
    if !days.is_finite() || days <= 0.0 || days > 2_958_465.0 {
        return None;
    }
    Some(((days - 25569.0) * 86400.0).round() as i64)
}

/// Windows Update's last check and install, in local time too: read on a thread of its own, as
/// its COM object can take long, so the rest of the slow facts don't wait for it.
pub fn read_updates(sys: &impl OsSystem) -> Result<UpdateTimes, WmiError> {
    sys.update_times().map(|t| UpdateTimes {
        checked_local: t.checked.and_then(|x| sys.local(x)),
        installed_local: t.installed.and_then(|x| sys.local(x)),
        ..t
    })
}

/// The time the page's ages count to: the live sample's, else when the facts were read.
pub fn now_of(m: &More, live: Option<&Live>) -> i64 {
    live.and_then(|l| l.now).unwrap_or(m.read_at)
}

// ---- How they read ----

/// Security Center's antivirus state: "on, up to date".
pub fn antivirus_text(state: i64) -> String {
    let on = match (state >> 12) & 0xF {
        1 => "on",
        0 | 2 => "off",
        3 => "snoozed",
        _ => "state unknown",
    };
    let fresh = if (state >> 4) & 0xF == 0 {
        "up to date"
    } else {
        "out of date"
    };
    format!("{on}, {fresh}")
}

/// An age in whole days or hours: "3 days", "5 hours", "less than an hour".
pub fn age(secs: i64) -> String {
    match secs {
        s if s < 3600 => "less than an hour".into(),
        s if s < 86400 => crate::fmt::count((s / 3600) as usize, "hour", "hours"),
        s => crate::fmt::count((s / 86400) as usize, "day", "days"),
    }
}

/// The edition a `GetProductInfo` number (its SKU) names, for the common ones (`PRODUCT_*` in
/// Windows' SDK).
pub fn sku_name(n: u32) -> Option<&'static str> {
    Some(match n {
        1 => "Ultimate",
        2 => "Home Basic",
        3 => "Home Premium",
        4 => "Enterprise",
        6 => "Business",
        7 => "Server Standard",
        8 => "Server Datacenter",
        10 => "Server Enterprise",
        11 => "Starter",
        27 => "Enterprise N",
        28 => "Ultimate N",
        48 => "Pro",
        49 => "Pro N",
        72 => "Enterprise Evaluation",
        98 => "Home N",
        99 => "Home China",
        100 => "Home Single Language",
        101 => "Home",
        103 => "Pro with Media Center",
        121 => "Education",
        122 => "Education N",
        125 => "Enterprise LTSC",
        126 => "Enterprise LTSC N",
        161 => "Pro for Workstations",
        162 => "Pro for Workstations N",
        164 => "Pro Education",
        171 => "Enterprise G",
        175 => "Enterprise multi-session",
        188 => "IoT Enterprise",
        191 => "IoT Enterprise LTSC",
        _ => return None,
    })
}

/// The crash dump Windows writes.
pub fn crash_text(c: &CrashDump) -> Option<String> {
    Some(match (c.kind?, c.filter_pages) {
        (0, _) => "none".into(),
        (1, Some(1)) => "active memory dump".into(),
        (1, _) => "complete memory dump".into(),
        (2, _) => "kernel memory dump".into(),
        (3, _) => "small memory dump (256 KB)".into(),
        (7, _) => "automatic memory dump".into(),
        (n, _) => format!("unknown setting ({n})"),
    })
}

/// The DirectX Windows comes with, by its version: what the registry's DirectX 9 number
/// doesn't say.
pub fn directx(version: (u32, u32, u32)) -> &'static str {
    match version {
        (10, ..) => "DirectX 12",
        (6, 3, _) => "DirectX 11.2",
        (6, 2, _) => "DirectX 11.1",
        (6, 1, _) => "DirectX 11 (11.1 with the Platform Update)",
        _ => "DirectX 11 or older",
    }
}

/// SmartScreen for programs: Explorer's setting, a policy first.
pub fn smartscreen_text(setting: Option<&str>, policy: Option<u32>) -> Option<String> {
    if let Some(p) = policy {
        return Some(
            if p == 0 {
                "off (set by a policy)"
            } else {
                "on (set by a policy)"
            }
            .into(),
        );
    }
    Some(
        match setting?.to_ascii_lowercase().as_str() {
            "requireadmin" => "on: an administrator approves unknown programs",
            "prompt" | "warn" => "on: warns before unknown programs",
            "block" => "on: blocks unknown programs",
            "off" => "off",
            other => return Some(format!("set to \"{other}\"")),
        }
        .into(),
    )
}

// ---- The page's rows ----

use crate::live::{self, Live};
use crate::model::{Row, Section};
use crate::os::{License, OsSlow, Stamp};
use crate::summary::Got;

const NO_WIN7: &str = "not available on Windows 7";

fn row(label: &str, v: Option<String>, why: &str) -> Row {
    match v {
        Some(v) if !v.is_empty() => Row::new(label, v),
        _ => Row::missing(label, why),
    }
}

/// "2026-12-05 13:44 (13 days ago)".
pub fn when(stamp: Option<Stamp>, at: Option<i64>, now: i64) -> Option<String> {
    let s = stamp?.text();
    Some(match at {
        Some(t) if now >= t => format!("{s} ({} ago)", age(now - t)),
        _ => s,
    })
}

/// The licence's rows past its state: how long it has left, an evaluation's end, its
/// description, a KMS client's server and renewals.
pub fn licence_rows(l: &License, slow: &OsSlow, now: Option<&Live>, at: i64) -> Vec<Row> {
    let mut rows = Vec::new();
    let kms = l.channel.as_deref().is_some_and(|c| c.contains("KMS"))
        || l.kms.is_some()
        || l.kms_found.is_some();
    let eval = l.eval_end.is_some()
        || l.name
            .as_deref()
            .is_some_and(|n| n.to_ascii_lowercase().contains("eval"));
    // The grace time counts down with the uptime since it was read.
    let left = l.grace_minutes.filter(|&m| m > 0).map(|m| {
        let gone = now
            .and_then(|n| n.uptime_s)
            .map_or(0, |up| up.saturating_sub(slow.read_uptime_s));
        (m as u64 * 60).saturating_sub(gone)
    });
    rows.push(
        match (l.status, left) {
            (Some(1), None) => Row::new("Time left", "no limit"),
            (Some(1), Some(s)) if eval => Row::new(
                "Time left",
                format!("{} of the evaluation", live::uptime(s)),
            ),
            (Some(1), Some(s)) if kms => Row::new(
                "Time left",
                format!(
                    "{} before it must renew with its KMS server",
                    live::uptime(s)
                ),
            ),
            (Some(1), Some(s)) => Row::new("Time left", live::uptime(s)),
            (Some(2..=6), Some(s)) => Row::new(
                "Time left",
                format!("{} of the grace period", live::uptime(s)),
            ),
            (Some(0 | 5), _) => Row::missing("Time left", "none: Windows isn't activated"),
            _ => Row::missing("Time left", "Windows doesn't say"),
        }
        .hint("How long the licence holds before Windows asks for activation again."),
    );
    if let Some(end) = l.eval_end_local {
        let days = l.eval_end.map(|e| (e - at).max(0) / 86400);
        rows.push(Row::new(
            "Evaluation ends",
            match days {
                Some(d) => format!(
                    "{} ({})",
                    end.text(),
                    crate::fmt::count(d as usize, "day left", "days left")
                ),
                None => end.text(),
            },
        ));
    }
    rows.push(row("Description", l.description.clone(), "not reported"));
    if kms {
        rows.push(
            match (&l.kms, &l.kms_found) {
                (Some(k), _) => Row::new("KMS server", k.clone()).private(),
                (None, Some(f)) => Row::new("KMS server", format!("{f} (found in DNS)")).private(),
                (None, None) => Row::missing("KMS server", "none set or found yet"),
            }
            .hint("The organisation's activation server this copy of Windows renews with."),
        );
        let minutes = |m: Option<i64>| m.filter(|&m| m > 0).map(|m| live::uptime(m as u64 * 60));
        rows.push(row(
            "Renews every",
            minutes(l.renewal_minutes),
            "not reported",
        ));
        rows.push(row(
            "Retries every",
            minutes(l.retry_minutes),
            "not reported",
        ));
        rows.push(Row::missing("Last activation", "Windows doesn't say"));
    }
    rows
}

/// Whether the firmware holds a Windows key.
pub fn firmware_key_row(m: &More) -> Row {
    match m.firmware_key {
        Some(true) => Row::new("Key in the firmware", "yes (the key itself is never read)"),
        Some(false) => Row::new("Key in the firmware", "no"),
        None => Row::missing("Key in the firmware", "the firmware's tables couldn't be read"),
    }
    .hint("PCs sold with Windows 8 and later keep their Windows key in the firmware (the MSDM table).")
}

/// Antivirus, Defender, the firewall and SmartScreen.
pub fn security_rows(m: &More, slow: Got<'_, OsSlow>, win7: bool, at: i64) -> Vec<Row> {
    let mut rows = Vec::new();
    let hint = "The antivirus programs Windows' Security Center knows, and their state.";
    match slow.get().map(|s| &s.antivirus) {
        Some(Ok(list)) if list.is_empty() => {
            rows.push(Row::new("Antivirus", "none registered").hint(hint))
        }
        // One row each, with the program's own icon.
        Some(Ok(list)) => rows.extend(list.iter().map(|a| {
            Row::new(
                "Antivirus",
                match a.state {
                    Some(st) => format!("{}: {}", a.name, antivirus_text(st)),
                    None => a.name.clone(),
                },
            )
            .icon(crate::model::icon::security_program(a.exe.as_deref()))
            .hint(hint)
        })),
        Some(Err(WmiError::Missing)) => rows.push(
            Row::missing(
                "Antivirus",
                "Security Center isn't on this edition (Windows Server)",
            )
            .hint(hint),
        ),
        Some(Err(e)) => rows.push(Row::missing("Antivirus", e.why()).hint(hint)),
        None => rows.push(Row::missing("Antivirus", slow.why()).hint(hint)),
    }
    let onoff = |b: Option<bool>| b.map(|b| if b { "on" } else { "off" }.to_string());
    let d = &m.defender;
    match slow.get().map(|s| &s.defender) {
        Some(Ok(Some(w))) => {
            let on = match (w.service, w.antivirus) {
                (Some(false), _) => Some("off".to_string()),
                (_, Some(a)) => onoff(Some(a)),
                _ => None,
            };
            rows.push(row("Microsoft Defender", on, "not reported"));
            rows.push(row(
                "Real-time protection",
                onoff(w.realtime),
                "not reported",
            ));
            rows.push(row("Tamper protection", onoff(w.tamper), "not reported"));
            rows.push(row(
                "Defender signatures",
                w.signatures.clone().map(|v| match w.updated {
                    Some(t) if at >= t => format!("{v}, {} old", age(at - t)),
                    _ => v,
                }),
                "not reported",
            ));
            rows.push(row("Defender engine", w.engine.clone(), "not reported"));
            rows.push(row("Defender version", w.product.clone(), "not reported"));
        }
        state => {
            // Windows 7's antispyware Defender, or where WMI can't tell: the registry.
            let why = match state {
                Some(Err(e)) if !win7 => e.why(),
                Some(_) => "not reported".to_string(),
                None => slow.why().to_string(),
            };
            rows.push(if d.off_by_policy {
                Row::new("Microsoft Defender", "off (set by a policy)")
            } else if d.signatures.is_some() {
                Row::new(
                    "Microsoft Defender",
                    if win7 {
                        "installed (antispyware only on Windows 7)"
                    } else {
                        "installed"
                    },
                )
            } else {
                Row::missing("Microsoft Defender", why.clone())
            });
            rows.push(row(
                "Real-time protection",
                d.realtime_off
                    .map(|off| if off { "off" } else { "on" }.to_string()),
                &why,
            ));
            rows.push(row(
                "Defender signatures",
                d.signatures.clone().map(|v| match d.updated {
                    Some(t) if at >= t => format!("{v}, {} old", age(at - t)),
                    _ => v,
                }),
                &why,
            ));
            rows.push(row("Defender engine", d.engine.clone(), &why));
        }
    }
    // The service first: stopped, no profile filters anything, whatever its setting says.
    rows.push(
        match m.firewall_service {
            Some(true) => Row::new("Firewall service", "running"),
            Some(false) => Row::new("Firewall service", "stopped: the firewall filters nothing"),
            None => Row::missing("Firewall service", "Windows doesn't say"),
        }
        .hint("Windows Defender Firewall's service (mpssvc): the profiles below only filter while it runs."),
    );
    let stopped = m.firewall_service == Some(false);
    for ((name, ..), fw) in PROFILES.iter().zip(&m.firewall) {
        let label = format!("Firewall, {}", name.to_lowercase());
        let set = match fw.on {
            Some(on) => format!(
                "{}{}",
                if on { "on" } else { "off" },
                if fw.by_policy {
                    " (set by a policy)"
                } else {
                    ""
                }
            ),
            // Nothing in the registry: what Windows does then, said as such.
            None => "on (Windows' default; not set)".to_string(),
        };
        rows.push(if stopped {
            Row::new(label, format!("off: its service is stopped (set {set})"))
        } else {
            Row::new(label, set)
        });
    }
    rows.push(if win7 {
        Row::missing(
            "SmartScreen",
            "not for programs on Windows 7 (Internet Explorer's own only)",
        )
    } else {
        // Neither set: Windows' default, which is on (a value, not a missing one).
        Row::new(
            "SmartScreen",
            smartscreen_text(m.smartscreen.as_deref(), m.smartscreen_policy)
                .unwrap_or_else(|| "on (Windows' default; not set)".into()),
        )
        .hint("Windows' check of programs downloaded from the internet.")
    });
    rows
}

/// Windows Update's last check and install (`updates`, read on their own: Windows Update can
/// take long to answer), with their age at `at`, and the servicing stack.
pub fn update_rows(m: &More, updates: Got<'_, Result<UpdateTimes, WmiError>>, at: i64) -> Vec<Row> {
    let times = updates.get();
    let one = |label: &str,
               pick: fn(&UpdateTimes) -> (Option<i64>, Option<Stamp>),
               reg: &Option<String>| {
        match times {
            Some(Ok(t)) => match pick(t) {
                (unix, Some(local)) => {
                    Row::new(label, when(Some(local), unix, at).unwrap_or_default())
                }
                _ => row(
                    label,
                    reg.clone().map(|r| format!("{r} (UTC)")),
                    "never, or Windows doesn't say",
                ),
            },
            Some(Err(e)) => row(label, reg.clone().map(|r| format!("{r} (UTC)")), &e.why()),
            None => row(
                label,
                reg.clone().map(|r| format!("{r} (UTC)")),
                updates.why(),
            ),
        }
    };
    vec![
        one(
            "Last checked",
            |t| (t.checked, t.checked_local),
            &m.update_checked,
        ),
        one(
            "Last installed",
            |t| (t.installed, t.installed_local),
            &m.update_installed,
        ),
        row(
            "Servicing stack",
            m.servicing_stack.clone(),
            "Windows doesn't say",
        )
        .hint("The part of Windows that installs updates; it is updated on its own."),
    ]
}

/// A list that tells where the PC or its owner is (languages and keyboards name countries):
/// hidden with the identifying details, its count left ("3 [hidden]").
fn by_place(label: &str, list: &[String], join: &str) -> Row {
    Row::new(label, list.join(join)).private_as(format!("{} {}", list.len(), crate::copy::HIDDEN))
}

/// A locale ("fr-FR: French (France)") hidden: its language without the country ("French
/// ([hidden])"); a bare code ("fr-FR") is hidden whole.
pub fn locale_hidden(v: &str) -> String {
    let hidden = crate::copy::HIDDEN;
    match v.split_once(": ") {
        Some((_, name)) => match name.split_once(" (") {
            Some((language, _)) => format!("{language} ({hidden})"),
            None => name.to_string(),
        },
        None => hidden.to_string(),
    }
}

/// The keyboard layouts: the session's (Windows' own list), else the user's settings (where a
/// session has no input desktop, such as a remote command).
pub fn keyboard_row(session: &[String], m: &More) -> Row {
    let list = if session.is_empty() {
        &m.input_languages
    } else {
        session
    };
    if list.is_empty() {
        Row::missing("Keyboard layouts", "none set for this user")
    } else {
        by_place("Keyboard layouts", list, "; ")
    }
    .hint("The keyboard layouts this user switches between, in order.")
}

/// Languages installed, code pages and region. The languages and the region tell where the PC
/// is: hidden together with the keyboard layouts.
pub fn language_rows(m: &More) -> Vec<Row> {
    vec![
        if m.ui_languages.is_empty() {
            Row::missing("Display languages installed", "Windows doesn't say")
        } else {
            by_place("Display languages installed", &m.ui_languages, ", ")
        },
        match m.code_pages {
            (0, 0) => Row::missing("Code pages", "Windows doesn't say"),
            (a, o) => Row::new("Code pages", format!("ANSI {a}, OEM {o}"))
                .hint("The character sets older programs and the command prompt use."),
        },
        row("Country or region", m.region.clone(), "Windows doesn't say").private(),
    ]
}

/// DirectX, WSL, Hyper-V and the Windows Subsystem for Android.
pub fn platform_rows(m: &More, slow: Got<'_, OsSlow>, version: (u32, u32, u32)) -> Vec<Row> {
    let win7 = (version.0, version.1) == (6, 1);
    let win10 = version.0 >= 10;
    let mut rows = vec![
        Row::new(
            "DirectX",
            match &m.directx_runtime {
                Some(r) => format!("{} (DirectX 9 runtime {r})", directx(version)),
                None => directx(version).to_string(),
            },
        )
        .hint("The graphics programming interfaces Windows includes."),
    ];
    let distros = m
        .distros
        .iter()
        .map(|d| {
            let v = d.version.map_or(String::new(), |v| format!("WSL {v}"));
            let def = if d.default { "default" } else { "" };
            let tags: Vec<&str> = [v.as_str(), def]
                .into_iter()
                .filter(|t| !t.is_empty())
                .collect();
            if tags.is_empty() {
                d.name.clone()
            } else {
                format!("{} ({})", d.name, tags.join(", "))
            }
        })
        .collect::<Vec<_>>();
    rows.push(
        match (&m.wsl_package, m.wsl_inbox) {
            _ if !win10 => Row::missing("WSL", "not before Windows 10"),
            (Some(v), _) => Row::new("WSL", format!("version {v}")),
            (None, true) => Row::new("WSL", "Windows' own (an optional feature)"),
            (None, false) => Row::new("WSL", "not installed"),
        }
        .hint("The Windows Subsystem for Linux: Linux programs on Windows."),
    );
    if win10 {
        rows.push(if distros.is_empty() {
            Row::new("Linux distributions", "none for this user")
        } else {
            // Their names are the user's own choice: identifying.
            Row::new("Linux distributions", distros.join(", ")).private()
        });
    }
    let running = match slow.get().map(|s| &s.membership) {
        Some(Ok(Some(ms))) => ms.hypervisor,
        _ => None,
    };
    rows.push(
        Row::new(
            "Hyper-V",
            match (m.hyperv, running) {
                (true, Some(true)) => "installed, its hypervisor runs",
                (true, Some(false)) => "installed, its hypervisor isn't running",
                (true, None) => "installed",
                (false, Some(true)) => "not installed; a hypervisor runs (virtualization-based security, or Windows runs in a virtual machine)",
                (false, _) => "not installed",
            },
        )
        .hint("Windows' own virtual machines."),
    );
    rows.push(if win7 {
        Row::missing("Virtual Machine Platform", NO_WIN7)
    } else {
        Row::new(
            "Virtual Machine Platform",
            if m.vm_platform { "on" } else { "off" },
        )
        .hint("The part of Hyper-V that WSL 2 and the Android subsystem use.")
    });
    rows.push(match (&m.wsa, version.2 >= 22000) {
        (Some(v), _) => Row::new("Windows Subsystem for Android", format!("version {v}")),
        (None, true) => Row::new("Windows Subsystem for Android", "not installed"),
        (None, false) => Row::missing("Windows Subsystem for Android", "Windows 11 only"),
    });
    rows
}

/// Hibernation, the power plan, crash dumps and System Restore.
pub fn power_section(m: &More) -> Section {
    let mut s = Section::new("Power and recovery")
        .row(
            // The power manager's answer is what is: the hibernation file there or not, and
            // which kind. The registry's setting only stands in for it.
            match (m.hibernation_now, m.hibernation) {
                (Some(h), _) => Row::new("Hibernation", h.text()),
                (None, Some(on)) => Row::new("Hibernation", if on { "on" } else { "off" }),
                (None, None) => Row::new("Hibernation", "on (Windows' default; not set)"),
            }
            .hint("Saving what is open to disk and turning the PC off; Fast Startup needs it."),
        )
        .row(row(
            "Power plan",
            m.power_plan.clone(),
            "Windows doesn't say",
        ))
        .row(
            row("Crash dump", crash_text(&m.crash), "Windows doesn't say").hint(
                "What Windows saves when it stops with an error (a blue screen), for finding why.",
            ),
        );
    match m.crash.kind {
        Some(3) => {
            s = s.row(row(
                "Crash dump folder",
                m.crash.minidump_dir.clone(),
                "Windows doesn't say",
            ))
        }
        Some(k) if k != 0 => {
            s = s.row(row(
                "Crash dump file",
                m.crash.file.clone(),
                "Windows doesn't say",
            ))
        }
        _ => {}
    }
    s = s.row(match m.crash.restart {
        Some(r) => Row::new("Restart after a crash", if r != 0 { "yes" } else { "no" }),
        None => Row::new("Restart after a crash", "yes (Windows' default; not set)"),
    });
    s.row(
        if m.restore_off_by_policy {
            Row::new("System Restore", "off (set by a policy)")
        } else if m.restore_drives.is_empty() {
            Row::new("System Restore", "off on every drive")
        } else {
            Row::new(
                "System Restore",
                format!("on for {}", m.restore_drives.join(", ")),
            )
        }
        .hint("Restore points: copies of Windows' settings and files to go back to."),
    )
}
