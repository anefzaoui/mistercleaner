//! The mark beside the file (`settings.json.unsaved`): there while a change isn't on the disk yet,
//! and it says which. A start that finds one that isn't what the file holds knows that the last
//! change was lost: the disk was too slow for the end of the program, refused the save, or the
//! program was ended before it.
//!
//! It is kept on a thread of its own (saver.rs), as a save may hold the writer thread for long.

use std::fs::File;
use std::io::{self, Read as _, Seek as _, Write as _};
use std::path::{Path, PathBuf};

use crate::Document;
use crate::file::{READ_RETRY, with_suffix};

/// What tells `value` from another one: every key but those nobody set ([`Document::UNSAID`]). The
/// same for every version of Mister Cleaner (FNV-1a), unlike the standard library's hashes.
pub(crate) fn of<T: Document>(value: &T) -> u64 {
    let mut json = serde_json::to_value(value).unwrap_or_default();
    if let Some(keys) = json.as_object_mut() {
        for key in T::UNSAID {
            keys.remove(*key);
        }
    }
    json.to_string()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        })
}

/// What the mark beside the file at `p` says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Found {
    None,
    /// The change that wasn't on the disk yet.
    Change(u64),
    /// There, and not readable: cut off as it was written.
    Unclear,
}

pub(crate) fn found(p: &Path) -> Found {
    let mut text = String::new();
    let read = File::open(path(p)).and_then(|f| f.take(64).read_to_string(&mut text));
    match read {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Found::None,
        Err(_) => Found::Unclear,
        Ok(_) if text.len() == 16 => {
            u64::from_str_radix(&text, 16).map_or(Found::Unclear, Found::Change)
        }
        Ok(_) => Found::Unclear,
    }
}

fn path(p: &Path) -> PathBuf {
    with_suffix(p, ".unsaved")
}

/// The mark, as the one that keeps it has it.
pub(crate) struct Mark {
    path: PathBuf,
    /// Held open, so that a newer change is one small write over the older one.
    file: Option<File>,
}

impl Mark {
    pub(crate) fn beside(p: &Path) -> Mark {
        Mark {
            path: path(p),
            file: None,
        }
    }

    /// `change` isn't on the disk yet. A save goes on without the mark when it can't be written.
    pub(crate) fn set(&mut self, change: u64) {
        if let Err(e) = self.write(change) {
            tracing::warn!("settings: a change waits without its mark ({e})");
        }
    }

    fn write(&mut self, change: u64) -> io::Result<()> {
        if self.file.is_none() {
            if let Some(dir) = self.path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let mut how = File::options();
            how.write(true).create(true).truncate(false);
            self.file = Some(how.open(&self.path)?);
        }
        let Some(file) = &mut self.file else {
            return Ok(());
        };
        file.rewind()?;
        file.write_all(format!("{change:016x}").as_bytes())?;
        file.set_len(16)
    }

    /// Everything is on the disk, `saved` last. A mark that can't be taken away says that, which
    /// no start takes for a loss.
    pub(crate) fn clear(&mut self, saved: u64) {
        self.file = None;
        match craft_atomic::retry_rename(READ_RETRY, || std::fs::remove_file(&self.path)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => {
                tracing::warn!("settings: the mark of a save stays ({e})");
                self.set(saved);
            }
            _ => {}
        }
    }
}
