//! Tools > Windows Update (#80), without a call to Windows: what an update is and which group it
//! belongs to ([`update`]), what a policy, a disabled service or an old Windows means for the page
//! ([`standing`]), Windows Update's result codes in plain words ([`codes`]), its history
//! ([`history`]), and the acts: which updates they take, what they ask, and what became of each
//! ([`acts`]).
//!
//! The app's `win32/winupdate.rs` asks Windows' own documented interface, the Windows Update Agent
//! API, and hands over the plain values here, so every rule is tested with made-up answers.
//! Sources: Microsoft's public documentation of that interface, of `wusa` and of its result codes.

pub mod acts;
pub mod codes;
pub mod history;
pub mod standing;
pub mod update;

#[cfg(test)]
mod made_up;
