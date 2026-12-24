//! The environment map: the folders a definition's variables (`%LocalAppData%`, `$APPDATA`)
//! stand for.
//!
//! Analyze never reads the process's own environment. Mister Cleaner always runs as
//! administrator, and an administrator's process may belong to another account than the person
//! whose folders are cleaned; the caller fills this map for the account being cleaned. Tests fill
//! it with temporary folders.

use std::collections::BTreeMap;

use crate::pattern::{Dialect, Piece};

/// The variables the vendored definitions use, with what each one is. The caller sets the ones
/// it can; an item whose path needs a missing one reports it instead of guessing.
pub const VARIABLES: &[(&str, &str)] = &[
    ("UserProfile", "the account's own folder, its profile"),
    ("AppData", "the account's roaming application data"),
    ("LocalAppData", "the account's local application data"),
    (
        "LocalLowAppData",
        "the account's low-integrity application data (AppData\\LocalLow)",
    ),
    (
        "LocalAppDataLow",
        "the same folder as LocalLowAppData, BleachBit's name",
    ),
    ("Temp", "the account's temporary folder"),
    ("Tmp", "the same folder as Temp"),
    ("Desktop", "the account's desktop, where Windows says it is"),
    ("Documents", "the account's Documents folder"),
    ("Music", "the account's Music folder"),
    ("Pictures", "the account's Pictures folder"),
    ("Video", "the account's Videos folder"),
    ("UserName", "the account's name"),
    ("ProgramData", "the folder of data shared by every account"),
    ("CommonAppData", "the same folder as ProgramData"),
    ("AllUsersProfile", "the same folder as ProgramData"),
    ("Public", "the Public account's folder"),
    ("WinDir", "the Windows folder"),
    ("SystemRoot", "the same folder as WinDir"),
    (
        "WindowsSystem",
        "System32, and on 64-bit Windows also SysWOW64 (two values)",
    ),
    ("SystemDrive", "the drive Windows is on (C:)"),
    (
        "ProgramFiles",
        "Program Files, and on 64-bit Windows also Program Files (x86) (two values)",
    ),
    ("ProgramFiles(x86)", "Program Files (x86)"),
    ("ProgramW6432", "the 64-bit Program Files"),
    (
        "CommonProgramFiles",
        "Common Files, both of them on 64-bit Windows (two values)",
    ),
    (
        "IELocalAppData",
        "BleachBit's: Internet Explorer's folder in LocalAppData",
    ),
];

/// A variable the map doesn't have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unresolved(pub String);

/// Variable names (any case) and their values. A variable may have several values (Winapp2's
/// `%ProgramFiles%` means both Program Files folders); a path then expands once per value.
#[derive(Clone, Debug, Default)]
pub struct Env {
    vars: BTreeMap<String, (String, Vec<String>)>,
}

impl Env {
    pub fn new() -> Env {
        Env::default()
    }

    /// Sets `name` to one value.
    pub fn with(mut self, name: &str, value: impl Into<String>) -> Env {
        self.set(name, [value.into()]);
        self
    }

    /// Sets `name` to its values, replacing what it had.
    pub fn set(&mut self, name: &str, values: impl IntoIterator<Item = String>) {
        let values: Vec<String> = values.into_iter().collect();
        self.vars
            .insert(name.to_lowercase(), (name.to_string(), values));
    }

    /// The values of `name`, case aside.
    pub fn get(&self, name: &str) -> Option<&[String]> {
        self.vars
            .get(&name.to_lowercase())
            .map(|(_, v)| v.as_slice())
    }

    /// Expands the variables of a definition's `raw` path into pieces, once per combination of
    /// values. `%Name%` must be known; a CleanerML `$Name` that isn't stays as written (Python's
    /// `expandvars` does the same, and `$Recycle.Bin` is a real folder name).
    pub(crate) fn expand_pieces(
        &self,
        raw: &str,
        dialect: Dialect,
    ) -> Result<Vec<Vec<Piece>>, Unresolved> {
        let mut variants: Vec<Vec<Piece>> = vec![Vec::new()];
        let push_raw = |variants: &mut Vec<Vec<Piece>>, text: &str| {
            for v in variants.iter_mut() {
                match v.last_mut() {
                    Some(Piece::Raw(t)) => t.push_str(text),
                    _ => v.push(Piece::Raw(text.to_string())),
                }
            }
        };
        let push_var = |variants: &mut Vec<Vec<Piece>>, values: &[String]| {
            let mut next = Vec::with_capacity(variants.len() * values.len());
            for v in variants.iter() {
                for value in values {
                    let mut v = v.clone();
                    v.push(Piece::Lit(value.clone()));
                    next.push(v);
                }
            }
            *variants = next;
        };

        let mut rest = raw;
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix('%')
                && let Some(end) = after.find('%')
                && is_name(&after[..end], true)
            {
                let name = &after[..end];
                // A variable set to no value is as missing as an unknown one.
                let values = self
                    .get(name)
                    .filter(|v| !v.is_empty())
                    .ok_or_else(|| Unresolved(name.to_string()))?;
                push_var(&mut variants, values);
                rest = &after[end + 1..];
                continue;
            }
            if dialect == Dialect::CleanerMl
                && let Some(after) = rest.strip_prefix('$')
            {
                let (name, len) = if let Some(inner) = after.strip_prefix('{') {
                    match inner.find('}') {
                        Some(end) => (&inner[..end], end + 2),
                        None => ("", 0),
                    }
                } else {
                    let end = after
                        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                        .unwrap_or(after.len());
                    (&after[..end], end)
                };
                if is_name(name, false)
                    && let Some(values) = self.get(name)
                {
                    if values.is_empty() {
                        return Err(Unresolved(name.to_string()));
                    }
                    push_var(&mut variants, values);
                    rest = &after[len..];
                    continue;
                }
            }
            let mut chars = rest.chars();
            let c = chars.next().unwrap_or_default();
            push_raw(&mut variants, &rest[..c.len_utf8()]);
            rest = chars.as_str();
        }
        Ok(variants)
    }
}

fn is_name(s: &str, percent: bool) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || (percent && (c == '(' || c == ')')))
        && !s.starts_with(|c: char| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pattern::{Glob, expand};

    #[test]
    fn expands_known_variables_and_keeps_values_literal() {
        let env = Env::new()
            .with("LocalAppData", r"C:\Users\someone [x]\AppData\Local")
            .with("APPDATA", r"C:\Users\someone [x]\AppData\Roaming");
        let p = expand(r"%localappdata%\Foo\*.log", &env, Dialect::CleanerMl).unwrap();
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].drive, "C:");
        // The value's `[x]` stays literal even in CleanerML, where `[` starts a class.
        assert_eq!(p[0].names[1], Glob::literal("someone [x]"));
        assert!(p[0].names[5].matches("a.log"));
        let p = expand(r"$APPDATA\Bar", &env, Dialect::CleanerMl).unwrap();
        assert_eq!(p[0].names.len(), 5);
        let p = expand(r"${APPDATA}\Bar", &env, Dialect::CleanerMl).unwrap();
        assert_eq!(p[0].names.len(), 5);
    }

    #[test]
    fn multi_valued_variables_expand_once_per_value() {
        let mut env = Env::new();
        env.set(
            "ProgramFiles",
            [
                r"C:\Program Files".to_string(),
                r"C:\Program Files (x86)".to_string(),
            ],
        );
        let p = expand(r"%ProgramFiles%\App\Logs", &env, Dialect::Winapp2).unwrap();
        assert_eq!(p.len(), 2);
        assert_eq!(p[1].names[0], Glob::literal("Program Files (x86)"));
    }

    #[test]
    fn unknown_variables() {
        let env = Env::new().with("WinDir", r"C:\Windows");
        assert_eq!(
            expand(r"%Nope%\x", &env, Dialect::Winapp2),
            Err(crate::pattern::PatternError::Unresolved(Unresolved(
                "Nope".into()
            )))
        );
        // `$Recycle.Bin` is a folder name, not a variable.
        let p = expand(r"C:\$Recycle.Bin\*", &Env::new(), Dialect::CleanerMl).unwrap();
        assert_eq!(p[0].names[0], Glob::literal("$Recycle.Bin"));
    }

    #[test]
    fn refuses_relative_network_and_dot_paths() {
        let env = Env::new().with("Temp", r"C:\T");
        assert!(expand(r"relative\x", &env, Dialect::Winapp2).is_err());
        assert!(expand(r"\\server\share\x", &env, Dialect::Winapp2).is_err());
        assert!(expand(r"%Temp%\..\x", &env, Dialect::Winapp2).is_err());
        assert!(expand(r"~/.cache", &env, Dialect::CleanerMl).is_err());
    }
}
