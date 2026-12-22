//! The Operating System category: its readers, WMI's facts and the page.

use std::collections::HashMap;

use crate::board::Firmware;
use crate::copy;
use crate::cpu::RegValue;
use crate::live::{Live, PageFile, Perf};
use crate::os::{self, *};
use crate::summary::{self, Got};
use crate::*;

const CV: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

#[derive(Default)]
struct Fake {
    version: (u32, u32, u32),
    reg: HashMap<(String, String), RegValue>,
    reg32: HashMap<(String, String), RegValue>,
    /// HKEY_CURRENT_USER.
    regu: HashMap<(String, String), RegValue>,
    acpi: Option<bool>,
    /// Files' versions, by lower-case path.
    files: HashMap<String, String>,
    updates: Option<Result<os_more::UpdateTimes, WmiError>>,
    /// How many times Windows Update was asked.
    updates_asked: std::cell::Cell<u32>,
    /// Whether the firewall's service runs.
    firewall_service: Option<bool>,
    /// The power manager's hibernation.
    hibernation: Option<os_more::Hibernation>,
    /// The session's keyboard layouts, when not the usual two.
    keyboards: Option<Vec<String>>,
    keys: HashMap<String, Vec<String>>,
    wmi: HashMap<String, Result<Vec<WmiRow>, WmiError>>,
    asked: std::cell::RefCell<Vec<String>>,
}

impl Fake {
    fn set(&mut self, key: &str, value: &str, v: RegValue) {
        self.reg
            .insert((key.to_lowercase(), value.to_lowercase()), v);
    }
    fn s(&mut self, key: &str, value: &str, v: &str) {
        self.set(key, value, RegValue::Str(v.into()));
    }
    fn d(&mut self, key: &str, value: &str, v: u32) {
        self.set(key, value, RegValue::Dword(v));
    }
    fn u(&mut self, key: &str, value: &str, v: RegValue) {
        self.regu
            .insert((key.to_lowercase(), value.to_lowercase()), v);
    }
}

impl OsSystem for Fake {
    fn version(&self) -> (u32, u32, u32) {
        self.version
    }
    fn reg(&self, view: View, key: &str, value: &str) -> Option<RegValue> {
        let map = match view {
            View::Native => &self.reg,
            View::Wow32 => &self.reg32,
            View::User => &self.regu,
        };
        map.get(&(key.to_lowercase(), value.to_lowercase()))
            .cloned()
    }
    fn subkeys(&self, _view: View, key: &str) -> Vec<String> {
        self.keys
            .get(&key.to_lowercase())
            .cloned()
            .unwrap_or_default()
    }
    fn value_names(&self, view: View, key: &str) -> Vec<String> {
        let map = match view {
            View::Native => &self.reg,
            View::Wow32 => &self.reg32,
            View::User => &self.regu,
        };
        map.keys()
            .filter(|(k, _)| *k == key.to_lowercase())
            .map(|(_, v)| v.clone())
            .collect()
    }
    fn product_type(&self) -> Option<u32> {
        Some(0x30)
    }
    fn arch(&self) -> Arch {
        Arch {
            windows: "x64",
            program: "x64",
        }
    }
    fn firmware(&self) -> Firmware {
        Firmware::Uefi
    }
    fn clean_boot(&self) -> u32 {
        0
    }
    fn computer(&self) -> Option<String> {
        Some("DESKTOP-NAME1".into())
    }
    fn dns_domain(&self) -> Option<String> {
        None
    }
    fn user(&self) -> Option<String> {
        Some("someone".into())
    }
    fn locales(&self) -> Locales {
        Locales {
            system: Some("en-US: English (United States)".into()),
            user: Some("fr-FR: French (France)".into()),
            ui_system: Some("en-US: English (United States)".into()),
            ui_user: Some("en-US: English (United States)".into()),
            keyboards: self.keyboards.clone().unwrap_or_else(|| {
                vec![
                    "French (France): French".into(),
                    "Arabic (Tunisia): Arabic (102)".into(),
                ]
            }),
        }
    }
    fn zone(&self) -> Option<Zone> {
        Some(Zone {
            key: "Romance Standard Time".into(),
            bias: -60,
            daylight_now: false,
            dst_off: false,
        })
    }
    fn windows_dir(&self) -> Option<String> {
        Some(r"C:\WINDOWS".into())
    }
    fn system_dir(&self) -> Option<String> {
        Some(r"C:\WINDOWS\system32".into())
    }
    fn dep_policy(&self) -> Option<u32> {
        Some(2)
    }
    fn code_integrity(&self) -> Option<u32> {
        Some(0x401)
    }
    fn dma_protection(&self) -> Option<bool> {
        (self.version.0 >= 10).then_some(true)
    }
    fn now(&self) -> i64 {
        1_766_000_000
    }
    fn uptime_ms(&self) -> u64 {
        3_600_000
    }
    fn local(&self, unix: i64) -> Option<Stamp> {
        // A day per 86400 seconds from 2025-12-17, enough to tell dates apart.
        let days = (unix - 1_765_929_600).div_euclid(86_400);
        let secs = (unix - 1_765_929_600).rem_euclid(86_400);
        Some(Stamp {
            year: 2025,
            month: 12,
            day: (17 + days).clamp(1, 31) as u8,
            hour: (secs / 3600) as u8,
            minute: (secs % 3600 / 60) as u8,
        })
    }
    fn acpi_table(&self, sig: [u8; 4]) -> Option<bool> {
        assert_eq!(&sig, b"MSDM", "only the key's table is asked for");
        self.acpi
    }
    fn file_version(&self, path: &str) -> Option<String> {
        self.files.get(&path.to_lowercase()).cloned()
    }
    fn code_pages(&self) -> (u32, u32) {
        (1252, 850)
    }
    fn region(&self) -> Option<String> {
        Some("Canada".into())
    }
    fn power_plan(&self) -> Option<String> {
        Some("Balanced".into())
    }
    fn update_times(&self) -> Result<os_more::UpdateTimes, WmiError> {
        self.updates_asked.set(self.updates_asked.get() + 1);
        self.updates.unwrap_or(Ok(os_more::UpdateTimes::default()))
    }
    fn service_running(&self, name: &str) -> Option<bool> {
        assert_eq!(name, "mpssvc", "only the firewall's service is asked about");
        self.firewall_service
    }
    fn hibernation(&self) -> Option<os_more::Hibernation> {
        self.hibernation
    }
    fn wmi(&self, namespace: &str, query: &str) -> Result<Vec<WmiRow>, WmiError> {
        self.asked.borrow_mut().push(format!("{namespace}|{query}"));
        let class = query
            .split(" FROM ")
            .nth(1)
            .unwrap_or("")
            .split_whitespace()
            .next()
            .unwrap_or("");
        self.wmi.get(class).cloned().unwrap_or(Ok(Vec::new()))
    }
    fn wmi_call(&self, _namespace: &str, path: &str, method: &str) -> Result<WmiRow, WmiError> {
        assert_eq!(method, "IsReady");
        assert_eq!(path, "Win32_Tpm=@", "the object's path in its namespace");
        Ok(row(&[("IsReady", Wmi::Bool(true))]))
    }
}

fn row(props: &[(&str, Wmi)]) -> WmiRow {
    props
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

/// A Windows 11 24H2 PC.
fn win11() -> Fake {
    let mut f = Fake {
        version: (10, 0, 26100),
        ..Fake::default()
    };
    f.s(CV, "ProductName", "Windows 10 Pro");
    f.s(CV, "EditionID", "Professional");
    f.s(CV, "DisplayVersion", "24H2");
    f.d(CV, "UBR", 2605);
    f.s(CV, "BuildLabEx", "26100.1.amd64fre.ge_release.240331-1435");
    f.s(CV, "InstallationType", "Client");
    f.set(
        CV,
        "InstallTime",
        RegValue::Qword((1_765_000_000 + 11_644_473_600) * 10_000_000),
    );
    f.s(CV, "RegisteredOwner", "Owner Name");
    f.s(CV, "ProductId", "00330-80000-00000-AA111");
    f.keys.insert(
        r"system\setup".into(),
        vec![
            "Source OS (Updated on 5/1/2025 10:00:00)".into(),
            "Status".into(),
        ],
    );
    f.d(
        r"SYSTEM\Setup\Source OS (Updated on 5/1/2025 10:00:00)",
        "InstallDate",
        1_700_000_000,
    );
    f.d(
        r"SYSTEM\CurrentControlSet\Control\SecureBoot\State",
        "UEFISecureBootEnabled",
        1,
    );
    f.d(
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Power",
        "HiberbootEnabled",
        1,
    );
    f.d(
        r"SOFTWARE\Microsoft\NET Framework Setup\NDP\v4\Full",
        "Release",
        533_320,
    );
    f.d(
        r"SOFTWARE\Microsoft\NET Framework Setup\NDP\v3.5",
        "Install",
        1,
    );
    f.d(r"SOFTWARE\Microsoft\NET Framework Setup\NDP\v3.5", "SP", 1);
    f.reg32.insert(
        (
            r"software\dotnet\setup\installedversions\x64\sharedfx\microsoft.netcore.app".into(),
            "8.0.11".into(),
        ),
        RegValue::Dword(1),
    );
    f.reg32.insert(
        (
            r"software\dotnet\setup\installedversions\x64\sharedfx\microsoft.netcore.app".into(),
            "8.0.2".into(),
        ),
        RegValue::Dword(1),
    );
    f.s(
        r"SOFTWARE\Microsoft\PowerShell\3\PowerShellEngine",
        "PowerShellVersion",
        "5.1.26100.1",
    );
    f.set(
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management",
        "PagingFiles",
        RegValue::Multi(vec![r"?:\pagefile.sys".into()]),
    );
    let pol = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
    f.d(pol, "EnableLUA", 1);
    f.d(pol, "ConsentPromptBehaviorAdmin", 5);
    f.d(pol, "PromptOnSecureDesktop", 1);
    f.d(
        r"SYSTEM\CurrentControlSet\Control\CI\Policy",
        "VerifiedAndReputablePolicyState",
        0,
    );
    f.s(
        r"SYSTEM\CurrentControlSet\Services\W32Time\Parameters",
        "NtpServer",
        "time.windows.com,0x9",
    );
    f.s(
        r"SYSTEM\CurrentControlSet\Services\W32Time\Parameters",
        "Type",
        "NTP",
    );
    f.s(
        &format!(r"{CV}\Time Zones\Romance Standard Time"),
        "Display",
        "(UTC+01:00) Brussels, Copenhagen, Madrid, Paris",
    );
    f.keys.insert(
        r"software\microsoft\windows\currentversion\windowsupdate\auto update".into(),
        vec!["RebootRequired".into()],
    );
    f.wmi.insert(
        "SoftwareLicensingProduct".into(),
        Ok(vec![row(&[
            ("Name", Wmi::Text("Windows(R), Professional edition".into())),
            (
                "Description",
                Wmi::Text("Windows(R) Operating System, RETAIL channel".into()),
            ),
            ("LicenseStatus", Wmi::Int(1)),
            ("GracePeriodRemaining", Wmi::Int(0)),
            ("PartialProductKey", Wmi::Text("3V66T".into())),
            ("ProductKeyChannel", Wmi::Text("Retail".into())),
        ])]),
    );
    f.wmi.insert(
        "Win32_DeviceGuard".into(),
        Ok(vec![row(&[
            ("VirtualizationBasedSecurityStatus", Wmi::Int(2)),
            ("SecurityServicesConfigured", Wmi::List(vec![Wmi::Int(2)])),
            ("SecurityServicesRunning", Wmi::List(vec![Wmi::Int(2)])),
            (
                "AvailableSecurityProperties",
                Wmi::List(vec![Wmi::Int(1), Wmi::Int(2), Wmi::Int(3)]),
            ),
        ])]),
    );
    f.wmi.insert(
        "Win32_Tpm".into(),
        Ok(vec![row(&[
            (
                "__PATH",
                Wmi::Text(r"\\PC\root\CIMV2\Security\MicrosoftTpm:Win32_Tpm=@".into()),
            ),
            ("__RELPATH", Wmi::Text("Win32_Tpm=@".into())),
            ("SpecVersion", Wmi::Text("2.0, 0, 1.59".into())),
            ("ManufacturerIdTxt", Wmi::Text("INTC".into())),
            ("ManufacturerVersion", Wmi::Text("600.18.0.0".into())),
            ("IsEnabled_InitialValue", Wmi::Bool(true)),
            ("IsActivated_InitialValue", Wmi::Bool(true)),
            ("IsOwned_InitialValue", Wmi::Bool(true)),
        ])]),
    );
    f.wmi.insert(
        "Win32_QuickFixEngineering".into(),
        Ok(vec![
            row(&[
                ("HotFixID", Wmi::Text("KB5050001".into())),
                ("Description", Wmi::Text("Update".into())),
                ("InstalledOn", Wmi::Text("12/10/2025".into())),
            ]),
            row(&[
                ("HotFixID", Wmi::Text("KB5050002".into())),
                ("Description", Wmi::Text("Security Update".into())),
                ("InstalledOn", Wmi::Null),
            ]),
        ]),
    );
    f.wmi.insert(
        "Win32_ComputerSystem".into(),
        Ok(vec![row(&[
            ("PartOfDomain", Wmi::Bool(false)),
            ("Workgroup", Wmi::Text("WORKGROUP".into())),
            ("AutomaticManagedPagefile", Wmi::Bool(true)),
        ])]),
    );
    f
}

fn live() -> Live {
    Live {
        uptime_s: Some(3 * 3600 + 120),
        perf: Some(Perf {
            processes: 312,
            threads: 4321,
            handles: 123_456,
            ..Perf::default()
        }),
        page_files: vec![PageFile {
            path: r"C:\pagefile.sys".into(),
            size: 8 << 30,
            used: 1 << 30,
            peak: 2 << 30,
        }],
        ..Live::default()
    }
}

fn value(p: &Page, section: &str, label: &str) -> String {
    let s = p
        .sections
        .iter()
        .find(|s| s.title == section)
        .unwrap_or_else(|| panic!("no section {section:?}"));
    s.items
        .iter()
        .find_map(|i| match i {
            Item::Row(r) if r.label == label => Some(r.value.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no row {label:?} in {section:?}"))
}

fn page_of(f: &Fake) -> Page {
    let facts = os::read(f);
    let slow = os::read_slow(f, facts.build());
    let times = os_more::read_updates(f);
    os::page(
        Got::Read(&facts),
        Got::Read(&slow),
        Got::Read(&times),
        Some(&live()),
    )
}

#[test]
fn the_os_page_shows_windows_its_install_and_its_start() {
    let p = page_of(&win11());
    assert_eq!(p.id, "os");
    assert_eq!(value(&p, "Windows", "Name"), "Windows 11 Pro");
    assert_eq!(value(&p, "Windows", "Version"), "24H2");
    assert_eq!(value(&p, "Windows", "Build"), "26100.2605");
    assert_eq!(value(&p, "Windows", "Architecture"), "64-bit (x64)");
    assert_eq!(value(&p, "Windows", "Product type"), "48 (0x30): Pro");
    assert_eq!(
        value(&p, "Installed and started", "Running for"),
        "3 h 2 min"
    );
    assert_eq!(value(&p, "Installed and started", "Fast Startup"), "on");
    assert_eq!(value(&p, "Installed and started", "Firmware"), "UEFI");
    assert_eq!(
        value(&p, "Installed and started", "Waiting for a restart"),
        "Windows Update"
    );
    // The first install is older than the last feature update's.
    let installed = value(&p, "Installed and started", "Installed");
    let first = value(&p, "Installed and started", "First installed");
    assert_ne!(installed, first);
    assert!(value(&p, "Installed and started", "Last started").starts_with("2025-12-"));
}

#[test]
fn the_os_page_shows_its_licence_security_and_settings() {
    let p = page_of(&win11());
    assert_eq!(value(&p, "Licence", "Activation"), "activated");
    assert_eq!(value(&p, "Licence", "Channel"), "Retail");
    assert_eq!(value(&p, "Security", "Secure Boot"), "on");
    assert_eq!(value(&p, "Security", "TPM"), "version 2.0, present and on");
    assert_eq!(value(&p, "Security", "TPM ready"), "yes");
    assert_eq!(
        value(&p, "Security", "BitLocker"),
        "on the Storage page, with each volume"
    );
    assert_eq!(
        value(&p, "Security", "Virtualization-based security"),
        "running"
    );
    assert_eq!(value(&p, "Security", "Memory integrity"), "running");
    // SmartScreen set nowhere is Windows' default: a value, not a missing one, said as unset.
    assert_eq!(
        value(&p, "Security", "SmartScreen"),
        "on (Windows' default; not set)"
    );
    // The firewall set nowhere either, its service not known.
    assert_eq!(
        value(&p, "Security", "Firewall, domain network"),
        "on (Windows' default; not set)"
    );
    assert_eq!(
        value(&p, "Security", "Firewall service"),
        "Windows doesn't say"
    );
    assert_eq!(
        value(&p, "Power and recovery", "Hibernation"),
        "on (Windows' default; not set)"
    );
    let smartscreen = p
        .sections
        .iter()
        .flat_map(|s| &s.items)
        .find_map(|i| match i {
            Item::Row(r) if r.label == "SmartScreen" => Some(r),
            _ => None,
        })
        .expect("the SmartScreen row");
    assert!(!smartscreen.missing);
    assert_eq!(value(&p, "Security", "Credential Guard"), "off");
    assert_eq!(value(&p, "Security", "Kernel DMA protection"), "on");
    assert_eq!(value(&p, "Security", "Smart App Control"), "off");
    assert_eq!(
        value(&p, "Security", "User Account Control"),
        "notify when apps make changes (the default)"
    );
    assert_eq!(
        value(&p, "Security", "Data Execution Prevention"),
        "on for Windows' own programs (the default)"
    );
    assert_eq!(
        value(&p, "Language and time", "Time zone"),
        "(UTC+01:00) Brussels, Copenhagen, Madrid, Paris"
    );
    assert_eq!(
        value(&p, "Language and time", "Now"),
        "UTC+01:00, standard time"
    );
    assert_eq!(
        value(&p, "Language and time", "Time server"),
        "time.windows.com"
    );
    assert_eq!(value(&p, "Folders", "System drive"), "C:");
    assert_eq!(
        value(&p, "Runtimes", ".NET Framework"),
        "4.8.1 (release 533320), 3.5 SP1"
    );
    assert_eq!(
        value(&p, "Runtimes", ".NET"),
        "NETCore 8.0.11 (x64), NETCore 8.0.2 (x64)"
    );
    assert_eq!(
        value(&p, "Runtimes", "PowerShell"),
        "Windows PowerShell 5.1.26100.1"
    );
    assert_eq!(
        value(&p, "Page files", "Setting"),
        "sized by Windows, on every drive"
    );
    assert_eq!(
        value(&p, "Page files", r"C:\pagefile.sys"),
        "1 GB of 8 GB (12 %), peak 2 GB"
    );
    assert_eq!(value(&p, "Updates", "Installed updates"), "2 updates");
    assert_eq!(value(&p, "Running now", "Processes"), "312");
    let text = copy::page_text(&p, false);
    assert!(
        text.contains("KB5050002  Security Update  not reported"),
        "{text}"
    );
}

#[test]
fn identifying_details_are_hidden_from_copies() {
    let p = page_of(&win11());
    let shown = copy::page_text(&p, false);
    let hidden = copy::page_text(&p, true);
    for id in [
        "Owner Name",
        "00330-80000-00000-AA111",
        "3V66T",
        "DESKTOP-NAME1",
        "someone",
        "WORKGROUP",
    ] {
        assert!(shown.contains(id), "{id} not shown:\n{shown}");
        assert!(!hidden.contains(id), "{id} not hidden:\n{hidden}");
    }
    assert_eq!(copy::page_text(&copy::masked(&p), false), hidden);
    // Windows' own time server says nothing about the PC: shown even when hiding.
    assert!(hidden.contains("Time server: time.windows.com"), "{hidden}");
}

/// A company's own time server names the company: hidden with the rest.
#[test]
fn a_company_time_server_is_hidden() {
    let mut f = win11();
    f.s(
        r"SYSTEM\CurrentControlSet\Services\W32Time\Parameters",
        "NtpServer",
        "ntp1.example-corp.test,0x9",
    );
    let p = page_of(&f);
    assert!(copy::page_text(&p, false).contains("ntp1.example-corp.test"));
    assert!(!copy::page_text(&p, true).contains("example-corp"));
}

#[test]
fn no_query_asks_for_win32_product() {
    for build in [7601, 9600, 19045, 26100] {
        for (_, ns, q) in os::queries(build) {
            assert!(!q.to_ascii_lowercase().contains("win32_product"), "{q}");
            assert!(!ns.is_empty());
            assert!(q.starts_with("SELECT "), "only reads: {q}");
        }
    }
    let f = win11();
    let _ = os::read_slow(&f, 26100);
    let asked = f.asked.borrow();
    // The page's five, Security Center's antivirus and Defender's status.
    assert_eq!(asked.len(), 7);
    for (ns, q) in [os_more::ANTIVIRUS, os_more::DEFENDER] {
        assert!(q.starts_with("SELECT ") && !q.to_ascii_lowercase().contains("win32_product"));
        assert!(asked.contains(&format!("{ns}|{q}")), "{q} not asked");
    }
    assert!(
        asked
            .iter()
            .all(|q| !q.to_ascii_lowercase().contains("win32_product"))
    );
}

/// Windows Update's times are a read of their own, which can take long: neither the quick facts
/// nor the slow ones wait for it.
#[test]
fn only_the_updates_reader_asks_windows_update() {
    for f in [win11(), win7()] {
        let facts = os::read(&f);
        let _ = os::read_slow(&f, facts.build());
        assert_eq!(f.updates_asked.get(), 0, "build {}", facts.build());
        let _ = os_more::read_updates(&f);
        assert_eq!(f.updates_asked.get(), 1);
    }
}

/// A Windows 7 SP1 PC: no Secure Boot, Fast Startup, Device Guard, DMA protection or Smart App
/// Control, its revision in BuildLabEx, its channel in the licence's description.
fn win7() -> Fake {
    let mut f = Fake {
        version: (6, 1, 7601),
        ..Fake::default()
    };
    f.s(CV, "ProductName", "Windows 7 Professional");
    f.s(CV, "CSDVersion", "Service Pack 1");
    f.s(
        CV,
        "BuildLabEx",
        "7601.24545.amd64fre.win7sp1_ldr_escrow.200102-1707",
    );
    f.d(CV, "InstallDate", 1_400_000_000);
    f.wmi.insert(
        "SoftwareLicensingProduct".into(),
        Ok(vec![row(&[
            (
                "Description",
                Wmi::Text("Windows Operating System, OEM_SLP channel".into()),
            ),
            ("LicenseStatus", Wmi::Int(1)),
        ])]),
    );
    f.wmi
        .insert("Win32_DeviceGuard".into(), Err(WmiError::Missing));
    f
}

#[test]
fn windows_7_says_what_it_cannot_tell() {
    let f = win7();
    let facts = os::read(&f);
    let slow = os::read_slow(&f, facts.build());
    let times = os_more::read_updates(&f);
    let p = os::page(
        Got::Read(&facts),
        Got::Read(&slow),
        Got::Read(&times),
        Some(&live()),
    );
    assert_eq!(value(&p, "Windows", "Name"), "Windows 7 Professional");
    assert_eq!(value(&p, "Windows", "Version"), "Service Pack 1");
    assert_eq!(value(&p, "Windows", "Build"), "7601.24545");
    assert_eq!(value(&p, "Licence", "Channel"), "OEM_SLP");
    assert_eq!(
        value(&p, "Security", "Secure Boot"),
        "not supported by Windows 7"
    );
    assert_eq!(
        value(&p, "Installed and started", "Fast Startup"),
        "not available on Windows 7"
    );
    assert_eq!(
        value(&p, "Security", "Virtualization-based security"),
        "not available on Windows 7"
    );
    assert_eq!(
        value(&p, "Security", "Kernel DMA protection"),
        "not available on Windows 7"
    );
    assert_eq!(
        value(&p, "Security", "Smart App Control"),
        "not available before Windows 11 22H2"
    );
    assert_eq!(
        value(&p, "Security", "Developer Mode"),
        "not available before Windows 10"
    );
    assert_eq!(
        value(&p, "Windows", "Composition edition"),
        "not used before Windows 10"
    );
    // Windows 7's licence query has no channel property (it would fail there).
    let asked = f.asked.borrow();
    let lic = asked
        .iter()
        .find(|q| q.contains("SoftwareLicensingProduct"))
        .unwrap();
    assert!(!lic.contains("ProductKeyChannel"), "{lic}");
}

/// #164: Windows asks every drive there is for the volumes' BitLocker state, sleeping, failed and
/// USB ones too. Opening this page must not.
#[test]
fn the_os_page_never_asks_for_bitlocker() {
    for f in [win11(), win7()] {
        os::read_slow(&f, os::read(&f).build());
        let asked = f.asked.borrow();
        assert!(!asked.is_empty());
        assert!(!asked.iter().any(|q| q.contains("EncryptableVolume")));
    }
}

#[test]
fn bitlockers_answer_names_each_volume() {
    let id = r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\";
    let rows = [
        row(&[
            ("DeviceID", Wmi::Text(id.into())),
            ("DriveLetter", Wmi::Text("C:".into())),
            ("ProtectionStatus", Wmi::Int(1)),
            ("ConversionStatus", Wmi::Int(1)),
            ("EncryptionMethod", Wmi::Int(6)),
            ("VolumeType", Wmi::Int(0)),
        ]),
        row(&[("DriveLetter", Wmi::Null)]),
    ];
    let got = os::encryption(&rows);
    assert_eq!(got[0].volume.as_deref(), Some(id));
    assert_eq!(
        os::bitlocker_text(&got[0]),
        "on, fully encrypted, XTS-AES 128"
    );
    assert_eq!(got[1], os::Encryption::default());
}

/// Windows says "off" also for an encrypted volume whose key lies open beside the data, and
/// "unknown" for more than a locked one: the row claims no more than that.
#[test]
fn bitlocker_says_no_more_than_windows_does() {
    let text = |protection, conversion, method| {
        os::bitlocker_text(&os::Encryption {
            protection,
            conversion,
            method,
            ..os::Encryption::default()
        })
    };
    let open = "protection off or suspended (the key is stored unprotected), fully encrypted";
    assert_eq!(text(Some(0), Some(1), None), open);
    assert_eq!(
        text(Some(0), Some(1), Some(6)),
        format!("{open}, XTS-AES 128")
    );
    assert_eq!(text(Some(0), Some(0), Some(0)), "off, not encrypted");
    assert_eq!(
        text(Some(0), Some(2), Some(6)),
        "off, encrypting, XTS-AES 128"
    );
    assert_eq!(text(Some(2), None, None), "unknown (it may be locked)");
    assert_eq!(text(None, None, None), "unknown");
}

#[test]
fn slow_facts_waiting_failing_or_timing_out_say_so() {
    let f = win11();
    let facts = os::read(&f);
    for (got, times, why) in [
        (Got::Reading, Got::Reading, summary::READING),
        (Got::Failed, Got::Failed, summary::NOT_READ),
        (Got::TimedOut, Got::TimedOut, summary::TIMED_OUT),
    ] {
        let p = os::page(Got::Read(&facts), got, times, Some(&live()));
        assert_eq!(value(&p, "Updates", "Last checked"), why);
        assert_eq!(value(&p, "Licence", "Activation"), why);
        assert_eq!(value(&p, "Security", "TPM"), why);
        assert_eq!(value(&p, "Updates", "Installed updates"), why);
        // The kernel's own flags still tell memory integrity.
        assert_eq!(value(&p, "Security", "Memory integrity"), "running");
    }
    // One query failing leaves only its part saying why.
    let mut f = win11();
    f.wmi.insert("Win32_Tpm".into(), Err(WmiError::Denied));
    f.wmi
        .insert("Win32_QuickFixEngineering".into(), Err(WmiError::TimedOut));
    let p = page_of(&f);
    assert_eq!(
        value(&p, "Security", "TPM"),
        "Windows refused to tell (access denied)"
    );
    assert_eq!(
        value(&p, "Updates", "Installed updates"),
        summary::TIMED_OUT
    );
    assert_eq!(value(&p, "Licence", "Activation"), "activated");
    // The quick facts still being read.
    let p = os::page(Got::Reading, Got::Reading, Got::Reading, None);
    assert_eq!(value(&p, "Windows", "Name"), summary::READING);
    assert_eq!(value(&p, "Running now", "Processes"), summary::READING);
}

#[test]
fn every_row_says_something() {
    for f in [
        win11(),
        win7(),
        Fake {
            version: (10, 0, 19045),
            ..Fake::default()
        },
    ] {
        let p = page_of(&f);
        for s in &p.sections {
            for i in &s.items {
                if let Item::Row(r) = i {
                    assert!(
                        !r.value.trim().is_empty(),
                        "{}: {} is blank",
                        s.title,
                        r.label
                    );
                }
            }
        }
    }
}

#[test]
fn values_read_as_people_write_them() {
    assert_eq!(os::dotnet4(528_372), "4.8");
    assert_eq!(os::dotnet4(378_389), "4.5");
    assert_eq!(os::dotnet4(1), "4.0");
    assert_eq!(os::utc_offset(-330), "UTC+05:30");
    assert_eq!(os::utc_offset(300), "UTC-05:00");
    assert_eq!(os::utc_offset(0), "UTC+00:00");
    assert_eq!(
        os::time_server("time.windows.com,0x9 pool.ntp.org,0x8"),
        "time.windows.com, pool.ntp.org"
    );
    assert!(os::windows_time_server("time.windows.com,0x9"));
    assert!(os::windows_time_server("TIME.WINDOWS.COM"));
    assert!(!os::windows_time_server(
        "time.windows.com,0x9 pool.ntp.org,0x8"
    ));
    assert!(!os::windows_time_server(""));
    // Hotfix dates as the rest of the page writes them.
    assert_eq!(os::hotfix_date("12/6/2026"), "2026-12-06");
    assert_eq!(os::hotfix_date(" 1/31/2011 "), "2011-01-31");
    // A FILETIME in hex (2011-01-31 00:00 UTC).
    assert_eq!(os::hotfix_date("01cbc0d9cd994000"), "2011-01-31");
    assert_eq!(os::hotfix_date("13/1/2026"), "13/1/2026");
    assert_eq!(os::hotfix_date("soon"), "soon");
    assert_eq!(
        os::paging_text(&[r"C:\pagefile.sys 0 0".into()]),
        r"C:\pagefile.sys: sized by Windows"
    );
    assert_eq!(
        os::paging_text(&[r"D:\pagefile.sys 1024 4096".into()]),
        r"D:\pagefile.sys: 1024 to 4096 MB"
    );
    assert_eq!(os::paging_text(&[]), "no page file");
    assert_eq!(
        os::channel_of("Windows(R) Operating System, VOLUME_MAK channel").as_deref(),
        Some("VOLUME_MAK")
    );
    assert_eq!(os::channel_of("no channel here"), None);
    assert_eq!(
        os::filetime_unix(116_444_736_000_000_000 + 10_000_000),
        Some(1)
    );
    assert_eq!(os::filetime_unix(0), None);
    let u = |c, d| {
        os::uac_text(&os::Uac {
            enabled: Some(1),
            consent: Some(c),
            secure_desktop: Some(d),
        })
    };
    assert_eq!(u(2, 1).as_deref(), Some("always notify"));
    assert_eq!(u(0, 0).as_deref(), Some("never notify"));
    assert_eq!(
        os::uac_text(&os::Uac {
            enabled: Some(0),
            ..Default::default()
        })
        .as_deref(),
        Some("off")
    );
    let lic = |status, grace| {
        os::license_text(&os::License {
            status: Some(status),
            grace_minutes: Some(grace),
            ..Default::default()
        })
    };
    assert_eq!(
        lic(2, 60 * 24 * 30),
        "not activated yet: in its first grace period (30 days left)"
    );
    assert_eq!(lic(0, 0), "not activated");
}

/// A Windows 11 PC with everything the rest of the page reads: a KMS evaluation licence, a
/// key in the firmware, Defender, a firewall policy, WSL, Hyper-V, crash dumps and restore.
fn win11_more() -> Fake {
    let mut f = win11();
    f.acpi = Some(true);
    f.files.insert(
        r"c:\windows\system32\hal.dll".into(),
        "10.0.26100.2605".into(),
    );
    f.files
        .insert(r"c:\program files\wsl\wsl.exe".into(), "2.3.26.0".into());
    f.s(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion",
        "ProgramFilesDir",
        r"C:\Program Files",
    );
    f.wmi.insert(
        "SoftwareLicensingProduct".into(),
        Ok(vec![row(&[
            (
                "Name",
                Wmi::Text("Windows(R), EnterpriseEval edition".into()),
            ),
            (
                "Description",
                Wmi::Text("Windows(R) Operating System, TIMEBASED_EVAL channel".into()),
            ),
            ("LicenseStatus", Wmi::Int(1)),
            // 10 days.
            ("GracePeriodRemaining", Wmi::Int(14_400)),
            ("PartialProductKey", Wmi::Text("ABCDE".into())),
            ("ProductKeyChannel", Wmi::Text("Volume:GVLK".into())),
            (
                "EvaluationEndDate",
                Wmi::Text("20251227120000.000000+000".into()),
            ),
            (
                "KeyManagementServiceMachine",
                Wmi::Text("kms.corp.example".into()),
            ),
            ("KeyManagementServicePort", Wmi::Int(1688)),
            ("VLRenewalInterval", Wmi::Int(10_080)),
            ("VLActivationInterval", Wmi::Int(120)),
        ])]),
    );
    f.wmi.insert(
        "AntiVirusProduct".into(),
        Ok(vec![row(&[
            ("displayName", Wmi::Text("Windows Defender".into())),
            ("productState", Wmi::Int(397_568)),
            (
                "pathToSignedProductExe",
                Wmi::Text("windowsdefender://".into()),
            ),
        ])]),
    );
    f.wmi.insert(
        "MSFT_MpComputerStatus".into(),
        Ok(vec![row(&[
            ("AMServiceEnabled", Wmi::Bool(true)),
            ("AntivirusEnabled", Wmi::Bool(true)),
            ("RealTimeProtectionEnabled", Wmi::Bool(true)),
            ("IsTamperProtected", Wmi::Bool(false)),
            ("AntivirusSignatureVersion", Wmi::Text("1.421.123.0".into())),
            // Two days before "now" (1_766_000_000).
            (
                "AntivirusSignatureLastUpdated",
                Wmi::Text("20251215193320.000000+000".into()),
            ),
            ("AMEngineVersion", Wmi::Text("1.1.24090.11".into())),
            ("AMProductVersion", Wmi::Text("4.18.24090.11".into())),
        ])]),
    );
    f.updates = Some(Ok(os_more::UpdateTimes {
        checked: Some(1_765_990_000),
        installed: Some(1_765_000_000),
        ..Default::default()
    }));
    f.d(
        r"SOFTWARE\Policies\Microsoft\WindowsFirewall\PublicProfile",
        "EnableFirewall",
        1,
    );
    f.firewall_service = Some(true);
    let fw = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy";
    f.d(&format!(r"{fw}\DomainProfile"), "EnableFirewall", 1);
    f.d(&format!(r"{fw}\StandardProfile"), "EnableFirewall", 0);
    f.s(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer",
        "SmartScreenEnabled",
        "Warn",
    );
    let cbs = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\Version";
    f.s(cbs, "10.0.26100.1150", r"%SystemRoot%\WinSxS\a");
    f.s(cbs, "10.0.26100.2600", r"%SystemRoot%\WinSxS\b");
    f.s(cbs, "10.0.26100.999", r"%SystemRoot%\WinSxS\c");
    f.keys.insert(
        r"system\currentcontrolset\control\mui\uilanguages".into(),
        vec!["fr-FR".into(), "en-US".into()],
    );
    f.u(
        r"Keyboard Layout\Preload",
        "1",
        RegValue::Str("0000040c".into()),
    );
    f.u(
        r"Keyboard Layout\Preload",
        "2",
        RegValue::Str("00000409".into()),
    );
    f.s(
        r"SYSTEM\CurrentControlSet\Control\Keyboard Layouts\0000040c",
        "Layout Text",
        "French",
    );
    f.s(r"SOFTWARE\Microsoft\DirectX", "Version", "4.09.00.0904");
    let lxss = r"Software\Microsoft\Windows\CurrentVersion\Lxss";
    f.keys
        .insert(lxss.to_lowercase(), vec!["{11111111-1111}".into()]);
    f.u(
        lxss,
        "DefaultDistribution",
        RegValue::Str("{11111111-1111}".into()),
    );
    f.u(
        &format!(r"{lxss}\{{11111111-1111}}"),
        "DistributionName",
        RegValue::Str("Ubuntu".into()),
    );
    f.u(
        &format!(r"{lxss}\{{11111111-1111}}"),
        "Version",
        RegValue::Dword(2),
    );
    f.d(r"SYSTEM\CurrentControlSet\Services\vmms", "Start", 2);
    f.d(r"SYSTEM\CurrentControlSet\Services\vmcompute", "Start", 3);
    f.keys.insert(
        r"software\classes\local settings\software\microsoft\windows\currentversion\appmodel\repository\families\microsoftcorporationii.windowssubsystemforandroid_8wekyb3d8bbwe".into(),
        vec!["MicrosoftCorporationII.WindowsSubsystemForAndroid_2407.40000.4.0_x64__8wekyb3d8bbwe".into()],
    );
    f.d(
        r"SYSTEM\CurrentControlSet\Control\Power",
        "HibernateEnabled",
        1,
    );
    let cc = r"SYSTEM\CurrentControlSet\Control\CrashControl";
    f.d(cc, "CrashDumpEnabled", 7);
    f.s(cc, "DumpFile", r"%SystemRoot%\MEMORY.DMP");
    f.d(cc, "AutoReboot", 1);
    f.set(
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\SPP\Clients",
        "{09F7EDC5-294E-4180-AF6A-FB0E6A0E9513}",
        RegValue::Multi(vec![
            r"\\?\Volume{0a1b2c3d-0000-0000-0000-100000000000}\:(C%3A)".into(),
        ]),
    );
    f
}

#[test]
fn the_os_page_shows_everything_windows_says_about_itself() {
    let p = page_of(&win11_more());
    let v = |s: &str, l: &str| value(&p, s, l);
    // Windows itself.
    assert_eq!(v("Windows", "HAL"), "10.0.26100.2605");
    assert!(v("Installed and started", "Installed").ends_with("days ago)"));
    // The licence: its time left (10 days, less the 2 h 2 min since it was read at an hour
    // of uptime),
    // the evaluation's end, a KMS server (identifying), the key in the firmware.
    assert_eq!(
        v("Licence", "Time left"),
        "9 days 21 h 58 min of the evaluation"
    );
    assert!(v("Licence", "Evaluation ends").contains("days left"));
    assert_eq!(v("Licence", "KMS server"), "kms.corp.example:1688");
    assert_eq!(v("Licence", "Renews every"), "7 days 0 h 0 min");
    assert_eq!(
        v("Licence", "Key in the firmware"),
        "yes (the key itself is never read)"
    );
    // Security.
    assert_eq!(
        v("Security", "Antivirus"),
        "Windows Defender: on, up to date"
    );
    assert_eq!(
        icon_of(&p, "Antivirus").as_deref(),
        Some(r"security:%SystemRoot%\System32\SecurityHealthSystray.exe")
    );
    assert_eq!(v("Security", "Microsoft Defender"), "on");
    assert_eq!(v("Security", "Tamper protection"), "off");
    assert_eq!(
        v("Security", "Defender signatures"),
        "1.421.123.0, 2 days old"
    );
    assert_eq!(v("Security", "Firewall service"), "running");
    assert_eq!(v("Security", "Firewall, domain network"), "on");
    assert_eq!(v("Security", "Firewall, private network"), "off");
    assert_eq!(
        v("Security", "Firewall, public network"),
        "on (set by a policy)"
    );
    assert_eq!(
        v("Security", "SmartScreen"),
        "on: warns before unknown programs"
    );
    // Updates and servicing.
    assert!(v("Updates", "Last checked").contains("ago"));
    assert_eq!(v("Updates", "Servicing stack"), "10.0.26100.2600");
    // Languages and region.
    assert_eq!(
        v("Language and time", "Display languages installed"),
        "en-US, fr-FR"
    );
    // The session's layouts; the user's settings repeat them, shown once.
    assert_eq!(
        v("Language and time", "Keyboard layouts"),
        "French (France): French; Arabic (Tunisia): Arabic (102)"
    );
    assert_eq!(v("Language and time", "Code pages"), "ANSI 1252, OEM 850");
    assert_eq!(v("Language and time", "Country or region"), "Canada");
    // Platforms.
    assert_eq!(
        v("Runtimes", "DirectX"),
        "DirectX 12 (DirectX 9 runtime 4.09.00.0904)"
    );
    assert_eq!(v("Runtimes", "WSL"), "version 2.3.26.0");
    assert_eq!(
        v("Runtimes", "Linux distributions"),
        "Ubuntu (WSL 2, default)"
    );
    assert_eq!(v("Runtimes", "Hyper-V"), "installed");
    assert_eq!(v("Runtimes", "Virtual Machine Platform"), "on");
    assert_eq!(
        v("Runtimes", "Windows Subsystem for Android"),
        "version 2407.40000.4.0"
    );
    // Power and recovery.
    assert_eq!(v("Power and recovery", "Hibernation"), "on");
    assert_eq!(v("Power and recovery", "Power plan"), "Balanced");
    assert_eq!(
        v("Power and recovery", "Crash dump"),
        "automatic memory dump"
    );
    assert_eq!(v("Power and recovery", "System Restore"), "on for C:");
    // The KMS server identifies the organisation, the region and the distributions' names
    // the user: hidden from copies.
    let hidden = copy::page_text(&p, true);
    for id in ["kms.corp.example", "Canada", "Ubuntu"] {
        assert!(!hidden.contains(id), "{id} not hidden:\n{hidden}");
    }
}

#[test]
fn the_grace_time_counts_down_with_the_uptime() {
    let f = win11_more();
    let facts = os::read(&f);
    let slow = os::read_slow(&f, facts.build());
    let at = |up: u64| {
        let l = Live {
            uptime_s: Some(up),
            ..live()
        };
        let times = os_more::read_updates(&f);
        let p = os::page(
            Got::Read(&facts),
            Got::Read(&slow),
            Got::Read(&times),
            Some(&l),
        );
        value(&p, "Licence", "Time left")
    };
    // Read at an hour of uptime; a day later a day less is left.
    assert_eq!(at(3600), "10 days 0 h 0 min of the evaluation");
    assert_eq!(at(3600 + 86_400), "9 days 0 h 0 min of the evaluation");
    assert_eq!(at(3600 + 20 * 86_400), "0 min of the evaluation");
}

#[test]
fn windows_7_says_what_the_rest_of_the_page_cannot_tell() {
    let mut f = win7();
    let sig = r"SOFTWARE\Microsoft\Windows Defender\Signature Updates";
    f.s(sig, "ASSignatureVersion", "1.95.191.0");
    f.s(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\Results\Detect",
        "LastSuccessTime",
        "2020-01-14 10:00:00",
    );
    f.updates = Some(Err(WmiError::Failed(-2147467259)));
    let p = page_of(&f);
    let v = |s: &str, l: &str| value(&p, s, l);
    assert!(v("Security", "SmartScreen").contains("Windows 7"));
    assert_eq!(
        v("Security", "Microsoft Defender"),
        "installed (antispyware only on Windows 7)"
    );
    assert_eq!(v("Security", "Defender signatures"), "1.95.191.0");
    assert_eq!(v("Updates", "Last checked"), "2020-01-14 10:00:00 (UTC)");
    assert_eq!(v("Runtimes", "WSL"), "not before Windows 10");
    assert_eq!(
        v("Runtimes", "Virtual Machine Platform"),
        "not available on Windows 7"
    );
    assert_eq!(
        v("Runtimes", "Windows Subsystem for Android"),
        "Windows 11 only"
    );
    assert!(v("Runtimes", "DirectX").starts_with("DirectX 11"));
    // Defender's WMI isn't asked before Windows 8.
    assert!(
        !f.asked
            .borrow()
            .iter()
            .any(|q| q.contains("MSFT_MpComputerStatus"))
    );
}

#[test]
fn the_rest_of_the_page_reads_its_formats() {
    use os_more::*;
    // WMI dates, with their minutes from UTC; WMI's empty dates are none.
    assert_eq!(wmi_time("19700101000000.000000+000"), Some(0));
    assert_eq!(wmi_time("19700101010000.000000+060"), Some(0));
    assert_eq!(wmi_time("20000301000000.000000-000"), Some(951_868_800));
    assert_eq!(wmi_time("16010101000000.000000-000"), None);
    assert_eq!(wmi_time("00000000000000.000000+000"), None);
    assert_eq!(wmi_time("2025"), None);
    assert_eq!(wmi_time("20251399000000.000000+000"), None);
    // OLE dates: 1970-01-01 is day 25569.
    assert_eq!(ole_date(25569.0), Some(0));
    assert_eq!(ole_date(0.0), None);
    assert_eq!(ole_date(f64::NAN), None);
    assert_eq!(
        restore_drives(&[
            r"\\?\Volume{a}\:(D%3A)".into(),
            r"\\?\Volume{b}\:(c%3a)".into(),
            "nonsense".into(),
            "(%3A)".into(),
        ]),
        ["C:", "D:"]
    );
    assert_eq!(
        newest_version(&["10.0.2.9".into(), "10.0.10.1".into(), "(Default)".into()]),
        Some("10.0.10.1".into())
    );
    assert_eq!(
        true_version("6.2.26100.2605", (10, 0, 26100)),
        "10.0.26100.2605"
    );
    assert_eq!(true_version("6.2.9200.1", (6, 2, 9200)), "6.2.9200.1");
    assert_eq!(true_version("6.1.7601.1", (6, 1, 7601)), "6.1.7601.1");
    assert_eq!(true_version("odd", (10, 0, 26100)), "odd");
    assert_eq!(package_version("Other_1.0_x64", "Mine"), None);
    assert_eq!(
        package_version("Mine_1.2.3.4_x64__abc", "Mine"),
        Some("1.2.3.4".into())
    );
    assert_eq!(antivirus_text(0x61100), "on, up to date");
    assert_eq!(antivirus_text(0x60110), "off, out of date");
    assert_eq!(age(30), "less than an hour");
    assert_eq!(age(7200), "2 hours");
    assert_eq!(age(3 * 86400), "3 days");
    assert_eq!(filetime_bytes(&[1, 2, 3]), None);
    let ft = (11_644_473_600u64 + 60) * 10_000_000;
    assert_eq!(filetime_bytes(&ft.to_le_bytes()), Some(60));
    let crash = |kind, filter| CrashDump {
        kind: Some(kind),
        filter_pages: filter,
        ..CrashDump::default()
    };
    assert_eq!(
        crash_text(&crash(1, Some(1))).as_deref(),
        Some("active memory dump")
    );
    assert_eq!(
        crash_text(&crash(1, None)).as_deref(),
        Some("complete memory dump")
    );
    assert_eq!(
        crash_text(&crash(3, None)).as_deref(),
        Some("small memory dump (256 KB)")
    );
    assert_eq!(
        smartscreen_text(Some("Off"), Some(1)).as_deref(),
        Some("on (set by a policy)")
    );
    assert_eq!(
        smartscreen_text(Some("RequireAdmin"), None).as_deref(),
        Some("on: an administrator approves unknown programs")
    );
}

/// A row's icon key, by its label.
fn icon_of(p: &Page, label: &str) -> Option<String> {
    p.sections
        .iter()
        .flat_map(|s| &s.items)
        .find_map(|i| match i {
            Item::Row(r) if r.label == label => Some(r.icon.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no row {label:?}"))
}

/// The rows of a label, in order.
fn rows_of<'a>(p: &'a Page, label: &str) -> Vec<&'a Row> {
    p.sections
        .iter()
        .flat_map(|s| &s.items)
        .filter_map(|i| match i {
            Item::Row(r) if r.label == label => Some(r),
            _ => None,
        })
        .collect()
}

/// The region, the keyboard layouts and the languages tell where the PC is: hidden together,
/// each list's count left, each locale's language left without its country.
#[test]
fn where_the_pc_is_hides_with_the_identifying_details() {
    let p = page_of(&win11_more());
    let shown = copy::page_text(&p, false);
    let hidden = copy::page_text(&p, true);
    for place in [
        "Canada",
        "Tunisia",
        "France",
        "United States",
        "fr-FR",
        "en-US",
    ] {
        assert!(shown.contains(place), "{place} not shown:\n{shown}");
        assert!(!hidden.contains(place), "{place} not hidden:\n{hidden}");
    }
    assert!(hidden.contains("Keyboard layouts: 2 [hidden]"), "{hidden}");
    assert!(
        hidden.contains("Display languages installed: 2 [hidden]"),
        "{hidden}"
    );
    assert!(
        hidden.contains("Regional format: French ([hidden])"),
        "{hidden}"
    );
    assert!(hidden.contains("Country or region: [hidden]"), "{hidden}");
    // The time zone's cities too, its offset left.
    assert!(
        shown.contains("Brussels, Copenhagen, Madrid, Paris"),
        "{shown}"
    );
    assert!(hidden.contains("Time zone: UTC+01:00 [hidden]"), "{hidden}");
    assert!(!hidden.contains("Brussels"), "{hidden}");
    assert_eq!(copy::page_text(&copy::masked(&p), false), hidden);
    // Every row of the masked page, one by one.
    let masked = copy::masked(&p);
    for s in &masked.sections {
        for i in &s.items {
            if let Item::Row(r) = i {
                for place in ["Canada", "Tunisia", "France"] {
                    assert!(!r.value.contains(place), "{}: {}", r.label, r.value);
                }
            }
        }
    }
    assert_eq!(
        os_more::locale_hidden("en-US: English (United States)"),
        "English ([hidden])"
    );
    assert_eq!(os_more::locale_hidden("ja-JP: Japanese"), "Japanese");
    assert_eq!(os_more::locale_hidden("fr-FR"), "[hidden]");
}

/// Without a session's own list (a remote command), the user's settings give the layouts.
#[test]
fn keyboard_layouts_fall_back_on_the_users_settings() {
    let mut f = win11_more();
    f.keyboards = Some(Vec::new());
    let p = page_of(&f);
    assert_eq!(
        value(&p, "Language and time", "Keyboard layouts"),
        "French (0000040c); 00000409"
    );
    assert!(rows_of(&p, "Input languages").is_empty());
    let mut f = win11();
    f.keyboards = Some(Vec::new());
    assert_eq!(
        value(&page_of(&f), "Language and time", "Keyboard layouts"),
        "none set for this user"
    );
}

/// Each antivirus on its own row with its program's icon; one without a program file gets the
/// shield.
#[test]
fn each_antivirus_shows_with_its_own_icon() {
    let mut f = win11_more();
    f.wmi.insert(
        "AntiVirusProduct".into(),
        Ok(vec![
            row(&[
                ("displayName", Wmi::Text("Windows Defender".into())),
                ("productState", Wmi::Int(393_472)),
                (
                    "pathToSignedProductExe",
                    Wmi::Text("windowsdefender://".into()),
                ),
            ]),
            row(&[
                ("displayName", Wmi::Text("Other Antivirus".into())),
                ("productState", Wmi::Int(397_312)),
                (
                    "pathToSignedProductExe",
                    Wmi::Text(r"C:\Program Files\Other\other.exe".into()),
                ),
            ]),
            row(&[("displayName", Wmi::Text("Old Antivirus".into()))]),
        ]),
    );
    let p = page_of(&f);
    let rows = rows_of(&p, "Antivirus");
    assert_eq!(rows.len(), 3);
    assert!(rows[0].value.starts_with("Windows Defender: "));
    assert!(rows[1].value.starts_with("Other Antivirus: "));
    assert_eq!(rows[2].value, "Old Antivirus");
    let icons: Vec<_> = rows.iter().map(|r| r.icon.clone().unwrap()).collect();
    assert_eq!(
        icons,
        [
            r"security:%SystemRoot%\System32\SecurityHealthSystray.exe",
            r"security:C:\Program Files\Other\other.exe",
            "security:",
        ]
    );
}

/// A stopped firewall service filters nothing, whatever the profiles are set to.
#[test]
fn a_stopped_firewall_service_is_not_shown_as_on() {
    let mut f = win11_more();
    f.firewall_service = Some(false);
    let p = page_of(&f);
    assert_eq!(
        value(&p, "Security", "Firewall service"),
        "stopped: the firewall filters nothing"
    );
    assert_eq!(
        value(&p, "Security", "Firewall, domain network"),
        "off: its service is stopped (set on)"
    );
    assert_eq!(
        value(&p, "Security", "Firewall, public network"),
        "off: its service is stopped (set on (set by a policy))"
    );
}

/// Hibernation as the power manager has it; the registry only when it can't say.
#[test]
fn hibernation_is_what_the_power_manager_says() {
    // As the power manager answers: hibernation possible, its file there, the file's type.
    let at = |h: Option<(bool, bool, u8)>, reg: Option<u32>| {
        let mut f = win11();
        f.hibernation = h.map(|(s4, file, kind)| os_more::Hibernation::of(s4, file, kind));
        if let Some(d) = reg {
            f.d(
                r"SYSTEM\CurrentControlSet\Control\Power",
                "HibernateEnabled",
                d,
            );
        }
        value(&page_of(&f), "Power and recovery", "Hibernation")
    };
    assert_eq!(
        at(Some((false, false, 0)), Some(1)),
        "not available on this PC"
    );
    assert_eq!(at(Some((true, false, 2)), Some(1)), "off");
    assert_eq!(at(Some((true, true, 2)), None), "on");
    // Before Windows 10 the type is a spare byte, 0.
    assert_eq!(at(Some((true, true, 0)), None), "on");
    // A reduced file holds what Fast Startup saves, never a hibernation (#121), whatever the
    // registry's setting and the "possible" beside it say.
    let reduced = "off; only Fast Startup's reduced file is there";
    assert_eq!(at(Some((true, true, 1)), Some(1)), reduced);
    assert_eq!(at(Some((false, true, 1)), Some(1)), reduced);
    // A type without its file: nothing is there.
    assert_eq!(at(Some((true, false, 1)), Some(1)), "off");
    assert_eq!(at(None, Some(0)), "off");
    assert_eq!(at(None, None), "on (Windows' default; not set)");
}

/// Ages count with the live clock while the page is open, not frozen when read.
#[test]
fn ages_count_on_while_the_page_is_open() {
    let f = win11_more();
    let facts = os::read(&f);
    let slow = os::read_slow(&f, facts.build());
    let times = os_more::read_updates(&f);
    let at = |now: Option<i64>| {
        let l = Live { now, ..live() };
        os::page(
            Got::Read(&facts),
            Got::Read(&slow),
            Got::Read(&times),
            Some(&l),
        )
    };
    // Read at 1_766_000_000; the signatures date from two days before.
    let then = at(None);
    let later = at(Some(1_766_000_000 + 86_400));
    assert_eq!(
        value(&then, "Security", "Defender signatures"),
        "1.421.123.0, 2 days old"
    );
    assert_eq!(
        value(&later, "Security", "Defender signatures"),
        "1.421.123.0, 3 days old"
    );
    for (s, l) in [
        ("Updates", "Last checked"),
        ("Installed and started", "Installed"),
    ] {
        assert_ne!(value(&then, s, l), value(&later, s, l), "{l}");
    }
}

/// The Windows Subsystem for Android found by its family's key, else in the list of packages.
#[test]
fn android_is_found_by_its_family_or_its_package() {
    let mut f = win11_more();
    assert_eq!(
        value(&page_of(&f), "Runtimes", "Windows Subsystem for Android"),
        "version 2407.40000.4.0"
    );
    let repo = r"software\classes\local settings\software\microsoft\windows\currentversion\appmodel\repository";
    f.keys.retain(|k, _| !k.starts_with(repo));
    assert_eq!(
        value(&page_of(&f), "Runtimes", "Windows Subsystem for Android"),
        "not installed"
    );
    f.keys.insert(
        format!(r"{repo}\packages"),
        vec![
            "Some.App_1.0.0.0_x64__abc".into(),
            "MicrosoftCorporationII.WindowsSubsystemForAndroid_2407.40000.4.0_x64__8wekyb3d8bbwe"
                .into(),
        ],
    );
    assert_eq!(
        value(&page_of(&f), "Runtimes", "Windows Subsystem for Android"),
        "version 2407.40000.4.0"
    );
}

/// The installed updates sort by their day.
#[test]
fn installed_updates_have_their_day_to_sort_by() {
    let p = page_of(&win11());
    let t = p
        .sections
        .iter()
        .find(|s| s.title == "Updates")
        .and_then(|s| {
            s.items.iter().find_map(|i| match i {
                Item::Table(t) => Some(t.clone()),
                _ => None,
            })
        })
        .expect("the updates' table");
    for (r, row) in t.rows.iter().enumerate() {
        assert_eq!(t.sort_key(r, 2), os::hotfix_day(&row[2]), "{row:?}");
    }
    assert!((0..t.rows.len()).any(|r| t.sort_key(r, 2).is_some()));
}
