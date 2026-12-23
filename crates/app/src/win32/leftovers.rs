//! What the Registry section's scan asks this PC ([`mcl_registry::Pc`], #20): keys and values as
//! the change engine reads them, raw and never through a link key, and files as the Tools pages
//! judge them. Reading only, and nothing outside this PC is asked.

use std::path::Path;

use mcl_changes::{NamedValue, RegKey, RegTree};
use mcl_registry::{Listed, Pc, There, Unread};
use windows_sys::Win32::System::Registry::KEY_READ;

use super::changes::{Listing, export_tree, keys_up_to, open_key, two_registry_views};
use super::changes::{values_up_to, view_flag};
use super::programs::ThisPc;
use crate::tools::{self, Found, command};

/// The most values or keys read of one key.
const MOST: usize = 100_000;

/// This PC, for the Registry section's scan.
pub struct ThisRegistry;

/// What a judged path means for a rule: only what Windows says isn't there is missing.
fn there(found: Found) -> There {
    match found {
        Found::File(_) | Found::Folder => There::Here,
        Found::Missing => There::Missing,
        // A bare name may be found in a folder this copy doesn't know of.
        Found::NoSuchName
        | Found::Unread
        | Found::Elsewhere
        | Found::Online
        | Found::NoFile
        | Found::TooLong => There::Unknown,
    }
}

fn listed<T>(l: Listing<T>) -> Listed<T> {
    Listed {
        items: l.items,
        odd: l.odd,
        cut: l.cut,
    }
}

impl Pc for ThisRegistry {
    fn two_views(&self) -> bool {
        // Not known: both are asked, and 32-bit Windows gives the same key for both.
        two_registry_views().unwrap_or(true)
    }

    fn windows(&self) -> Option<String> {
        let folder = super::machine_folders().windows?;
        folder.into_os_string().into_string().ok()
    }

    fn expand(&self, text: &str) -> String {
        tools::variables(text, &ThisPc).unwrap_or_else(|| text.to_owned())
    }

    fn values(&self, key: &RegKey) -> Result<Listed<NamedValue>, Unread> {
        match open_key(key, KEY_READ) {
            Ok(Some(h)) => values_up_to(&h, MOST).map(listed).map_err(|_| Unread),
            Ok(None) => Ok(Listed::default()),
            Err(_) => Err(Unread),
        }
    }

    fn keys(&self, key: &RegKey) -> Result<Listed<String>, Unread> {
        match open_key(key, KEY_READ) {
            Ok(Some(h)) => keys_up_to(&h, MOST).map(listed).map_err(|_| Unread),
            Ok(None) => Ok(Listed::default()),
            Err(_) => Err(Unread),
        }
    }

    fn key_exists(&self, key: &RegKey) -> Result<bool, Unread> {
        let key = open_key(key, KEY_READ).map_err(|_| Unread)?;
        Ok(key.is_some())
    }

    fn tree(&self, key: &RegKey) -> Result<Option<RegTree>, Unread> {
        let Some(h) = open_key(key, KEY_READ).map_err(|_| Unread)? else {
            return Ok(None);
        };
        let name = key.path.rsplit('\\').next().unwrap_or_default().to_owned();
        let tree = export_tree(&h, name, view_flag(key.view)).map_err(|_| Unread)?;
        Ok(Some(tree))
    }

    fn at(&self, path: &str) -> There {
        there(tools::local_file(Path::new(path), &ThisPc))
    }

    fn program(&self, line: &str) -> There {
        there(command::program(line, &ThisPc))
    }
}
