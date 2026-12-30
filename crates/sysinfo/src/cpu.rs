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
    /// REG_QWORD.
    Qword(u64),
    /// REG_MULTI_SZ: its strings.
    Multi(Vec<String>),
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
    /// Windows' counters gave samples, but every clock in them was 0 (some virtual machines):
    /// no clock to show (#369).
    pub clocks_all_zero: bool,
    /// Each logical processor's load, %, and all of them together: from the live samples.
    pub loads: Vec<(Lp, f64)>,
    pub load: Option<f64>,
    /// The firmware's memory modules (its table is read here, for the sockets, once).
    pub modules: Vec<smbios::Module>,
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
/// Each logical processor's clock from the counters' samples, and the nominal clock. A clock of
/// 0 is no clock (some virtual machines report it): it is left out, so no page shows "0 MHz"
/// (#369).
fn clocks_from(samples: &[ClockSample]) -> (Vec<(Lp, f64)>, Option<f64>) {
    let mut clocks = Vec::new();
    let mut nominal = None;
    for s in samples {
        if let Some(lp) = instance_lp(&s.instance) {
            let mhz = s.nominal_mhz * s.percent / 100.0;
            if s.nominal_mhz > 0.0 && mhz > 0.0 {
                clocks.push((lp, mhz));
                nominal.get_or_insert(s.nominal_mhz);
            }
        }
    }
    clocks.sort_by_key(|c| c.0);
    (clocks, nominal)
}

impl CpuFacts {
    /// Takes a live sample's clocks and loads (those it has).
    pub fn apply_live(&mut self, live: &crate::live::Live) {
        if !live.clocks.is_empty() {
            let (clocks, nominal) = clocks_from(&live.clocks);
            if !clocks.is_empty() {
                self.clocks = clocks;
                self.nominal_mhz = nominal.or(self.nominal_mhz);
                self.clocks_all_zero = false;
            } else if self.clocks.is_empty() {
                self.clocks_all_zero = true;
            }
        }
        let mut loads: Vec<(Lp, f64)> = live
            .loads
            .iter()
            .filter_map(|(i, v)| Some((instance_lp(i)?, *v)))
            .collect();
        loads.sort_by_key(|l| l.0);
        self.loads = loads;
        self.load = live.load;
    }

    /// The average load of logical processors `lps`, %.
    fn load_of(&self, lps: &[Lp]) -> Option<f64> {
        let v: Vec<f64> = lps
            .iter()
            .filter_map(|lp| self.loads.iter().find(|(l, _)| l == lp).map(|c| c.1))
            .collect();
        (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
    }
}

pub fn read(sys: &impl CpuSystem, cpuid: &(impl Cpuid + Sync)) -> CpuFacts {
    let build = sys.build();
    let ident = Ident::read(cpuid);
    let ptr = std::mem::size_of::<usize>();
    let topo = sys.processor_info().and_then(|b| topology::parse(&b, ptr));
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
    let mut clocks_all_zero = false;
    if let Some((samples, boost)) = sys.clocks() {
        clocks_boost = boost;
        (clocks, nominal) = clocks_from(&samples);
        clocks_all_zero = clocks.is_empty() && !samples.is_empty();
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
    let modules = table.as_ref().map(smbios::modules).unwrap_or_default();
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
        clocks_all_zero,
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
        modules,
        loads: Vec::new(),
        load: None,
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
            self.nominal_mhz
                .map(|n| (n, "from Windows' performance counters"))
        }
    }

    /// The x86-64 level (v1 to v4) the instruction sets reach.
    pub fn x86_64_level(&self) -> Option<u8> {
        let has = |names: &[&str]| names.iter().all(|n| self.ident.has(n));
        if !has(&[
            "x86-64",
            "CMOV",
            "CMPXCHG8B",
            "FPU",
            "FXSR",
            "MMX",
            "SSE",
            "SSE2",
        ]) {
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

/// The CPU page.
pub fn page(f: &CpuFacts) -> Page {
    let id = &f.ident;
    let topo = f.topo.as_ref();
    let win7 = f.build < 9200;
    let win10 = f.build >= 10240;
    let mut sections = Vec::new();

    // ---- Overview ----
    let mut s = Section::new("Overview");
    let brand = f.brand();
    let cores = topo.map(|t| t.cores.len());
    let threads = topo.map(|t| t.threads());
    let types = f.core_types();
    let p_cores = types
        .iter()
        .filter(|t| **t == Some(CoreType::Performance))
        .count();
    let e_cores = types
        .iter()
        .filter(|t| **t == Some(CoreType::Efficient))
        .count();
    let smt_on = topo.is_some_and(|t| t.cores.iter().any(|c| c.smt));
    let mut glance = Vec::new();
    if let Some(c) = cores {
        glance.push(Chip::plain(fmt::count(c, "core", "cores")));
    }
    if let Some(t) = threads {
        glance.push(Chip::plain(fmt::count(t, "thread", "threads")));
    }
    if p_cores > 0 && e_cores > 0 {
        glance.push(
            Chip::plain(format!("{p_cores}P + {e_cores}E"))
                .hint("Performance cores for heavy work, efficient cores for background work."),
        );
    }
    if let Some((b, _)) = f.base_mhz() {
        glance.push(Chip::plain(format!("{} base", fmt::mhz(b))));
    }
    if let Some(m) = id.max_mhz {
        glance.push(Chip::plain(format!("{} max", fmt::mhz(m as f64))));
    }
    if let Some(l) = f.x86_64_level() {
        glance.push(Chip::plain(format!("x86-64-v{l}")).hint(
            "The instruction level programs can require: v2 has SSE4.2 and POPCNT, v3 adds AVX2, v4 adds AVX-512.",
        ));
    }
    let virt_name = if id.is_amd() { "AMD-V" } else { "VT-x" };
    let virt_on = f.virt_firmware || f.hyperv_root();
    if id.has("VT-x") || id.has("AMD-V") || f.hyperv_root() {
        glance
            .push(Chip::on_off(virt_name, virt_on).hint(
                "Hardware support for virtual machines; on means the firmware turned it on.",
            ));
    }
    if smt_on {
        glance.push(Chip::on_off(
            if id.is_intel() {
                "Hyper-Threading"
            } else {
                "SMT"
            },
            true,
        ));
    }
    s = s.chips("At a glance", glance);
    match &brand {
        Some(b) => {
            s = s
                .row(Row::new("Name", short_name(b)).icon(icon::PROCESSOR))
                .row(Row::new("Specification", b.clone()).hint(
                    "The full name the processor reports about itself (CPUID's brand string).",
                ));
        }
        None => s = s.row(Row::missing("Name", "the processor doesn't report it")),
    }
    s = s.row(
        Row::new(
            "Maker",
            if id.vendor.is_empty() {
                "unknown".into()
            } else {
                format!("{} ({})", id.maker(), id.vendor)
            },
        )
        .hint("The vendor string the processor reports."),
    );
    if let Some(sock) = f.sockets.first() {
        let v = match (sock.upgrade, &sock.designation) {
            (Some(u), Some(d)) => format!("{u} (labelled \"{d}\" on the board)"),
            (Some(u), None) => u.to_string(),
            (None, Some(d)) => format!("labelled \"{d}\" on the board"),
            (None, None) => String::new(),
        };
        s = s.row(if v.is_empty() {
            Row::missing("Socket", "the firmware doesn't say")
        } else {
            Row::new("Socket", v).hint("The slot on the motherboard the processor sits in.")
        });
    } else {
        s = s.row(Row::missing(
            "Socket",
            "the firmware doesn't say (no SMBIOS record)",
        ));
    }
    if let Some(t) = topo {
        s = s.row(
            Row::new("Packages", t.packages.len().to_string())
                .hint("Physical processors (chips in sockets)."),
        );
    }
    s = s.row(match cores {
        Some(c) => Row::new("Cores", c.to_string()).hint("Independent processing units."),
        None => Row::missing("Cores", "Windows didn't say"),
    });
    s = s.row(match threads {
        Some(t) => Row::new("Threads", t.to_string())
            .hint("Logical processors: what Task Manager shows as CPUs."),
        None => Row::missing("Threads", "Windows didn't say"),
    });
    if p_cores > 0 && e_cores > 0 {
        s = s.row(
            Row::new(
                "Core types",
                format!("{p_cores} performance + {e_cores} efficient"),
            )
            .hint("Hybrid processors mix fast performance cores with small efficient ones."),
        );
    } else if !win10 {
        s = s.row(Row::missing("Core types", "not reported before Windows 10"));
    } else {
        s = s.row(Row::new("Core types", "one kind (not a hybrid processor)"));
    }
    let ht_label = if id.is_intel() {
        "Hyper-Threading"
    } else {
        "SMT"
    };
    let tpc = id.threads_per_core.unwrap_or(1);
    let ht = if smt_on {
        let smt_cores = topo.map_or(0, |t| t.cores.iter().filter(|c| c.smt).count());
        if cores.is_some_and(|c| c != smt_cores) {
            format!("supported, on ({smt_cores} of the cores run 2 threads)")
        } else {
            "supported, on (2 threads per core)".to_string()
        }
    } else if tpc > 1 {
        "supported, off".to_string()
    } else {
        "off or not supported (one thread per core)".to_string()
    };
    s = s.row(Row::new(ht_label, ht).hint(
        "One core runs two threads at once, sharing its units: more work done when programs use many threads.",
    ));
    s = s.row(match f.microcode {
        Some(m) => {
            let mut v = format!("0x{m:X}");
            if let Some(b) = f.microcode_before
                && b != m
            {
                v.push_str(&format!(" (updated by Windows from 0x{b:X})"));
            }
            Row::new("Microcode", v)
                .hint("The processor's own firmware revision; updates fix bugs and security holes.")
        }
        None => Row::missing("Microcode", "Windows didn't record it"),
    });
    s = s
        .row(Row::new("Architecture", {
            let isa = if id.has("x86-64") {
                "x86-64 (64-bit)"
            } else if id.vendor.is_empty() {
                "unknown"
            } else {
                "x86 (32-bit only)"
            };
            format!("{isa}; this copy of Mister Cleaner runs as {}", f.arch)
        }))
        .row(Row::missing("Temperature", NEEDS_DRIVER).hint(
            "The processor's sensors are read through a kernel driver; Mister Cleaner installs none.",
        ));
    sections.push(s);

    // ---- Clocks ----
    let mut s = Section::new("Clocks");
    s = s.row(match f.base_mhz() {
        Some((b, src)) => {
            Row::new("Base clock", fmt::mhz(b)).hint(format!("The guaranteed clock, {src}."))
        }
        None => Row::missing("Base clock", "not reported"),
    });
    s = s.row(match id.max_mhz {
        Some(m) => Row::new("Max boost clock", fmt::mhz(m as f64))
            .hint("The highest clock the processor reports it can reach (CPUID)."),
        None => Row::missing(
            "Max boost clock",
            if id.is_amd() {
                "AMD processors don't report it"
            } else if id.hypervisor.is_some() {
                "not reported (a hypervisor can hide it; see the firmware's max speed)"
            } else {
                "not reported by the processor (see the firmware's max speed)"
            },
        ),
    });
    let all: Vec<f64> = f.clocks.iter().map(|c| c.1).collect();
    if all.is_empty() {
        let why = if f.clocks_all_zero {
            "Not reported by Windows' performance counters"
        } else {
            "Windows' performance counters didn't answer"
        };
        s = s.row(Row::missing("Current clock", why));
    } else {
        let avg = all.iter().sum::<f64>() / all.len() as f64;
        let max = all.iter().cloned().fold(0.0, f64::max);
        let how = if f.clocks_boost {
            "sampled from Windows' performance counters (% Processor Performance x the nominal clock)"
        } else {
            "sampled from Windows' performance counters; this Windows reports no boost, so it stops at the nominal clock"
        };
        s = s
            .row(Row::new("Current clock (average)", fmt::mhz(avg)).hint(how))
            .row(Row::new("Current clock (fastest core)", fmt::mhz(max)).hint(how));
    }
    if let Some(l) = f.load {
        s = s.row(
            Row::new("Load", format!("{l:.0} %"))
                .bar(l as f32 / 100.0)
                .hint("How busy all the processor's threads are together, over the last second."),
        );
    }
    let (bus, bus_src) = f.bus();
    s = s.row(
        Row::new("Bus (reference) clock", fmt::mhz(bus))
            .hint(format!("The clock the multiplier multiplies, {bus_src}.")),
    );
    if let Some(max) = all.iter().cloned().reduce(f64::max) {
        s = s.row(
            Row::new("Multiplier (approx.)", format!("x{:.1}", max / bus))
                .hint("The fastest core's clock divided by the bus clock. The exact multiplier is read through a driver."),
        );
    }
    if let Some(m) = f.reg_mhz {
        s = s.row(
            Row::new("Measured by Windows at start", fmt::mhz(m as f64))
                .hint("The clock Windows measured when it started (registry ~MHz)."),
        );
    }
    if let Some(sock) = f.sockets.first() {
        if let Some(m) = sock.max_speed {
            s = s.row(
                Row::new("Max speed (firmware)", fmt::mhz(m as f64))
                    .hint("As the motherboard's firmware states it; often a placeholder."),
            );
        }
        if let Some(v) = sock.voltage {
            s = s.row(
                Row::new("Voltage (firmware)", format!("{v:.1} V"))
                    .hint("As the firmware states it, not measured."),
            );
        }
    }
    s = s
        .row(Row::missing("Core voltage", NEEDS_DRIVER))
        .row(Row::missing("Package power", NEEDS_DRIVER));
    sections.push(s);

    // ---- Cores ----
    if let Some(t) = topo {
        let groups =
            t.groups.len() > 1 || t.cores.iter().flat_map(|c| &c.threads).any(|l| l.group > 0);
        let hybrid = types.iter().any(Option::is_some);
        let live = !f.loads.is_empty();
        let mut cols = vec![Column::new("Core").right()];
        if hybrid {
            cols.push(Column::new("Type"));
        }
        cols.push(
            Column::new("Clock")
                .right()
                .hint("The core's fastest thread, sampled from Windows' counters."),
        );
        cols.push(
            Column::new("Multiplier (approx.)")
                .right()
                .hint("The clock divided by the bus clock."),
        );
        if live {
            cols.push(
                Column::new("Load")
                    .right()
                    .hint("How busy the core's threads are, on average, over the last second."),
            );
        }
        cols.push(
            Column::new("Threads (APIC id)")
                .hint("Each thread's APIC id: its number in the processor's own numbering."),
        );
        cols.push(Column::new("Windows' CPUs").hint("The numbers Task Manager gives the threads."));
        if hybrid {
            cols.push(
                Column::new("Efficiency class")
                    .right()
                    .hint("Windows' ranking of the core: higher is faster."),
            );
        }
        let mut rows = Vec::new();
        // Each row's numbers, by column, for sorting.
        let mut keys = Vec::new();
        for (i, core) in t.cores.iter().enumerate() {
            let mut r = vec![i.to_string()];
            let mut k = vec![Some(i as f64)];
            if hybrid {
                r.push(
                    match types.get(i).copied().flatten() {
                        Some(CoreType::Performance) => "Performance",
                        Some(CoreType::Efficient) => "Efficient",
                        None => "",
                    }
                    .into(),
                );
            }
            k.resize(r.len(), None);
            match f.clock_of(&core.threads) {
                Some(c) => {
                    k.extend([Some(c), Some(c / bus)]);
                    r.push(fmt::mhz(c));
                    r.push(format!("x{:.1}", c / bus));
                }
                None => {
                    r.push("not reported".into());
                    r.push("not reported".into());
                }
            }
            k.resize(r.len(), None);
            if live {
                let load = f.load_of(&core.threads);
                k.push(load);
                r.push(load.map_or("not read".into(), |l| format!("{l:.0} %")));
            }
            let apics: Vec<String> = core
                .threads
                .iter()
                .map(|lp| {
                    f.threads
                        .iter()
                        .find(|(l, _)| l == lp)
                        .map_or("?".into(), |(_, th)| th.apic.to_string())
                })
                .collect();
            r.push(apics.join(", "));
            r.push(
                core.threads
                    .iter()
                    .map(|&lp| lp_name(lp, groups))
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            if hybrid {
                k.resize(r.len(), None);
                k.push(Some(f64::from(core.efficiency)));
                r.push(core.efficiency.to_string());
            }
            rows.push(r);
            keys.push(k);
        }
        let mut cores = Table::new(cols, rows).source("Windows");
        cores.keys = keys;
        sections.push(Section::new("Cores").table(cores));
    }

    // ---- Caches ----
    if let Some(t) = topo
        && !t.caches.is_empty()
    {
        let mut s = Section::new("Caches");
        let all_threads = t.threads();
        // One line per level and kind: "6 x 48 KB + 4 x 32 KB".
        let mut by_kind: BTreeMap<(u8, u8), BTreeMap<u32, usize>> = BTreeMap::new();
        for c in &t.caches {
            let order = match c.kind {
                CacheKind::Data => 0,
                CacheKind::Instruction => 1,
                CacheKind::Unified => 2,
                CacheKind::Trace => 3,
            };
            *by_kind
                .entry((c.level, order))
                .or_default()
                .entry(c.size)
                .or_default() += 1;
        }
        for ((level, order), sizes) in &by_kind {
            let label = match order {
                0 => format!("L{level} data"),
                1 => format!("L{level} instruction"),
                3 => format!("L{level} trace"),
                _ => format!("L{level}"),
            };
            let mut parts: Vec<(u32, usize)> = sizes.iter().map(|(s, n)| (*s, *n)).collect();
            parts.sort_by_key(|a| std::cmp::Reverse(a.0));
            let total: u64 = parts.iter().map(|(s, n)| *s as u64 * *n as u64).sum();
            let v = parts
                .iter()
                .map(|(s, n)| format!("{n} x {}", fmt::bytes(*s as u64)))
                .collect::<Vec<_>>()
                .join(" + ");
            // One cache alone reads as its size; several add up.
            let v = if parts.len() > 1 || parts[0].1 > 1 {
                format!("{v} ({} in all)", fmt::bytes(total))
            } else {
                fmt::bytes(total)
            };
            let hint = match level {
                1 => "The smallest, fastest memory, inside each core.",
                2 => "A larger, slower cache, per core or per cluster of cores.",
                _ => "The largest cache, usually shared by every core.",
            };
            s = s.row(Row::new(label, v).hint(hint));
        }
        let cols = vec![
            Column::new("Cache"),
            Column::new("Count").right(),
            Column::new("Size").right(),
            Column::new("Associativity")
                .hint("How many places in the cache a piece of memory can go (ways)."),
            Column::new("Line")
                .right()
                .hint("The bytes moved at a time."),
            Column::new("Shared by"),
        ];
        // Alike caches share a line: same level, kind, size, ways, line and number of cores.
        type Key = (u8, u8, u32, u8, u16, usize, bool);
        let mut groups: BTreeMap<Key, Vec<Vec<u32>>> = BTreeMap::new();
        for c in &t.caches {
            let order = match c.kind {
                CacheKind::Data => 0,
                CacheKind::Instruction => 1,
                CacheKind::Unified => 2,
                CacheKind::Trace => 3,
            };
            let cores: std::collections::BTreeSet<u32> = c
                .shared
                .iter()
                .filter_map(|&lp| t.core_of(lp))
                .map(|c| c as u32)
                .collect();
            let all = c.shared.len() == all_threads && all_threads > 1;
            groups
                .entry((c.level, order, c.size, c.ways, c.line, cores.len(), all))
                .or_default()
                .push(cores.into_iter().collect());
        }
        let mut groups: Vec<(Key, Vec<Vec<u32>>)> = groups.into_iter().collect();
        // In each level and kind, the caches of the first cores first.
        groups
            .sort_by_key(|((level, order, ..), cores)| (*level, *order, cores[0].first().copied()));
        let rows = groups
            .iter()
            .map(|((level, order, size, ways, line, k, all), cores)| {
                let kind = match order {
                    0 => " data",
                    1 => " instruction",
                    3 => " trace",
                    _ => "",
                };
                let each = if cores.len() > 1 { " each" } else { "" };
                let shared = if *all {
                    format!("all {all_threads} threads")
                } else if *k == 1 {
                    let union: Vec<u32> = cores.iter().flatten().copied().collect();
                    format!("1 core{each} ({})", fmt::ranges(union))
                } else {
                    let lists: Vec<String> = cores.iter().map(|c| fmt::ranges(c.clone())).collect();
                    format!("{k} cores{each} ({})", lists.join("; "))
                };
                vec![
                    format!("L{level}{kind}"),
                    cores.len().to_string(),
                    fmt::bytes(*size as u64),
                    match ways {
                        0xFF => "fully associative".into(),
                        0 => "".into(),
                        w => format!("{w}-way"),
                    },
                    format!("{line} bytes"),
                    shared,
                ]
            })
            .collect();
        type Group = (Key, Vec<Vec<u32>>);
        let key = |f: &dyn Fn(&Group) -> f64| -> Vec<Option<f64>> {
            groups.iter().map(|g| Some(f(g))).collect()
        };
        s = s.table(
            Table::new(cols, rows)
                .source("Windows")
                .column_keys(
                    0,
                    key(&|((level, order, ..), _)| f64::from(*level) * 10.0 + f64::from(*order)),
                )
                .column_keys(1, key(&|(_, cores)| cores.len() as f64))
                .column_keys(2, key(&|((_, _, size, ..), _)| f64::from(*size)))
                .column_keys(3, key(&|((_, _, _, ways, ..), _)| f64::from(*ways)))
                .column_keys(4, key(&|((_, _, _, _, line, ..), _)| f64::from(*line))),
        );
        sections.push(s);
    }

    // ---- Identification ----
    let mut s = Section::new("Identification");
    if id.max_leaf == 0 {
        s = s.row(Row::missing(
            "CPUID",
            "this processor doesn't answer CPUID (not an x86 processor)",
        ));
    } else {
        s = s
            .row(Row::new("Family", hex(id.base_family)).hint("The processor generation's number, as the maker numbers it (base part)."))
            .row(Row::new("Extended family", hex(id.ext_family)).hint("Added to the family when the family is 15."))
            .row(Row::new("Model", hex(id.base_model)).hint("The design within the family (base part)."))
            .row(Row::new("Extended model", hex(id.ext_model)).hint("The model's upper digit."))
            .row(Row::new("Stepping", hex(id.stepping)).hint("The revision of the chip's design."))
            .row(
                Row::new(
                    "Family and model",
                    format!("family {} (0x{:X}), model {} (0x{:X})", id.family, id.family, id.model, id.model),
                )
                .hint("The full numbers, extended parts included, as tools and the makers' documents use them."),
            )
            .row(Row::new("Signature", format!("0x{:08X}", id.signature)).hint("CPUID leaf 1's EAX: family, model and stepping in one number."));
    }
    if let Some(i) = &f.reg_identifier {
        s = s.row(Row::new("Windows' identifier", i.clone()));
    }
    if let Some(p) = id.phys_bits {
        s = s.row(
            Row::new(
                "Physical address bits",
                format!(
                    "{p} ({} of memory)",
                    fmt::bytes(1u64.checked_shl(p).unwrap_or(0))
                ),
            )
            .hint("How much memory the processor can address."),
        );
    }
    if let Some(v) = id.virt_bits {
        s = s.row(Row::new("Virtual address bits", v.to_string()));
    }
    if let Some(l) = id.clflush_line {
        s = s.row(Row::new("Cache line", format!("{l} bytes")));
    }
    s = s.row(
        Row::new(
            "Highest leaves",
            format!("0x{:X} basic, 0x{:X} extended", id.max_leaf, id.max_ext),
        )
        .hint("The highest CPUID leaves the processor answers."),
    );
    sections.push(s);

    // ---- Virtualization ----
    let mut s = Section::new("Virtualization");
    let hw = if id.is_amd() {
        "AMD-V (SVM)"
    } else {
        "VT-x (VMX)"
    };
    let supported = id.has("VT-x") || id.has("AMD-V");
    s = s.row(if f.hyperv_root() {
        Row::new(
            "Hardware virtualization",
            format!("{hw}: enabled, in use by Hyper-V"),
        )
        .hint("Windows itself runs on Microsoft's hypervisor (Hyper-V, virtualization-based security or WSL 2), which keeps the processor's virtualization for itself.")
    } else if f.in_vm() {
        Row::new(
            "Hardware virtualization",
            if supported {
                format!("{hw}: passed on to this virtual machine")
            } else {
                "not passed on to this virtual machine".to_string()
            },
        )
    } else if !supported {
        Row::new("Hardware virtualization", "not supported by this processor")
    } else if win7 {
        Row::new(
            "Hardware virtualization",
            format!("{hw}: supported; on or off in the firmware is unknown on Windows 7"),
        )
    } else if f.virt_firmware {
        Row::new("Hardware virtualization", format!("{hw}: supported, on in the firmware"))
    } else {
        Row::new(
            "Hardware virtualization",
            format!("{hw}: supported, off in the firmware (turn it on in the BIOS/UEFI setup)"),
        )
    });
    s = s.row(if win7 {
        Row::missing("SLAT", "unknown on Windows 7")
    } else if f.slat {
        Row::new("SLAT", "yes")
    } else if f.hyperv_root() {
        Row::missing("SLAT", "not reported while Hyper-V runs")
    } else {
        Row::new("SLAT", "no")
    }
    .hint("Second-level address translation (Intel EPT, AMD NPT): Hyper-V and fast virtual machines need it."));
    s = s.row(match &id.hypervisor {
        Some(h) => Row::new(
            "Hypervisor",
            format!(
                "{} ({})",
                match h.vendor.as_str() {
                    "Microsoft Hv" => "Microsoft Hyper-V",
                    "VMwareVMware" => "VMware",
                    "KVMKVMKVM" => "KVM",
                    "VBoxVBoxVBox" => "VirtualBox",
                    "XenVMMXenVMM" => "Xen",
                    "prl hyperv" => "Parallels",
                    "TCGTCGTCGTCG" => "QEMU",
                    v => v,
                },
                if h.root {
                    "Windows runs on it as its root"
                } else {
                    "Windows runs in a virtual machine"
                }
            ),
        )
        .hint("Software that runs operating systems on the processor's virtualization."),
        None => Row::new("Hypervisor", "none: Windows runs directly on the hardware"),
    });
    if win10 {
        let ci = f.code_integrity.unwrap_or(0);
        let running = ci & CI_HVCI_IUM_ENABLED != 0 || ci & CI_HVCI_KMCI_ENABLED != 0;
        let vbs = if running {
            "running".to_string()
        } else {
            match f.vbs_setting {
                Some(1) => "turned on in the settings, not running".into(),
                Some(0) => "off".into(),
                _ => "off (not set)".into(),
            }
        };
        s = s
            .row(Row::new("Virtualization-based security", vbs).hint(
                "Windows keeps its most sensitive parts in a separate, isolated memory area run by the hypervisor.",
            ))
            .row(
                Row::new(
                    "Memory integrity",
                    if ci & CI_HVCI_KMCI_ENABLED != 0 { "on" } else { "off" },
                )
                .hint("Core isolation's memory integrity (HVCI): drivers are checked by the hypervisor before they run."),
            );
    } else {
        s = s.row(Row::missing(
            "Virtualization-based security",
            "not part of Windows before Windows 10",
        ));
    }
    s = s.row(
        Row::new(
            "No-execute (DEP)",
            if f.nx_enabled {
                "on in Windows"
            } else if id.has("NX") {
                "supported, off in Windows"
            } else {
                "not supported"
            },
        )
        .hint("Data memory can't be run as code: blocks a common kind of attack."),
    );
    sections.push(s);

    // ---- Features: one section per group, what it has and what it hasn't ----
    for (group, title, hint) in [
        (
            Group::Instructions,
            "Instruction sets",
            "Groups of instructions programs can use. Some programs and games need a given set.",
        ),
        (
            Group::Security,
            "Security features",
            "Features that protect memory and code from attacks.",
        ),
        (
            Group::Platform,
            "Platform features",
            "Clocks, power, memory paging and the processor's other abilities.",
        ),
        (
            Group::Virtualization,
            "Virtualization features",
            "Hardware support for running virtual machines.",
        ),
    ] {
        let (has, hasnt) = id.split(group);
        let mut s = Section::new(title);
        let chip = |fl: &crate::cpuid::Flag, on: bool| {
            let mut c = if on {
                Chip::plain(fl.name)
            } else {
                Chip::on_off(fl.name, false)
            };
            if !fl.hint.is_empty() {
                c = c.hint(fl.hint);
            }
            c
        };
        let mut yes: Vec<Chip> = has.iter().map(|fl| chip(fl, true)).collect();
        let mut no: Vec<Chip> = hasnt.iter().map(|fl| chip(fl, false)).collect();
        if group == Group::Virtualization && f.hyperv_root() {
            // Hyper-V hides VMX/SVM from Windows: the feature is there, in use.
            let name = if id.is_amd() { "AMD-V" } else { "VT-x" };
            no.retain(|c| c.text != name);
            yes.push(Chip::plain(name).hint("Hidden from Windows while Hyper-V uses it."));
        }
        if yes.is_empty() {
            s = s.row(Row::missing("Supported", "none reported"));
        } else {
            s = s.chips("Supported", yes).chips_hint(hint);
        }
        if !no.is_empty() {
            s = s
                .chips("Not supported", no)
                .chips_hint("Features this processor doesn't report (or Windows hides).");
        }
        sections.push(s);
    }
    if let Some(l) = f.x86_64_level() {
        let last = sections.len() - 4;
        let s = std::mem::take(&mut sections[last]);
        sections[last] = s.row(
            Row::new("x86-64 level", format!("v{l}"))
                .hint("The level programs can require: v2 has SSE4.2 and POPCNT, v3 adds AVX2, v4 adds AVX-512."),
        )
        .row(
            Row::new(
                "Windows 11 24H2's instruction needs",
                fmt::yes(id.has("POPCNT") && id.has("SSE4.2")).to_string(),
            )
            .hint("Windows 11 24H2 and later need POPCNT and SSE4.2."),
        );
    }

    // ---- Topology ----
    if let Some(t) = topo {
        let mut s = Section::new("Topology");
        let active: usize = t.groups.iter().map(|g| g.active as usize).sum();
        let max: usize = t.groups.iter().map(|g| g.max as usize).sum();
        s = s
            .row(
                Row::new(
                    "Processor groups",
                    format!(
                        "{} ({} of {} logical processors active)",
                        t.groups.len(),
                        active,
                        max
                    ),
                )
                .hint("Windows puts at most 64 logical processors in a group; PCs with more have several."),
            )
            .row(
                Row::new(
                    "NUMA nodes",
                    format!(
                        "{} ({})",
                        t.numa.len(),
                        t.numa
                            .iter()
                            .map(|n| format!(
                                "node {}: {}",
                                n.node,
                                fmt::count(n.lps.len(), "processor", "processors")
                            ))
                            .collect::<Vec<_>>()
                            .join("; ")
                    ),
                )
                .hint("Parts of the processor with their own memory nearby; most PCs have one."),
            )
            .row(match t.dies {
                Some(d) => Row::new("Dies", d.to_string()).hint("Separate pieces of silicon in the package."),
                None if win10 => Row::new("Dies", "not reported"),
                None => Row::missing("Dies", "not reported before Windows 10"),
            });
        if let Some(m) = t.modules {
            s = s.row(
                Row::new("Modules", m.to_string())
                    .hint("Clusters of cores that share a cache (Windows 11)."),
            );
        }
        sections.push(s);
    }

    // ---- The firmware's record ----
    if !f.sockets.is_empty() {
        for (n, sock) in f.sockets.iter().enumerate() {
            let title = if f.sockets.len() > 1 {
                format!("Firmware record, socket {}", n + 1)
            } else {
                "Firmware record".to_string()
            };
            let mut s = Section::new(title);
            let opt = |s: Section, label: &str, v: Option<String>| match v {
                Some(v) => s.row(Row::new(label, v)),
                None => s,
            };
            s = opt(s, "Socket label", sock.designation.clone());
            s = opt(s, "Socket type", sock.upgrade.map(String::from));
            s = opt(s, "Maker", sock.maker.clone());
            s = opt(s, "Version", sock.version.clone());
            s = s.row(Row::new("Populated", fmt::yes(sock.populated).to_string()));
            s = opt(s, "Status", sock.status.map(String::from));
            s = opt(
                s,
                "External clock",
                sock.external_clock.map(|c| format!("{c} MHz")),
            );
            s = opt(
                s,
                "Current speed",
                sock.current_speed.map(|c| format!("{c} MHz")),
            );
            s = opt(s, "Cores", sock.cores.map(|c| c.to_string()));
            s = opt(
                s,
                "Cores enabled",
                sock.cores_enabled.map(|c| c.to_string()),
            );
            s = opt(s, "Threads", sock.threads.map(|c| c.to_string()));
            s = opt(
                s,
                "Threads enabled",
                sock.threads_enabled.map(|c| c.to_string()),
            );
            if let Some(v) = &sock.serial {
                s = s.row(Row::new("Serial number", v.clone()).private());
            }
            if let Some(v) = &sock.asset_tag {
                s = s.row(Row::new("Asset tag", v.clone()).private());
            }
            s = opt(s, "Part number", sock.part_number.clone());
            if !sock.characteristics.is_empty() {
                s = s.chips(
                    "Characteristics",
                    sock.characteristics
                        .iter()
                        .map(|c| Chip::plain(*c))
                        .collect(),
                );
            }
            if let Some(v) = &f.smbios_version {
                s = s.row(
                    Row::new("SMBIOS version", v.clone())
                        .hint("The version of the standard the firmware describes the PC with."),
                );
            }
            sections.push(s);
        }
    }

    Page {
        id: "cpu".into(),
        title: "CPU".into(),
        note: None,
        sections,
    }
}

/// The CPU's lines on the Summary page.
pub fn summary(f: &CpuFacts) -> Vec<Row> {
    let mut rows = Vec::new();
    let name = f.brand().map(|b| short_name(&b));
    rows.push(match name {
        Some(n) => Row::new("Processor", n).icon(icon::PROCESSOR),
        None => Row::missing("Processor", "not reported"),
    });
    if let Some(t) = &f.topo {
        let types = f.core_types();
        let p = types
            .iter()
            .filter(|t| **t == Some(CoreType::Performance))
            .count();
        let e = types
            .iter()
            .filter(|t| **t == Some(CoreType::Efficient))
            .count();
        let mut v = format!(
            "{}, {}",
            fmt::count(t.cores.len(), "core", "cores"),
            fmt::count(t.threads(), "thread", "threads")
        );
        if p > 0 && e > 0 {
            v = format!(
                "{} ({p}P + {e}E), {}",
                fmt::count(t.cores.len(), "core", "cores"),
                fmt::count(t.threads(), "thread", "threads")
            );
        }
        rows.push(Row::new("Cores", v));
    }
    let mut clock = Vec::new();
    if let Some((b, _)) = f.base_mhz() {
        clock.push(format!("{} base", fmt::mhz(b)));
    }
    if let Some(m) = f.ident.max_mhz {
        clock.push(format!("{} max", fmt::mhz(m as f64)));
    }
    let now: Vec<f64> = f.clocks.iter().map(|c| c.1).collect();
    if !now.is_empty() && !f.loads.is_empty() {
        // Live: the clock now, then the processor's own figures.
        let avg = now.iter().sum::<f64>() / now.len() as f64;
        let max = now.iter().cloned().fold(0.0, f64::max);
        clock.insert(
            0,
            format!("{} average, {} fastest core", fmt::mhz(avg), fmt::mhz(max)),
        );
    }
    if !clock.is_empty() {
        rows.push(Row::new("Clock", clock.join(", ")));
    } else if f.clocks_all_zero {
        rows.push(Row::missing(
            "Clock",
            "Not reported by Windows' performance counters",
        ));
    }
    if let Some(l) = f.load {
        rows.push(Row::new("Load", format!("{l:.0} %")).bar(l as f32 / 100.0));
    }
    if let Some(t) = &f.topo {
        let l3: u64 = t
            .caches
            .iter()
            .filter(|c| c.level == 3)
            .map(|c| c.size as u64)
            .sum();
        let l2: u64 = t
            .caches
            .iter()
            .filter(|c| c.level == 2)
            .map(|c| c.size as u64)
            .sum();
        if l2 + l3 > 0 {
            let mut v = Vec::new();
            if l2 > 0 {
                v.push(format!("L2 {}", fmt::bytes(l2)));
            }
            if l3 > 0 {
                v.push(format!("L3 {}", fmt::bytes(l3)));
            }
            rows.push(Row::new("Cache", v.join(", ")));
        }
    }
    rows.push(Row::missing("Temperature", NEEDS_DRIVER));
    rows
}
