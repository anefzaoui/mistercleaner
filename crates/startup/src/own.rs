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
const CARRIERS: [&str; 17] = [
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
