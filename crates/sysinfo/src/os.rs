//! The Operating System category: which Windows this is and how it was installed and started,
//! its licence, its security (Secure Boot, TPM, BitLocker, virtualization-based security), its
//! language and time, the runtimes it has (.NET, PowerShell), its page files and updates.
//!
//! Quick facts (the registry and one system call each) are read together on a thread when the
//! page opens; the slow ones (WMI: activation, BitLocker, Device Guard, TPM, hotfixes) on
//! another, with a time limit. `Win32_Product` is never queried: it makes Windows Installer
//! check, and sometimes repair, every installed package.
//!
//! # Windows 7
//!
//! Windows 7 has no Secure Boot, no Fast Startup, no `DisplayVersion` or `UBR` (its revision is
//! in `BuildLabEx`), no virtualization-based security (Device Guard), no Smart App Control and
//! no kernel DMA protection: the page says "not available on Windows 7" for each. `GetFirmwareType`
//! (Windows 8) is looked up at run time; on 7 the firmware's kind is asked another way.

use std::collections::BTreeMap;

use crate::board::Firmware;
use crate::cpu::RegValue;

/// Which registry view a value is read from: the system's own (64-bit on 64-bit Windows), or
/// the 32-bit programs' (`WOW6432Node`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Native,
    Wow32,
    /// HKEY_CURRENT_USER: the signed-in user's own settings (the system's view).
    User,
}

/// A WMI property's value.
#[derive(Clone, Debug, PartialEq)]
pub enum Wmi {
    Null,
    Bool(bool),
    Int(i64),
    Text(String),
    List(Vec<Wmi>),
}

/// One WMI object: its properties by name.
pub type WmiRow = BTreeMap<String, Wmi>;

/// Why a WMI query gave nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WmiError {
    /// The namespace or class doesn't exist on this Windows (or this edition).
    Missing,
    /// Access denied.
    Denied,
    /// Windows didn't answer in time.
    TimedOut,
    /// Another failure, with its HRESULT.
    Failed(i32),
}

impl WmiError {
    /// What a row says when its query failed so.
    pub fn why(self) -> String {
        match self {
            WmiError::Missing => "not available on this Windows".into(),
            WmiError::Denied => "Windows refused to tell (access denied)".into(),
            WmiError::TimedOut => crate::summary::TIMED_OUT.into(),
            WmiError::Failed(h) => format!("couldn't be read (error 0x{:08X})", h as u32),
        }
    }
}

impl Wmi {
    pub fn text(&self) -> Option<String> {
        match self {
            Wmi::Text(s) => Some(crate::board::clean(s)).filter(|s| !s.is_empty()),
            Wmi::Int(n) => Some(n.to_string()),
            _ => None,
        }
    }

    pub fn int(&self) -> Option<i64> {
        match self {
            Wmi::Int(n) => Some(*n),
            Wmi::Bool(b) => Some(*b as i64),
            // 64-bit numbers come as text.
            Wmi::Text(s) => s.trim().parse().ok(),
            _ => None,
        }
    }

    pub fn bool(&self) -> Option<bool> {
        match self {
            Wmi::Bool(b) => Some(*b),
            Wmi::Int(n) => Some(*n != 0),
            _ => None,
        }
    }

    pub fn ints(&self) -> Vec<i64> {
        match self {
            Wmi::List(v) => v.iter().filter_map(Wmi::int).collect(),
            other => other.int().into_iter().collect(),
        }
    }
}

/// A local date and time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stamp {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
}

impl Stamp {
    /// "2025-03-14 09:12".
    pub fn text(&self) -> String {
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute
        )
    }
}

/// The system's and the user's languages, as Windows names them (`en-US`) with their English
/// names ("English (United States)").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Locales {
    pub system: Option<String>,
    pub user: Option<String>,
    pub ui_system: Option<String>,
    pub ui_user: Option<String>,
    /// Each keyboard layout's language and layout.
    pub keyboards: Vec<String>,
}

/// The time zone.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Zone {
    /// Windows' name for it ("W. Europe Standard Time").
    pub key: String,
    /// Minutes to add to local time for UTC (Windows' bias, daylight saving included).
    pub bias: i32,
    pub daylight_now: bool,
    /// Daylight saving time is off for this zone (the user's setting).
    pub dst_off: bool,
}

/// The processor architecture of Windows and of this program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Arch {
    /// "x64", "x86", "ARM64".
    pub windows: &'static str,
    pub program: &'static str,
}

/// What the Operating System page asks Windows. Every method only reads.
pub trait OsSystem {
    /// The true version (`RtlGetVersion`): major, minor, build.
    fn version(&self) -> (u32, u32, u32);
    /// A value under HKEY_LOCAL_MACHINE in `view`.
    fn reg(&self, view: View, key: &str, value: &str) -> Option<RegValue>;
    /// The names of a key's subkeys, and of its values.
    fn subkeys(&self, view: View, key: &str) -> Vec<String>;
    fn value_names(&self, view: View, key: &str) -> Vec<String>;
    /// `GetProductInfo`'s product type for this version.
    fn product_type(&self) -> Option<u32>;
    fn arch(&self) -> Arch;
    fn firmware(&self) -> Firmware;
    /// `GetSystemMetrics(SM_CLEANBOOT)`: 0 normal, 1 safe mode, 2 safe mode with networking.
    fn clean_boot(&self) -> u32;
    /// The computer's name, its DNS domain and the user's name.
    fn computer(&self) -> Option<String>;
    fn dns_domain(&self) -> Option<String>;
    fn user(&self) -> Option<String>;
    fn locales(&self) -> Locales;
    fn zone(&self) -> Option<Zone>;
    /// The Windows and System32 folders.
    fn windows_dir(&self) -> Option<String>;
    fn system_dir(&self) -> Option<String>;
    /// `GetSystemDEPPolicy`.
    fn dep_policy(&self) -> Option<u32>;
    /// `NtQuerySystemInformation(SystemCodeIntegrityInformation)`'s options.
    fn code_integrity(&self) -> Option<u32>;
    /// Kernel DMA protection (`SystemDmaGuardPolicyInformation`, Windows 10 1803 on).
    fn dma_protection(&self) -> Option<bool>;
    /// Seconds since 1970 (UTC), and milliseconds since Windows started.
    fn now(&self) -> i64;
    fn uptime_ms(&self) -> u64;
    /// A moment (seconds since 1970, UTC) in local time.
    fn local(&self, unix: i64) -> Option<Stamp>;
    /// Whether the firmware has the ACPI table `sig` (`MSDM`: a Windows key in the firmware);
    /// its contents are never read.
    fn acpi_table(&self, sig: [u8; 4]) -> Option<bool>;
    /// A file's version ("10.0.19041.1"); none when the file isn't there or has none.
    fn file_version(&self, path: &str) -> Option<String>;
    /// The ANSI and OEM code pages.
    fn code_pages(&self) -> (u32, u32);
    /// The user's country or region, by its name.
    fn region(&self) -> Option<String>;
    /// The active power plan's name.
    fn power_plan(&self) -> Option<String>;
    /// Windows Update's last successful check and install (its COM object). It has no time
    /// limit of its own: it is read on a thread of its own, the page's limit applying.
    fn update_times(&self) -> Result<crate::os_more::UpdateTimes, WmiError>;
    /// Whether the service `name` is running (the service manager); none when it can't say.
    fn service_running(&self, name: &str) -> Option<bool>;
    /// Hibernation as the power manager has it: possible on this PC, and on (its file there).
    fn hibernation(&self) -> Option<(bool, bool)>;
    /// A WMI query in `namespace` (`root\cimv2`), with a time limit.
    fn wmi(&self, namespace: &str, query: &str) -> Result<Vec<WmiRow>, WmiError>;
    /// A WMI method that only reads (Win32_Tpm's `IsReady`), on the object at `path`.
    fn wmi_call(&self, namespace: &str, path: &str, method: &str) -> Result<WmiRow, WmiError>;
}

const CV: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

/// A string value, cleaned and capped; none when empty.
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

/// The User Account Control settings (`Policies\System`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Uac {
    pub enabled: Option<u32>,
    pub consent: Option<u32>,
    pub secure_desktop: Option<u32>,
}

/// Everything the quick readers give (the registry and one call each).
#[derive(Clone, Debug, Default)]
pub struct OsFacts {
    pub version: (u32, u32, u32),
    pub ubr: Option<u32>,
    pub product_name: Option<String>,
    pub edition_id: Option<String>,
    pub composition_edition: Option<String>,
    pub product_type: Option<u32>,
    pub display_version: Option<String>,
    pub release_id: Option<String>,
    pub csd_version: Option<String>,
    pub build_lab: Option<String>,
    pub installation_type: Option<String>,
    /// When Windows was installed, or last upgraded to a new version (10 and 11 reset it), and
    /// the earliest install the upgrades remember.
    pub installed: Option<Stamp>,
    /// The same, in seconds since 1970: for the time since.
    pub installed_at: Option<i64>,
    pub first_installed: Option<Stamp>,
    /// When Windows last started (now less the time it has run).
    pub started: Option<Stamp>,
    pub registered_owner: Option<String>,
    pub registered_org: Option<String>,
    pub product_id: Option<String>,
    pub computer: Option<String>,
    pub dns_domain: Option<String>,
    pub user: Option<String>,
    pub arch: Arch,
    pub firmware: Firmware,
    pub secure_boot: Option<bool>,
    pub fast_startup: Option<bool>,
    pub clean_boot: u32,
    pub locales: Locales,
    pub zone: Option<Zone>,
    /// The time zone's display name ("(UTC+01:00) Amsterdam, Berlin...").
    pub zone_display: Option<String>,
    pub time_server: Option<String>,
    pub time_sync: Option<String>,
    pub windows_dir: Option<String>,
    pub system_dir: Option<String>,
    pub dotnet: Vec<String>,
    pub dotnet_core: Vec<String>,
    pub powershell: Vec<String>,
    /// The page files' setting (`PagingFiles`): "C:\pagefile.sys 0 0", "?:\pagefile.sys"...
    pub paging: Vec<String>,
    pub uac: Uac,
    pub dep: Option<u32>,
    pub code_integrity: Option<u32>,
    /// Virtualization-based security and memory integrity as set in the registry (Device Guard).
    pub vbs_setting: Option<u32>,
    pub hvci_setting: Option<u32>,
    pub lsa_protection: Option<u32>,
    pub smart_app_control: Option<u32>,
    pub dma_protection: Option<bool>,
    pub developer_mode: Option<u32>,
    /// What waits for a restart.
    pub pending: Vec<&'static str>,
    /// The rest: security, servicing, languages, platforms, power and recovery.
    pub more: crate::os_more::More,
}

impl OsFacts {
    pub fn build(&self) -> u32 {
        self.version.2
    }

    /// Windows 7 (and Server 2008 R2): build 7601 and below.
    pub fn win7(&self) -> bool {
        self.build() < 9200
    }

    /// Windows 10 or later.
    pub fn win10(&self) -> bool {
        self.version.0 >= 10
    }
}

/// .NET Framework 4.5 and later by its `Release` number (Microsoft's published table): the
/// first release number of each version.
pub fn dotnet4(release: u32) -> &'static str {
    const VERSIONS: &[(u32, &str)] = &[
        (533_320, "4.8.1"),
        (528_040, "4.8"),
        (461_808, "4.7.2"),
        (461_308, "4.7.1"),
        (460_798, "4.7"),
        (394_802, "4.6.2"),
        (394_254, "4.6.1"),
        (393_295, "4.6"),
        (379_893, "4.5.2"),
        (378_675, "4.5.1"),
        (378_389, "4.5"),
    ];
    VERSIONS
        .iter()
        .find(|(r, _)| release >= *r)
        .map_or("4.0", |(_, v)| v)
}

const NDP: &str = r"SOFTWARE\Microsoft\NET Framework Setup\NDP";

/// Every .NET Framework installed, newest first: "4.8.1 (release 533320)", "3.5 SP1".
pub fn dotnet_framework(sys: &impl OsSystem) -> Vec<String> {
    let mut out = Vec::new();
    let v = View::Native;
    if let Some(r) = dword(sys, v, &format!(r"{NDP}\v4\Full"), "Release") {
        out.push(format!("{} (release {r})", dotnet4(r)));
    } else if dword(sys, v, &format!(r"{NDP}\v4\Full"), "Install") == Some(1) {
        out.push("4.0".into());
    } else if dword(sys, v, &format!(r"{NDP}\v4\Client"), "Install") == Some(1) {
        out.push("4.0 Client Profile".into());
    }
    for (key, name) in [
        (r"v3.5", "3.5"),
        (r"v3.0", "3.0"),
        (r"v2.0.50727", "2.0"),
        (r"v1.1.4322", "1.1"),
    ] {
        let k = format!(r"{NDP}\{key}");
        let installed = dword(sys, v, &k, "Install") == Some(1)
            || dword(sys, v, &format!(r"{k}\Setup"), "InstallSuccess") == Some(1);
        if !installed {
            continue;
        }
        out.push(match dword(sys, v, &k, "SP") {
            Some(sp) if sp > 0 => format!("{name} SP{sp}"),
            _ => name.to_string(),
        });
    }
    out
}

/// .NET (Core) and .NET 5+ runtimes: each shared framework's versions, per architecture
/// (`dotnet\Setup\InstalledVersions`, kept in the 32-bit view for every architecture).
pub fn dotnet_runtimes(sys: &impl OsSystem) -> Vec<String> {
    let mut out = Vec::new();
    for arch in ["x64", "x86", "arm64"] {
        for fx in [
            "Microsoft.NETCore.App",
            "Microsoft.WindowsDesktop.App",
            "Microsoft.AspNetCore.App",
        ] {
            let key = format!(r"SOFTWARE\dotnet\Setup\InstalledVersions\{arch}\sharedfx\{fx}");
            let mut versions: Vec<String> = sys
                .value_names(View::Wow32, &key)
                .into_iter()
                .chain(sys.value_names(View::Native, &key))
                .map(|s| crate::board::clean(&s))
                .filter(|s| !s.is_empty())
                .take(64)
                .collect();
            versions.sort_by_key(|v| std::cmp::Reverse(version_key(v)));
            versions.dedup();
            let short = fx.trim_start_matches("Microsoft.").trim_end_matches(".App");
            for ver in versions {
                out.push(format!("{short} {ver} ({arch})"));
            }
        }
    }
    out
}

/// A version's numbers, for sorting ("8.0.11" before "8.0.2").
fn version_key(v: &str) -> Vec<u64> {
    v.split(['.', '-'])
        .map(|p| p.parse::<u64>().unwrap_or(0))
        .collect()
}

/// Every PowerShell installed: Windows PowerShell 2.0 and 5.1, and PowerShell 7 and later.
pub fn powershell(sys: &impl OsSystem) -> Vec<String> {
    let mut out = Vec::new();
    for n in ["3", "1"] {
        let key = format!(r"SOFTWARE\Microsoft\PowerShell\{n}\PowerShellEngine");
        if let Some(v) = text(sys, View::Native, &key, "PowerShellVersion") {
            out.push(format!("Windows PowerShell {v}"));
        }
    }
    let core = r"SOFTWARE\Microsoft\PowerShellCore\InstalledVersions";
    for view in [View::Native, View::Wow32] {
        for id in sys.subkeys(view, core).into_iter().take(32) {
            if let Some(v) = text(sys, view, &format!(r"{core}\{id}"), "SemanticVersion") {
                let s = format!("PowerShell {v}");
                if !out.contains(&s) {
                    out.push(s);
                }
            }
        }
    }
    out
}

/// What waits for Windows to restart: component servicing, Windows Update, files to replace.
pub fn pending(sys: &impl OsSystem) -> Vec<&'static str> {
    let v = View::Native;
    let has = |parent: &str, name: &str| {
        sys.subkeys(v, parent)
            .iter()
            .any(|k| k.eq_ignore_ascii_case(name))
    };
    let mut out = Vec::new();
    if has(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing",
        "RebootPending",
    ) {
        out.push("Windows component updates");
    }
    if has(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update",
        "RebootRequired",
    ) {
        out.push("Windows Update");
    }
    if sys
        .reg(
            v,
            r"SYSTEM\CurrentControlSet\Control\Session Manager",
            "PendingFileRenameOperations",
        )
        .is_some_and(|r| match r {
            RegValue::Multi(l) => l.iter().any(|s| !s.is_empty()),
            _ => true,
        })
    {
        out.push("files to replace");
    }
    out
}

/// The earliest install the feature updates remember (`Setup\Source OS (Updated on ...)`
/// keys), as seconds since 1970.
pub fn first_install(sys: &impl OsSystem) -> Option<i64> {
    sys.subkeys(View::Native, r"SYSTEM\Setup")
        .into_iter()
        .filter(|k| k.starts_with("Source OS"))
        .take(64)
        .filter_map(|k| {
            dword(
                sys,
                View::Native,
                &format!(r"SYSTEM\Setup\{k}"),
                "InstallDate",
            )
        })
        .filter(|&d| d > 0)
        .min()
        .map(i64::from)
}

/// A FILETIME (100 ns since 1601) as seconds since 1970.
pub fn filetime_unix(ft: u64) -> Option<i64> {
    let secs = (ft / 10_000_000) as i64;
    secs.checked_sub(11_644_473_600).filter(|&s| s > 0)
}

/// A date in the calendar from days since 1970.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// A hotfix's "installed on" as the rest of the page writes dates ("2026-12-06"): Windows gives
/// it as month/day/year, or on some systems as a FILETIME in hex. Anything else stays as it is.
pub fn hotfix_date(s: &str) -> String {
    let t = s.trim();
    let mdy: Vec<&str> = t.split('/').collect();
    if let [m, d, y] = mdy[..]
        && let (Ok(m), Ok(d), Ok(y)) = (m.parse::<u32>(), d.parse::<u32>(), y.parse::<u32>())
        && (1..=12).contains(&m)
        && (1..=31).contains(&d)
        && (1601..=9999).contains(&y)
    {
        return format!("{y:04}-{m:02}-{d:02}");
    }
    if t.len() == 16
        && t.bytes().all(|b| b.is_ascii_hexdigit())
        && let Some(unix) = u64::from_str_radix(t, 16).ok().and_then(filetime_unix)
    {
        let (y, m, d) = civil_from_days(unix.div_euclid(86_400));
        return format!("{y:04}-{m:02}-{d:02}");
    }
    t.to_string()
}

/// The day a hotfix's date (as [`hotfix_date`] writes it) names, as a number to sort by; none
/// for a date Windows gave in a form of its own.
pub fn hotfix_day(date: &str) -> Option<f64> {
    let ymd: Vec<u32> = date
        .split('-')
        .map(|p| p.parse().ok())
        .collect::<Option<_>>()?;
    let [y, m, d] = ymd[..] else { return None };
    Some(f64::from(y) * 10_000.0 + f64::from(m) * 100.0 + f64::from(d))
}

/// Whether a time server is one of Windows' own (time.windows.com, as Windows sets it): the
/// only ones that say nothing about where this PC is or whose it is.
pub fn windows_time_server(s: &str) -> bool {
    !s.trim().is_empty()
        && s.split([',', ' '])
            .filter(|p| !p.is_empty() && !p.starts_with("0x"))
            .all(|p| p.eq_ignore_ascii_case("time.windows.com"))
}

/// Reads every quick fact.
pub fn read(sys: &impl OsSystem) -> OsFacts {
    let n = View::Native;
    let version = sys.version();
    let installed = match sys.reg(n, CV, "InstallTime") {
        Some(RegValue::Qword(ft)) => filetime_unix(ft),
        _ => None,
    }
    .or_else(|| {
        dword(sys, n, CV, "InstallDate")
            .filter(|&d| d > 0)
            .map(i64::from)
    });
    let first = first_install(sys).filter(|f| installed.is_none_or(|i| *f < i));
    let uptime = (sys.uptime_ms() / 1000) as i64;
    let started = sys.now().checked_sub(uptime);
    let policies = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
    let paging = match sys.reg(
        n,
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management",
        "PagingFiles",
    ) {
        Some(RegValue::Multi(l)) => l
            .into_iter()
            .map(|s| crate::board::clean(&s))
            .filter(|s| !s.is_empty())
            .take(26)
            .collect(),
        Some(RegValue::Str(s)) if !s.trim().is_empty() => vec![crate::board::clean(&s)],
        _ => Vec::new(),
    };
    let zone = sys.zone();
    let zone_display = zone
        .as_ref()
        .and_then(|z| text(sys, n, &format!(r"{CV}\Time Zones\{}", z.key), "Display"));
    let w32 = r"SYSTEM\CurrentControlSet\Services\W32Time\Parameters";
    OsFacts {
        version,
        ubr: dword(sys, n, CV, "UBR"),
        product_name: text(sys, n, CV, "ProductName"),
        edition_id: text(sys, n, CV, "EditionID"),
        composition_edition: text(sys, n, CV, "CompositionEditionID"),
        product_type: sys.product_type(),
        display_version: text(sys, n, CV, "DisplayVersion"),
        release_id: text(sys, n, CV, "ReleaseId"),
        csd_version: text(sys, n, CV, "CSDVersion"),
        build_lab: text(sys, n, CV, "BuildLabEx").or_else(|| text(sys, n, CV, "BuildLab")),
        installation_type: text(sys, n, CV, "InstallationType"),
        installed: installed.and_then(|t| sys.local(t)),
        installed_at: installed,
        first_installed: first.and_then(|t| sys.local(t)),
        started: started.and_then(|t| sys.local(t)),
        registered_owner: text(sys, n, CV, "RegisteredOwner"),
        registered_org: text(sys, n, CV, "RegisteredOrganization"),
        product_id: text(sys, n, CV, "ProductId"),
        computer: sys.computer(),
        dns_domain: sys.dns_domain(),
        user: sys.user(),
        arch: sys.arch(),
        firmware: sys.firmware(),
        secure_boot: dword(
            sys,
            n,
            r"SYSTEM\CurrentControlSet\Control\SecureBoot\State",
            "UEFISecureBootEnabled",
        )
        .map(|d| d == 1),
        fast_startup: dword(
            sys,
            n,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
            "HiberbootEnabled",
        )
        .map(|d| d == 1),
        clean_boot: sys.clean_boot(),
        locales: sys.locales(),
        zone,
        zone_display,
        time_server: text(sys, n, w32, "NtpServer"),
        time_sync: text(sys, n, w32, "Type"),
        windows_dir: sys.windows_dir(),
        system_dir: sys.system_dir(),
        dotnet: dotnet_framework(sys),
        dotnet_core: dotnet_runtimes(sys),
        powershell: powershell(sys),
        paging,
        uac: Uac {
            enabled: dword(sys, n, policies, "EnableLUA"),
            consent: dword(sys, n, policies, "ConsentPromptBehaviorAdmin"),
            secure_desktop: dword(sys, n, policies, "PromptOnSecureDesktop"),
        },
        dep: sys.dep_policy(),
        code_integrity: sys.code_integrity(),
        vbs_setting: dword(
            sys,
            n,
            r"SYSTEM\CurrentControlSet\Control\DeviceGuard",
            "EnableVirtualizationBasedSecurity",
        ),
        hvci_setting: dword(
            sys,
            n,
            r"SYSTEM\CurrentControlSet\Control\DeviceGuard\Scenarios\HypervisorEnforcedCodeIntegrity",
            "Enabled",
        ),
        lsa_protection: dword(sys, n, r"SYSTEM\CurrentControlSet\Control\Lsa", "RunAsPPL"),
        smart_app_control: dword(
            sys,
            n,
            r"SYSTEM\CurrentControlSet\Control\CI\Policy",
            "VerifiedAndReputablePolicyState",
        ),
        dma_protection: sys.dma_protection(),
        developer_mode: dword(
            sys,
            n,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\AppModelUnlock",
            "AllowDevelopmentWithoutDevLicense",
        ),
        pending: pending(sys),
        more: crate::os_more::read(sys),
    }
}

// ---- The slow facts (WMI) ----

/// Windows' licence (`SoftwareLicensingProduct`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct License {
    pub name: Option<String>,
    pub description: Option<String>,
    /// 0 unlicensed, 1 licensed, 2 to 6 grace periods and notification.
    pub status: Option<i64>,
    /// Minutes left in a grace period.
    pub grace_minutes: Option<i64>,
    /// "Retail", "OEM:DM", "Volume:MAK"... (Windows 8 on; on 7 from the description).
    pub channel: Option<String>,
    /// The key's last five characters: identifying.
    pub partial_key: Option<String>,
    /// An evaluation's end (Windows 8 on), in seconds since 1970 and in local time.
    pub eval_end: Option<i64>,
    pub eval_end_local: Option<Stamp>,
    /// A KMS client's server: the one set ("kms.example:1688") and the one found in DNS.
    pub kms: Option<String>,
    pub kms_found: Option<String>,
    /// Minutes between a KMS client's renewals, and between its tries while not activated.
    pub renewal_minutes: Option<i64>,
    pub retry_minutes: Option<i64>,
}

/// A volume's BitLocker state (`Win32_EncryptableVolume`). Recovery keys are never read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Encryption {
    pub letter: Option<String>,
    /// 0 off, 1 on, 2 unknown (locked).
    pub protection: Option<i64>,
    /// 0 fully decrypted, 1 fully encrypted, 2 encrypting, 3 decrypting, 4 and 5 paused.
    pub conversion: Option<i64>,
    pub method: Option<i64>,
    /// 0 the system's volume, 1 a fixed data volume, 2 a removable one.
    pub kind: Option<i64>,
}

/// Virtualization-based security (`Win32_DeviceGuard`, Windows 10 on).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceGuard {
    /// 0 off, 1 on but not running, 2 running.
    pub vbs: Option<i64>,
    /// Services: 1 Credential Guard, 2 memory integrity, 3 System Guard, 4 SMM measurement,
    /// 5 kernel stack protection, 7 paging translation protection.
    pub configured: Vec<i64>,
    pub running: Vec<i64>,
    /// What the hardware offers: 1 hypervisor, 2 Secure Boot, 3 DMA protection, 4 secure memory
    /// overwrite, 5 NX protections, 6 SMM mitigations, 7 MBEC/GMET, 8 APIC virtualization.
    pub available: Vec<i64>,
    /// 0 off, 1 audit, 2 enforced: code integrity policies, kernel and user mode.
    pub ci_policy: Option<i64>,
    pub umci_policy: Option<i64>,
}

/// The TPM (`Win32_Tpm`, administrator only).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tpm {
    /// "2.0, 0, 1.59": the version, its level and revision.
    pub spec: Option<String>,
    pub maker: Option<String>,
    pub maker_version: Option<String>,
    pub enabled: Option<bool>,
    pub activated: Option<bool>,
    pub owned: Option<bool>,
    pub ready: Option<bool>,
}

/// An installed update (`Win32_QuickFixEngineering`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hotfix {
    pub id: String,
    pub kind: Option<String>,
    pub installed: Option<String>,
}

/// The computer's domain or workgroup and the page file's management (`Win32_ComputerSystem`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Membership {
    pub domain: Option<String>,
    pub in_domain: Option<bool>,
    pub workgroup: Option<String>,
    pub managed_page_file: Option<bool>,
    /// A hypervisor runs under Windows (Hyper-V, or Windows in a virtual machine; Windows 8
    /// on).
    pub hypervisor: Option<bool>,
}

/// Everything WMI gives the page: each part read, or why not.
#[derive(Clone, Debug)]
pub struct OsSlow {
    pub licenses: Result<Vec<License>, WmiError>,
    pub bitlocker: Result<Vec<Encryption>, WmiError>,
    pub device_guard: Result<Option<DeviceGuard>, WmiError>,
    pub tpm: Result<Option<Tpm>, WmiError>,
    pub hotfixes: Result<Vec<Hotfix>, WmiError>,
    pub membership: Result<Option<Membership>, WmiError>,
    pub antivirus: Result<Vec<crate::os_more::Antivirus>, WmiError>,
    pub defender: Result<Option<crate::os_more::Defender>, WmiError>,
    /// Seconds since Windows started when this was read: a grace period counts down from it.
    pub read_uptime_s: u64,
}

/// Windows' own licence application id (the other products are Office and the like).
const WINDOWS_APP: &str = "55c92734-d682-4d71-983e-d6ec3f16059f";

/// The WMI namespaces and queries the page makes, by name: every one only reads. Never
/// `Win32_Product` (a test holds it).
pub fn queries(build: u32) -> [(&'static str, &'static str, String); 6] {
    let kms = "KeyManagementServiceMachine, KeyManagementServicePort, DiscoveredKeyManagementServiceMachineName, DiscoveredKeyManagementServiceMachinePort, VLRenewalInterval, VLActivationInterval";
    let licence_props = if build >= 9200 {
        format!(
            "Name, Description, LicenseStatus, GracePeriodRemaining, PartialProductKey, ProductKeyChannel, EvaluationEndDate, {kms}"
        )
    } else {
        format!("Name, Description, LicenseStatus, GracePeriodRemaining, PartialProductKey, {kms}")
    };
    let membership = if build >= 9200 {
        "SELECT Domain, PartOfDomain, Workgroup, AutomaticManagedPagefile, HypervisorPresent FROM Win32_ComputerSystem"
    } else {
        "SELECT Domain, PartOfDomain, Workgroup, AutomaticManagedPagefile FROM Win32_ComputerSystem"
    };
    [
        (
            "licence",
            r"root\cimv2",
            format!(
                "SELECT {licence_props} FROM SoftwareLicensingProduct WHERE ApplicationID = '{WINDOWS_APP}' AND PartialProductKey IS NOT NULL"
            ),
        ),
        (
            "bitlocker",
            r"root\CIMV2\Security\MicrosoftVolumeEncryption",
            "SELECT * FROM Win32_EncryptableVolume".into(),
        ),
        (
            "device guard",
            r"root\Microsoft\Windows\DeviceGuard",
            "SELECT * FROM Win32_DeviceGuard".into(),
        ),
        (
            "tpm",
            r"root\CIMV2\Security\MicrosoftTpm",
            "SELECT * FROM Win32_Tpm".into(),
        ),
        (
            "hotfixes",
            r"root\cimv2",
            "SELECT HotFixID, Description, InstalledOn FROM Win32_QuickFixEngineering".into(),
        ),
        ("membership", r"root\cimv2", membership.into()),
    ]
}

fn get<'a>(r: &'a WmiRow, k: &str) -> Option<&'a Wmi> {
    r.get(k).filter(|v| **v != Wmi::Null)
}

/// "Windows(R) Operating System, OEM_DM channel" (Windows 7's description) as "OEM_DM".
pub fn channel_of(description: &str) -> Option<String> {
    let d = description.trim();
    let before = d.strip_suffix("channel")?.trim_end();
    let word = before.rsplit([',', ' ']).next()?.trim();
    (!word.is_empty()).then(|| crate::board::clean(word))
}

/// Reads every slow fact. Each query has its own time limit (the trait's); one that fails
/// leaves only its part saying why.
pub fn read_slow(sys: &impl OsSystem, build: u32) -> OsSlow {
    let q = queries(build);
    let run = |i: usize| sys.wmi(q[i].1, &q[i].2);
    let licenses = run(0).map(|rows| {
        rows.iter()
            .take(16)
            .map(|r| {
                let description = get(r, "Description").and_then(Wmi::text);
                let eval_end = get(r, "EvaluationEndDate")
                    .and_then(Wmi::text)
                    .and_then(|t| crate::os_more::wmi_time(&t));
                // "kms.example:1688": a server, with its port when one is set.
                let server = |name: &str, port: &str| {
                    let machine = get(r, name).and_then(Wmi::text)?;
                    Some(match get(r, port).and_then(Wmi::int).filter(|&p| p > 0) {
                        Some(p) => format!("{machine}:{p}"),
                        None => machine,
                    })
                };
                License {
                    name: get(r, "Name").and_then(Wmi::text),
                    channel: get(r, "ProductKeyChannel")
                        .and_then(Wmi::text)
                        .or_else(|| description.as_deref().and_then(channel_of)),
                    description,
                    status: get(r, "LicenseStatus").and_then(Wmi::int),
                    grace_minutes: get(r, "GracePeriodRemaining").and_then(Wmi::int),
                    partial_key: get(r, "PartialProductKey").and_then(Wmi::text),
                    eval_end,
                    eval_end_local: eval_end.and_then(|t| sys.local(t)),
                    kms: server("KeyManagementServiceMachine", "KeyManagementServicePort"),
                    kms_found: server(
                        "DiscoveredKeyManagementServiceMachineName",
                        "DiscoveredKeyManagementServiceMachinePort",
                    ),
                    renewal_minutes: get(r, "VLRenewalInterval").and_then(Wmi::int),
                    retry_minutes: get(r, "VLActivationInterval").and_then(Wmi::int),
                }
            })
            .collect()
    });
    let bitlocker = run(1).map(|rows| {
        let mut v: Vec<Encryption> = rows
            .iter()
            .take(64)
            .map(|r| Encryption {
                letter: get(r, "DriveLetter").and_then(Wmi::text),
                protection: get(r, "ProtectionStatus").and_then(Wmi::int),
                conversion: get(r, "ConversionStatus").and_then(Wmi::int),
                method: get(r, "EncryptionMethod").and_then(Wmi::int),
                kind: get(r, "VolumeType").and_then(Wmi::int),
            })
            .collect();
        v.sort_by(|a, b| a.letter.cmp(&b.letter));
        v
    });
    let device_guard = run(2).map(|rows| {
        rows.first().map(|r| DeviceGuard {
            vbs: get(r, "VirtualizationBasedSecurityStatus").and_then(Wmi::int),
            configured: get(r, "SecurityServicesConfigured").map_or(Vec::new(), Wmi::ints),
            running: get(r, "SecurityServicesRunning").map_or(Vec::new(), Wmi::ints),
            available: get(r, "AvailableSecurityProperties").map_or(Vec::new(), Wmi::ints),
            ci_policy: get(r, "CodeIntegrityPolicyEnforcementStatus").and_then(Wmi::int),
            umci_policy: get(r, "UsermodeCodeIntegrityPolicyEnforcementStatus").and_then(Wmi::int),
        })
    });
    let tpm = run(3).map(|rows| {
        rows.first().map(|r| {
            // "Is it ready" is a method that only reads, called on the object by its path in
            // its namespace ("Win32_Tpm=@"); the full path names the computer too.
            let ready = get(r, "__RELPATH")
                .or_else(|| get(r, "__PATH"))
                .and_then(Wmi::text)
                .and_then(|p| sys.wmi_call(q[3].1, &p, "IsReady").ok())
                .and_then(|out| get(&out, "IsReady").and_then(Wmi::bool));
            Tpm {
                spec: get(r, "SpecVersion").and_then(Wmi::text),
                maker: get(r, "ManufacturerIdTxt").and_then(Wmi::text),
                maker_version: get(r, "ManufacturerVersion").and_then(Wmi::text),
                enabled: get(r, "IsEnabled_InitialValue").and_then(Wmi::bool),
                activated: get(r, "IsActivated_InitialValue").and_then(Wmi::bool),
                owned: get(r, "IsOwned_InitialValue").and_then(Wmi::bool),
                ready,
            }
        })
    });
    let hotfixes = run(4).map(|rows| {
        rows.iter()
            .take(1024)
            .filter_map(|r| {
                Some(Hotfix {
                    id: get(r, "HotFixID").and_then(Wmi::text)?,
                    kind: get(r, "Description").and_then(Wmi::text),
                    installed: get(r, "InstalledOn")
                        .and_then(Wmi::text)
                        .map(|t| hotfix_date(&t)),
                })
            })
            .collect()
    });
    let membership = run(5).map(|rows| {
        rows.first().map(|r| Membership {
            domain: get(r, "Domain").and_then(Wmi::text),
            in_domain: get(r, "PartOfDomain").and_then(Wmi::bool),
            workgroup: get(r, "Workgroup").and_then(Wmi::text),
            managed_page_file: get(r, "AutomaticManagedPagefile").and_then(Wmi::bool),
            hypervisor: get(r, "HypervisorPresent").and_then(Wmi::bool),
        })
    });
    // Security Center is on client editions; Defender's WMI from Windows 8 on.
    let antivirus = crate::os_more::read_antivirus(sys);
    let defender = if build >= 9200 {
        crate::os_more::read_defender(sys)
    } else {
        Err(WmiError::Missing)
    };
    OsSlow {
        licenses,
        bitlocker,
        device_guard,
        tpm,
        hotfixes,
        membership,
        antivirus,
        defender,
        read_uptime_s: sys.uptime_ms() / 1000,
    }
}

// ---- How the facts read ----

/// Windows' name: `ProductName`, with "Windows 11" for builds from 22000 on (Windows 11 still
/// writes "Windows 10" there).
pub fn product(f: &OsFacts) -> Option<String> {
    let name = f.product_name.clone()?;
    Some(if f.build() >= 22000 {
        name.replacen("Windows 10", "Windows 11", 1)
    } else {
        name
    })
}

/// The release: "24H2", "1909", "Service Pack 1", or "8.1" from the version.
pub fn release(f: &OsFacts) -> Option<String> {
    f.display_version
        .clone()
        .or_else(|| f.release_id.clone().filter(|_| f.win10()))
        .or_else(|| f.csd_version.clone())
        .or_else(|| (f.version.0, f.version.1).eq(&(6, 3)).then(|| "8.1".into()))
}

/// The build with its revision: "26100.2605"; Windows 7 and 8.1 keep the revision in
/// `BuildLabEx` ("7601.24545.amd64fre...").
pub fn build_text(f: &OsFacts) -> String {
    let rev = f.ubr.or_else(|| {
        let lab = f.build_lab.as_deref()?;
        let mut parts = lab.split('.');
        let b: u32 = parts.next()?.parse().ok()?;
        (b == f.build()).then(|| parts.next()?.parse().ok())?
    });
    match rev {
        Some(r) => format!("{}.{r}", f.build()),
        None => f.build().to_string(),
    }
}

/// The User Account Control level, as its slider names it.
pub fn uac_text(u: &Uac) -> Option<String> {
    if u.enabled == Some(0) {
        return Some("off".into());
    }
    Some(match (u.consent?, u.secure_desktop.unwrap_or(1)) {
        (2, 1) => "always notify".into(),
        (5, 1) => "notify when apps make changes (the default)".into(),
        (5, 0) => "notify when apps make changes, without dimming the desktop".into(),
        (0, _) => "never notify".into(),
        (c, d) => format!("custom (prompt {c}, secure desktop {d})"),
    })
}

/// Data Execution Prevention's system policy.
pub fn dep_text(p: u32) -> &'static str {
    match p {
        0 => "off for every program",
        1 => "on for every program",
        2 => "on for Windows' own programs (the default)",
        3 => "on for every program but those excluded",
        _ => "unknown",
    }
}

/// A licence's state.
pub fn license_text(l: &License) -> String {
    let days = l.grace_minutes.filter(|&m| m > 0).map(|m| m / (60 * 24));
    let grace = |what: &str| match days {
        Some(d) => format!("{what} ({d} days left)"),
        None => what.to_string(),
    };
    match l.status {
        Some(0) => "not activated".into(),
        Some(1) => "activated".into(),
        Some(2) => grace("not activated yet: in its first grace period"),
        Some(3) => grace("needs activating again: in a grace period (hardware changed)"),
        Some(4) => grace("in a grace period: not genuine"),
        Some(5) => "not activated (notification mode)".into(),
        Some(6) => grace("in an extended grace period"),
        Some(n) => format!("unknown state ({n})"),
        None => "not reported".into(),
    }
}

/// A volume's BitLocker state: "on, fully encrypted, XTS-AES 128".
pub fn bitlocker_text(e: &Encryption) -> String {
    let mut parts: Vec<String> = Vec::new();
    parts.push(
        match e.protection {
            Some(0) => "off",
            Some(1) => "on",
            Some(2) => "locked",
            _ => "unknown",
        }
        .into(),
    );
    if let Some(c) = e.conversion {
        parts.push(
            match c {
                0 => "not encrypted",
                1 => "fully encrypted",
                2 => "encrypting",
                3 => "decrypting",
                4 => "encryption paused",
                5 => "decryption paused",
                _ => "unknown progress",
            }
            .into(),
        );
    }
    if let Some(m) = e.method.filter(|&m| m != 0) {
        parts.push(
            match m {
                1 => "AES 128 with diffuser",
                2 => "AES 256 with diffuser",
                3 => "AES 128",
                4 => "AES 256",
                5 => "the drive's own hardware encryption",
                6 => "XTS-AES 128",
                7 => "XTS-AES 256",
                _ => "another method",
            }
            .into(),
        );
    }
    parts.join(", ")
}

/// A Device Guard security service's name.
pub fn guard_service(n: i64) -> Option<&'static str> {
    Some(match n {
        1 => "Credential Guard",
        2 => "Memory integrity (HVCI)",
        3 => "System Guard Secure Launch",
        4 => "SMM firmware measurement",
        5 => "Kernel stack protection",
        6 => "Kernel stack protection (audit)",
        7 => "Paging translation protection",
        _ => return None,
    })
}

/// A UTC offset in Windows' bias (minutes to add for UTC): "UTC+01:00".
pub fn utc_offset(bias: i32) -> String {
    let off = -bias;
    let sign = if off < 0 { '-' } else { '+' };
    let a = off.unsigned_abs();
    format!("UTC{sign}{:02}:{:02}", a / 60, a % 60)
}

/// The time server without its flags: "time.windows.com,0x9" reads "time.windows.com".
pub fn time_server(s: &str) -> String {
    s.split_whitespace()
        .map(|p| p.split(',').next().unwrap_or(p))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The page files' setting in words.
pub fn paging_text(list: &[String]) -> String {
    if list.is_empty() {
        return "no page file".into();
    }
    list.iter()
        .map(|e| {
            let mut p = e.split_whitespace();
            let path = p.next().unwrap_or("");
            let (min, max) = (p.next(), p.next());
            if path.starts_with("?:") {
                return "sized by Windows, on every drive".to_string();
            }
            match (min, max) {
                (Some("0"), Some("0")) | (None, None) => format!("{path}: sized by Windows"),
                (Some(a), Some(b)) => format!("{path}: {a} to {b} MB"),
                _ => path.to_string(),
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

// ---- The page ----

use crate::fmt;
use crate::live::{self, Live};
use crate::model::*;
use crate::summary::{self, Got};

/// A row with the value, else one that says why there is none.
fn row(label: &str, v: Option<String>, why: &str) -> Row {
    match v {
        Some(v) if !v.is_empty() => Row::new(label, v),
        _ => Row::missing(label, why),
    }
}

fn private_row(label: &str, v: Option<String>, why: &str) -> Row {
    match v {
        Some(v) if !v.is_empty() => Row::new(label, v).private(),
        _ => Row::missing(label, why),
    }
}

const NOT_SET: &str = "not set";
const NO_WIN7: &str = "not available on Windows 7";

/// A row filled from the slow facts' part `part`, or saying why it isn't there.
fn slow_row<T>(
    label: &str,
    slow: Got<'_, OsSlow>,
    part: impl Fn(&OsSlow) -> &Result<T, WmiError>,
    f: impl Fn(&T) -> Row,
) -> Row {
    match slow.get() {
        Some(s) => match part(s) {
            Ok(v) => f(v),
            Err(e) => Row::missing(label, e.why()),
        },
        None => Row::missing(label, slow.why()),
    }
}

fn windows(f: &OsFacts) -> Section {
    let arch = match (f.arch.windows, f.arch.program) {
        (w, p) if w == p || p.is_empty() => format!("{} ({w})", bits(w)),
        ("x64", "x86") => "64-bit (x64), this program runs as 32-bit".into(),
        ("ARM64", p) => format!("64-bit (ARM64), this program runs as {p}, emulated"),
        (w, p) => format!("{} ({w}), this program runs as {p}", bits(w)),
    };
    Section::new("Windows")
        .row(row("Name", product(f), "Windows doesn't say"))
        .row(row("Version", release(f), "Windows doesn't say").hint(
            "The release: Windows 10 and 11 get a new one each year (24H2: 2024, second half).",
        ))
        .row(Row::new("Build", build_text(f)).hint(
            "The build and, after the dot, the update revision: it grows with each monthly update.",
        ))
        .row(
            Row::new("Kernel version", format!("{}.{}", f.version.0, f.version.1)).hint(
                "Windows' internal version number: 6.1 is Windows 7, 10.0 is Windows 10 and 11.",
            ),
        )
        .row(row("HAL", f.more.hal.clone(), "Windows doesn't say").hint(
            "The hardware abstraction layer: the part of Windows between its kernel and the board.",
        ))
        .row(Row::new("Architecture", arch))
        .row(row("Edition", f.edition_id.clone(), "Windows doesn't say"))
        .row(
            row(
                "Composition edition",
                f.composition_edition.clone(),
                if f.win10() {
                    "Windows doesn't say"
                } else {
                    "not used before Windows 10"
                },
            )
            .hint("The edition Windows was built as; N and KN editions come without media apps."),
        )
        .row(
            row(
                "Product type",
                f.product_type.map(|t| match crate::os_more::sku_name(t) {
                    Some(name) => format!("{t} (0x{t:X}): {name}"),
                    None => format!("{t} (0x{t:X})"),
                }),
                "Windows doesn't say",
            )
            .hint("Windows' own number for its edition (GetProductInfo)."),
        )
        .row(row(
            "Installation type",
            f.installation_type.clone(),
            "Windows doesn't say",
        ))
        .row(
            row("Build lab", f.build_lab.clone(), "Windows doesn't say")
                .hint("Where and when Microsoft built this kernel."),
        )
}

fn bits(arch: &str) -> &'static str {
    match arch {
        "x86" => "32-bit",
        _ => "64-bit",
    }
}

fn started(f: &OsFacts, now: Option<&Live>) -> Section {
    let mut s = Section::new("Installed and started")
        .row(row(
            "Installed",
            crate::os_more::when(
                f.installed,
                f.installed_at,
                crate::os_more::now_of(&f.more, now),
            ),
            "Windows doesn't say",
        ).hint(
            "When Windows was installed, or last moved to a new version (Windows 10 and 11 reset this date with each yearly update).",
        ));
    if let Some(first) = f.first_installed {
        s = s.row(
            Row::new("First installed", first.text())
                .hint("The earliest install the yearly updates remember."),
        );
    }
    s = s
        .row(row("Last started", f.started.map(|t| t.text()), "Windows doesn't say"))
        .row(match now.and_then(|l| l.uptime_s) {
            Some(up) => {
                let r = Row::new("Running for", live::uptime(up));
                if f.fast_startup == Some(true) {
                    r.hint("Counted from the last full start: with Fast Startup, shutting down and starting again doesn't restart Windows, only a restart does.")
                } else {
                    r
                }
            }
            None => Row::missing(
                "Running for",
                if now.is_some_and(|l| l.failed) {
                    summary::NOT_READ
                } else {
                    summary::READING
                },
            ),
        })
        .row(match f.fast_startup {
            Some(on) => Row::new("Fast Startup", if on { "on" } else { "off" }).hint(
                "Shutting down saves Windows' core to disk so the next start is quicker.",
            ),
            None if f.win7() => Row::missing("Fast Startup", NO_WIN7),
            None => Row::new("Fast Startup", "off (not set)"),
        })
        .row(Row::new(
            "Started in",
            match f.clean_boot {
                0 => "normal mode",
                1 => "safe mode",
                2 => "safe mode with networking",
                _ => "an unknown mode",
            },
        ))
        .row(match f.firmware {
            Firmware::Unknown => Row::missing("Firmware", "Windows doesn't say"),
            fw => Row::new("Firmware", fw.name()).hint(
                "UEFI is the modern firmware; legacy BIOS (or UEFI's compatibility mode) the old one.",
            ),
        })
        .row(if f.pending.is_empty() {
            Row::new("Waiting for a restart", "nothing")
        } else {
            Row::new("Waiting for a restart", f.pending.join(", "))
                .hint("Changes Windows finishes when it next restarts.")
        });
    s
}

fn licence(f: &OsFacts, slow: Got<'_, OsSlow>, now: Option<&Live>) -> Section {
    let windows = |s: &OsSlow| -> Option<License> {
        s.licenses
            .as_ref()
            .ok()?
            .iter()
            .find(|l| l.status == Some(1))
            .or_else(|| s.licenses.as_ref().ok()?.first())
            .cloned()
    };
    let lic = slow.get().and_then(windows);
    let mut s = Section::new("Licence").row(slow_row(
        "Activation",
        slow,
        |s| &s.licenses,
        |list| match list.iter().find(|l| l.status == Some(1)).or(list.first()) {
            Some(l) => Row::new("Activation", license_text(l)),
            None => Row::missing("Activation", "no Windows licence found"),
        },
    ));
    if let Some(l) = &lic {
        s = s
            .row(row("Licence", l.name.clone(), "not reported"))
            .row(row("Channel", l.channel.clone(), "not reported").hint(
                "How the licence came: Retail (bought), OEM (with the PC), Volume (an organisation's).",
            ))
            .row(private_row("Partial product key", l.partial_key.as_ref().map(|k| format!("...-{k}")), "not reported").hint(
                "The key's last five characters only: Mister Cleaner never reads the whole key.",
            ));
        if let Some(sl) = slow.get() {
            for r in crate::os_more::licence_rows(l, sl, now, crate::os_more::now_of(&f.more, now))
            {
                s = s.row(r);
            }
        }
    }
    s = s.row(crate::os_more::firmware_key_row(&f.more));
    s.row(
        private_row("Product ID", f.product_id.clone(), "Windows doesn't say")
            .hint("Windows' install number (not the product key)."),
    )
}

fn owner(f: &OsFacts, slow: Got<'_, OsSlow>) -> Section {
    Section::new("Owner and computer")
        .row(private_row(
            "Registered owner",
            f.registered_owner.clone(),
            NOT_SET,
        ))
        .row(private_row(
            "Registered organization",
            f.registered_org.clone(),
            NOT_SET,
        ))
        .row(private_row(
            "Computer name",
            f.computer.clone(),
            "Windows doesn't say",
        ))
        .row(private_row(
            "Signed-in user",
            f.user.clone(),
            "Windows doesn't say",
        ))
        .row(slow_row(
            "Domain or workgroup",
            slow,
            |s| &s.membership,
            |m| match m {
                Some(m) if m.in_domain == Some(true) => match &m.domain {
                    Some(d) => Row::new("Domain or workgroup", format!("domain {d}")).private(),
                    None => Row::missing("Domain or workgroup", "a domain Windows doesn't name"),
                },
                Some(m) => match &m.workgroup {
                    Some(w) => Row::new("Domain or workgroup", format!("workgroup {w}")).private(),
                    None => Row::missing("Domain or workgroup", "not reported"),
                },
                None => Row::missing("Domain or workgroup", "not reported"),
            },
        ))
        .row(private_row(
            "DNS domain",
            f.dns_domain.clone(),
            "none (not joined to a domain)",
        ))
}

// Code integrity's options (SYSTEM_CODEINTEGRITY_INFORMATION).
const CI_TESTSIGN: u32 = 0x02;
const CI_DEBUGMODE: u32 = 0x80;
const CI_HVCI_KMCI_ENABLED: u32 = 0x400;

fn security(f: &OsFacts, slow: Got<'_, OsSlow>, now: Option<&Live>) -> Section {
    let mut s = Section::new("Security");
    s = s.row(
        match f.secure_boot {
            _ if f.win7() => Row::missing("Secure Boot", "not supported by Windows 7"),
            _ if f.firmware == Firmware::Bios => {
                Row::new("Secure Boot", "off (it needs UEFI firmware)")
            }
            Some(on) => Row::new("Secure Boot", if on { "on" } else { "off" }),
            None => Row::missing("Secure Boot", "not supported by this firmware"),
        }
        .hint(
            "The firmware starts only signed boot programs, so malware can't load before Windows.",
        ),
    );

    // ---- TPM ----
    s = s.row(slow_row(
        "TPM",
        slow,
        |s| &s.tpm,
        |t| match t {
            None => Row::new("TPM", "none found"),
            Some(t) => {
                let ver = t
                    .spec
                    .as_deref()
                    .and_then(|v| v.split(',').next())
                    .map(|v| v.trim().to_string());
                let state = match (t.enabled, t.activated) {
                    (Some(false), _) => "present, off in the firmware",
                    (_, Some(false)) => "present, not activated",
                    _ => "present and on",
                };
                Row::new(
                    "TPM",
                    match ver {
                        Some(v) => format!("version {v}, {state}"),
                        None => state.to_string(),
                    },
                )
                .hint("A security chip (or the processor's firmware) that keeps keys: BitLocker and Windows 11 use it.")
            }
        },
    ));
    if let Some(Ok(Some(t))) = slow.get().map(|s| &s.tpm) {
        s = s
            .row(
                Row::new(
                    "TPM ready",
                    match t.ready {
                        Some(true) => "yes",
                        Some(false) => "no",
                        None => "not reported",
                    },
                )
                .hint("Ready for Windows to use: on, activated and taken by Windows."),
            )
            .row(row("TPM maker", t.maker.clone(), "not reported"))
            .row(row("TPM firmware", t.maker_version.clone(), "not reported"))
            .row(row("TPM specification", t.spec.clone(), "not reported"))
            .row(Row::new(
                "TPM owned by Windows",
                match t.owned {
                    Some(true) => "yes",
                    Some(false) => "no",
                    None => "not reported",
                },
            ));
    }

    // ---- BitLocker ----
    match slow.get().map(|s| &s.bitlocker) {
        Some(Ok(list)) if !list.is_empty() => {
            for e in list {
                let label = match &e.letter {
                    Some(l) => format!("BitLocker on {l}"),
                    None => "BitLocker on a volume without a letter".into(),
                };
                // The drive's own icon, by its kind (VolumeType 2: a removable one).
                let kind = if e.kind == Some(2) {
                    crate::live::DriveKind::Removable
                } else {
                    crate::live::DriveKind::Fixed
                };
                let letter = e.letter.as_deref().unwrap_or("");
                s = s.row(
                    Row::new(label, bitlocker_text(e))
                        .icon(crate::model::icon::volume(letter, kind)),
                );
            }
        }
        Some(Ok(_)) => s = s.row(Row::new("BitLocker", "no volume can use it")),
        Some(Err(WmiError::Missing)) => {
            s = s.row(Row::missing(
                "BitLocker",
                "not available on this edition of Windows",
            ))
        }
        Some(Err(e)) => s = s.row(Row::missing("BitLocker", e.why())),
        None => s = s.row(Row::missing("BitLocker", slow.why())),
    }

    // ---- Virtualization-based security ----
    let ci = f.code_integrity.unwrap_or(0);
    match slow.get().map(|s| &s.device_guard) {
        _ if f.win7() => {
            s = s.row(Row::missing("Virtualization-based security", NO_WIN7));
        }
        Some(Ok(Some(g))) => {
            let state = match g.vbs {
                Some(0) => "off",
                Some(1) => "on, not running",
                Some(2) => "running",
                _ => "not reported",
            };
            s = s.row(Row::new("Virtualization-based security", state).hint(
                "Windows keeps its most sensitive parts in a part of memory the hypervisor walls off.",
            ));
            let on = |n: i64| {
                if g.running.contains(&n) {
                    "running"
                } else if g.configured.contains(&n) {
                    "on, not running"
                } else {
                    "off"
                }
            };
            s = s
                .row(Row::new("Memory integrity", on(2)).hint(
                    "Hypervisor-protected code integrity (HVCI): only signed drivers can run in the kernel.",
                ))
                .row(Row::new("Credential Guard", on(1)).hint(
                    "Keeps sign-in secrets where malware can't read them.",
                ))
                .row(Row::new("System Guard", on(3)));
            let others: Vec<Chip> = g
                .running
                .iter()
                .filter(|n| !matches!(n, 1..=3))
                .filter_map(|n| guard_service(*n))
                .map(|n| Chip::on_off(n, true))
                .collect();
            if !others.is_empty() {
                s = s.chips("Other services running", others);
            }
            let avail: Vec<Chip> = g
                .available
                .iter()
                .filter_map(|n| {
                    Some(Chip::plain(match n {
                        1 => "Hypervisor support",
                        2 => "Secure Boot",
                        3 => "DMA protection",
                        4 => "Secure memory overwrite",
                        5 => "NX protections",
                        6 => "SMM mitigations",
                        7 => "MBEC/GMET",
                        8 => "APIC virtualization",
                        _ => return None,
                    }))
                })
                .collect();
            if !avail.is_empty() {
                s = s
                    .chips("Hardware offers", avail)
                    .chips_hint("What this PC's hardware gives virtualization-based security.");
            }
        }
        other => {
            // No WMI answer: the kernel's own flags still tell memory integrity.
            let why = match other {
                Some(Ok(None)) => "not reported".to_string(),
                Some(Err(e)) => e.why(),
                _ => slow.why().to_string(),
            };
            s = s.row(Row::missing("Virtualization-based security", why));
            s = s.row(Row::new(
                "Memory integrity",
                if ci & CI_HVCI_KMCI_ENABLED != 0 {
                    "running"
                } else {
                    "off"
                },
            ));
        }
    }
    s = s.row(match f.dma_protection {
        Some(on) => Row::new("Kernel DMA protection", if on { "on" } else { "off" }).hint(
            "Stops devices plugged in (Thunderbolt, USB4) from reading memory before Windows allows them.",
        ),
        None if f.win7() => Row::missing("Kernel DMA protection", NO_WIN7),
        None => Row::missing("Kernel DMA protection", "not available before Windows 10 1803"),
    });
    s = s.row(
        match f.lsa_protection {
            Some(0) => Row::new("LSA protection", "off"),
            Some(_) => Row::new("LSA protection", "on"),
            None => Row::new("LSA protection", "off (not set)"),
        }
        .hint("Runs the process that checks passwords as a protected one."),
    );
    s = s.row(match f.smart_app_control {
        Some(0) => Row::new("Smart App Control", "off"),
        Some(1) => Row::new("Smart App Control", "on"),
        Some(2) => Row::new("Smart App Control", "evaluation"),
        Some(n) => Row::new("Smart App Control", format!("unknown state ({n})")),
        None if f.build() >= 22621 => Row::new("Smart App Control", "off (not set)"),
        None => Row::missing("Smart App Control", "not available before Windows 11 22H2"),
    });
    s = s.row(
        row("User Account Control", uac_text(&f.uac), "not reported")
            .hint("How Windows asks before a program makes changes as administrator."),
    );
    s = s.row(
        row(
            "Data Execution Prevention",
            f.dep.map(|d| dep_text(d).to_string()),
            "not reported",
        )
        .hint("Stops code from running from memory meant for data."),
    );
    s = s.row(
        Row::new(
            "Test signing",
            if ci & CI_TESTSIGN != 0 { "on" } else { "off" },
        )
        .hint("On, Windows loads drivers signed with test certificates."),
    );
    s = s.row(Row::new(
        "Kernel debugging",
        if ci & CI_DEBUGMODE != 0 { "on" } else { "off" },
    ));
    s = s.row(match f.developer_mode {
        Some(1) => Row::new("Developer Mode", "on"),
        _ if f.win10() => Row::new("Developer Mode", "off"),
        _ => Row::missing("Developer Mode", "not available before Windows 10"),
    });
    let at = crate::os_more::now_of(&f.more, now);
    for r in crate::os_more::security_rows(&f.more, slow, f.win7(), at) {
        s = s.row(r);
    }
    s
}

fn language(f: &OsFacts) -> Section {
    let l = &f.locales;
    // A locale names a country ("French (France)"): hidden with the region and the keyboard
    // layouts, its language left.
    let locale = |label: &str, v: Option<String>| match v {
        Some(v) if !v.is_empty() => {
            let masked = crate::os_more::locale_hidden(&v);
            Row::new(label, v).private_as(masked)
        }
        _ => Row::missing(label, "Windows doesn't say"),
    };
    let mut s = Section::new("Language and time")
        .row(
            locale(
                "Display language",
                l.ui_user.clone().or(l.ui_system.clone()),
            )
            .hint("The language Windows' menus and messages are in."),
        )
        .row(locale("Windows' install language", l.ui_system.clone()))
        .row(
            locale("Regional format", l.user.clone())
                .hint("How dates, times and numbers are written for this user."),
        )
        .row(
            locale("System locale", l.system.clone())
                .hint("The language older, non-Unicode programs use."),
        );
    s = s.row(crate::os_more::keyboard_row(&l.keyboards, &f.more));
    for r in crate::os_more::language_rows(&f.more) {
        s = s.row(r);
    }
    s = s.row(match &f.zone {
        Some(z) => {
            let name = f.zone_display.clone().unwrap_or_else(|| z.key.clone());
            // Its cities name countries ("Tokyo, Osaka"): hidden with the region, its offset
            // left.
            Row::new("Time zone", name).private_as(format!(
                "{} {}",
                utc_offset(z.bias),
                crate::copy::HIDDEN
            ))
        }
        None => Row::missing("Time zone", "Windows doesn't say"),
    });
    if let Some(z) = &f.zone {
        s = s.row(Row::new(
            "Now",
            format!(
                "{}{}",
                utc_offset(z.bias),
                match (z.daylight_now, z.dst_off) {
                    (true, _) => ", daylight saving time",
                    (false, true) => ", daylight saving time is turned off",
                    (false, false) => ", standard time",
                }
            ),
        ));
    }
    // A company's or a country's own server says where the PC is or whose it is.
    let server = row(
        "Time server",
        f.time_server.as_deref().map(time_server),
        NOT_SET,
    )
    .hint("Where Windows sets its clock from.");
    let own = f.time_server.as_deref().is_some_and(windows_time_server);
    s.row(if own || server.missing {
        server
    } else {
        server.private()
    })
    .row(row(
        "Time sync",
        f.time_sync.as_deref().map(|t| match t {
            "NTP" => "from the time server (NTP)".to_string(),
            "NT5DS" => "from the domain".to_string(),
            "AllSync" => "from the domain or the time server".to_string(),
            "NoSync" => "off".to_string(),
            other => other.to_string(),
        }),
        NOT_SET,
    ))
}

fn folders(f: &OsFacts) -> Section {
    let drive = f
        .windows_dir
        .as_deref()
        .and_then(|w| w.get(..2))
        .filter(|d| d.ends_with(':'))
        .map(String::from);
    Section::new("Folders")
        .row(row(
            "Windows folder",
            f.windows_dir.clone(),
            "Windows doesn't say",
        ))
        .row(row(
            "System folder",
            f.system_dir.clone(),
            "Windows doesn't say",
        ))
        .row(row("System drive", drive, "Windows doesn't say"))
}

fn runtimes(f: &OsFacts, slow: Got<'_, OsSlow>) -> Section {
    let list = |label: &str, v: &[String], none: &str| {
        if v.is_empty() {
            Row::new(label, none)
        } else {
            Row::new(label, v.join(", "))
        }
    };
    let mut s = Section::new("Runtimes")
        .row(
            list(".NET Framework", &f.dotnet, "none found")
                .hint("The older .NET many Windows programs need; Windows includes it."),
        )
        .row(
            list(".NET", &f.dotnet_core, "none installed")
                .hint("The newer .NET (Core and 5 on): each version programs can run on."),
        )
        .row(
            list("PowerShell", &f.powershell, "none found")
                .hint("Windows' command shell for scripts."),
        );
    for r in crate::os_more::platform_rows(&f.more, slow, f.version) {
        s = s.row(r);
    }
    s
}

fn page_files(f: &OsFacts, slow: Got<'_, OsSlow>, now: Option<&Live>) -> Section {
    let mut s = Section::new("Page files").row(Row::new("Setting", paging_text(&f.paging)).hint(
        "The page file holds memory Windows moves out of RAM; it lets Windows promise programs more memory than the PC has.",
    ));
    if let Some(Ok(Some(m))) = slow.get().map(|s| &s.membership)
        && let Some(managed) = m.managed_page_file
    {
        s = s.row(Row::new(
            "Size managed by Windows",
            fmt::yes(managed).to_string(),
        ));
    }
    match now {
        Some(l) if !l.failed => {
            if l.page_files.is_empty() {
                s = s.row(Row::new("In use", "no page file"));
            }
            for p in &l.page_files {
                let (text, share) = live::share(p.used, p.size);
                s = s.row(
                    Row::new(
                        p.path.clone(),
                        format!("{text}, peak {}", fmt::bytes(live::round_tenth(p.peak))),
                    )
                    .bar(share),
                );
            }
        }
        Some(_) => s = s.row(Row::missing("In use", summary::NOT_READ)),
        None => s = s.row(Row::missing("In use", summary::READING)),
    }
    s
}

fn updates(
    f: &OsFacts,
    slow: Got<'_, OsSlow>,
    times: Got<'_, Result<crate::os_more::UpdateTimes, WmiError>>,
    now: Option<&Live>,
) -> Section {
    let mut s = Section::new("Updates");
    let at = crate::os_more::now_of(&f.more, now);
    for r in crate::os_more::update_rows(&f.more, times, at) {
        s = s.row(r);
    }
    match slow.get().map(|s| &s.hotfixes) {
        Some(Ok(list)) => {
            s = s.row(Row::new(
                "Installed updates",
                fmt::count(list.len(), "update", "updates"),
            ).hint("Updates Windows lists as installed hotfixes (the monthly updates replace older ones, so the list stays short)."));
            if !list.is_empty() {
                let rows = list
                    .iter()
                    .map(|h| {
                        vec![
                            h.id.clone(),
                            h.kind.clone().unwrap_or_else(|| "not reported".into()),
                            h.installed.clone().unwrap_or_else(|| "not reported".into()),
                        ]
                    })
                    .collect();
                s = s.table(
                    Table::new(
                        vec![
                            Column::new("Update"),
                            Column::new("Kind"),
                            Column::new("Installed on"),
                        ],
                        rows,
                    )
                    .source("Windows")
                    .column_keys(
                        2,
                        list.iter()
                            .map(|h| h.installed.as_deref().and_then(hotfix_day)),
                    ),
                );
            }
        }
        Some(Err(e)) => s = s.row(Row::missing("Installed updates", e.why())),
        None => s = s.row(Row::missing("Installed updates", slow.why())),
    }
    s
}

fn running(now: Option<&Live>) -> Section {
    let s = Section::new("Running now");
    match now.and_then(|l| l.perf) {
        Some(p) => s
            .row(
                Row::new("Processes", p.processes.to_string())
                    .hint("Programs and services running."),
            )
            .row(
                Row::new("Threads", p.threads.to_string())
                    .hint("Their lines of work running side by side."),
            )
            .row(
                Row::new("Handles", p.handles.to_string())
                    .hint("Files, keys and other objects they hold open."),
            ),
        None => {
            let why = if now.is_some_and(|l| l.failed) {
                summary::NOT_READ
            } else {
                summary::READING
            };
            s.row(Row::missing("Processes", why))
                .row(Row::missing("Threads", why))
                .row(Row::missing("Handles", why))
        }
    }
}

/// The Operating System page: quick facts `f`, WMI's `slow` ones, Windows Update's `times`
/// (read on their own) and the live values `now`.
pub fn page(
    f: Got<'_, OsFacts>,
    slow: Got<'_, OsSlow>,
    times: Got<'_, Result<crate::os_more::UpdateTimes, WmiError>>,
    now: Option<&Live>,
) -> Page {
    let sections = match f.get() {
        Some(f) => vec![
            windows(f),
            started(f, now),
            licence(f, slow, now),
            owner(f, slow),
            security(f, slow, now),
            language(f),
            folders(f),
            runtimes(f, slow),
            page_files(f, slow, now),
            crate::os_more::power_section(&f.more),
            updates(f, slow, times, now),
            running(now),
        ],
        None => vec![
            Section::new("Windows").row(Row::missing("Name", f.why())),
            running(now),
        ],
    };
    Page {
        id: "os".into(),
        title: "Operating System".into(),
        sections,
    }
}
