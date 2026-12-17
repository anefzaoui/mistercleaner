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

/// Every feature bit the page names, in the order the page lists them.
pub const FLAGS: &[Flag] = &[
    // Instructions.
    f("MMX", L1D, 23, I, "The first instructions for working on several numbers at once (1997)."),
    f("SSE", L1D, 25, I, "Streaming SIMD Extensions: math on several numbers at once."),
    f("SSE2", L1D, 26, I, "Needed by Windows 8 and later."),
    f("SSE3", L1C, 0, I, ""),
    f("SSSE3", L1C, 9, I, "Supplemental SSE3."),
    f("SSE4.1", L1C, 19, I, ""),
    f("SSE4.2", L1C, 20, I, "Adds fast text compare and CRC32 checksums."),
    f("SSE4a", E1C, 6, I, "AMD's own SSE4 additions."),
    f("x86-64", E1D, 29, I, "Runs 64-bit Windows and programs (Intel 64, AMD64)."),
    f("NX", E1D, 20, S, "No-execute: data memory can't be run as code. Windows needs it (DEP)."),
    f("AVX", L1C, 28, I, "Advanced Vector Extensions: math on 256 bits at once."),
    f("AVX2", L7B, 5, I, "Integer math in AVX's 256-bit registers. Many newer programs and games need it."),
    f("AVX-512F", L7B, 16, I, "AVX-512's base: math on 512 bits at once."),
    f("AVX-512DQ", L7B, 17, I, ""),
    f("AVX-512IFMA", L7B, 21, I, ""),
    f("AVX-512PF", L7B, 26, I, ""),
    f("AVX-512ER", L7B, 27, I, ""),
    f("AVX-512CD", L7B, 28, I, ""),
    f("AVX-512BW", L7B, 30, I, ""),
    f("AVX-512VL", L7B, 31, I, ""),
    f("AVX-512VBMI", L7C, 1, I, ""),
    f("AVX-512VBMI2", L7C, 6, I, ""),
    f("AVX-512VNNI", L7C, 11, I, ""),
    f("AVX-512BITALG", L7C, 12, I, ""),
    f("AVX-512VPOPCNTDQ", L7C, 14, I, ""),
    f("AVX-512_4VNNIW", L7D, 2, I, ""),
    f("AVX-512_4FMAPS", L7D, 3, I, ""),
    f("AVX-512VP2INTERSECT", L7D, 8, I, ""),
    f("AVX-512FP16", L7D, 23, I, ""),
    f("AVX-512BF16", L71A, 5, I, ""),
    f("AVX-VNNI", L71A, 4, I, "Fast math for AI models, without AVX-512."),
    f("AVX-IFMA", L71A, 23, I, ""),
    f("AVX-VNNI-INT8", L71D, 4, I, ""),
    f("AVX-NE-CONVERT", L71D, 5, I, ""),
    f("AVX10", L71D, 19, I, "The successor of AVX-512."),
    f("FMA3", L1C, 12, I, "Multiply and add in one step."),
    f("FMA4", E1C, 16, I, "AMD's older multiply-and-add."),
    f("F16C", L1C, 29, I, "Converts half-precision numbers."),
    f("AES", L1C, 25, I, "Encryption in hardware (AES-NI): faster BitLocker, VPNs and HTTPS."),
    f("VAES", L7C, 9, I, "AES on several blocks at once."),
    f("PCLMULQDQ", L1C, 1, I, "Carry-less multiply, used by encryption."),
    f("VPCLMULQDQ", L7C, 10, I, ""),
    f("SHA", L7B, 29, I, "SHA-1 and SHA-256 hashes in hardware."),
    f("GFNI", L7C, 8, I, ""),
    f("AMX-BF16", L7D, 22, I, "Advanced Matrix Extensions, for AI."),
    f("AMX-TILE", L7D, 24, I, ""),
    f("AMX-INT8", L7D, 25, I, ""),
    f("AMX-FP16", L71A, 21, I, ""),
    f("BMI1", L7B, 3, I, "Bit manipulation instructions."),
    f("BMI2", L7B, 8, I, ""),
    f("ADX", L7B, 19, I, "Fast big-number math (cryptography)."),
    f("POPCNT", L1C, 23, I, "Counts set bits. Windows 11 24H2 needs it."),
    f("LZCNT", E1C, 5, I, "Counts leading zero bits (ABM)."),
    f("MOVBE", L1C, 22, I, ""),
    f("CMPXCHG16B", L1C, 13, I, "Needed by 64-bit Windows 8.1 and later."),
    f("CMPXCHG8B", L1D, 8, I, ""),
    f("CMOV", L1D, 15, I, ""),
    f("LAHF/SAHF", E1C, 0, I, "Needed by 64-bit Windows 8.1 and later."),
    f("PREFETCHW", E1C, 8, I, "Needed by 64-bit Windows 8.1 and later."),
    f("RDRAND", L1C, 30, I, "Random numbers from the processor."),
    f("RDSEED", L7B, 18, I, ""),
    f("RDTSCP", E1D, 27, I, ""),
    f("RDPID", L7C, 22, I, ""),
    f("FXSR", L1D, 24, I, ""),
    f("XSAVE", L1C, 26, I, "Saves the processor's extended state; AVX needs it."),
    f("OSXSAVE", L1C, 27, I, "Windows turned XSAVE on."),
    f("XSAVEOPT", LD1A, 0, I, ""),
    f("XSAVEC", LD1A, 1, I, ""),
    f("XSAVES", LD1A, 3, I, ""),
    f("FSGSBASE", L7B, 0, I, ""),
    f("CLFLUSH", L1D, 19, I, ""),
    f("CLFLUSHOPT", L7B, 23, I, ""),
    f("CLWB", L7B, 24, I, ""),
    f("SERIALIZE", L7D, 14, I, ""),
    f("MOVDIRI", L7C, 27, I, ""),
    f("MOVDIR64B", L7C, 28, I, ""),
    f("WAITPKG", L7C, 5, I, ""),
    f("MONITOR", L1C, 3, I, ""),
    f("XOP", E1C, 11, I, "AMD's eXtended Operations (Bulldozer family)."),
    f("TBM", E1C, 21, I, ""),
    f("3DNow!", E1D, 31, I, "AMD's old 3D math instructions."),
    f("3DNow! Ext", E1D, 30, I, ""),
    f("MMX Ext", E1D, 22, I, ""),
    f("ERMS", L7B, 9, I, "Fast memory copy (enhanced REP MOVSB)."),
    f("FSRM", L7D, 4, I, ""),
    f("HLE", L7B, 4, I, "Transactional memory (TSX), often turned off by updates."),
    f("RTM", L7B, 11, I, "Transactional memory (TSX), often turned off by updates."),
    // Virtualization.
    f("VT-x", L1C, 5, V, "Intel's hardware support for virtual machines (VMX)."),
    f("AMD-V", E1C, 2, V, "AMD's hardware support for virtual machines (SVM)."),
    // Security.
    f("SMEP", L7B, 7, S, "Stops the kernel from running user code."),
    f("SMAP", L7B, 20, S, "Stops the kernel from reading user memory by mistake."),
    f("UMIP", L7C, 2, S, ""),
    f("PKU", L7C, 3, S, "Memory protection keys."),
    f("CET-SS", L7C, 7, S, "Shadow stack: protects return addresses (Hardware-enforced Stack Protection)."),
    f("CET-IBT", L7D, 20, S, "Indirect branch tracking."),
    f("SGX", L7B, 2, S, "Software Guard Extensions: sealed memory enclaves."),
    f("SMX", L1C, 6, S, "Safer Mode Extensions (Intel TXT)."),
    f("TME", L7C, 13, S, "Total Memory Encryption."),
    f("SME", E1FA, 0, S, "AMD's Secure Memory Encryption."),
    f("SEV", E1FA, 1, S, "AMD's Secure Encrypted Virtualization."),
    f("SEV-ES", E1FA, 3, S, ""),
    f("SEV-SNP", E1FA, 4, S, ""),
    f("IBRS/IBPB", L7D, 26, S, "Protection against Spectre (branch speculation)."),
    f("STIBP", L7D, 27, S, ""),
    f("SSBD", L7D, 31, S, "Protection against Speculative Store Bypass."),
    f("MD_CLEAR", L7D, 10, S, "Protection against MDS attacks."),
    f("PCONFIG", L7D, 18, S, ""),
    // Platform.
    f("FPU", L1D, 0, P, "Floating-point unit."),
    f("TSC", L1D, 4, P, "Time stamp counter."),
    f("Invariant TSC", E7D, 8, P, "The time stamp counter keeps a steady rate whatever the clock."),
    f("HTT", L1D, 28, P, "More than one logical processor per package."),
    f("EIST", L1C, 7, P, "Enhanced SpeedStep: the clock changes with the load."),
    f("Turbo Boost", L6A, 1, P, "Runs above the base clock when there is room (Intel Turbo Boost; AMD's Precision Boost doesn't report here)."),
    f("HWP", L6A, 7, P, "Speed Shift: the processor picks its own clock."),
    f("Thermal sensor", L6A, 0, P, "A digital temperature sensor per core (read only by a driver)."),
    f("APIC", L1D, 9, P, ""),
    f("x2APIC", L1C, 21, P, ""),
    f("ACPI", L1D, 22, P, "Thermal monitor and clock control."),
    f("TM", L1D, 29, P, "Thermal monitor."),
    f("TM2", L1C, 8, P, ""),
    f("PAE", L1D, 6, P, "Physical Address Extension. Needed by Windows 8 and later."),
    f("PSE", L1D, 3, P, ""),
    f("PAT", L1D, 16, P, ""),
    f("MTRR", L1D, 12, P, ""),
    f("MCA", L1D, 14, P, "Machine check architecture: reports hardware errors."),
    f("MCE", L1D, 7, P, ""),
    f("PCID", L1C, 17, P, "Makes Meltdown's fix cheaper."),
    f("INVPCID", L7B, 10, P, ""),
    f("1 GB pages", E1D, 26, P, ""),
    f("LA57", L7C, 16, P, "Five-level paging (more than 256 TB of address space)."),
    f("Intel PT", L7B, 25, P, "Processor trace, for debuggers."),
    f("Hybrid", L7D, 15, P, "Performance and efficient cores in one processor."),
    f("TSC deadline", L1C, 24, P, ""),
    f("DCA", L1C, 18, P, ""),
    f("SYSCALL", E1D, 11, P, ""),
    f("SEP", L1D, 11, P, "Fast system calls (SYSENTER)."),
    f("Topology extensions", E1C, 22, P, ""),
    f("MONITORX", E1C, 29, P, ""),
    f("CLZERO", E8B, 0, P, ""),
    f("WBNOINVD", E8B, 9, P, ""),
];

/// What CPUID says about the processor.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ident {
    /// "GenuineIntel", "AuthenticAMD"...
    pub vendor: String,
    /// The name the processor gives itself, trimmed.
    pub brand: String,
    pub max_leaf: u32,
    pub max_ext: u32,
    /// Leaf 1's EAX: stepping, model, family, type, extended model, extended family.
    pub signature: u32,
    pub stepping: u32,
    pub base_model: u32,
    pub base_family: u32,
    pub ext_model: u32,
    pub ext_family: u32,
    /// The family and model as the makers number them, extended parts included.
    pub family: u32,
    pub model: u32,
    /// Feature bits, by register: `regs[reg as usize]`.
    pub regs: [u32; 14],
    /// The hypervisor's name when Windows runs on one ("Microsoft Hv"), and whether this
    /// Windows is its root (Hyper-V on this PC) rather than a virtual machine.
    pub hypervisor: Option<Hypervisor>,
    /// Base, top and bus (reference) clocks, MHz (leaf 0x16; Intel, 6th generation on).
    pub base_mhz: Option<u32>,
    pub max_mhz: Option<u32>,
    pub bus_mhz: Option<u32>,
    pub phys_bits: Option<u32>,
    pub virt_bits: Option<u32>,
    /// Logical processors per core the processor reports (2 with Hyper-Threading or SMT).
    pub threads_per_core: Option<u32>,
    /// The cache line, bytes (leaf 1).
    pub clflush_line: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hypervisor {
    pub vendor: String,
    /// Hyper-V's root partition: Windows itself runs on Hyper-V (Hyper-V, VBS, WSL 2...).
    pub root: bool,
}

fn ascii(words: &[u32]) -> String {
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    String::from_utf8_lossy(&bytes)
        .trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .to_string()
}
