//! Names that programs keep in their resources: `@C:\App\app.dll,-101`.

/// A text in a program file's resources.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resource {
    /// The file, as written (it may hold `%variables%` and have no folder).
    pub file: String,
    pub id: u32,
}

/// What finds a text in a file's resources: the app, which judges the file's path first. None
/// when it can't be loaded.
pub trait Texts {
    fn load(&self, from: &Resource) -> Option<String>;
}

/// `@file,-id` taken apart; what comes after a `;` (a version, a comment) isn't part of it.
/// `@{package...}` is another kind, which isn't loaded.
pub fn resource(s: &str) -> Option<Resource> {
    let s = s.trim().strip_prefix('@')?;
    if s.starts_with('{') {
        return None;
    }
    let (file, rest) = s.rsplit_once(",-")?;
    let digits = rest.split(';').next()?.trim();
    let file = file.trim().trim_matches('"').trim();
    if file.is_empty() || digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(Resource {
        file: file.into(),
        id: digits.parse().ok()?,
    })
}

/// A name for people.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Name {
    /// As written, or loaded.
    Is(String),
    /// It points into a file's resources, and can't be loaded.
    Unloaded,
    /// Nothing is written.
    None,
}

/// What `written` says: itself, or the text it points to.
pub fn name(written: Option<&str>, texts: &dyn Texts) -> Name {
    let Some(s) = written.map(str::trim).filter(|s| !s.is_empty()) else {
        return Name::None;
    };
    // One `@` alone is a name like any other.
    if !s.starts_with('@') || !(s.contains(',') || s.starts_with("@{")) {
        return Name::Is(s.into());
    }
    let loaded = resource(s).and_then(|r| texts.load(&r));
    match loaded.map(|t| t.trim().to_string()) {
        Some(t) if !t.is_empty() => Name::Is(t),
        _ => Name::Unloaded,
    }
}

/// A menu's text without the mark of its access key: `&Open`, `Find && Replace`, `開く(&O)`.
pub fn without_mark(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '&' {
            if chars.peek() == Some(&'&') {
                chars.next();
                out.push('&');
            }
            continue;
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Resources of a made-up PC, by file and number.
    pub(crate) struct Made(pub &'static [(&'static str, u32, &'static str)]);

    impl Texts for Made {
        fn load(&self, from: &Resource) -> Option<String> {
            let found = self.0.iter().find(|r| (r.0, r.1) == (&from.file, from.id));
            found.map(|r| r.2.to_string())
        }
    }

    #[test]
    fn a_resource_is_a_file_and_a_number() {
        let is = |file: &str, id| {
            Some(Resource {
                file: file.into(),
                id,
            })
        };
        for (s, want) in [
            (r"@shell32.dll,-8506", is("shell32.dll", 8506)),
            (
                r"@%SystemRoot%\system32\a,b.dll,-7;v2",
                is(r"%SystemRoot%\system32\a,b.dll", 7),
            ),
            (r#"@"C:\My App\a.dll",-1"#, is(r"C:\My App\a.dll", 1)),
            ("@{Some.App_1.0?ms-resource://x/y}", None),
            ("@a.dll,7", None),
            ("@a.dll,-", None),
            ("@,-7", None),
            ("@a.dll,-7x", None),
            ("@a.dll,-99999999999", None),
            ("a.dll,-7", None),
        ] {
            assert_eq!(resource(s), want, "{s}");
        }
    }

    #[test]
    fn a_name_that_cant_be_loaded_is_told_apart() {
        let pc = Made(&[("a.dll", 1, " Example "), ("a.dll", 2, "  ")]);
        for (s, want) in [
            (Some("Example Tool"), Name::Is("Example Tool".into())),
            (Some("@a.dll,-1"), Name::Is("Example".into())),
            (Some("@a.dll,-2"), Name::Unloaded),
            (Some("@gone.dll,-1"), Name::Unloaded),
            (Some("@{App?ms-resource://a}"), Name::Unloaded),
            (Some("@home"), Name::Is("@home".into())),
            (Some("  "), Name::None),
            (None, Name::None),
        ] {
            assert_eq!(name(s, &pc), want, "{s:?}");
        }
    }

    #[test]
    fn the_access_keys_mark_goes() {
        for (s, want) in [
            ("&Open", "Open"),
            ("Find && &Replace", "Find & Replace"),
            ("End&", "End"),
            ("Open", "Open"),
        ] {
            assert_eq!(without_mark(s), want);
        }
    }
}
