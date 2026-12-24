//! Whether an entry is Windows' own, or Microsoft's. The page hides those behind a tick, so this
//! errs to one side only: whatever isn't surely Windows' own is shown.
//!
//! The company is what a file says of itself, not a check of its signature. A program that lies
//! there has to have put its file where the rule wants it, for which it needs an administrator's
//! rights; the page always says how many entries it hides.

use crate::Rule;

/// What was found behind one thing an entry starts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Behind {
    /// The file, every link on the way resolved; none when it isn't there or can't be read.
    pub file: Option<String>,
    /// The company it names.
    pub company: Option<String>,
    /// What the file is given to work with (arguments, data, parameters), its variables filled in;
    /// none when that couldn't be read.
    pub given: Option<Vec<String>>,
}

/// Programs that do what they are told: their own maker says nothing of the entry.
const CARRIERS: [&str; 21] = [
    "cmd.exe",
    "powershell.exe",
    "powershell_ise.exe",
    "pwsh.exe",
    "wscript.exe",
    "cscript.exe",
    "mshta.exe",
    "rundll32.exe",
    "regsvr32.exe",
    "msiexec.exe",
    "svchost.exe",
    "dllhost.exe",
    "taskhostw.exe",
    "conhost.exe",
    "explorer.exe",
    "forfiles.exe",
    "installutil.exe",
    "dotnet.exe",
    // .NET's loader, for a class whose own file isn't known.
    "mscoree.dll",
    // Runs a class's script.
    "scrobj.dll",
    // Starts the program in its service's parameters.
    "srvany.exe",
];

/// Whether an entry with `rule` can turn out to be Windows' own once its files are known.
pub fn may_be_own(rule: Rule) -> bool {
    !matches!(
        rule,
        Rule::Task {
            in_windows_folder: false
        }
    )
}

/// Whether an entry with `rule` is Windows' own, by everything that is `behind` it. `windows` is
/// Windows' folder (`C:\Windows`).
pub fn is_own(rule: Rule, behind: &[Behind], windows: Option<&str>) -> bool {
    let inside = |b: &Behind| {
        let (Some(file), Some(windows)) = (&b.file, windows) else {
            return false;
        };
        in_windows(file, windows)
    };
    !behind.is_empty()
        && behind.iter().all(|b| {
            microsofts(b)
                && b.given
                    .as_ref()
                    .is_some_and(|g| !g.iter().any(|text| names_outside(text, windows)))
                && match rule {
                    Rule::Task { in_windows_folder } => in_windows_folder && inside(b),
                    Rule::Menu => inside(b),
                    Rule::Service => true,
                }
        })
}

/// Whether the file names Microsoft, and isn't one that only carries out what it is given.
fn microsofts(b: &Behind) -> bool {
    let (Some(file), Some(company)) = (&b.file, &b.company) else {
        return false;
    };
    let name = file.rsplit(['\\', '/']).next().unwrap_or(file);
    let company = company.trim().to_lowercase();
    (company == "microsoft" || company.starts_with("microsoft "))
        && !CARRIERS.iter().any(|c| name.eq_ignore_ascii_case(c))
}

/// Whether `file` is in Windows' folder. Compared as text: `file` is a resolved path, and one
/// spelled in another way (a short name, a prefix) counts as outside, which only shows the entry.
/// Windows' folder for temporary files is open to every program.
fn in_windows(file: &str, windows: &str) -> bool {
    let low = |s: &str| s.replace('/', "\\").to_lowercase();
    let (file, windows) = (low(file), low(windows));
    let Some(rest) = file
        .strip_prefix(windows.trim_end_matches('\\'))
        .and_then(|r| r.strip_prefix('\\'))
    else {
        return false;
    };
    !rest.starts_with(r"temp\") && !rest.split('\\').any(|p| p == "..")
}

/// Whether `text` (arguments, data) names a file that isn't surely in Windows' folder: a whole
/// path, one from a drive's or a share's root, one that goes up, one with a variable that has no
/// value, an address. Not recognised, since the text doesn't say where they are: a bare name
/// (`a.dll`) and a path that starts with a folder's name (`App\a.dll`).
fn names_outside(text: &str, windows: Option<&str>) -> bool {
    let low = text.to_lowercase();
    if ["://", r"..\", "../"].iter().any(|s| low.contains(s)) || has_variable(&low) {
        return true;
    }
    let windows = windows.map(|w| w.trim_end_matches('\\').to_lowercase());
    let mut before: Option<char> = None;
    let mut at = 0;
    while let Some(c) = low[at..].chars().next() {
        let rest = &low[at..];
        let drive = c.is_ascii_alphabetic()
            && rest[1..].starts_with(':')
            && !before.is_some_and(char::is_alphanumeric);
        let mut step = c.len_utf8();
        if drive {
            let after = &rest[2..];
            let ends = after.is_empty()
                || after.starts_with(|c: char| c.is_whitespace() || matches!(c, '"' | '\''));
            // `/a:x` is a switch.
            let switch = matches!(before, Some('/' | '-')) && !after.starts_with(['\\', '/']);
            if !ends && !switch {
                match windows.as_deref().filter(|w| is_below(rest, w)) {
                    Some(w) => step = w.len(),
                    None => return true,
                }
            } else {
                step = 2;
            }
        } else {
            let starts = before.is_none_or(|b| b.is_whitespace() || "\"'=,;:(<>|&".contains(b));
            if starts && (c == '\\' || (c == '/' && is_rooted(&rest[1..], before))) {
                return true;
            }
        }
        before = low[at..at + step].chars().next_back();
        at += step;
    }
    false
}

/// Whether what follows a `/` is the rest of a path (`/App/a.dll`, `//server`) and not a switch
/// (`/quiet`, `/file:C:\a`). `before` is what stands before the `/`: within quotes a blank is part
/// of the path. Two switches in one (`/a/b`) count as a path, which only shows the entry.
fn is_rooted(rest: &str, before: Option<char>) -> bool {
    let quote = before.filter(|b| matches!(b, '"' | '\''));
    let ends = |c: char| match quote {
        Some(q) => c == q || matches!(c, ':' | '='),
        None => c.is_whitespace() || "\"':=,;".contains(c),
    };
    let word = rest.split(ends).next().unwrap_or_default();
    word.contains(['/', '\\'])
}

/// Whether the path at the start of `rest` is Windows' folder or in it, but not in its folder for
/// temporary files. Both in lower case. A blank after the folder may belong to another folder's name.
fn is_below(rest: &str, windows: &str) -> bool {
    let rest = rest.replace('/', "\\");
    let Some(after) = rest.strip_prefix(windows) else {
        return false;
    };
    match after.strip_prefix('\\') {
        Some(more) => {
            let ends = |c: char| c.is_whitespace() || "\\\"',;".contains(c);
            let first = more.split(ends).next().unwrap_or_default();
            // Windows drops the dots at a name's end; `.` and nothing are the same folder again.
            match first.trim_end_matches('.') {
                "temp" => false,
                "" => first.is_empty() && !more.starts_with('\\'),
                _ => true,
            }
        }
        None => after.is_empty() || after.starts_with(['"', '\'', ',', ';']),
    }
}

/// Whether a `%name%` is left in `text`: a variable without a value. `%1` and `%*` are the file
/// that is clicked.
fn has_variable(text: &str) -> bool {
    text.split('%')
        .skip(1)
        .zip(text.split('%').skip(2))
        .any(|(name, _)| {
            name.len() > 1
                && name
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '(' | ')'))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: Option<&str> = Some(r"C:\Windows");
    const TASK: Rule = Rule::Task {
        in_windows_folder: true,
    };

    fn at(file: &str, company: &str) -> Behind {
        Behind {
            file: Some(file.into()),
            company: Some(company.into()),
            given: Some(Vec::new()),
        }
    }

    fn given(file: &str, given: &str) -> Behind {
        Behind {
            given: Some(vec![given.into()]),
            ..at(file, "Microsoft Corporation")
        }
    }

    #[test]
    fn a_task_is_windows_own_by_its_folder_and_every_file() {
        let own = at(r"C:\WINDOWS\System32\a.exe", "Microsoft Corporation");
        let other = at(r"C:\Program Files\App\a.exe", "Microsoft Corporation");
        assert!(is_own(TASK, std::slice::from_ref(&own), WINDOWS));
        let elsewhere = Rule::Task {
            in_windows_folder: false,
        };
        assert!(!is_own(elsewhere, std::slice::from_ref(&own), WINDOWS));
        assert!(may_be_own(TASK) && !may_be_own(elsewhere));
        assert!(!is_own(TASK, &[own.clone(), other], WINDOWS));
        assert!(!is_own(TASK, &[own.clone(), Behind::default()], WINDOWS));
        assert!(!is_own(TASK, &[], WINDOWS), "nothing is known of it");
        assert!(!is_own(TASK, &[own], None));
    }

    #[test]
    fn any_doubt_shows_the_entry() {
        for (file, company) in [
            (r"C:\Windows\System32\a.exe", "Example Ltd"),
            (r"C:\Windows\System32\a.exe", "Microsoftish"),
            (r"C:\Windows\System32\a.exe", "Not Microsoft Corporation"),
            (r"C:\Windows\System32\CMD.exe", "Microsoft Corporation"),
            (r"C:\Windows\System32\svchost.exe", "Microsoft Corporation"),
            (r"C:\Windows\Temp\a.exe", "Microsoft Corporation"),
            (r"C:\Windows\..\a.exe", "Microsoft Corporation"),
            (r"C:\Windows2\a.exe", "Microsoft Corporation"),
            (r"C:\WINDOW~1\a.exe", "Microsoft Corporation"),
            (r"\\?\C:\Windows\a.exe", "Microsoft Corporation"),
        ] {
            assert!(!is_own(Rule::Menu, &[at(file, company)], WINDOWS), "{file}");
        }
        let nameless = Behind {
            file: Some(r"C:\Windows\a.exe".into()),
            company: None,
            given: Some(Vec::new()),
        };
        assert!(!is_own(Rule::Menu, &[nameless], WINDOWS));
    }

    /// Microsoft's programs that run what others wrote.
    #[test]
    fn a_carrier_is_never_windows_own() {
        for name in ["mscoree.dll", "scrobj.dll", "dotnet.exe", "SrvAny.exe"] {
            let file = format!(r"C:\Windows\System32\{name}");
            for rule in [TASK, Rule::Menu, Rule::Service] {
                let behind = [at(&file, "Microsoft Corporation")];
                assert!(!is_own(rule, &behind, WINDOWS), "{name}");
            }
        }
    }

    #[test]
    fn an_entry_that_is_given_a_file_outside_windows_is_shown() {
        let own = |text: &str| {
            let behind = [given(r"C:\Windows\System32\a.exe", text)];
            is_own(Rule::Service, &behind, WINDOWS)
        };
        for text in [
            r"C:\App\a.dll",
            r#"/run "c:/App/a.dll" /quiet"#,
            r"/file:C:\App\a.dll",
            r"/x=D:a.cmd",
            r"\\server\share\a.dll",
            "//server/share/a.dll",
            "https://example.com/a.ps1",
            r"file:///C:/App/a.dll",
            r"\App\a.dll",
            r"..\..\App\a.dll",
            r"C:\Windows\..\App\a.dll",
            r"C:\Windows\Temp\a.dll",
            r"C:\Windows\.\Temp\a.dll",
            r"C:\Windows\\Temp\a.dll",
            r"C:\Windows\Temp.\a.dll",
            r"C:\Windows\Temp",
            "/App/a.dll",
            r"/x /App\a.dll",
            r#"/x "/My App/a.dll""#,
            r"C:\Windows2\a.dll",
            r"C:\Windows\a.dll;C:\App\b.dll",
            r"%SOMEWHERE%\a.dll",
            r"é:\a C:\é.dll",
        ] {
            assert!(!own(text), "{text}");
        }
        for text in [
            "",
            "/svc",
            "-c -h -o -$",
            "/autoclean /d C:",
            r"-k netsvcs -p",
            r"C:\Windows\System32\b.dll,Entry",
            r#""c:/windows/system32/b.dll" "%1" %*"#,
            r"C:\WINDOWS",
            r"C:\Windows\",
            r#"/file:"C:\Windows\System32\b.dll" /q"#,
            "/out=C:/Windows/b.txt",
            // Not recognised: where they are isn't known.
            "a.dll",
            r"App\a.dll",
        ] {
            assert!(own(text), "{text}");
        }
        let mut unread = given(r"C:\Windows\System32\a.exe", "");
        unread.given = None;
        assert!(!is_own(Rule::Service, &[unread], WINDOWS), "not known");
    }

    /// Microsoft's services aren't all in Windows' folder; an interpreter is nobody's.
    #[test]
    fn a_service_goes_by_the_company_alone() {
        let own = |b| is_own(Rule::Service, &[b], WINDOWS);
        assert!(own(at(
            r"C:\Program Files\X\x.exe",
            "Microsoft Corporation"
        )));
        assert!(!own(at(r"C:\Program Files\X\x.exe", "Example Ltd")));
        assert!(!own(at(
            r"C:\Windows\System32\cmd.exe",
            "Microsoft Corporation"
        )));
        assert!(!own(Behind::default()));
    }
}
