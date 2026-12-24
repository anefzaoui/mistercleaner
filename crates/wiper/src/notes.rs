//! The notes of the folders a wipe makes, each on the disk before its folder is: after a cut, the
//! next start knows by them what to remove.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::PathBuf;

use crate::FolderName;

/// A wipe's folder: its name, and the volume it is on by the volume's own name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub volume: String,
    pub folder: FolderName,
}

/// Where the notes are kept.
pub trait Notes {
    /// Keeps the note: it is on the disk itself when this returns.
    fn keep(&mut self, note: &Note) -> io::Result<()>;
    /// The note isn't needed any more.
    fn forget(&mut self, note: &Note) -> io::Result<()>;
    /// Every note, and how many more there are that can't be read.
    fn all(&mut self) -> io::Result<(Vec<Note>, usize)>;
}

/// One small file for each note, in a folder of Mister Cleaner's data: `<the 32 digits>.txt`.
#[derive(Clone, Debug)]
pub struct NoteFolder(pub PathBuf);

const FIRST_LINE: &str = "Mister Cleaner wipe, 1";

/// Whether `s` is a volume's own name, exactly as Windows writes it: `\\?\Volume{...}\`.
pub fn is_volume(s: &str) -> bool {
    let Some(id) = s
        .strip_prefix(r"\\?\Volume{")
        .and_then(|s| s.strip_suffix(r"}\"))
    else {
        return false;
    };
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

impl NoteFolder {
    fn file(&self, folder: &FolderName) -> PathBuf {
        self.0.join(format!("{}.txt", folder.digits()))
    }
}

/// The note in the file called `name`.
fn read(path: &std::path::Path, name: &str) -> Option<Note> {
    let folder = FolderName::from_digits(name.strip_suffix(".txt")?)?;
    let mut text = String::new();
    // A note is one short line and a volume's name: no more is read of anything longer.
    File::open(path)
        .ok()?
        .take(1024)
        .read_to_string(&mut text)
        .ok()?;
    let mut lines = text.lines();
    let volume = (lines.next() == Some(FIRST_LINE)).then(|| lines.next())??;
    is_volume(volume).then(|| Note {
        volume: volume.to_owned(),
        folder,
    })
}

impl Notes for NoteFolder {
    fn keep(&mut self, note: &Note) -> io::Result<()> {
        if !is_volume(&note.volume) {
            // It couldn't be read back.
            return Err(io::ErrorKind::InvalidInput.into());
        }
        fs::create_dir_all(&self.0)?;
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(self.file(&note.folder))?;
        writeln!(f, "{FIRST_LINE}\n{}", note.volume)?;
        f.sync_all()
    }

    fn forget(&mut self, note: &Note) -> io::Result<()> {
        match fs::remove_file(self.file(&note.folder)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    fn all(&mut self) -> io::Result<(Vec<Note>, usize)> {
        let dir = match fs::read_dir(&self.0) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((Vec::new(), 0)),
            other => other?,
        };
        let (mut notes, mut unread) = (Vec::new(), 0);
        for entry in dir {
            let entry = entry?;
            let name = entry.file_name();
            let plain = entry.file_type().is_ok_and(|t| t.is_file());
            match name
                .to_str()
                .filter(|_| plain)
                .and_then(|n| read(&entry.path(), n))
            {
                Some(note) => notes.push(note),
                None => unread += 1,
            }
        }
        Ok((notes, unread))
    }
}
