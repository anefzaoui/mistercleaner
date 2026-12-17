//! Custom Clean's adapter to `mcl-cleaners`: the page asks it for its lists, ticks, and Analyze,
//! and never sees where an item comes from (BleachBit's CleanerML or Winapp2.ini).
//!
//! - [`catalog`]: the rows of the Windows and Applications tabs;
//! - [`account`]: the folders, registry and Windows version Detect and Analyze look at;
//! - [`task`]: finding the installed applications, and Analyze, each on a thread of its own.

pub mod account;
pub mod catalog;
pub mod task;
