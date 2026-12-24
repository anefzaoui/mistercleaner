//! Paths as text, and the paths in a text. Any program can have written it.

use crate::{Pc, Real};

/// The most places a line without quotes is cut at.
const MOST_CUTS: usize = 64;

/// The endings a program's file may have, for the end of its path in a line without quotes.
const PROGRAMS: [&str; 5] = [".exe", ".com", ".bat", ".cmd", ".scr"];

/// `path` without the marks that only Windows' own calls use (`\\?\`, `\??\`).
fn unmarked(path: &str) -> &str {
    let rest = path
        .strip_prefix(r"\\?\")
        .or_else(|| path.strip_prefix(r"\??\"));
    rest.filter(|r| on_drive(r)).unwrap_or(path)
}

/// Whether `path` is a whole path on a drive (`C:\…`).
pub fn on_drive(path: &str) -> bool {
    let b = path.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
}

/// A path as Windows reads its text: `/` as `\`, `.` and `..` taken off, no dots or blanks at a
/// part's end. None for anything but a whole path on a drive.
pub fn tidy(path: &str) -> Option<String> {
    let path = unmarked(path.trim());
    if !on_drive(path) {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in path[3..].split(['\\', '/']) {
        match part {
            ".." => {
                parts.pop();
            }
            part => parts.extend(Some(part.trim_end_matches(['.', ' '])).filter(|p| !p.is_empty())),
        }
    }
    Some(format!("{}\\{}", &path[..2], parts.join("\\")))
}

/// A path for comparing: lower case, with `\` only and none at its end (a drive's top is `c:`).
pub fn low(path: &str) -> String {
    let path = unmarked(path).replace('/', "\\").to_lowercase();
    path.trim_end_matches('\\').to_owned()
}

/// Whether `path` is `folder` or in it, both as [`low`] gives them.
pub fn within(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}

/// The last part of a path.
pub fn last(path: &str) -> &str {
    let path = path.trim_end_matches('\\');
    path.rsplit('\\').next().unwrap_or(path)
}

/// The folder a path is in; none for a drive's top.
pub fn parent(path: &str) -> Option<&str> {
    let path = path.trim_end_matches('\\');
    let (folder, _) = path.rsplit_once('\\')?;
    Some(folder)
}

/// Where a path really is, and whether something is there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// As Windows spells it, without a link or a short name (`PROGRA~1`) in the part that exists.
    pub path: String,
    pub there: bool,
    pub folder: bool,
}

/// Where `path` really is; none when Windows doesn't say. Of a path with nothing at its end, the
/// folders that do exist are resolved.
pub fn resolve(pc: &dyn Pc, path: &str) -> Option<Resolved> {
    let whole = tidy(path)?;
    let mut rest: Vec<&str> = Vec::new();
    let mut at = whole.as_str();
    loop {
        let asked = if at.len() == 2 {
            format!("{at}\\")
        } else {
            at.to_owned()
        };
        match pc.real(&asked) {
            Real::Unknown => return None,
            Real::Is { path, folder } => {
                let mut path = path.trim_end_matches('\\').to_owned();
                for part in rest.iter().rev() {
                    path.push('\\');
                    path.push_str(part);
                }
                return Some(Resolved {
                    path,
                    there: rest.is_empty(),
                    folder: folder && rest.is_empty(),
                });
            }
            // A drive that isn't there says nothing of what is on it.
            Real::Missing if at.len() == 2 => return None,
            Real::Missing => {
                rest.push(last(at));
                at = parent(at)?;
            }
        }
    }
}

/// Every piece of `text` that begins as a path on a drive does, up to the next quote, the next such
/// path or a character no path has.
pub fn pieces(text: &str) -> Vec<&str> {
    let begins: Vec<usize> = text
        .char_indices()
        .filter(|(i, _)| {
            let before = text[..*i].chars().next_back();
            on_drive(&text[*i..]) && !before.is_some_and(char::is_alphanumeric)
        })
        .map(|(i, _)| i)
        .collect();
    let mut out = Vec::new();
    for (n, begin) in begins.iter().enumerate() {
        let end = begins.get(n + 1).copied().unwrap_or(text.len());
        let piece = &text[*begin..end];
        // The drive's own colon aside.
        let stop = piece[2..].find(['"', '|', '<', '>', '*', '?', ':', '\n', '\r']);
        out.push(piece[..stop.map_or(piece.len(), |s| s + 2)].trim_end());
    }
    out
}

/// Where the path in `piece` may end, the shortest first: at each blank and comma, and at its end.
pub fn cuts(piece: &str) -> Vec<&str> {
    let mut out: Vec<&str> = piece
        .char_indices()
        .filter(|(_, c)| c.is_whitespace() || matches!(c, ',' | ';'))
        .take(MOST_CUTS)
        .map(|(i, _)| piece[..i].trim_end())
        .collect();
    out.push(piece);
    out.dedup();
    out
}

/// The program a command line starts, judged as Windows does it: what is in quotes, or the first
/// end of its path that has a program there. With none there, the path up to the first program's
/// ending. None when the line names no whole path, or it isn't known what is there.
pub fn target(pc: &dyn Pc, command: &str) -> Option<Resolved> {
    let command = command.trim();
    if let Some(rest) = command.strip_prefix('"') {
        return resolve(pc, rest.split('"').next()?);
    }
    let command = unmarked(command);
    if !on_drive(command) {
        return None;
    }
    let mut missing = None;
    for cut in cuts(command) {
        let named = PROGRAMS.iter().any(|e| cut.to_lowercase().ends_with(e));
        let tried = [Some(cut.to_owned()), (!named).then(|| format!("{cut}.exe"))];
        for path in tried.into_iter().flatten() {
            let at = resolve(pc, &path)?;
            if at.there && !at.folder {
                return Some(at);
            }
            if named && missing.is_none() {
                missing = Some(at);
            }
        }
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakePc;

    #[test]
    fn a_path_is_read_as_windows_reads_it() {
        for (text, is) in [
            (r"C:\a\..\b", Some(r"C:\b")),
            (r"C:/a/./b. /c", Some(r"C:\a\b\c")),
            (r"\\?\C:\a\", Some(r"C:\a")),
            (r"\??\C:\a", Some(r"C:\a")),
            (r"C:\..\..\a", Some(r"C:\a")),
            (r"C:\", Some(r"C:\")),
            (r"C:a", None),
            (r"\\server\share\a", None),
            (r"a\b", None),
            ("", None),
        ] {
            assert_eq!(tidy(text).as_deref(), is, "{text}");
        }
        assert_eq!(low(r"C:\"), "c:");
        assert!(within(r"c:\foo\x", r"c:\foo") && within("c:\\foo", "c:"));
        assert!(!within(r"c:\foobar", r"c:\foo"));
        assert_eq!((last(r"C:\a\b\"), parent(r"C:\a\b\")), ("b", Some(r"C:\a")));
        assert_eq!(parent(r"C:\"), None);
    }

    #[test]
    fn a_place_goes_by_the_name_it_has() {
        let mut pc = FakePc::new();
        pc.file(r"C:\Program Files\Foo\foo.exe", 1);
        pc.short(r"C:\PROGRA~1", r"C:\Program Files");
        pc.link(r"C:\Now", r"C:\Program Files\Foo");
        pc.cant_look(r"C:\Closed");
        let at = |p: &str| resolve(&pc, p).map(|r| (r.path, r.there));
        let real = r"C:\Program Files\Foo\foo.exe".to_owned();
        assert_eq!(at(r"C:\PROGRA~1\foo\FOO.exe"), Some((real.clone(), true)));
        assert_eq!(at(r"C:\Now\foo.exe"), Some((real, true)));
        let gone = r"C:\Program Files\Foo\gone\x.exe".to_owned();
        assert_eq!(at(r"C:\PROGRA~1\Foo\gone\x.exe"), Some((gone, false)));
        assert_eq!(at(r"C:\Closed\x"), None);
        assert_eq!(at(r"X:\x"), None, "a drive that isn't there");
    }

    #[test]
    fn the_paths_in_a_text() {
        let line = r#"rundll32.exe "C:\A b\c.dll",Run D:\x y\z.exe /s:C:\q"#;
        assert_eq!(pieces(line), [r"C:\A b\c.dll", r"D:\x y\z.exe /s", r"C:\q"]);
        assert_eq!(cuts(r"C:\a b\c,1"), [r"C:\a", r"C:\a b\c", r"C:\a b\c,1"]);
        assert!(pieces("http://example.com nothing").is_empty());
        assert!(pieces("abc:/x").is_empty());
    }

    #[test]
    fn the_program_of_a_command() {
        let mut pc = FakePc::new();
        pc.file(r"C:\Program Files\Foo Bar\foo.exe", 1);
        let at = |c: &str| target(&pc, c).map(|r| (r.path, r.there));
        let foo = Some((r"C:\Program Files\Foo Bar\foo.exe".to_owned(), true));
        assert_eq!(at(r#""C:\Program Files\Foo Bar\foo.exe" /x"#), foo);
        assert_eq!(at(r"C:\Program Files\Foo Bar\foo.exe /x C:\y.exe"), foo);
        assert_eq!(at(r"C:\Program Files\Foo Bar\foo -x"), foo);
        assert_eq!(at(r"\??\C:\Program Files\Foo Bar\foo.exe"), foo);
        let gone = Some((r"C:\Program Files\Foo Bar\gone.exe".to_owned(), false));
        assert_eq!(at(r"C:\Program Files\Foo Bar\gone.exe /x"), gone);
        for nothing in ["foo.exe", r"system32\drivers\a.sys", "", r"C:\no program"] {
            assert_eq!(at(nothing), None, "{nothing}");
        }
    }
}
