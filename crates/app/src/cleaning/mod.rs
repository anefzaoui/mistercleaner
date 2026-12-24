//! Custom Clean's adapter to `mcl-cleaners`: the page asks it for its lists, ticks, and Analyze,
//! and never sees where an item comes from (BleachBit's CleanerML or Winapp2.ini).
//!
//! - [`catalog`]: the rows of the Windows and Applications tabs;
//! - [`icons`]: what each row's program or Windows item is, for its own icon (#87);
//! - [`account`]: the folders, registry and Windows version Detect and Analyze look at;
//! - [`contents`]: what tells which files are one database, read from the disk;
//! - [`restore`]: the restore point before a clean: when, how long, and what a refusal means;
//! - [`task`]: finding the installed applications, and Analyze, each on a thread of its own;
//! - [`ticks`]: the ticks the person set, kept between runs;
//! - [`state`]: the page's state across frames (ticks, the applications found, Analyze).

pub mod account;
pub mod catalog;
#[cfg(windows)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Run Cleaner's planner (#19) is the first to use it"
    )
)]
pub mod contents;
pub mod icons;
#[cfg(windows)]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "Run Cleaner's page (#19) is the first to use it")
)]
pub mod restore;
pub mod state;
pub mod task;
pub mod ticks;

pub use catalog::{Kind, Row};
pub use state::{Custom, Run, Tab, Wake};
