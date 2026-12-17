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

/// Reads every fact. `cpuid` answers on whichever processor runs it (the native reader), so the
/// per-processor facts are read on threads pinned by `sys`.
pub fn read(sys: &impl CpuSystem, cpuid: &(impl Cpuid + Sync)) -> CpuFacts {
    let build = sys.build();
    let ident = Ident::read(cpuid);
    let ptr = std::mem::size_of::<usize>();
    let topo = sys
        .processor_info()
        .and_then(|b| topology::parse(&b, ptr));
    let mut threads = Vec::new();
    if let Some(t) = &topo {
        for core in &t.cores {
            for &lp in &core.threads {
                let mut got = None;
                let mut f = || got = Some(Thread::read(cpuid));
                if sys.on_processor(lp, &mut f)
                    && let Some(th) = got
                {
                    threads.push((lp, th));
                }
            }
        }
    }
    let (mut clocks, mut clocks_boost, mut nominal) = (Vec::new(), false, None);
    if let Some((samples, boost)) = sys.clocks() {
        clocks_boost = boost;
        for s in samples {
            if let Some(lp) = instance_lp(&s.instance) {
                clocks.push((lp, s.nominal_mhz * s.percent / 100.0));
                nominal.get_or_insert(s.nominal_mhz);
            }
        }
        clocks.sort_by_key(|c| c.0);
    }
    let str_value = |name: &str| match sys.reg(PROCESSOR_KEY, name) {
        Some(RegValue::Str(s)) => Some(s.trim().to_string()).filter(|s| !s.is_empty()),
        _ => None,
    };
    let rev = |name: &str| sys.reg(PROCESSOR_KEY, name).and_then(|v| microcode(&v));
    let microcode = rev("Update Revision").or_else(|| rev("Update Signature"));
    let microcode_before =
        rev("Previous Update Revision").or_else(|| rev("Previous Update Signature"));
    let table = sys.smbios().and_then(|b| smbios::parse(&b));
    let vbs_setting = match sys.reg(
        r"SYSTEM\CurrentControlSet\Control\DeviceGuard",
        "EnableVirtualizationBasedSecurity",
    ) {
        Some(RegValue::Dword(d)) => Some(d),
        _ => None,
    };
    CpuFacts {
        build,
        topo,
        threads,
        clocks,
        clocks_boost,
        nominal_mhz: nominal,
        reg_name: str_value("ProcessorNameString"),
        reg_identifier: str_value("Identifier"),
        reg_mhz: match sys.reg(PROCESSOR_KEY, "~MHz") {
            Some(RegValue::Dword(d)) if d > 0 => Some(d),
            _ => None,
        },
        microcode,
        microcode_before,
        sockets: table.as_ref().map(smbios::sockets).unwrap_or_default(),
        smbios_version: table.as_ref().map(|t| t.version()),
        virt_firmware: sys.feature(PF_VIRT_FIRMWARE_ENABLED),
        slat: sys.feature(PF_SECOND_LEVEL_ADDRESS_TRANSLATION),
        nx_enabled: sys.feature(PF_NX_ENABLED),
        code_integrity: sys.code_integrity(),
        vbs_setting,
        arch: if cfg!(target_arch = "x86_64") {
            "x64"
        } else if cfg!(target_arch = "x86") {
            "x86"
        } else {
            "ARM64"
        },
        ident,
    }
}

/// A processor name without trademark marks, "CPU" or the clock: "Intel(R) Core(TM) i5-13400F
/// CPU @ 2.50GHz" reads "Intel Core i5-13400F".
pub fn short_name(brand: &str) -> String {
    let mut s = brand.to_string();
    for mark in ["(R)", "(r)", "(TM)", "(tm)", "®", "™"] {
        s = s.replace(mark, "");
    }
    if let Some(at) = s.find(" @ ") {
        s.truncate(at);
    }
    let words: Vec<&str> = s
        .split_whitespace()
        .filter(|w| !w.eq_ignore_ascii_case("CPU") && !w.eq_ignore_ascii_case("Processor"))
        .collect();
    let mut out = words.join(" ");
    // AMD's names end with the core count: "AMD Ryzen 7 5800X 8-Core".
    if let Some(i) = out.rfind(' ')
        && out[i + 1..].ends_with("-Core")
    {
        out.truncate(i);
    }
    out
}

impl CpuFacts {
    /// The name the processor gives itself (CPUID), else Windows' copy of it.
    pub fn brand(&self) -> Option<String> {
        Some(self.ident.brand.clone())
            .filter(|b| !b.is_empty())
            .or_else(|| self.reg_name.clone())
    }

    /// Whether Windows runs on Hyper-V (as its root partition: Hyper-V, VBS, WSL 2 on).
    pub fn hyperv_root(&self) -> bool {
        self.ident.hypervisor.as_ref().is_some_and(|h| h.root)
    }

    /// In a virtual machine (a hypervisor, and Windows isn't its root).
    pub fn in_vm(&self) -> bool {
        self.ident.hypervisor.as_ref().is_some_and(|h| !h.root)
    }

    /// The reference (bus) clock, MHz, and where it came from.
    pub fn bus(&self) -> (f64, &'static str) {
        if let Some(b) = self.ident.bus_mhz {
            (b as f64, "from the processor (CPUID)")
        } else if let Some(b) = self.sockets.iter().find_map(|s| s.external_clock) {
            (b as f64, "as the firmware states it (SMBIOS)")
        } else {
            (100.0, "assumed: the usual reference clock")
        }
    }

    /// Core types by index in the topology's cores: from the efficiency class (Windows 10 on),
    /// else from CPUID's leaf 0x1A.
    fn core_types(&self) -> Vec<Option<CoreType>> {
        let Some(t) = &self.topo else {
            return Vec::new();
        };
        let classes = t.classes();
        t.cores
            .iter()
            .map(|c| {
                if classes.len() > 1 {
                    Some(if c.efficiency == classes[0] {
                        CoreType::Performance
                    } else {
                        CoreType::Efficient
                    })
                } else {
                    c.threads.iter().find_map(|lp| {
                        self.threads
                            .iter()
                            .find(|(l, _)| l == lp)
                            .and_then(|(_, th)| th.core_type)
                    })
                }
            })
            .collect()
    }

    fn clock_of(&self, lps: &[Lp]) -> Option<f64> {
        let v: Vec<f64> = lps
            .iter()
            .filter_map(|lp| self.clocks.iter().find(|(l, _)| l == lp).map(|c| c.1))
            .collect();
        (!v.is_empty()).then(|| v.iter().cloned().fold(0.0, f64::max))
    }

    fn base_mhz(&self) -> Option<(f64, &'static str)> {
        if let Some(b) = self.ident.base_mhz {
            Some((b as f64, "from the processor (CPUID)"))
        } else if let Some(m) = self.reg_mhz {
            Some((m as f64, "as Windows measured it at start"))
        } else {
            self.nominal_mhz.map(|n| (n, "from Windows' performance counters"))
        }
    }

    /// The x86-64 level (v1 to v4) the instruction sets reach.
    pub fn x86_64_level(&self) -> Option<u8> {
        let has = |names: &[&str]| names.iter().all(|n| self.ident.has(n));
        if !has(&["x86-64", "CMOV", "CMPXCHG8B", "FPU", "FXSR", "MMX", "SSE", "SSE2"]) {
            return None;
        }
        let v2 = [
            "CMPXCHG16B",
            "LAHF/SAHF",
            "POPCNT",
            "SSE3",
            "SSE4.1",
            "SSE4.2",
            "SSSE3",
        ];
        let v3 = [
            "AVX", "AVX2", "BMI1", "BMI2", "F16C", "FMA3", "LZCNT", "MOVBE", "OSXSAVE",
        ];
        let v4 = [
            "AVX-512F",
            "AVX-512BW",
            "AVX-512CD",
            "AVX-512DQ",
            "AVX-512VL",
        ];
        Some(if !has(&v2) {
            1
        } else if !has(&v3) {
            2
        } else if !has(&v4) {
            3
        } else {
            4
        })
    }
}

fn hex(v: u32) -> String {
    format!("{v} (0x{v:X})")
}

fn lp_name(lp: Lp, groups: bool) -> String {
    if groups {
        format!("{}:{}", lp.group, lp.number)
    } else {
        lp.number.to_string()
    }
}
