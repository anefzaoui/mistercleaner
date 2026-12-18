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

/// TrustedInstaller's SID.
const TI: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";

/// These tests change the system: only elevated, in a test machine.
fn elevated() {
    assert_eq!(
        super::super::super::is_elevated(),
        Some(true),
        "the vm_* tests run elevated, in a test machine only"
    );
}

/// The system's drive (`C:`).
fn system_drive() -> String {
    std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_owned())
}

/// A key of this run under `HKLM\SOFTWARE\MisterCleanerTest`, in `view`.
fn hklm_key(view: RegView) -> RegKey {
    RegKey::new(
        RegRoot::LocalMachine,
        &format!(r"SOFTWARE\MisterCleanerTest\{}", unique()),
    )
    .in_view(view)
}

/// `tree` with its values and subkeys in name order, all the way down.
fn sorted(mut tree: RegTree) -> RegTree {
    tree.values.sort_by_key(|v| v.name.to_lowercase());
    tree.subkeys = tree.subkeys.into_iter().map(sorted).collect();
    tree.subkeys.sort_by_key(|k| k.name.to_lowercase());
    tree
}
