//! Tools > System Restore (#25): the restore points there are, whether each drive is protected and
//! how much room that takes, and the rules for removing a point or making one.
//!
//! Windows is asked through [`Pc`], only to read ([`read`]); the acts ask through traits of their own
//! ([`acts`]). Nothing here calls Windows, so a test gives a made-up one ([`fake`]).
//!
//! # Where each fact comes from (Windows 7 to 11 alike)
//!
//! - **The points:** WMI's `SystemRestore` class in `ROOT\DEFAULT`, which wants administrator rights.
//!   It gives the number, the description, the time (UTC) and the kind as a number.
//! - **A drive's protection:** the list of protected volumes Windows keeps in the registry
//!   ([`read::CLIENTS`]). Microsoft doesn't document it. So an answer that isn't clear is "not known",
//!   never "on" or "off". A policy that turns System Restore off counts before it.
//! - **The room:** WMI's `Win32_ShadowStorage`, which wants administrator rights too. It counts all
//!   shadow copies of a drive, those of a backup program among them, and the page says so.
//!
//! # The newest point stays
//!
//! It is the way back from whatever goes wrong next. The newest is the one with the highest number:
//! Windows counts up, while a date is only as good as the clock was. A list that couldn't be read whole
//! can't say which one is the newest, so nothing is removed by it.

pub mod acts;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod read;

pub use acts::{Keep, Made, Maker, Question, Removed, Remover};
pub use read::{Drive, Limit, Pc, Point, Points, Protection, Reg, Room, Volume, Why};

#[cfg(test)]
mod tests;
