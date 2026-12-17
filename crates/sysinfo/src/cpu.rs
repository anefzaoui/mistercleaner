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
