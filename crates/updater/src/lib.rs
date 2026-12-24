//! Tools > Software Updater (#24): what Windows' package manager (winget) says about the installed
//! programs, as the page's rows ([`list`]).
//!
//! Nothing here asks winget or Windows: the app does (`win32/winget.rs`) and hands over plain
//! values, so all of it is tested with made-up answers.

pub mod list;
