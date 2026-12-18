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

