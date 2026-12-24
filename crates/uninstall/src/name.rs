//! Names of programs, publishers and folders, made fit to compare. A name is weak proof: what is
//! found by its name alone is never ticked, and a name that could mean two programs means none.

/// Names too common to say whose a folder or key is, as [`key`] gives them.
const COMMON: [&str; 68] = [
    "app",
    "application",
    "applicationdata",
    "applications",
    "apps",
    "backup",
    "backups",
    "bin",
    "cache",
    "caches",
    "classes",
    "clients",
    "common",
    "commonfiles",
    "config",
    "data",
    "default",
    "desktop",
    "documents",
    "downloads",
    "drivers",
    "fonts",
    "game",
    "games",
    "install",
    "installer",
    "installshieldinstallationinformation",
    "local",
    "locallow",
    "logs",
    "media",
    "microsoft",
    "mozilla",
    "music",
    "network",
    "odbc",
    "packagecache",
    "packages",
    "pictures",
    "player",
    "plugins",
    "policies",
    "program",
    "programdata",
    "programfiles",
    "programs",
    "publishers",
    "regid",
    "registeredapplications",
    "roaming",
    "server",
    "service",
    "settings",
    "setup",
    "shared",
    "software",
    "startmenu",
    "system",
    "temp",
    "templates",
    "tools",
    "uninstall",
    "update",
    "updater",
    "user",
    "windows",
    "windowsapps",
    "wow6432node",
];

/// What a company adds to its name.
const COMPANY: [&str; 17] = [
    "ab",
    "ag",
    "bv",
    "co",
    "company",
    "corp",
    "corporation",
    "gmbh",
    "inc",
    "incorporated",
    "kg",
    "limited",
    "llc",
    "ltd",
    "oy",
    "sa",
    "srl",
];

/// The shortest name that is looked for.
const SHORTEST: usize = 3;

/// A name's letters, digits, `+` and `#`, in lower case: `Foo-Bar 2` and `foobar2` are one name,
/// `Edit` and `Edit++` two.
pub fn key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '+' | '#'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// A program's name without its version and what is in brackets: `Foo 2.1 (64-bit)` is `foo`.
pub fn base(name: &str) -> String {
    let mut depth = 0usize;
    let plain: String = name
        .chars()
        .filter(|c| {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' => depth = depth.saturating_sub(1),
                _ => return depth == 0,
            }
            false
        })
        .collect();
    let words = plain.split_whitespace().enumerate();
    let kept: Vec<&str> = words
        .filter(|(n, w)| *n == 0 || !is_version(w))
        .map(|(_, w)| w)
        .collect();
    key(&kept.join(" "))
}

/// `2.1`, `v3`, `2024`, `x64`, `64-bit`.
fn is_version(word: &str) -> bool {
    let word = word.to_lowercase();
    if [
        "x64", "x86", "amd64", "arm64", "64-bit", "32-bit", "version", "-",
    ]
    .contains(&word.as_str())
    {
        return true;
    }
    let number = word.strip_prefix('v').unwrap_or(&word);
    number.starts_with(|c: char| c.is_ascii_digit())
        && number
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | ',' | '-' | '_'))
}

/// A publisher's name without the kind of company it is.
pub fn publisher(name: &str) -> String {
    let words: Vec<&str> = name.split([' ', ',']).filter(|w| !w.is_empty()).collect();
    let mut n = words.len();
    while n > 1 && COMPANY.contains(&key(words[n - 1]).as_str()) {
        n -= 1;
    }
    key(&words[..n].join(" "))
}

/// Whether a name, as [`key`] gives it, says whose something is.
pub fn says_whose(key: &str) -> bool {
    key.chars().count() >= SHORTEST && !COMMON.contains(&key)
}

/// Whether two names, as [`key`] or [`publisher`] gives them, could be the same one's: one begins with
/// the other (`Acme`, `Acme Software`).
pub fn near(one: &str, other: &str) -> bool {
    let begins = one.starts_with(other) || other.starts_with(one);
    one == other || (begins && says_whose(one) && says_whose(other))
}

/// Whether a folder's name is a program's: one begins with the other (`VLC`, `VLC media player`).
pub fn fits(folder: &str, program: &str) -> bool {
    let (folder, base, whole) = (key(folder), base(program), key(program));
    says_whose(&folder)
        && says_whose(&base)
        && (whole.starts_with(&folder) || folder.starts_with(&base))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_compare_by_what_they_say() {
        assert_eq!(key("Foo-Bar_2 "), "foobar2");
        assert_ne!(key("Edit++"), key("Edit"));
        for (name, is) in [
            ("Foo 2.1 (64-bit)", "foo"),
            ("Foo Player v3 x64", "fooplayer"),
            ("7-Zip 23.01 (x64)", "7zip"),
            ("2048", "2048"),
            ("Office 2019", "office"),
            ("Foo (beta", "foo"),
            ("Föö – Größe", "föögröße"),
        ] {
            assert_eq!(base(name), is, "{name}");
        }
        assert_eq!(publisher("Example Tools, Inc."), "exampletools");
        assert_eq!(publisher("Example Co., Ltd."), "example");
        assert_eq!(publisher("Ltd"), "ltd", "something stays");
    }

    #[test]
    fn common_and_short_names_say_nothing() {
        for name in [
            "Common Files",
            "Temp",
            "Microsoft",
            "R",
            "",
            "...",
            "Package Cache",
        ] {
            assert!(!says_whose(&key(name)), "{name}");
        }
        assert!(says_whose("foo"));
        let mut sorted = COMMON;
        sorted.sort_unstable();
        assert_eq!(sorted, COMMON, "each once, in order");
    }

    #[test]
    fn near_names() {
        assert!(near("acme", "acmesoftware") && near("acmesoftware", "acme"));
        assert!(near("r", "r") && !near("r", "rfoo"));
        assert!(!near("acme", "ace") && !near("system", "systemfoo"));
    }

    #[test]
    fn a_folder_for_a_program() {
        assert!(fits("VLC", "VLC media player"));
        assert!(fits("Foo Player 3", "Foo Player 3.1 (x64)"));
        assert!(!fits("Tools", "Tools for Foo"), "a common name");
        assert!(!fits("Bar", "Foo"));
        assert!(!fits("Xy", "Xyz"), "too short");
    }
}
