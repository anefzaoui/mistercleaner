//! Health Check (#29): what it makes of what the other sections know, without a call to Windows.
//!
//! - [`protection`]: whether Windows' protections are on, as Windows itself reports them, and
//!   which of Windows' own pages puts one right;
//! - [`cards`]: the four cards of the summary, in words.
//!
//! The rule both keep: what couldn't be looked at is said, and never counts as fine.

pub mod cards;
pub mod protection;
