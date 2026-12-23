//! Mister Cleaner's own files and keys, which no change may touch: the journal, the holding
//! area, the logs, the update files, the program's folder, whatever the caller adds. A change is
//! refused when its target is one of them, is inside one, or holds one (removing a folder above
//! the data folder would take the journal with it).
//!
//! Paths are compared in a normal form: `/` as `\`, no `\\?\`, `.` and `..` resolved by their
//! text, no trailing dots or spaces in a part, no trailing `\`, lower case. The engine checks a
//! target's text and, when the system can resolve it, its final path
//! ([`crate::System::canonical_path`]) against both forms of each protected folder. Short (8.3)
//! names and links can't be seen in the text: the engine also compares by file identity
//! ([`crate::System::file_id`]) and refuses any path with a link on it.

use std::path::Path;

use crate::hives::Hives;

/// A path's normal form (see the module's documentation).
pub(crate) fn normal(path: &Path) -> String {
    let s = path.to_string_lossy().replace('/', "\\");
    let s = if let Some(rest) = s.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{rest}")
    } else if let Some(rest) = s
        .strip_prefix("\\\\?\\")
        .or_else(|| s.strip_prefix("\\\\.\\"))
    {
        rest.to_owned()
    } else {
        s
    };
    let (prefix, rest) = if let Some(unc) = s.strip_prefix("\\\\") {
        // \\server\share is the root.
        let mut parts = unc.splitn(3, '\\');
        let server = parts.next().unwrap_or("");
        let share = parts.next().unwrap_or("");
        (
            format!("\\\\{server}\\{share}"),
            parts.next().unwrap_or("").to_owned(),
        )
    } else if s.len() >= 2 && s.as_bytes()[1] == b':' {
        (s[..2].to_owned(), s[2..].to_owned())
    } else {
        (String::new(), s)
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            // Windows drops a part's trailing dots and spaces ("data." is "data").
            p => {
                let p = p.trim_end_matches(['.', ' ']);
                if !p.is_empty() {
                    parts.push(p);
                }
            }
        }
    }
    let joined = parts.join("\\");
    let out = match (prefix.is_empty(), joined.is_empty()) {
        (true, _) => joined,
        (false, true) => prefix,
        (false, false) => format!("{prefix}\\{joined}"),
    };
    out.to_lowercase()
}

/// Whether a path is absolute the Windows way: a drive and a backslash, or a share.
pub(crate) fn absolute(path: &Path) -> bool {
    let s = path.to_string_lossy().replace('/', "\\");
    let b = s.as_bytes();
    s.starts_with("\\\\")
        || (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\')
}

/// Whether the path names a stream of a file or folder: a `:` anywhere after the drive's
/// (`file.txt:name`, `file.txt::$DATA`, `folder::$INDEX_ALLOCATION`), in any spelling.
pub(crate) fn names_stream(path: &Path) -> bool {
    let s = path.to_string_lossy().replace('/', "\\");
    let s = s
        .strip_prefix("\\\\?\\")
        .or_else(|| s.strip_prefix("\\\\.\\"))
        .unwrap_or(&s);
    let b = s.as_bytes();
    let rest = if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        &s[2..]
    } else {
        s
    };
    rest.contains(':')
}

/// Whether a part of the path is `.` or `..` (or only dots and spaces, which Windows reads the
/// same way). Such a path is refused, never resolved by its text: `D:\Cache\..\Documents` names
/// `D:\Cache` in its text but not on the disk.
pub(crate) fn has_dot_part(path: &Path) -> bool {
    let s = path.to_string_lossy().replace('/', "\\");
    let s = s
        .strip_prefix("\\\\?\\")
        .or_else(|| s.strip_prefix("\\\\.\\"))
        .unwrap_or(&s);
    s.split('\\')
        .any(|part| !part.is_empty() && part.trim_end_matches(['.', ' ']).is_empty())
}

/// Whether Windows opens another name than the one written: it drops the dots and spaces at the end
/// of each part (`a.tmp.` is read as `a.tmp`), except in a `\\?\` path, which is taken as it is.
pub(crate) fn read_as_another(path: &Path) -> bool {
    let s = path.to_string_lossy();
    !s.starts_with("\\\\?\\") && s.split(['\\', '/']).any(|part| part.ends_with(['.', ' ']))
}

/// Whether normal path `a` is `b` or inside it.
pub(crate) fn within(a: &str, b: &str) -> bool {
    a == b || (a.len() > b.len() && a.starts_with(b) && a.as_bytes()[b.len()] == b'\\')
}

/// The folders and keys no change may touch.
#[derive(Clone, Debug, Default)]
pub(crate) struct Protected {
    paths: Vec<String>,
    /// Keys in their one spelling ([`Hives::canon`]), with every `WOW6432Node` left out
    /// ([`Hives::loose`]).
    keys: Vec<String>,
}

impl Protected {
    pub(crate) fn add_path(&mut self, normal_path: String) {
        if !normal_path.is_empty() && !self.paths.contains(&normal_path) {
            self.paths.push(normal_path);
        }
    }

    /// A key in its one spelling ([`Hives::canon_all`]).
    pub(crate) fn add_key(&mut self, canon: &str) {
        let loose = Hives::loose(canon);
        if !self.keys.contains(&loose) {
            self.keys.push(loose);
        }
    }

    /// Whether a change to this normal path would touch a protected folder: it is one, is inside
    /// one, or holds one.
    pub(crate) fn path(&self, normal_path: &str) -> bool {
        self.paths
            .iter()
            .any(|p| within(normal_path, p) || within(p, normal_path))
    }

    /// Whether a change to a value in this key (in its one spelling; or, with `tree`, to the key
    /// and everything under it) would touch a protected key. Compared in both registry views.
    pub(crate) fn key(&self, canon: &str, tree: bool) -> bool {
        let key = Hives::loose(canon);
        self.keys
            .iter()
            .any(|k| within(&key, k) || (tree && within(k, &key)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_forms() {
        let n = |s: &str| normal(Path::new(s));
        assert_eq!(n(r"C:\Data\A\Cache\"), r"c:\data\a\cache");
        assert_eq!(n(r"\\?\C:\Data\A"), r"c:\data\a");
        assert_eq!(n("C:/Data/A/./x/../y"), r"c:\data\a\y");
        assert_eq!(n(r"C:\..\..\Windows"), r"c:\windows");
        assert_eq!(n(r"C:\Data. \A..\x"), r"c:\data\a\x");
        assert_eq!(n(r"\\?\UNC\srv\share\x"), r"\\srv\share\x");
        assert_eq!(n(r"C:\"), "c:");
        assert!(within(r"c:\a\b", "c:"));
        assert!(within(r"c:\a\b", r"c:\a"));
        assert!(!within(r"c:\ab", r"c:\a"));
        assert!(absolute(Path::new(r"C:\x")));
        assert!(absolute(Path::new(r"\\srv\share")));
        assert!(!absolute(Path::new(r"x\y")));
        assert!(!absolute(Path::new(r"C:x")));
        assert!(has_dot_part(Path::new(r"C:\a\..\b")));
        assert!(has_dot_part(Path::new(r"C:\a\.\b")));
        assert!(has_dot_part(Path::new("C:/a/../b")));
        assert!(has_dot_part(Path::new(r"C:\a\. .")));
        assert!(!has_dot_part(Path::new(r"\\?\C:\a\b")));
        assert!(!has_dot_part(Path::new(r"\\.\C:\a\b")));
        assert!(!has_dot_part(Path::new(r"C:\a.\.b\c..d")));
        assert!(read_as_another(Path::new(r"C:\a\b.tmp.")));
        assert!(read_as_another(Path::new(r"C:\a\b.tmp ")));
        assert!(read_as_another(Path::new(r"C:\a.\b.tmp")));
        assert!(read_as_another(Path::new("C:/a /b.tmp")));
        assert!(!read_as_another(Path::new(r"C:\.a b\b..tmp")));
        assert!(!read_as_another(Path::new(r"\\?\C:\a.\b.tmp ")));
    }
}
