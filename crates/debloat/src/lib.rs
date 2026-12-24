//! The Debloat section's own part (#143): what its pages show and how it is sorted, without a
//! call to Windows. The Apps page has the Store apps ([`apps`], #30) and the ordinary programs
//! beside them ([`programs`]); the AI features page is [`ai`] (#31). All of it only shows.

pub mod ai;
pub mod apps;
pub mod programs;
