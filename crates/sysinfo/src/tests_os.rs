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
    keys: HashMap<String, Vec<String>>,
    wmi: HashMap<String, Result<Vec<WmiRow>, WmiError>>,
    asked: std::cell::RefCell<Vec<String>>,
}

impl Fake {
    fn set(&mut self, key: &str, value: &str, v: RegValue) {
        self.reg.insert((key.to_lowercase(), value.to_lowercase()), v);
    }
    fn s(&mut self, key: &str, value: &str, v: &str) {
        self.set(key, value, RegValue::Str(v.into()));
    }
    fn d(&mut self, key: &str, value: &str, v: u32) {
        self.set(key, value, RegValue::Dword(v));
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
        };
        map.get(&(key.to_lowercase(), value.to_lowercase())).cloned()
    }
    fn subkeys(&self, _view: View, key: &str) -> Vec<String> {
        self.keys.get(&key.to_lowercase()).cloned().unwrap_or_default()
    }
    fn value_names(&self, view: View, key: &str) -> Vec<String> {
        let map = match view {
            View::Native => &self.reg,
            View::Wow32 => &self.reg32,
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
            keyboards: vec!["French (France): French".into()],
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
    fn wmi(&self, namespace: &str, query: &str) -> Result<Vec<WmiRow>, WmiError> {
        self.asked.borrow_mut().push(format!("{namespace}|{query}"));
        let class = query.split(" FROM ").nth(1).unwrap_or("").split_whitespace().next().unwrap_or("");
        self.wmi.get(class).cloned().unwrap_or(Ok(Vec::new()))
    }
    fn wmi_call(&self, _namespace: &str, path: &str, method: &str) -> Result<WmiRow, WmiError> {
        assert_eq!(method, "IsReady");
        assert!(path.contains("Win32_Tpm"));
        Ok(row(&[("IsReady", Wmi::Bool(true))]))
    }
}

fn row(props: &[(&str, Wmi)]) -> WmiRow {
    props.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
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
    f.set(CV, "InstallTime", RegValue::Qword((1_765_000_000 + 11_644_473_600) * 10_000_000));
    f.s(CV, "RegisteredOwner", "Owner Name");
    f.s(CV, "ProductId", "00330-80000-00000-AA111");
    f.keys.insert(
        r"system\setup".into(),
        vec!["Source OS (Updated on 5/1/2025 10:00:00)".into(), "Status".into()],
    );
    f.d(r"SYSTEM\Setup\Source OS (Updated on 5/1/2025 10:00:00)", "InstallDate", 1_700_000_000);
    f.d(r"SYSTEM\CurrentControlSet\Control\SecureBoot\State", "UEFISecureBootEnabled", 1);
    f.d(r"SYSTEM\CurrentControlSet\Control\Session Manager\Power", "HiberbootEnabled", 1);
    f.d(r"SOFTWARE\Microsoft\NET Framework Setup\NDP\v4\Full", "Release", 533_320);
    f.d(r"SOFTWARE\Microsoft\NET Framework Setup\NDP\v3.5", "Install", 1);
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
    f.s(r"SOFTWARE\Microsoft\PowerShell\3\PowerShellEngine", "PowerShellVersion", "5.1.26100.1");
    f.set(
        r"SYSTEM\CurrentControlSet\Control\Session Manager\Memory Management",
        "PagingFiles",
        RegValue::Multi(vec![r"?:\pagefile.sys".into()]),
    );
    let pol = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Policies\System";
    f.d(pol, "EnableLUA", 1);
    f.d(pol, "ConsentPromptBehaviorAdmin", 5);
    f.d(pol, "PromptOnSecureDesktop", 1);
    f.d(r"SYSTEM\CurrentControlSet\Control\CI\Policy", "VerifiedAndReputablePolicyState", 0);
    f.s(r"SYSTEM\CurrentControlSet\Services\W32Time\Parameters", "NtpServer", "time.windows.com,0x9");
    f.s(r"SYSTEM\CurrentControlSet\Services\W32Time\Parameters", "Type", "NTP");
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
            ("Description", Wmi::Text("Windows(R) Operating System, RETAIL channel".into())),
            ("LicenseStatus", Wmi::Int(1)),
            ("GracePeriodRemaining", Wmi::Int(0)),
            ("PartialProductKey", Wmi::Text("3V66T".into())),
            ("ProductKeyChannel", Wmi::Text("Retail".into())),
        ])]),
    );
    f.wmi.insert(
        "Win32_EncryptableVolume".into(),
        Ok(vec![row(&[
            ("DriveLetter", Wmi::Text("C:".into())),
            ("ProtectionStatus", Wmi::Int(1)),
            ("ConversionStatus", Wmi::Int(1)),
            ("EncryptionMethod", Wmi::Int(6)),
            ("VolumeType", Wmi::Int(0)),
        ])]),
    );
    f.wmi.insert(
        "Win32_DeviceGuard".into(),
        Ok(vec![row(&[
            ("VirtualizationBasedSecurityStatus", Wmi::Int(2)),
            ("SecurityServicesConfigured", Wmi::List(vec![Wmi::Int(2)])),
            ("SecurityServicesRunning", Wmi::List(vec![Wmi::Int(2)])),
            ("AvailableSecurityProperties", Wmi::List(vec![Wmi::Int(1), Wmi::Int(2), Wmi::Int(3)])),
        ])]),
    );
    f.wmi.insert(
        "Win32_Tpm".into(),
        Ok(vec![row(&[
            ("__PATH", Wmi::Text(r"\\PC\root\CIMV2\Security\MicrosoftTpm:Win32_Tpm=@".into())),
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
    os::page(Got::Read(&facts), Got::Read(&slow), Some(&live()))
}

#[test]
fn the_os_page_shows_windows_its_install_and_its_start() {
    let p = page_of(&win11());
    assert_eq!(p.id, "os");
    assert_eq!(value(&p, "Windows", "Name"), "Windows 11 Pro");
    assert_eq!(value(&p, "Windows", "Version"), "24H2");
    assert_eq!(value(&p, "Windows", "Build"), "26100.2605");
    assert_eq!(value(&p, "Windows", "Architecture"), "64-bit (x64)");
    assert_eq!(value(&p, "Windows", "Product type"), "48 (0x30)");
    assert_eq!(value(&p, "Installed and started", "Running for"), "3 h 2 min");
    assert_eq!(value(&p, "Installed and started", "Fast Startup"), "on");
    assert_eq!(value(&p, "Installed and started", "Firmware"), "UEFI");
    assert_eq!(value(&p, "Installed and started", "Waiting for a restart"), "Windows Update");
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
    assert_eq!(value(&p, "Security", "BitLocker on C:"), "on, fully encrypted, XTS-AES 128");
    assert_eq!(value(&p, "Security", "Virtualization-based security"), "running");
    assert_eq!(value(&p, "Security", "Memory integrity"), "running");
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
    assert_eq!(value(&p, "Language and time", "Time zone"), "(UTC+01:00) Brussels, Copenhagen, Madrid, Paris");
    assert_eq!(value(&p, "Language and time", "Now"), "UTC+01:00, standard time");
    assert_eq!(value(&p, "Language and time", "Time server"), "time.windows.com");
    assert_eq!(value(&p, "Folders", "System drive"), "C:");
    assert_eq!(value(&p, "Runtimes", ".NET Framework"), "4.8.1 (release 533320), 3.5 SP1");
    assert_eq!(value(&p, "Runtimes", ".NET"), "NETCore 8.0.11 (x64), NETCore 8.0.2 (x64)");
    assert_eq!(value(&p, "Runtimes", "PowerShell"), "Windows PowerShell 5.1.26100.1");
    assert_eq!(value(&p, "Page files", "Setting"), "sized by Windows, on every drive");
    assert_eq!(value(&p, "Page files", r"C:\pagefile.sys"), "1 GB of 8 GB (12 %), peak 2 GB");
    assert_eq!(value(&p, "Updates", "Installed updates"), "2 updates");
    assert_eq!(value(&p, "Running now", "Processes"), "312");
    let text = copy::page_text(&p, false);
    assert!(text.contains("KB5050002  Security Update  not reported"), "{text}");
}

#[test]
fn identifying_details_are_hidden_from_copies() {
    let p = page_of(&win11());
    let shown = copy::page_text(&p, false);
    let hidden = copy::page_text(&p, true);
    for id in ["Owner Name", "00330-80000-00000-AA111", "3V66T", "DESKTOP-NAME1", "someone", "WORKGROUP"] {
        assert!(shown.contains(id), "{id} not shown:\n{shown}");
        assert!(!hidden.contains(id), "{id} not hidden:\n{hidden}");
    }
    assert_eq!(copy::page_text(&copy::masked(&p), false), hidden);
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
    assert_eq!(asked.len(), 6);
    assert!(asked.iter().all(|q| !q.to_ascii_lowercase().contains("win32_product")));
}
