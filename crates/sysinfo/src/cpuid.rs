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
