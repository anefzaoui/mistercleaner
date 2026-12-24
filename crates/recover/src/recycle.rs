//! The Recycle Bin's own records (Windows Vista and later): for each file or folder `$Rxxxxxx.ext` in
//! an account's folder of the bin there is a small `$Ixxxxxx.ext` that says what it was called, where
//! it was, its size and when it was deleted.

use crate::bytes;
use crate::time::When;

/// The bin's folder in a drive's root, compared without case.
pub const FOLDER: &str = "$Recycle.Bin";

/// The size of the first form of the record: a fixed 260 characters.
const FIRST: usize = 24 + 520;
/// The most characters of a path in the second form; also what bounds a record's size.
const LONGEST: usize = 32_768;
pub const LARGEST: u64 = (28 + 2 * LONGEST) as u64;
pub const SMALLEST: u64 = 28;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Original {
    /// The folder from the drive's root (`\Photos`), and the name.
    pub folder: String,
    pub name: String,
    pub deleted: Option<When>,
}

impl Original {
    pub fn path(&self) -> String {
        format!("{}\\{}", self.folder.trim_end_matches('\\'), self.name)
    }
}

/// What the record `b` says; none when it isn't one.
pub fn read(b: &[u8]) -> Option<Original> {
    let name = match bytes::u64(b, 0)? {
        1 => b.get(24..FIRST)?,
        2 => {
            let chars = bytes::u32(b, 24)? as usize;
            if chars > LONGEST {
                return None;
            }
            b.get(28..28 + 2 * chars)?
        }
        _ => return None,
    };
    let deleted = When::filetime(bytes::u64(b, 16)?);
    let path = bytes::text(name);
    let path = path.split('\0').next()?;
    // `C:\Photos\Boat.jpg`: the letter is the one the drive had then.
    let (letter, rest) = path.split_at_checked(2)?;
    if !letter.ends_with(':') || !rest.starts_with('\\') {
        return None;
    }
    let (folder, name) = rest.rsplit_once('\\')?;
    (!name.is_empty()).then(|| Original {
        folder: if folder.is_empty() { "\\" } else { folder }.to_owned(),
        name: name.to_owned(),
        deleted,
    })
}

/// The part of a name in the bin that a file and its record share, and whether it is the record's.
pub fn pair(name: &str) -> Option<(&str, bool)> {
    let (start, rest) = name.split_at_checked(2)?;
    match start {
        "$I" => Some((rest, true)),
        "$R" => Some((rest, false)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::made_up::bin_record;

    #[test]
    fn both_forms_give_the_place_and_the_time() {
        let when = 133_800_000_000_000_000;
        for form in [1, 2] {
            let b = bin_record(form, r"D:\Photos\2026\Boat.jpg", 77, when);
            let o = read(&b).unwrap();
            assert_eq!(
                (o.folder.as_str(), o.name.as_str()),
                (r"\Photos\2026", "Boat.jpg")
            );
            assert_eq!(o.deleted, When::filetime(when));
            assert_eq!(o.path(), r"\Photos\2026\Boat.jpg");
        }
        let root = read(&bin_record(2, r"D:\Boat.jpg", 1, when)).unwrap();
        assert_eq!(
            (root.folder.as_str(), root.path().as_str()),
            ("\\", "\\Boat.jpg")
        );
    }

    #[test]
    fn anything_else_is_no_record() {
        let good = bin_record(2, r"D:\Boat.jpg", 1, 1);
        for n in 0..good.len() - 2 {
            assert_eq!(read(&good[..n]), None, "{n}");
        }
        let mut long = good.clone();
        long[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(read(&long), None);
        assert_eq!(read(&bin_record(3, r"D:\Boat.jpg", 1, 1)), None);
        for path in ["", "Boat.jpg", r"\\host\share\Boat.jpg", r"D:\"] {
            assert_eq!(read(&bin_record(2, path, 1, 1)), None, "{path}");
        }
        assert_eq!(pair("$RABC.jpg"), Some(("ABC.jpg", false)));
        assert_eq!(pair("$IABC.jpg"), Some(("ABC.jpg", true)));
        assert_eq!(pair("é"), None);
    }
}
