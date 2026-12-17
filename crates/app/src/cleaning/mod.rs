//! Custom Clean's adapter to `mcl-cleaners`: the page asks it for its lists, ticks, and Analyze,
//! and never sees where an item comes from (BleachBit's CleanerML or Winapp2.ini).
//!
//! - [`catalog`]: the rows of the Windows and Applications tabs.

pub mod catalog;
