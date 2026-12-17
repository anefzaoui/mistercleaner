//! CPUID decoding, Windows' processor records, SMBIOS and the CPU page, on fixtures.

use crate::copy;
use crate::cpu::{self, ClockSample, CpuSystem, RegValue};
use crate::cpuid::{CoreType, Cpuid, Ident, Leaves, Thread};
use crate::fmt;
use crate::model::*;
use crate::smbios;
use crate::topology::{self, CacheKind, Lp};

fn words(s: &str) -> Vec<u32> {
    let mut b = s.as_bytes().to_vec();
    b.resize(48, 0);
    b.chunks(4)
        .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

fn bits(list: &[u8]) -> u32 {
    list.iter().fold(0, |a, b| a | (1 << b))
}
