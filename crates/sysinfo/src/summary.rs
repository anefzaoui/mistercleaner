//! The Summary page: one block per category, enough to answer "what is this PC" at a glance,
//! each line a link to its category's page. And, until each category gets its own readers
//! (#77's next steps), that category's page from the same few facts.

use crate::cpu::{self, CpuFacts};
use crate::fmt;
use crate::model::*;

/// The quick facts other categories give the Summary (registry and one system call each).
#[derive(Clone, Debug, Default)]
pub struct Basics {
    /// "Windows 11 Pro 64-bit (24H2, build 26100)".
    pub os: String,
    pub ram_total: Option<u64>,
    pub ram_free: Option<u64>,
    /// The board's maker and model.
    pub board: String,
    /// The PC's maker and model (the system, not the board).
    pub system: String,
    /// The firmware's vendor, version and date.
    pub bios: String,
    pub gpus: Vec<String>,
    pub disks: Vec<String>,
    pub optical: Vec<String>,
}

/// What a category not built yet says in its place.
pub const LATER: &str = "read in a later step of System Info";
/// What the CPU's rows say while its facts are read.
pub const READING: &str = "reading...";
