//! What Custom Clean's Analyze asks Windows for the items that are no files and registry values
//! (#19; mcl-cleaners' steps.rs says what each item is). Only reads: nothing here empties, deletes
//! or opens what it counts. Every function is in a DLL and export Windows 7 SP1 has.

use mcl_cleaners::steps::SystemView;
use mcl_sysinfo::os::OsSystem;
use windows_sys::Win32::Foundation::{ERROR_NOT_FOUND, GetLastError};
use windows_sys::Win32::Security::Credentials::{
    CRED_TYPE_DOMAIN_CERTIFICATE, CRED_TYPE_DOMAIN_EXTENDED, CRED_TYPE_DOMAIN_PASSWORD,
    CRED_TYPE_DOMAIN_VISIBLE_PASSWORD, CREDENTIALW, CredEnumerateW, CredFree,
};
use windows_sys::Win32::System::DataExchange::CountClipboardFormats;
use windows_sys::Win32::UI::Shell::{SHQUERYRBINFO, SHQueryRecycleBinW};

use super::OsWin;

/// This PC, for the account this copy runs as.
pub struct LiveSystem;

impl SystemView for LiveSystem {
    fn recycle_bin(&self) -> Option<(u64, u64)> {
        let mut info = SHQUERYRBINFO {
            cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
            i64Size: 0,
            i64NumItems: 0,
        };
        // SAFETY: no path asks for the bins of all drives; room for the answer, its size said.
        let r = unsafe { SHQueryRecycleBinW(std::ptr::null(), &mut info) };
        // Copied out before use (the structure is packed on 32-bit Windows).
        let (items, bytes) = (info.i64NumItems, info.i64Size);
        if r < 0 {
            return None;
        }
        Some((items.try_into().ok()?, bytes.try_into().ok()?))
    }

    fn clipboard(&self) -> Option<bool> {
        // How many forms its content has. The clipboard isn't opened, so no program waits for it and
        // nothing of it is read.
        // SAFETY: a plain call.
        Some(unsafe { CountClipboardFormats() } > 0)
    }

    fn dns_cache(&self) -> Option<bool> {
        OsWin.service_running("Dnscache")
    }

    fn network_passwords(&self) -> Option<u64> {
        let mut count = 0;
        let mut list: *mut *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: no filter: all of the account's; room for the list and its length.
        if unsafe { CredEnumerateW(std::ptr::null(), 0, &mut count, &mut list) } == 0 {
            // SAFETY: a plain call, right after the one that failed.
            let none = unsafe { GetLastError() } == ERROR_NOT_FOUND;
            return none.then_some(0);
        }
        let mut found = 0;
        for i in 0..count as usize {
            // SAFETY: Windows gave `count` pointers to credentials, all in the one block freed below.
            let one = unsafe { &mut **list.add(i) };
            // A program's own (generic) password is that program's business, not the network's.
            if matches!(
                one.Type,
                CRED_TYPE_DOMAIN_PASSWORD
                    | CRED_TYPE_DOMAIN_CERTIFICATE
                    | CRED_TYPE_DOMAIN_VISIBLE_PASSWORD
                    | CRED_TYPE_DOMAIN_EXTENDED
            ) {
                found += 1;
            }
            // Windows hands the secrets over with the list. Nothing reads them, and none stays in
            // the memory given back.
            if !one.CredentialBlob.is_null() {
                // SAFETY: the credential's own bytes, as many as it says, in the same block.
                unsafe {
                    std::ptr::write_bytes(one.CredentialBlob, 0, one.CredentialBlobSize as usize)
                };
            }
        }
        // SAFETY: the block CredEnumerateW gave, freed once; nothing points into it any more.
        unsafe { CredFree(list.cast()) };
        Some(found)
    }
}
