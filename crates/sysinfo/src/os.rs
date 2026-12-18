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
    /// A WMI query in `namespace` (`root\cimv2`), with a time limit.
    fn wmi(&self, namespace: &str, query: &str) -> Result<Vec<WmiRow>, WmiError>;
    /// A WMI method that only reads (Win32_Tpm's `IsReady`), on the object at `path`.
    fn wmi_call(&self, namespace: &str, path: &str, method: &str) -> Result<WmiRow, WmiError>;
}
