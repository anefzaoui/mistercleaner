//! The CPU category: every fact Windows and the processor give without a driver, read through
//! [`CpuSystem`] (answered by the app's win32.rs) and CPUID ([`Cpuid`]), then laid out as a
//! [`Page`].
//!
//! # What Windows 7 leaves empty
//!
//! Everything here reads on Windows 7 SP1 except:
//! - core types (performance/efficient): the efficiency class is 0 before Windows 10 (CPUID's
//!   leaf 0x1A still tells on Intel hybrids, which Windows 7 doesn't run on anyway);
//! - "virtualization on in the firmware" and SLAT: `IsProcessorFeaturePresent` knows them from
//!   Windows 8 on; on 7 the page says "unknown on Windows 7";
//! - dies (Windows 10 on) and modules (Windows 11 on);
//! - virtualization-based security and memory integrity (Windows 10 on);
//! - the microcode revision is in `Update Signature`, not `Update Revision`;
//! - the effective clock: Windows 7 may have `% of Maximum Frequency` only (no boost), which
//!   the page labels as such.

use std::collections::BTreeMap;

use crate::cpuid::{CoreType, Cpuid, Group, Ident, Thread};
use crate::fmt;
use crate::model::*;
use crate::smbios::{self, Socket};
use crate::topology::{self, CacheKind, Lp, Topology};

/// A registry value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegValue {
    Str(String),
    Dword(u32),
    Binary(Vec<u8>),
}

/// One processor's clock sample from the performance counters (`\Processor Information(g,n)`).
#[derive(Clone, Debug, PartialEq)]
pub struct ClockSample {
    /// The counter's instance: "0,5" (group 0, processor 5).
    pub instance: String,
    /// `% Processor Performance` (with boost, Windows 8 on) or `% of Maximum Frequency`.
    pub percent: f64,
    /// `Processor Frequency`: the nominal clock, MHz.
    pub nominal_mhz: f64,
}

/// What the CPU page asks Windows. Every method only reads.
pub trait CpuSystem {
    /// Windows' build number: 7601 is Windows 7 SP1, 9200 is 8, 9600 is 8.1, 10240 and up 10,
    /// 22000 and up 11.
    fn build(&self) -> u32;
    /// `GetLogicalProcessorInformationEx(RelationAll)`'s buffer.
    fn processor_info(&self) -> Option<Vec<u8>>;
    /// A value under HKEY_LOCAL_MACHINE.
    fn reg(&self, key: &str, value: &str) -> Option<RegValue>;
    /// `IsProcessorFeaturePresent(pf)`.
    fn feature(&self, pf: u32) -> bool;
    /// `GetSystemFirmwareTable('RSMB', 0)`'s buffer.
    fn smbios(&self) -> Option<Vec<u8>>;
    /// Runs `f` on a thread pinned to logical processor `lp`; false if it couldn't be pinned.
    fn on_processor(&self, lp: Lp, f: &mut (dyn FnMut() + Send)) -> bool;
    /// Each processor's clock, sampled over a short time; and whether the counter includes
    /// boost (`% Processor Performance`) or stops at the nominal clock.
    fn clocks(&self) -> Option<(Vec<ClockSample>, bool)>;
    /// `NtQuerySystemInformation(SystemCodeIntegrityInformation)`'s options.
    fn code_integrity(&self) -> Option<u32>;
}

// IsProcessorFeaturePresent's features.
const PF_NX_ENABLED: u32 = 12;
const PF_SECOND_LEVEL_ADDRESS_TRANSLATION: u32 = 20;
const PF_VIRT_FIRMWARE_ENABLED: u32 = 21;
// SYSTEM_CODEINTEGRITY_INFORMATION's options.
const CI_HVCI_KMCI_ENABLED: u32 = 0x400;
const CI_HVCI_IUM_ENABLED: u32 = 0x2000;

const PROCESSOR_KEY: &str = r"HARDWARE\DESCRIPTION\System\CentralProcessor\0";

/// Everything read about the processor, before it is laid out.
#[derive(Clone, Debug, Default)]
pub struct CpuFacts {
    pub build: u32,
    pub ident: Ident,
    pub topo: Option<Topology>,
    /// What each logical processor said about itself, read while pinned to it.
    pub threads: Vec<(Lp, Thread)>,
    /// Each logical processor's effective clock, MHz.
    pub clocks: Vec<(Lp, f64)>,
    /// The clocks include boost (else they stop at the nominal clock).
    pub clocks_boost: bool,
    pub nominal_mhz: Option<f64>,
    pub reg_name: Option<String>,
    pub reg_identifier: Option<String>,
    pub reg_mhz: Option<u32>,
    pub microcode: Option<u32>,
    pub microcode_before: Option<u32>,
    pub sockets: Vec<Socket>,
    pub smbios_version: Option<String>,
    pub virt_firmware: bool,
    pub slat: bool,
    pub nx_enabled: bool,
    pub code_integrity: Option<u32>,
    /// The registry's virtualization-based security setting (Device Guard).
    pub vbs_setting: Option<u32>,
    /// The program's own architecture: what Windows runs it as.
    pub arch: &'static str,
}

/// The microcode revision in a registry value: 4 bytes (Windows 10 and 11), or 8 with the
/// revision in the upper 4 (Windows 7 and 8).
pub fn microcode(v: &RegValue) -> Option<u32> {
    let RegValue::Binary(b) = v else {
        return None;
    };
    let word = |o: usize| Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?));
    let r = match b.len() {
        4 => word(0),
        8 => word(4).filter(|&w| w != 0).or_else(|| word(0)),
        _ => None,
    }?;
    (r != 0).then_some(r)
}

/// "0,5" (a `Processor Information` instance) as group 0, processor 5; totals are none.
pub fn instance_lp(s: &str) -> Option<Lp> {
    let (g, n) = s.split_once(',')?;
    Some(Lp {
        group: g.trim().parse().ok()?,
        number: n.trim().parse().ok()?,
    })
}
