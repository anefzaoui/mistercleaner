//! Tools > Software Updater (#24): what Windows' package manager (winget) says about the installed
//! programs, as the page's rows ([`list`]), and how an update of some of them goes ([`act`]).
//!
//! Nothing here asks winget or Windows: the app does (`win32/winget.rs`) and hands over plain
//! values, so all of it is tested with made-up answers.

pub mod act;
pub mod list;
