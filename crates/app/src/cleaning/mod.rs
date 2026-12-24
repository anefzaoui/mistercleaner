//! Custom Clean's adapter to `mcl-cleaners`: the page asks it for its lists, ticks, and Analyze,
//! and never sees where an item comes from (BleachBit's CleanerML or Winapp2.ini).
//!
//! - [`catalog`]: the rows of the Windows and Applications tabs;
//! - [`icons`]: what each row's program or Windows item is, for its own icon (#87);
//! - [`account`]: the folders, registry and Windows version Detect and Analyze look at;
//! - [`clean`]: the earlier cleans, as the page orders and is told of them (#19);
//! - [`contents`]: what tells which files are one database, read from the disk;
//! - [`plan`]: what a clean would change, from what Analyze listed;
//! - [`hold`]: whether a planned database is still as it was, looked at right before it goes;
//! - [`task`]: finding the installed applications, and Analyze, each on a thread of its own;
//! - [`ticks`]: the ticks the person set, kept between runs;
//! - [`state`]: the page's state across frames (ticks, the applications found, Analyze).

pub mod account;
pub mod catalog;
#[cfg_attr(
    not(any(test, debug_assertions)),
    allow(dead_code, reason = "no release build has a cleaner yet (#19)")
)]
pub mod clean;
#[cfg(windows)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "Run Cleaner's planner (#19) is the first to use it"
    )
)]
pub mod contents;
#[cfg(windows)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the part that runs a plan (#19) is the first to use it"
    )
)]
pub mod hold;
pub mod icons;
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the part that runs a plan (#19) is the first to use it"
    )
)]
pub mod plan;
pub mod state;
pub mod task;
pub mod ticks;

pub use catalog::{Kind, Row};
pub use state::{Custom, Run, Tab, Wake};
