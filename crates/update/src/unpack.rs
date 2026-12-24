//! An update's zip unpacked. It is one the release key vouches for, so this isn't a defence against
//! its content; it makes sure that a mistake in a release, or a damaged list, never writes outside
//! the folder or over a file of its own.

use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::Error;
use crate::exchange::disk;

/// The most files a release's zip has, and the most they are unpacked: many times what one is.
const MOST_FILES: usize = 10_000;
const MOST_BYTES: u64 = 2 << 30;

fn bad(e: zip::result::ZipError) -> Error {
    match e {
        zip::result::ZipError::Io(e) => Error::Io(e),
        e => Error::BadRelease(format!("the zip can't be read: {e}")),
    }
}

/// Unpack every file of `zip` into the new folder `into`, keeping its folders. The first thing in it
/// that isn't as a release's is ends it.
pub fn unpack(zip: &File, into: &Path) -> Result<(), Error> {
    let mut from = zip.try_clone()?;
    from.seek(SeekFrom::Start(0))?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(from)).map_err(bad)?;
    if archive.len() > MOST_FILES {
        return Err(Error::BadRelease("the zip has too many files".into()));
    }
    disk::create_dir_all(into)?;
    let mut seen = HashSet::new();
    let mut left = MOST_BYTES;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(bad)?;
        let name = entry.name().map_err(bad)?.into_owned();
        let Some(path) = safe(&name).filter(|_| !entry.is_symlink()) else {
            return Err(Error::BadRelease(format!(
                "the zip has a name that isn't a file's: {name:?}"
            )));
        };
        let out = into.join(path);
        if entry.is_dir() {
            disk::create_dir_all(&out)?;
            continue;
        }
        // Windows takes names that differ only in their case for one.
        if !seen.insert(name.replace('\\', "/").to_lowercase()) {
            return Err(Error::BadRelease(format!("the zip has {name:?} twice")));
        }
        if let Some(parent) = out.parent() {
            disk::create_dir_all(parent)?;
        }
        disk::before("unpack", &out)?;
        let mut file = File::create_new(&out)?;
        // One more than is left: read, it is too much.
        let wrote = std::io::copy(&mut (&mut entry).take(left + 1), &mut file)?;
        left = left
            .checked_sub(wrote)
            .ok_or_else(|| Error::BadRelease("the zip is larger than it can be".into()))?;
    }
    Ok(())
}

/// The name of a zip's entry as a path inside a folder, on Windows: no way up or out, no drive or
/// stream, no name Windows changes or keeps for a device.
fn safe(name: &str) -> Option<PathBuf> {
    let mut path = PathBuf::new();
    for part in name.trim_end_matches(['/', '\\']).split(['/', '\\']) {
        let stem = part.split('.').next().unwrap_or(part).trim_end();
        let device = ["con", "prn", "aux", "nul", "conin$", "conout$"]
            .iter()
            .any(|d| stem.eq_ignore_ascii_case(d))
            || (stem.len() == 4
                && stem
                    .get(..3)
                    .is_some_and(|s| ["com", "lpt"].iter().any(|d| s.eq_ignore_ascii_case(d)))
                && stem.ends_with(|c: char| c.is_ascii_digit()));
        let plain = !part.is_empty()
            && part != "."
            && part != ".."
            && !part.ends_with(['.', ' '])
            && !part.contains([':', '*', '?', '"', '<', '>', '|'])
            && !part.chars().any(char::is_control);
        if !plain || device {
            return None;
        }
        path.push(part);
    }
    Some(path)
}

/// The one folder an unpacked release holds (its files are inside it), or `dir` itself.
pub fn single_folder(dir: &Path) -> PathBuf {
    let entries: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|r| r.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    match entries.as_slice() {
        [only] if only.is_dir() => only.clone(),
        _ => dir.to_owned(),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::io::Write;

    use super::*;

    /// A zip of `files` (name, content) at `path`, opened.
    pub(crate) fn zip_of(path: &Path, files: &[(&str, &str)]) -> File {
        let mut w = zip::ZipWriter::new(File::create(path).unwrap());
        let how = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, content) in files {
            w.start_file(*name, how).unwrap();
            w.write_all(content.as_bytes()).unwrap();
        }
        w.finish().unwrap();
        File::open(path).unwrap()
    }

    #[test]
    fn a_release_is_unpacked_with_its_folders() {
        let dir = tempfile::tempdir().unwrap();
        let zip = zip_of(
            &dir.path().join("a.zip"),
            &[
                ("MisterCleaner/mistercleaner.exe", "new"),
                ("MisterCleaner/licences/a.txt", "a"),
            ],
        );
        let into = dir.path().join("in");
        unpack(&zip, &into).unwrap();
        let at = single_folder(&into);
        assert_eq!(at, into.join("MisterCleaner"));
        assert_eq!(std::fs::read(at.join("mistercleaner.exe")).unwrap(), b"new");
        assert_eq!(std::fs::read(at.join("licences/a.txt")).unwrap(), b"a");
        // Read from its start again, whoever read the file before.
        unpack(&zip, &dir.path().join("again")).unwrap();
    }

    #[test]
    fn nothing_is_written_outside_or_twice() {
        let dir = tempfile::tempdir().unwrap();
        for (n, files) in [
            vec![("../out.txt", "x")],
            vec![("a/../../out.txt", "x")],
            vec![("..\\out.txt", "x")],
            vec![("C:/out.txt", "x")],
            vec![("/out.txt", "x")],
            vec![("a.txt:stream", "x")],
            vec![("a.txt", "1"), ("A.TXT", "2")],
        ]
        .into_iter()
        .enumerate()
        {
            let zip = zip_of(&dir.path().join(format!("{n}.zip")), &files);
            let into = dir.path().join(format!("in{n}"));
            let got = unpack(&zip, &into);
            assert!(
                matches!(got, Err(Error::BadRelease(_))),
                "{files:?}: {got:?}"
            );
            assert!(!dir.path().join("out.txt").exists(), "{files:?}");
        }
        let not = dir.path().join("not.zip");
        std::fs::write(&not, "not a zip").unwrap();
        let got = unpack(&File::open(&not).unwrap(), &dir.path().join("none"));
        assert!(matches!(got, Err(Error::BadRelease(_))), "{got:?}");
    }

    #[test]
    fn a_name_is_a_path_inside_the_folder_or_nothing() {
        for bad in [
            "", "/", "a//b", ".", "a/.", "a/..", "a. ", "a.", "nul", "NUL.txt", "a/com1", "Lpt9.x",
            "a\u{0}b", "a?",
        ] {
            assert_eq!(safe(bad), None, "{bad:?}");
        }
        for fine in [
            "a",
            "a/b.txt",
            "a\\b",
            "a/",
            "common.txt",
            "com.txt",
            "null",
            ".x",
        ] {
            assert!(safe(fine).is_some(), "{fine:?}");
        }
    }
}
