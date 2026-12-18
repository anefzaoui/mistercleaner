//! [`Win32System`] on this computer, without administrator rights: everything here happens in a
//! test's own folder in the temporary folder and in a test's own key under
//! `HKCU\Software\MisterCleanerTest`, both removed when the test ends. What needs an
//! administrator (HKLM, owners given back, System32, restore points) runs in the test machines
//! only: [`vm`].

use std::path::{Path, PathBuf};

use mcl_changes::{
    ErrorKind, FileId, HELD_SECURITY, KeyInfo, PackageId, PackageKind, RegKey, RegRoot, RegTree,
    RegValue, RegView, StartType, SysError, SysResult, System,
};

use super::super::tests::{junction, scratch};
use super::{Parts, Rules, Win32System};


// ---- Helpers ----
