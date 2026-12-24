//! Copies found files to another drive.
//!
//! - **Never to the drive that was searched:** a new file there can take the place of the very files
//!   that are looked for. Which drive a folder is on is asked of the system ([`Drives`]) right before
//!   each file, not taken from what the page thought; a folder whose drive can't be told is refused.
//! - **Never over a file:** each copy is made as a new one ("Boat (2).jpg" beside "Boat.jpg").
//! - **The truth for each file** ([`Done`]): copied, copied though nothing proves its content, or not,
//!   and why. What failed halfway is taken away again.
//!
//! It only adds files, so its way back is deleting them: [`Done::Copied`] names each.

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read, Seek, Write};
use std::path::{Path, PathBuf};

use crate::disk::Disk;
use crate::judge::State;
use crate::{Found, Packed};

/// Which drive something is on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    /// The volume's own name, the same for every way to it.
    pub volume: String,
    /// The physical disks it lies on.
    pub disks: Vec<u32>,
}

/// Asked of the system.
pub trait Drives {
    /// The drive the folder is really on: after every link on the way. None when that can't be told.
    fn of(&self, folder: &Path) -> Option<Drive>;
}

/// How near a target folder is to the drive that was searched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Near {
    /// On other disks.
    Other,
    /// On another part of the same disk, or the system can't say on which: allowed, with a warning, as
    /// a disk that fails takes both.
    SameDisk,
}

/// Why nothing may be copied to a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    SameDrive,
    /// Which drive it is on can't be told.
    UnknownDrive,
}

impl Refused {
    pub fn text(self) -> &'static str {
        match self {
            Refused::SameDrive => {
                "This folder is on the drive that was searched. Copying to it could overwrite the \
                 files you want back. Choose a folder on another drive."
            }
            Refused::UnknownDrive => {
                "Mister Cleaner can't tell which drive this folder is on. Choose another one."
            }
        }
    }
}

/// Whether files from `searched` may be copied to `folder`.
pub fn allowed(searched: &Drive, folder: &Path, drives: &dyn Drives) -> Result<Near, Refused> {
    let there = drives.of(folder).ok_or(Refused::UnknownDrive)?;
    // Without a name nothing says that they differ.
    if there.volume.is_empty() || searched.volume.is_empty() {
        return Err(Refused::UnknownDrive);
    }
    if there.volume.eq_ignore_ascii_case(&searched.volume) {
        return Err(Refused::SameDrive);
    }
    let unknown = there.disks.is_empty() || searched.disks.is_empty();
    let shared = unknown || there.disks.iter().any(|d| searched.disks.contains(d));
    Ok(if shared { Near::SameDisk } else { Near::Other })
}

/// What became of a file.
#[derive(Debug)]
pub enum Done {
    /// All of its bytes were read and written to this new file.
    Copied {
        to: PathBuf,
        /// It wasn't rated excellent: nothing proves that what was read is all its own.
        doubtful: bool,
    },
    Not(Reason),
}

#[derive(Debug)]
pub enum Reason {
    Refused(Refused),
    Packed(Packed),
    /// Nothing of it is left.
    Lost,
    /// Its place on the searched drive couldn't be read.
    Read(io::Error),
    /// The copy couldn't be written, and nothing of it is left.
    Write(io::Error),
    /// The copy couldn't be finished, and what there is of it couldn't be taken away.
    LeftPart(PathBuf, io::Error),
    Stopped,
}

impl Reason {
    pub fn text(&self) -> String {
        match self {
            Reason::Refused(r) => r.text().into(),
            Reason::Packed(Packed::Compressed) => {
                "Not copied: Windows had compressed it, and Mister Cleaner can't unpack that yet."
                    .into()
            }
            Reason::Packed(Packed::Encrypted) => {
                "Not copied: Windows had encrypted it for an account.".into()
            }
            Reason::Lost => "Not copied: nothing of it is left.".into(),
            Reason::Read(e) => format!("Not copied: its place couldn't be read ({e})."),
            Reason::Write(e) => format!("Not copied: the copy couldn't be written ({e})."),
            Reason::LeftPart(to, e) => format!(
                "Not copied ({e}). An unfinished copy was left: {}",
                to.display()
            ),
            Reason::Stopped => "Not copied: you stopped it before.".into(),
        }
    }
}

/// How much is copied at once.
const CHUNK: usize = 1 << 20;
/// The names tried for a file: "Boat.jpg", "Boat (2).jpg" and so on.
const MOST_NAMES: u32 = 10_000;

/// Copies `files` from the searched disk into `folder`, which has to be there; one answer for each,
/// in their order. `watch` is told how many bytes are done of all, and says whether to go on.
///
/// The caller asks the person first, and its own switch whether the app does this at all.
pub fn restore<R: Read + Seek>(
    disk: &mut Disk<R>,
    files: &[&Found],
    searched: &Drive,
    folder: &Path,
    drives: &dyn Drives,
    watch: &mut dyn FnMut(u64, u64) -> bool,
) -> Vec<Done> {
    let all = files.iter().fold(0u64, |n, f| n.saturating_add(f.size));
    let (mut done, mut stopped) = (0u64, false);
    let one = |f: &&Found| {
        let answer = copy(disk, f, searched, folder, drives, &mut |n| {
            stopped = stopped || !watch(done.saturating_add(n).min(all), all);
            !stopped
        });
        done = done.saturating_add(f.size);
        match answer {
            Ok(d) => d,
            Err(r) => Done::Not(r),
        }
    };
    files.iter().map(one).collect()
}

fn copy<R: Read + Seek>(
    disk: &mut Disk<R>,
    f: &Found,
    searched: &Drive,
    folder: &Path,
    drives: &dyn Drives,
    go_on: &mut dyn FnMut(u64) -> bool,
) -> Result<Done, Reason> {
    if !go_on(0) {
        return Err(Reason::Stopped);
    }
    if let Some(p) = f.packed {
        return Err(Reason::Packed(p));
    }
    if f.state == State::Lost {
        return Err(Reason::Lost);
    }
    allowed(searched, folder, drives).map_err(Reason::Refused)?;
    // The first part is read before anything is made: most of what can't be read shows there.
    let mut b = vec![0; f.size.min(CHUNK as u64) as usize];
    let mut n = f.read(disk, 0, &mut b).map_err(Reason::Read)?;
    let (mut file, to) = create(folder, &f.name).map_err(Reason::Write)?;
    let mut at = 0;
    let failed = loop {
        if let Err(e) = file.write_all(&b[..n]) {
            break Reason::Write(e);
        }
        at += n as u64;
        if at >= f.size {
            // On the disk, not only in Windows' memory: a stick is pulled out right after.
            match file.sync_all().and_then(|()| file.metadata()) {
                Ok(m) if m.len() == f.size => {
                    let doubtful = f.state != State::Excellent;
                    dates(&file, f);
                    return Ok(Done::Copied { to, doubtful });
                }
                Ok(_) => break Reason::Write(ErrorKind::WriteZero.into()),
                Err(e) => break Reason::Write(e),
            }
        }
        if !go_on(at) {
            break Reason::Stopped;
        }
        n = match f.read(disk, at, &mut b) {
            Ok(n) if n > 0 => n,
            Ok(_) => break Reason::Read(ErrorKind::UnexpectedEof.into()),
            Err(e) => break Reason::Read(e),
        };
    };
    drop(file);
    // Made by this call, as a new file: nobody else's.
    match std::fs::remove_file(&to) {
        Ok(()) => Err(failed),
        Err(e) => Err(Reason::LeftPart(to, e)),
    }
}

/// The day it was last changed, as before; a file system that can't hold it has the copy's own.
fn dates(file: &File, f: &Found) {
    let changed = f.changed.filter(|w| w.utc).and_then(|w| {
        let since = std::time::Duration::from_secs(u64::try_from(w.secs).ok()?);
        std::time::UNIX_EPOCH.checked_add(since)
    });
    if let Some(t) = changed {
        // The content is what counts, and it is there.
        file.set_modified(t).ok();
    }
}

/// A new file for `name` in `folder`; never one that is there.
fn create(folder: &Path, name: &str) -> io::Result<(File, PathBuf)> {
    let name = safe_name(name);
    let (base, ext) = match name.rsplit_once('.') {
        Some((base, ext)) if !base.is_empty() => (base, format!(".{ext}")),
        _ => (name.as_str(), String::new()),
    };
    for n in 1..=MOST_NAMES {
        let to = folder.join(match n {
            1 => name.clone(),
            n => format!("{base} ({n}){ext}"),
        });
        match OpenOptions::new().write(true).create_new(true).open(&to) {
            Ok(file) => return Ok((file, to)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// `name`, from a disk that may say anything, as the name of a file directly in a folder: no way to
/// another folder, stream or device.
pub fn safe_name(name: &str) -> String {
    let mut safe: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    // Windows allows 255; room for " (10000)" is left. The ending is kept.
    let units = |s: &str| s.encode_utf16().count();
    if units(&safe) > 240 {
        let dot = safe.rfind('.').filter(|i| safe.len() - i <= 16);
        let ext = dot.map_or(String::new(), |i| safe.split_off(i));
        while units(&safe) + units(&ext) > 240 {
            safe.pop();
        }
        safe.push_str(&ext);
    }
    // Windows drops these at a name's end: "a.txt." would be "a.txt".
    let mut safe = safe.trim_end_matches(['.', ' ']).to_owned();
    let base = safe.split('.').next().unwrap_or_default().trim_end();
    let device = |s: &str| {
        let up = s.to_ascii_uppercase();
        let port = up.strip_prefix("COM").or_else(|| up.strip_prefix("LPT"));
        ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&up.as_str())
            || port.is_some_and(|n| {
                let mut c = n.chars();
                let digit = |c: char| c.is_ascii_digit() || "¹²³".contains(c);
                c.next().is_some_and(digit) && c.next().is_none()
            })
    };
    if safe.is_empty() || device(base) {
        safe.insert(0, '_');
    }
    safe
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_never_leads_elsewhere() {
        for (name, wanted) in [
            ("Boat.jpg", "Boat.jpg"),
            (r"..\..\Boat.jpg", ".._.._Boat.jpg"),
            ("C:/Boat.jpg", "C__Boat.jpg"),
            ("Boat.jpg:stream", "Boat.jpg_stream"),
            ("..", "_"),
            ("", "_"),
            ("Boat. . ", "Boat"),
            ("con", "_con"),
            ("NUL.txt", "_NUL.txt"),
            ("com1 .txt", "_com1 .txt"),
            ("LPT²", "_LPT²"),
            ("com10.txt", "com10.txt"),
            ("a\nb\0c", "a_b_c"),
        ] {
            assert_eq!(safe_name(name), wanted, "{name:?}");
        }
        let long = safe_name(&format!("{}.jpg", "🚤".repeat(300)));
        assert!(long.encode_utf16().count() <= 240 && long.ends_with(".jpg"));
    }
}
