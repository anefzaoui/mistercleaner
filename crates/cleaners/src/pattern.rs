//! Path patterns: a definition's path with its variables expanded, split into folder names, each
//! one a wildcard match.
//!
//! What came from the environment map (a user's folders) is always literal: a `[` or `*` in a
//! folder name of the user's never acts as a wildcard. Only the definition's own text does.

use crate::env::{Env, Unresolved};

/// Which wildcards a definition's text may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    /// BleachBit's CleanerML: `*`, `?` and `[...]` (Python's glob), `%Var%`, `$Var` and `${Var}`.
    CleanerMl,
    /// Winapp2.ini: `*` and `?`; `[` is an ordinary character there; `%Var%` only.
    Winapp2,
}

/// One part of a name: a literal character or a wildcard.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Tok {
    Lit(char),
    /// `*`: any run of characters, the empty one too.
    Any,
    /// `?`: one character.
    One,
    /// `[...]`: one character in (or, with `!` or `^`, not in) the ranges.
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
    },
}

/// One file or folder name pattern, matched without regard to case, as Windows names are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Glob {
    toks: Vec<Tok>,
    /// The name as written, for a literal one's path.
    text: String,
}

fn fold(c: char) -> char {
    // Windows compares names by their upper case; a one-character lower case is close enough
    // for matching and keeps every pattern a sequence of single characters.
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) => l,
        _ => c,
    }
}

impl Glob {
    /// A name with no wildcard at all.
    pub fn literal(name: &str) -> Glob {
        Glob {
            toks: name.chars().map(|c| Tok::Lit(fold(c))).collect(),
            text: name.to_string(),
        }
    }

    /// A mask as a definition writes it (`*.log`, `Cache*`, `chatmsg[0-9]*.dbb`).
    pub fn parse(mask: &str, dialect: Dialect) -> Glob {
        let mut g = Glob::empty();
        g.push_raw(mask, dialect);
        g
    }

    fn empty() -> Glob {
        Glob {
            toks: Vec::new(),
            text: String::new(),
        }
    }

    fn push_raw(&mut self, text: &str, dialect: Dialect) {
        self.text.push_str(text);
        let chars: Vec<char> = text.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            match c {
                '*' => {
                    if self.toks.last() != Some(&Tok::Any) {
                        self.toks.push(Tok::Any);
                    }
                }
                '?' => self.toks.push(Tok::One),
                '[' if dialect == Dialect::CleanerMl => {
                    if let Some((tok, next)) = parse_class(&chars, i) {
                        self.toks.push(tok);
                        i = next;
                        continue;
                    }
                    self.toks.push(Tok::Lit('['));
                }
                _ => self.toks.push(Tok::Lit(fold(c))),
            }
            i += 1;
        }
    }

    fn push_literal(&mut self, text: &str) {
        self.text.push_str(text);
        self.toks.extend(text.chars().map(|c| Tok::Lit(fold(c))));
    }

    /// The name as written, when the pattern has no wildcard.
    pub fn as_literal(&self) -> Option<&str> {
        self.toks
            .iter()
            .all(|t| matches!(t, Tok::Lit(_)))
            .then_some(self.text.as_str())
    }

    /// Whether it matches every name (`*`, or Winapp2's `*.*`).
    pub fn matches_all(&self) -> bool {
        self.toks == [Tok::Any]
    }

    /// Whether `name` matches, case aside.
    pub fn matches(&self, name: &str) -> bool {
        let name: Vec<char> = name.chars().map(fold).collect();
        let (mut p, mut n) = (0usize, 0usize);
        // The last `*` seen and the name position it was tried at: on a mismatch, that star
        // takes one more character (the classic linear wildcard match, no recursion).
        let mut star: Option<(usize, usize)> = None;
        while n < name.len() {
            match self.toks.get(p) {
                Some(Tok::Any) => {
                    star = Some((p, n));
                    p += 1;
                    continue;
                }
                Some(t) if tok_matches(t, name[n]) => {
                    p += 1;
                    n += 1;
                    continue;
                }
                _ => {}
            }
            match star {
                Some((sp, sn)) => {
                    p = sp + 1;
                    n = sn + 1;
                    star = Some((sp, sn + 1));
                }
                None => return false,
            }
        }
        self.toks[p..].iter().all(|t| *t == Tok::Any)
    }
}

fn tok_matches(t: &Tok, c: char) -> bool {
    match t {
        Tok::Lit(l) => *l == c,
        Tok::One => true,
        Tok::Any => true,
        Tok::Class { negated, ranges } => {
            let inside = ranges
                .iter()
                .any(|&(a, b)| (a..=b).contains(&c) || (fold(a)..=fold(b)).contains(&c));
            inside != *negated
        }
    }
}

/// `[...]` at `start`: the class and the index after its `]`, or `None` when it isn't closed
/// (then the `[` is an ordinary character, as in Python's glob).
fn parse_class(chars: &[char], start: usize) -> Option<(Tok, usize)> {
    let mut i = start + 1;
    let negated = matches!(chars.get(i), Some('!') | Some('^'));
    if negated {
        i += 1;
    }
    let mut ranges = Vec::new();
    let mut first = true;
    while i < chars.len() {
        let c = chars[i];
        if c == ']' && !first {
            return Some((Tok::Class { negated, ranges }, i + 1));
        }
        first = false;
        if chars.get(i + 1) == Some(&'-') && chars.get(i + 2).is_some_and(|&e| e != ']') {
            ranges.push((c, chars[i + 2]));
            i += 3;
        } else {
            ranges.push((c, c));
            i += 1;
        }
    }
    None
}

/// An absolute local path pattern: a drive and folder names, each name a [`Glob`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathPattern {
    /// `C:`, upper case.
    pub drive: String,
    /// The names after the drive.
    pub names: Vec<Glob>,
}

/// Why a definition's path can't be used here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PatternError {
    /// A variable the environment map doesn't have.
    Unresolved(Unresolved),
    /// Not `X:\...` after expansion: relative, a network path, or a device path.
    NotLocalAbsolute(String),
    /// A `..` or `.` name, which could climb out of the folder the item declares.
    DotName(String),
    /// A name ending in a dot or a space, which Windows would open as another name.
    LooseName(String),
    /// A name holding a character Windows reserves (`:` `<` `>` `"` `|` or a control
    /// character). A drive letter in the middle (`...\%SystemDrive%\Windows`) would start a new
    /// path when joined, outside the folder the item declares.
    ReservedName(String),
}

impl std::fmt::Display for PatternError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PatternError::Unresolved(u) => write!(f, "unknown variable %{}%", u.0),
            PatternError::NotLocalAbsolute(p) => write!(f, "not a local absolute path: {p}"),
            PatternError::DotName(p) => write!(f, "a '.' or '..' name in {p}"),
            PatternError::LooseName(p) => write!(f, "a name ending in a dot or a space in {p}"),
            PatternError::ReservedName(p) => write!(f, "a reserved character in a name in {p}"),
        }
    }
}

/// A piece of a path once its variables are expanded: the definition's own text (may hold
/// wildcards) or a value from the environment map (always literal).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Piece {
    Raw(String),
    Lit(String),
}

/// Expands `raw`'s variables through `env` and splits it into path patterns, one per
/// combination of a multi-valued variable's values (`%ProgramFiles%` has two on 64-bit Windows).
pub fn expand(raw: &str, env: &Env, dialect: Dialect) -> Result<Vec<PathPattern>, PatternError> {
    let variants = env
        .expand_pieces(raw, dialect)
        .map_err(PatternError::Unresolved)?;
    variants
        .into_iter()
        .map(|pieces| split(&pieces, dialect, raw))
        .collect()
}

fn split(pieces: &[Piece], dialect: Dialect, raw: &str) -> Result<PathPattern, PatternError> {
    // Each name is built from raw and literal runs; `\` and `/` end a name in both.
    let mut names: Vec<(Glob, String)> = Vec::new();
    let mut cur = Glob::empty();
    let mut cur_text = String::new();
    let flush = |cur: &mut Glob, text: &mut String, names: &mut Vec<(Glob, String)>| {
        if !text.is_empty() {
            names.push((std::mem::replace(cur, Glob::empty()), std::mem::take(text)));
        }
    };
    for piece in pieces {
        let (text, raw_piece) = match piece {
            Piece::Raw(t) => (t.as_str(), true),
            Piece::Lit(t) => (t.as_str(), false),
        };
        for (i, part) in text.split(['\\', '/']).enumerate() {
            if i > 0 {
                flush(&mut cur, &mut cur_text, &mut names);
            }
            if raw_piece {
                cur.push_raw(part, dialect);
            } else {
                cur.push_literal(part);
            }
            cur_text.push_str(part);
        }
    }
    flush(&mut cur, &mut cur_text, &mut names);

    let mut it = names.into_iter();
    let drive = match it.next() {
        Some((g, text)) if is_drive(&text) && g.as_literal().is_some() => text.to_ascii_uppercase(),
        _ => return Err(PatternError::NotLocalAbsolute(raw.to_string())),
    };
    // A leading `\\` (network or device path) leaves empty names before the drive, which
    // `flush` dropped; catch it from the text.
    let flat: String = pieces
        .iter()
        .map(|p| match p {
            Piece::Raw(t) | Piece::Lit(t) => t.as_str(),
        })
        .collect();
    if flat.starts_with(['\\', '/']) {
        return Err(PatternError::NotLocalAbsolute(raw.to_string()));
    }
    let mut out = Vec::new();
    for (g, text) in it {
        if text == "." || text == ".." {
            return Err(PatternError::DotName(raw.to_string()));
        }
        if text.ends_with(['.', ' ']) {
            return Err(PatternError::LooseName(raw.to_string()));
        }
        if text
            .chars()
            .any(|c| matches!(c, ':' | '<' | '>' | '"' | '|') || c.is_control())
        {
            return Err(PatternError::ReservedName(raw.to_string()));
        }
        out.push(g);
    }
    Ok(PathPattern { drive, names: out })
}

fn is_drive(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_inside_a_path_is_refused() {
        let env = Env::new()
            .with("LocalAppData", r"C:\Users\a\AppData\Local")
            .with("SystemDrive", "C:");
        for raw in [
            r"%LocalAppData%\%SystemDrive%\Windows",
            r"%LocalAppData%\App\C:\Windows",
            r"%LocalAppData%\App\C:Windows",
            r"%LocalAppData%\A<B",
            r"%LocalAppData%\A|B",
        ] {
            for dialect in [Dialect::Winapp2, Dialect::CleanerMl] {
                assert_eq!(
                    expand(raw, &env, dialect),
                    Err(PatternError::ReservedName(raw.to_string())),
                    "{raw}"
                );
            }
        }
        // The drive itself, at the start, is still fine.
        assert!(expand(r"%SystemDrive%\Temp", &env, Dialect::Winapp2).is_ok());
    }

    #[test]
    fn wildcards() {
        let g = Glob::parse("*.log", Dialect::Winapp2);
        assert!(g.matches("a.LOG"));
        assert!(g.matches(".log"));
        assert!(!g.matches("a.log1"));
        let g = Glob::parse("Profile *", Dialect::CleanerMl);
        assert!(g.matches("profile 2"));
        assert!(!g.matches("Default"));
        let g = Glob::parse("History Index ????-??", Dialect::CleanerMl);
        assert!(g.matches("History Index 2026-12"));
        assert!(!g.matches("History Index 2026-1"));
        let g = Glob::parse("chatmsg[0-9]*.dbb", Dialect::CleanerMl);
        assert!(g.matches("chatmsg7abc.dbb"));
        assert!(!g.matches("chatmsgx.dbb"));
        // Winapp2 has no classes: `[1]` is three characters.
        let g = Glob::parse("www.office[1].xml", Dialect::Winapp2);
        assert!(g.matches("www.office[1].xml"));
        assert!(!g.matches("www.office1.xml"));
        let g = Glob::parse("*a*b*", Dialect::Winapp2);
        assert!(g.matches("xxaxxbxx"));
        assert!(!g.matches("xxbxxaxx"));
    }
}
