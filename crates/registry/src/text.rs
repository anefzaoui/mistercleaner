//! Text from registry values, and the paths in it. Any program can have written it.

use mcl_changes::RegValue;

/// The most characters a command line has; longer text names no file.
const MOST: usize = 32_767;

#[cfg(any(test, feature = "fake"))]
/// The endings a program's file may have, for the end of its path in a line without quotes.
const PROGRAMS: [&str; 6] = [".exe", ".com", ".bat", ".cmd", ".scr", ".msi"];

/// A text value's text up to its first NUL, as Windows reads it, without blanks around it. None
/// for another type, for what isn't valid UTF-16, and for text that is empty or too long.
pub fn text(value: &RegValue) -> Option<String> {
    if !matches!(value.kind, RegValue::SZ | RegValue::EXPAND_SZ) {
        return None;
    }
    let (units, _) = value.data.as_chunks::<2>();
    let units: Vec<u16> = units
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|c| *c != 0)
        .collect();
    if units.len() > MOST {
        return None;
    }
    let text = String::from_utf16(&units).ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Whether a text value holds its text and nothing else: whole characters, and nothing behind the
/// first NUL.
pub fn is_clean(value: &RegValue) -> bool {
    let (units, half) = value.data.as_chunks::<2>();
    let behind = units.iter().skip_while(|c| **c != [0, 0]);
    half.is_empty() && behind.into_iter().all(|c| *c == [0, 0])
}

/// A number's value.
pub fn number(value: &RegValue) -> Option<u32> {
    let bytes = value.data.as_slice().try_into().ok()?;
    (value.kind == RegValue::DWORD).then(|| u32::from_le_bytes(bytes))
}

/// `s` without one pair of quotes around it.
pub fn unquoted(s: &str) -> &str {
    let s = s.trim();
    let inner = s.strip_prefix('"').and_then(|s| s.strip_suffix('"'));
    inner.unwrap_or(s).trim()
}

#[cfg(any(test, feature = "fake"))]
/// Every path the program at the start of a command line can have, as far as the text alone tells
/// it, the shortest first: what is in quotes, or everything up to each program's ending. None when
/// there is no telling.
pub fn program_paths(command: &str) -> Vec<&str> {
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        let quoted = rest.split_once('"').map(|(path, _)| path.trim());
        return quoted.into_iter().collect();
    }
    // ASCII lower case keeps every byte in its place.
    let low = command.to_ascii_lowercase();
    let mut ends: Vec<usize> = PROGRAMS
        .iter()
        .flat_map(|ending| low.match_indices(ending).map(|(at, e)| at + e.len()))
        .filter(|end| {
            low[*end..]
                .chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || matches!(c, ',' | ';'))
        })
        .collect();
    ends.sort_unstable();
    ends.into_iter().map(|end| &command[..end]).collect()
}

/// The folder of `path`, for one with a folder below its drive's top.
pub fn folder_of(path: &str) -> Option<&str> {
    let (folder, _) = path.rsplit_once(['\\', '/'])?;
    (folder.len() > 2).then_some(folder)
}

/// A path for comparing: lower case, with `\` only.
pub fn low(path: &str) -> String {
    path.replace('/', "\\").to_lowercase()
}

/// Whether `path` is `folder` or in it, both as [`low`] gives them.
pub fn within(path: &str, folder: &str) -> bool {
    let folder = folder.trim_end_matches('\\');
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// Whether a path's text may stand for another folder than it seems to: a short name
/// (`PROGRA~1`), `.` or `..`, a part that ends in a dot or a blank, two separators in a row.
pub fn may_mean_another(path: &str) -> bool {
    let path = low(path);
    let path = path.strip_suffix('\\').unwrap_or(&path);
    path.split('\\').skip(1).any(|part| {
        part.is_empty()
            || part.ends_with(['.', ' '])
            || part
                .split('~')
                .skip(1)
                .any(|s| s.starts_with(|c: char| c.is_ascii_digit()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(kind: u32, units: &[u16]) -> RegValue {
        let data = units.iter().flat_map(|u| u.to_le_bytes()).collect();
        RegValue { kind, data }
    }

    #[test]
    fn text_is_read_as_windows_reads_it() {
        let abc = [97, 98, 99];
        assert_eq!(text(&RegValue::sz(" a b ")).as_deref(), Some("a b"));
        assert_eq!(text(&raw(1, &abc)).as_deref(), Some("abc"), "no NUL");
        assert_eq!(text(&raw(2, &[97, 0, 98, 0])).as_deref(), Some("a"));
        for (value, why) in [
            (raw(1, &[]), "nothing"),
            (raw(1, &[0]), "empty"),
            (raw(1, &[97, 0xD800, 98]), "half a character"),
            (raw(3, &abc), "bytes"),
            (raw(7, &abc), "a list"),
            (raw(1, &vec![97; MOST + 1]), "too long"),
        ] {
            assert_eq!(text(&value), None, "{why}");
        }
        assert_eq!(number(&RegValue::dword(7)), Some(7));
        assert_eq!(number(&raw(4, &[1])), None, "too short");
        assert_eq!(number(&RegValue::sz("7")), None);
    }

    #[test]
    fn the_file_in_a_text() {
        assert_eq!(unquoted(r#" "C:\a b\c.exe" "#), r"C:\a b\c.exe");
        assert_eq!(unquoted(r#""C:\a"#), r#""C:\a"#, "one quote is no pair");
        for (s, path) in [
            (r#""C:\a b\c.exe" /x"#, Some(r"C:\a b\c.exe")),
            (r"C:\a b\c.exe /x d.exe", Some(r"C:\a b\c.exe")),
            (r"C:\a.exe.old\C.EXE", Some(r"C:\a.exe.old\C.EXE")),
            (r"C:\İ\c.exe", Some(r"C:\İ\c.exe")),
            (r"C:\a b\c /x", None),
            (r#""C:\a"#, None),
            ("", None),
        ] {
            assert_eq!(program_paths(s).first().copied(), path, "{s}");
        }
        assert_eq!(
            program_paths(r"C:\A.exe b\c.com; /x"),
            [r"C:\A.exe", r"C:\A.exe b\c.com"]
        );
        assert_eq!(program_paths(r#""C:\A.exe b\c.exe" d.exe"#).len(), 1);
        assert_eq!(folder_of(r"C:\a\b.exe"), Some(r"C:\a"));
        assert_eq!(folder_of(r"C:\b.exe"), None, "a drive's top says nothing");
        assert_eq!(folder_of("b.exe"), None);
    }

    #[test]
    fn a_path_in_a_folder() {
        assert!(within(r"c:\windows\x", r"c:\windows"));
        assert!(within(r"c:\windows", r"c:\windows\"));
        assert!(!within(r"c:\windows.old\x", r"c:\windows"));
        for odd in [
            r"C:\PROGRA~1\a.exe",
            r"C:\a\..\Windows\b.dll",
            r"C:\a\.\b",
            r"C:\Windows.\b",
            r"C:\Windows \b",
            r"C:\\Windows\b",
        ] {
            assert!(may_mean_another(odd), "{odd}");
        }
        for plain in [r"C:\a~b\c.exe", r"C:\a.b\c d.exe", "C:/a/b.exe", r"C:\a\"] {
            assert!(!may_mean_another(plain), "{plain}");
        }
    }
}
