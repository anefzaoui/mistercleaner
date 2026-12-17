//! The processor's own description of itself (the CPUID instruction): maker, name, family, model
//! and stepping, every feature bit by name, its clocks, a hypervisor under Windows. Read through
//! [`Cpuid`], so fixtures stand in for a processor in tests. Leaves and bits are as Intel's and
//! AMD's public manuals give them.

/// Answers CPUID for a leaf and sub-leaf: `[eax, ebx, ecx, edx]`.
pub trait Cpuid {
    fn cpuid(&self, leaf: u32, sub: u32) -> [u32; 4];
}
