//! Paths and kinds of files as a person types or pastes them, and as the settings have them.

/// Why a text isn't a path or a kind of file these lists take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrong {
    Empty,
    /// Not `C:\...`: relative, or without its drive.
    NotFull,
    Network,
    /// `\\?\`, `\\.\`: names for programs.
    Device,
    /// A name that is only dots.
    Dots,
    /// A name that ends in a dot or a space: Windows opens another one for it.
    LooseEnd,
    /// A character no file name has.
    Reserved,
    /// `*` or `?` in a path.
    Wildcard,
    /// `CON`, `COM1`: Windows opens a device for them.
    DeviceName,
    TooLong,
    /// A kind of file with a folder in it.
    KindWithFolder,
    TooManyKinds,
    /// Not `HKEY_CURRENT_USER\...`, `HKEY_LOCAL_MACHINE\...` or `HKEY_CLASSES_ROOT\...`.
    NotAKey,
    /// Another account's keys, or a copy of them Windows makes.
    OtherHive,
    NotASite,
}

impl Wrong {
    /// What to tell the person.
    pub fn says(self) -> &'static str {
        match self {
            Wrong::Empty => "Type or paste something first.",
            Wrong::NotFull => "Give the whole path, with its drive, such as C:\\Folder\\file.txt.",
            Wrong::Network => {
                "This is on another computer. Mister Cleaner only cleans this PC's own drives."
            }
            Wrong::Device => "Give the path as File Explorer shows it, such as C:\\Folder.",
            Wrong::Dots => "Give the path without \"..\" or \".\" in it.",
            Wrong::LooseEnd => {
                "A name in it ends in a dot or a space. Windows would open another one for it."
            }
            Wrong::Reserved => "A character in it can't be part of a file's name.",
            Wrong::Wildcard => {
                "A path has no * or ? in it. Choose kinds of files to use them, such as *.tmp."
            }
            Wrong::DeviceName => "A name in it stands for a device, not for a file.",
            Wrong::TooLong => "This is longer than a path can be.",
            Wrong::KindWithFolder => "A kind of file has no folder in it: *.tmp, not Temp\\*.tmp.",
            Wrong::TooManyKinds => "At most 50 kinds of files fit in one entry.",
            Wrong::NotAKey => {
                "Give the whole key: HKEY_CURRENT_USER\\..., HKEY_LOCAL_MACHINE\\... or \
                 HKEY_CLASSES_ROOT\\..."
            }
            Wrong::OtherHive => {
                "Give the key under HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE or HKEY_CLASSES_ROOT."
            }
            Wrong::NotASite => "This isn't the name of a site, such as example.com.",
        }
    }
}

/// The longest path Windows has.
const LONGEST: usize = 32_000;

/// The most kinds of files in an entry.
pub const MOST_KINDS: usize = 50;

/// `text` as a full path on a drive of this PC: quotes, blanks around it, `/` and a `\` too many are
/// put right, everything else that isn't a plain path is refused. Nothing is looked up.
pub fn path(text: &str) -> Result<String, Wrong> {
    let text = text.trim();
    // As "Copy as path" gives it.
    let text = text
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(text)
        .trim_start();
    if text.is_empty() {
        return Err(Wrong::Empty);
    }
    if text.len() > LONGEST {
        return Err(Wrong::TooLong);
    }
    let text = text.replace('/', "\\");
    if text.starts_with(r"\\?\") || text.starts_with(r"\\.\") || text.starts_with(r"\??\") {
        return Err(Wrong::Device);
    }
    if text.starts_with(r"\\") {
        return Err(Wrong::Network);
    }
    let mut chars = text.chars();
    let drive = match (chars.next(), chars.next(), chars.next()) {
        (Some(d), Some(':'), Some('\\')) if d.is_ascii_alphabetic() => d.to_ascii_uppercase(),
        _ => return Err(Wrong::NotFull),
    };
    let mut names = Vec::new();
    for name in chars.as_str().split('\\').filter(|n| !n.is_empty()) {
        if name.contains(['*', '?']) {
            return Err(Wrong::Wildcard);
        }
        plain_name(name)?;
        names.push(name);
    }
    Ok(format!("{drive}:\\{}", names.join("\\")))
}

/// Whether `name` is an ordinary file's name.
fn plain_name(name: &str) -> Result<(), Wrong> {
    if name.chars().all(|c| c == '.') {
        return Err(Wrong::Dots);
    }
    if name.ends_with(['.', ' ']) {
        return Err(Wrong::LooseEnd);
    }
    if name
        .chars()
        .any(|c| matches!(c, ':' | '<' | '>' | '"' | '|') || c.is_control())
    {
        return Err(Wrong::Reserved);
    }
    // `con.txt` is the console too.
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let stem = stem.to_uppercase();
    let numbered = |s: &str| {
        s.strip_prefix("COM")
            .or_else(|| s.strip_prefix("LPT"))
            .is_some_and(|n| {
                matches!(
                    n,
                    "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
    };
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
    );
    if device || numbered(&stem) {
        return Err(Wrong::DeviceName);
    }
    Ok(())
}

/// The kinds of files in `text`, apart by `;`: `*.tmp; *.log`, or a whole name. Each once.
pub fn kinds(text: &str) -> Result<Vec<String>, Wrong> {
    let mut out: Vec<String> = Vec::new();
    for kind in text.split(';').map(str::trim).filter(|k| !k.is_empty()) {
        let kind = self::kind(kind)?;
        if !out.iter().any(|k| k.eq_ignore_ascii_case(&kind)) {
            out.push(kind);
        }
    }
    match out.len() {
        0 => Err(Wrong::Empty),
        n if n > MOST_KINDS => Err(Wrong::TooManyKinds),
        _ => Ok(out),
    }
}

/// One kind of file: a name with `*` and `?` in it, or without. `*.*` is every file, as it always
/// was on Windows.
pub fn kind(text: &str) -> Result<String, Wrong> {
    let text = text.trim();
    if text.is_empty() {
        return Err(Wrong::Empty);
    }
    if text.contains(['\\', '/']) {
        return Err(Wrong::KindWithFolder);
    }
    if text == "*.*" {
        return Ok("*".to_owned());
    }
    if text.len() > 260 {
        return Err(Wrong::TooLong);
    }
    if text.contains(['*', '?']) {
        let bad = |c: char| matches!(c, ':' | '<' | '>' | '"' | '|' | ';') || c.is_control();
        return match text.chars().any(bad) {
            true => Err(Wrong::Reserved),
            false => Ok(text.to_owned()),
        };
    }
    plain_name(text).map(|()| text.to_owned())
}

/// What to say about kinds that are a whole name and look like an ending: `docx` is a file called just
/// that, not every Word document.
pub fn hint(kinds: &[String]) -> Option<String> {
    let kind = kinds.iter().find(|k| {
        let end = k.strip_prefix('.').unwrap_or(k);
        !end.contains(['.', '*', '?']) && end.chars().count() <= 5
    })?;
    let end = kind.trim_start_matches('.');
    Some(format!(
        "\"{kind}\" stands for files with exactly this name. For every file that ends in it, use \
         *.{end}."
    ))
}

/// Whether a kind takes every file.
pub fn is_every(kind: &str) -> bool {
    !kind.is_empty() && kind.chars().all(|c| c == '*')
}

/// `path` cut into the folder it is in and its last name; none for a drive's root.
pub fn split(path: &str) -> Option<(&str, &str)> {
    let (folder, name) = path.rsplit_once('\\')?;
    if name.is_empty() {
        return None;
    }
    // `C:` alone would be another place than `C:\`.
    Some(match folder.len() {
        2 => (&path[..3], name),
        _ => (folder, name),
    })
}

/// Whether `path` is a drive's root.
pub fn is_root(path: &str) -> bool {
    path.len() == 3
}

/// How `path` lies to `place`, letter case aside.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lies {
    Same,
    Above,
    Below,
    Apart,
}

pub fn lies(path: &str, place: &str) -> Lies {
    let fold = |p: &str| p.trim_end_matches('\\').to_lowercase();
    let (path, place) = (fold(path), fold(place));
    let below = |a: &str, b: &str| a.strip_prefix(b).is_some_and(|rest| rest.starts_with('\\'));
    if path == place {
        Lies::Same
    } else if below(&place, &path) {
        Lies::Above
    } else if below(&path, &place) {
        Lies::Below
    } else {
        Lies::Apart
    }
}
