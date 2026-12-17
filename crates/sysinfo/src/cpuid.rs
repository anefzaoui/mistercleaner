//! The processor's own description of itself (the CPUID instruction): maker, name, family, model
//! and stepping, every feature bit by name, its clocks, a hypervisor under Windows. Read through
//! [`Cpuid`], so fixtures stand in for a processor in tests. Leaves and bits are as Intel's and
//! AMD's public manuals give them.

/// Answers CPUID for a leaf and sub-leaf: `[eax, ebx, ecx, edx]`.
pub trait Cpuid {
    fn cpuid(&self, leaf: u32, sub: u32) -> [u32; 4];
}

/// The processor this code runs on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Native;

impl Cpuid for Native {
    fn cpuid(&self, leaf: u32, sub: u32) -> [u32; 4] {
        #[cfg(target_arch = "x86_64")]
        {
            let r = std::arch::x86_64::__cpuid_count(leaf, sub);
            [r.eax, r.ebx, r.ecx, r.edx]
        }
        #[cfg(target_arch = "x86")]
        {
            let r = std::arch::x86::__cpuid_count(leaf, sub);
            [r.eax, r.ebx, r.ecx, r.edx]
        }
        // Windows on ARM has no CPUID: every leaf reads as empty, and the page says so.
        #[cfg(not(any(target_arch = "x86_64", target_arch = "x86")))]
        {
            let _ = (leaf, sub);
            [0; 4]
        }
    }
}

/// Recorded leaves (tests, or a report from another PC): a leaf not recorded reads as zeros.
#[derive(Clone, Debug, Default)]
pub struct Leaves(pub Vec<((u32, u32), [u32; 4])>);

impl Cpuid for Leaves {
    fn cpuid(&self, leaf: u32, sub: u32) -> [u32; 4] {
        self.0
            .iter()
            .find(|(k, _)| *k == (leaf, sub))
            .map_or([0; 4], |(_, v)| *v)
    }
}

/// Which register of which leaf a feature bit is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reg {
    /// Leaf 1, ECX and EDX.
    L1C,
    L1D,
    /// Leaf 6 (power management), EAX.
    L6A,
    /// Leaf 7 sub-leaf 0, EBX, ECX, EDX; sub-leaf 1, EAX and EDX.
    L7B,
    L7C,
    L7D,
    L71A,
    L71D,
    /// Leaf 0xD sub-leaf 1 (XSAVE), EAX.
    LD1A,
    /// Leaf 0x80000001, ECX and EDX.
    E1C,
    E1D,
    /// Leaf 0x80000007 (advanced power management), EDX.
    E7D,
    /// Leaf 0x80000008, EBX (AMD's extra features).
    E8B,
    /// Leaf 0x8000001F (AMD's memory encryption), EAX.
    E1FA,
}

/// What a feature is about, to group the chips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// Instructions programs can use (SSE, AVX, AES...).
    Instructions,
    /// Running other systems (VT-x, AMD-V).
    Virtualization,
    /// Protection against attacks and of memory.
    Security,
    /// Clocks, power and the rest of the platform.
    Platform,
}

/// A named feature bit.
#[derive(Clone, Copy, Debug)]
pub struct Flag {
    pub name: &'static str,
    pub reg: Reg,
    pub bit: u8,
    pub group: Group,
    /// What it means, in plain words; empty when the name is all there is to say.
    pub hint: &'static str,
}

const fn f(name: &'static str, reg: Reg, bit: u8, group: Group, hint: &'static str) -> Flag {
    Flag {
        name,
        reg,
        bit,
        group,
        hint,
    }
}

use Group::{Instructions as I, Platform as P, Security as S, Virtualization as V};
use Reg::*;
