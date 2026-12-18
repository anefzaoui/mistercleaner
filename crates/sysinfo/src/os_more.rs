//! The rest of what Windows says about itself on the Operating System page (#77): the
//! licence's time left and its KMS server, a key in the firmware, the HAL, the antivirus,
//! Defender, the firewall and SmartScreen, Windows Update's last check and install and the
//! servicing stack, the languages installed, code pages and region, DirectX, WSL, Hyper-V and
//! the Windows Subsystem for Android, hibernation, the power plan, crash dumps and System
//! Restore.
//!
//! The quick facts ([`More`]) come from the registry and a few calls, with the rest of
//! [`OsFacts`](crate::os::OsFacts); the slow ones (WMI's antivirus and Defender, Windows
//! Update's COM object) with [`OsSlow`](crate::os::OsSlow).
//!
//! # Windows 7
//!
//! Windows 7 has no SmartScreen for programs, no Defender WMI (only its antispyware, from the
//! registry), no WSL and no Hyper-V on client editions: each says so. Its Windows Update keeps
//! its last check and install in the registry, which Windows 10 dropped; the COM object
//! answers on both.

use crate::cpu::RegValue;
use crate::os::{OsSystem, View, Wmi, WmiError, WmiRow};
