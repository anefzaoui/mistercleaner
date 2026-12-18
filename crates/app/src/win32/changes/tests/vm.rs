//! What only the test machines may run: changes an administrator makes (HKLM, owners given back,
//! the real `%ProgramData%`, System32, restore points, disks of other file systems). Each test is
//! `#[ignore]`d and named `vm_*`. In a test machine, elevated, the whole module runs (its other
//! tests then run elevated too: held items get their real security, owners are given back):
//!
//! ```text
//! <test binary> win32::changes --include-ignored --test-threads=1   (MCL_VM_SR=off, then on)
//! ```
//!
//! first with System Restore off (`MCL_VM_SR=off`), then on (`MCL_VM_SR=on`); then the machine
//! is reverted to its clean checkpoint.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use mcl_changes::{
    Action, Change, Config, Engine, ErrorKind, HELD_SECURITY, NamedValue, Outcome, RegKey, RegRoot,
    RegTree, RegView, RestorePointRecord, System, UndoOptions,
};

use super::super::Win32System;
use super::{
    Probe, TestKey, id_of, kind, sample_folder, sample_tree, sddl, snapshot, sz, unique, value,
};
