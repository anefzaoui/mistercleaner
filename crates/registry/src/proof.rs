//! When an entry is listed, and when it may be ticked by itself: one place decides both
//! ([`Judge::decide`]). A tick needs proof, so an entry starts without one. It is proven when
//! everything in it was understood, every path in it is surely missing, and none of them can be
//! Windows' own, on another disk or in another place than its text says.

use mcl_changes::{NamedValue, RegValue};

use crate::text::{is_clean, low, may_mean_another, text, unquoted, within};
use crate::{Doubt, Pc, There};

/// The variables that Windows sets itself and that mean the same for every account.
const FOR_ALL: [&str; 12] = [
    "systemroot",
    "windir",
    "systemdrive",
    "programfiles",
    "programfiles(x86)",
    "programw6432",
    "commonprogramfiles",
    "commonprogramfiles(x86)",
    "commonprogramw6432",
    "programdata",
    "allusersprofile",
    "public",
];

/// The endings of what Windows starts by exactly the name that is written. For another name it may
/// look for more files than are asked for here: `sync` can be `sync.cmd`.
const PROGRAMS: [&str; 8] = ["exe", "com", "bat", "cmd", "scr", "pif", "lnk", "msc"];

/// Folders that Windows has or may have, wherever they are, besides those named `Windows...` and
/// `Microsoft...`. "IIS" holds Microsoft's additions to the web server, as its documentation says.
/// "RUXIM" is a folder of Windows Update's: Microsoft names only the files in it (KB5001716).
const OF_WINDOWS: [&str; 9] = [
    "dvd maker",
    "hyper-v",
    "iis",
    "internet explorer",
    "modifiablewindowsapps",
    "msbuild",
    "reference assemblies",
    "ruxim",
    "uninstall information",
];

/// Folders of Windows' own in the folder given first.
const OF_WINDOWS_IN: [(&str, &[&str]); 2] = [
    (
        "common files",
        &["designer", "odbc", "services", "speechengines", "system"],
    ),
    ("local", &["packages"]),
];

/// The entry holds something that is there, or may be: it stays.
pub(crate) struct Stays;

/// What a text names, and what isn't sure about it.
#[derive(Debug, Default)]
pub(crate) struct Named {
    /// The paths in it, as they are written.
    pub paths: Vec<String>,
    /// What it could name instead. When one of these isn't missing, the text isn't understood.
    pub near: Vec<String>,
    pub doubt: Option<Doubt>,
}

impl Named {
    /// A path and nothing else: a value's name, or a folder that was worked out.
    pub fn path(path: &str) -> Named {
        Named {
            paths: vec![path.to_owned()],
            ..Named::default()
        }
    }

    fn unclear() -> Named {
        Named {
            doubt: Some(Doubt::NotUnderstood),
            ..Named::default()
        }
    }

    /// Whether it names a program with its ending.
    pub fn has_program_ending(&self) -> bool {
        self.paths.iter().any(|path| {
            path.rsplit_once('.')
                .is_some_and(|(_, end)| PROGRAMS.iter().any(|p| end.eq_ignore_ascii_case(p)))
        })
    }

    /// What a value holds, whatever its name is.
    pub fn value(value: &NamedValue) -> Named {
        let mut named = Named::data(&value.value);
        if value.name.contains(['\\', '/', '%']) {
            named.doubt = Some(Doubt::NotUnderstood);
        }
        named
    }

    pub fn data(value: &RegValue) -> Named {
        const QWORD: u32 = 11;
        if value.kind == RegValue::DWORD
            || value.kind == QWORD
            || value.data.iter().all(|b| *b == 0)
        {
            return Named::default();
        }
        let Some(text) = text(value) else {
            return Named::unclear();
        };
        let mut named = Named::text(&text);
        // Windows fills variables in only where the value says so; not every program knows.
        let filled_in = value.kind == RegValue::EXPAND_SZ || !text.contains('%');
        if !is_clean(value) || !filled_in {
            named.doubt = named.doubt.or(Some(Doubt::NotUnderstood));
        }
        named
    }

    /// The paths in a text: one alone, one with arguments or an icon's number behind it, or a
    /// list with `;`.
    fn text(text: &str) -> Named {
        let web = ["http://", "https://"]
            .iter()
            .any(|start| text.to_ascii_lowercase().starts_with(start));
        if web && !text.contains(char::is_whitespace) {
            return Named::default();
        }
        if let Some(rest) = text.strip_prefix('"') {
            let Some((path, rest)) = rest.split_once('"') else {
                return Named::unclear();
            };
            let mut named = Named::path(path.trim());
            named.near.push(format!("{}.exe", path.trim()));
            let apart = rest.is_empty() || rest.starts_with([' ', '\t', ',']);
            if !is_whole_path(path) || !apart || !is_plain_rest(rest) {
                named.doubt = Some(Doubt::NotUnderstood);
            }
            return named;
        }
        if !is_whole_path(text) {
            return if is_plain(text) {
                Named::default()
            } else {
                Named::unclear()
            };
        }
        let parts: Vec<&str> = text.split(';').map(str::trim).collect();
        if parts.len() == 1 {
            return Named::unquoted(text);
        }
        let mut all = Named::default();
        if !parts.iter().all(|p| p.is_empty() || is_whole_path(p)) {
            // One path, with a `;` in it.
            all.paths.push(text.to_owned());
        }
        for part in parts.into_iter().filter(|p| !p.is_empty()) {
            let one = if is_whole_path(part) {
                Named::unquoted(part)
            } else {
                Named::unclear()
            };
            all.paths.extend(one.paths);
            all.near.extend(one.near);
            all.doubt = all.doubt.or(one.doubt);
        }
        all
    }

    /// A text that starts with a whole path, without quotes: where that ends is a guess.
    fn unquoted(text: &str) -> Named {
        let mut named = Named::default();
        // Each file it can start with, as far as an ending shows it.
        let files: Vec<&str> = ends_of_files(text).map(|end| &text[..end]).collect();
        let rest = files.first().map_or("", |file| &text[file.len()..]);
        if files.len() > 1 {
            named.doubt = Some(Doubt::OddPath);
        } else if !is_plain_rest(rest) || files.first().unwrap_or(&text).contains('/') {
            named.doubt = Some(Doubt::NotUnderstood);
        }
        if files.is_empty() || !(rest.is_empty() || rest.contains(['/', ','])) {
            named.paths.push(text.to_owned());
        }
        named.paths.extend(files.iter().map(|f| (*f).to_owned()));
        // A program whose ending isn't written can end at every blank: `C:\Tools\sync job.exe` is
        // `sync.cmd` with an argument too.
        let last = text.rfind('\\').unwrap_or(0);
        for (at, _) in text.match_indices(char::is_whitespace) {
            let ends = PROGRAMS.iter().map(|end| format!("{}.{end}", &text[..at]));
            named.near.extend(ends);
            if at > last && files.is_empty() {
                named.near.push(text[..at].to_owned());
            }
        }
        named.near.push(format!("{text}.exe"));
        if files.is_empty() && [" -", " /"].iter().any(|a| text[last..].contains(a)) {
            named.doubt = Some(Doubt::NotUnderstood);
        }
        named
    }
}

/// Where a file's name can end in `text`: behind an ending (`.exe`, `.dll`) with nothing or a
/// blank, `,` or `;` after it.
fn ends_of_files(text: &str) -> impl Iterator<Item = usize> {
    let mut ends = Vec::new();
    for (dot, _) in text.match_indices('.') {
        let rest = &text[dot + 1..];
        let len = rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .unwrap_or(rest.len());
        let ending = is_ending(&rest[..len]);
        let next = rest[len..].chars().next();
        if ending && next.is_none_or(|c| c.is_whitespace() || matches!(c, ',' | ';')) {
            ends.push(dot + 1 + len);
        }
    }
    ends.into_iter()
}

fn is_ending(s: &str) -> bool {
    (1..=4).contains(&s.len())
        && s.starts_with(|c: char| c.is_ascii_alphabetic())
        && s.chars().all(|c| c.is_ascii_alphanumeric())
}

/// Whether what follows a path is an icon's number, or arguments that name nothing.
fn is_plain_rest(rest: &str) -> bool {
    let rest = rest.trim();
    if let Some(number) = rest.strip_prefix(',') {
        return number.trim().parse::<i64>().is_ok();
    }
    rest.split_whitespace()
        .all(|word| is_plain(word.trim_start_matches(['/', '-'])))
}

/// Whether a text names nothing: words and numbers, without anything a path, a variable or the
/// name of a file or a class has.
fn is_plain(text: &str) -> bool {
    !text.contains([
        '\\', '/', ':', '%', '"', '{', '}', '<', '>', '|', '*', '?', ';',
    ]) && !text.chars().any(char::is_control)
        && !text.split([' ', ',', '=']).any(|word| {
            word.rsplit_once('.')
                .is_some_and(|(name, ending)| !name.is_empty() && is_ending(ending))
        })
}

/// Whether `s` starts as a whole path does: a drive, another computer, or a variable.
fn is_whole_path(s: &str) -> bool {
    let start: Vec<char> = s.trim().chars().take(3).collect();
    match start[..] {
        [drive, ':', '\\' | '/'] => drive.is_ascii_alphabetic(),
        ['\\', '\\', ..] => true,
        ['%', ..] => s.matches('%').count() > 1,
        _ => false,
    }
}

/// Asks a PC about what one entry names.
pub(crate) struct Judge<'a> {
    pub pc: &'a dyn Pc,
    /// The entry is everyone's: a variable of the account that scans says nothing about it.
    pub everyones: bool,
    /// The entry goes with the account to other PCs: what is missing here may be there.
    pub roams: bool,
}

impl Judge<'_> {
    /// Whether an entry that holds `named` is listed, and what speaks against ticking it: this is
    /// the only place that says "nothing". `more` is what the check itself has against it. When
    /// one of its paths isn't missing, the entry [`Stays`], or has the doubt `there`.
    pub fn decide(
        &self,
        named: &[Named],
        there: Option<Doubt>,
        more: &[Doubt],
    ) -> Result<Option<Doubt>, Stays> {
        let mut doubts = more.to_vec();
        doubts.extend(self.roams.then_some(Doubt::Roaming));
        let mut proven = 0;
        for one in named {
            doubts.extend(one.doubt);
            for path in &one.paths {
                if self.missing(path) {
                    doubts.extend(self.doubt(path));
                    proven += 1;
                } else {
                    doubts.push(there.ok_or(Stays)?);
                }
            }
            if !one.near.iter().all(|path| self.missing(path)) {
                doubts.push(Doubt::NotUnderstood);
            }
        }
        if proven == 0 {
            doubts.push(Doubt::NotUnderstood);
        }
        Ok(doubts.into_iter().min())
    }

    /// Whether surely nothing is at `path`, whatever folder its text can mean.
    pub fn missing(&self, path: &str) -> bool {
        self.all_missing(path, |p| self.pc.at(p))
    }

    /// Whether what `command` starts is surely missing.
    pub fn starts_nothing(&self, command: &str) -> bool {
        self.all_missing(command, |c| self.pc.program(c))
    }

    fn all_missing(&self, written: &str, ask: impl Fn(&str) -> There) -> bool {
        let spellings = self.spellings(written);
        !spellings.is_empty() && spellings.iter().all(|s| ask(s) == There::Missing)
    }

    /// Every spelling `written`, a path or a command line, can mean. None when it has a variable
    /// that nobody knows, or in everyone's entry one that isn't the same for every account.
    fn spellings(&self, written: &str) -> Vec<String> {
        if self.everyones && !only_windows_variables(written) {
            return Vec::new();
        }
        let two = self.pc.two_views();
        let mut all = vec![written.to_owned()];
        if two {
            // A 32-bit program means its own folders by these names.
            for name in ["ProgramFiles", "CommonProgramFiles"] {
                let other = replaced(written, &format!("%{name}%"), &format!("%{name}(x86)%"));
                all.extend(other);
            }
        }
        let mut all: Vec<String> = all.iter().map(|s| self.pc.expand(s)).collect();
        if all.iter().any(|s| s.matches('%').count() > 1) {
            return Vec::new();
        }
        if two && let Some(windows) = self.pc.windows() {
            let windows = windows.trim_end_matches('\\');
            let system = |name: &str| format!(r"{windows}\{name}\");
            for s in &mut all {
                // The real System32, as a 32-bit program names it.
                if let Some(real) = replaced(s, &system("Sysnative"), &system("System32")) {
                    *s = real;
                }
            }
            let other: Vec<String> = all
                .iter()
                .filter_map(|s| replaced(s, &system("System32"), &system("SysWOW64")))
                .collect();
            all.extend(other);
        }
        all
    }

    /// What speaks against a tick for an entry that names `path`, which is missing.
    fn doubt(&self, path: &str) -> Option<Doubt> {
        let Some(windows) = self.pc.windows() else {
            return Some(Doubt::Windows);
        };
        let doubts = self.spellings(path);
        let doubts = doubts.iter().filter_map(|s| doubt_of(s, &low(&windows)));
        // Another variable is known as it was when this program started, not as it is now.
        let old = (!only_windows_variables(path)).then_some(Doubt::NotUnderstood);
        doubts.chain(old).min()
    }
}

/// Whether every variable in `written` is one of [`FOR_ALL`].
fn only_windows_variables(written: &str) -> bool {
    let mut names = written.split('%').skip(1).step_by(2);
    written.matches('%').count() < 2
        || names.all(|name| FOR_ALL.contains(&name.to_lowercase().as_str()))
}

/// What speaks against `path`, whole and with its variables filled in; `windows`: Windows' folder
/// as [`low`] gives it.
fn doubt_of(path: &str, windows: &str) -> Option<Doubt> {
    let path = low(path);
    let sure = !path.contains(['"', '<', '>', '|', '*', '?', '%'])
        && !path.chars().any(char::is_control)
        && path.matches(':').count() == 1;
    if may_mean_another(&path) {
        Some(Doubt::OddPath)
    } else if within(&path, windows) || can_be_windows_own(&path) {
        Some(Doubt::Windows)
    } else if path.get(..2) != windows.get(..2) {
        Some(Doubt::OtherDrive)
    } else if !sure {
        Some(Doubt::NotUnderstood)
    } else {
        None
    }
}

/// Whether `path` ([`low`]) goes through a folder that Windows has or may have, or is one.
fn can_be_windows_own(path: &str) -> bool {
    let parts: Vec<&str> = path.split('\\').skip(1).collect();
    parts.iter().enumerate().any(|(n, part)| {
        let above = n.checked_sub(1).map(|n| parts[n]);
        ["windows", "microsoft"].iter().any(|w| part.starts_with(w))
            || OF_WINDOWS.contains(part)
            || OF_WINDOWS_IN
                .iter()
                .any(|(folder, own)| above == Some(*folder) && own.contains(part))
    })
}

/// Whether `path` is in a folder for temporary files, or is one.
pub(crate) fn is_temporary(path: &str, pc: &dyn Pc) -> bool {
    let path = low(&pc.expand(path));
    path.split('\\').any(|part| part == "temp" || part == "tmp")
}

/// The folders that `paths` are in; none when one of them is at its drive's top.
pub(crate) fn folders(paths: &[String], pc: &dyn Pc) -> Option<Vec<String>> {
    let folder = |path: &String| {
        let folder = crate::text::folder_of(path)?;
        // `%SystemDrive%` is a drive's top too.
        (pc.expand(folder).trim_end_matches('\\').len() > 2).then(|| folder.to_owned())
    };
    paths.iter().map(folder).collect()
}

/// The path that is all of `text`, quotes aside: none when there is more, or no telling.
pub(crate) fn only_path(text: &str) -> Option<&str> {
    let path = unquoted(text);
    let more = path.contains(['"', ';']) || ends_of_files(path).any(|end| end < path.len());
    (!more).then_some(path)
}

/// `s` with every `from` in it, in any case and with `/` or `\`, as `to`; none when it has none.
fn replaced(s: &str, from: &str, to: &str) -> Option<String> {
    let mut out = String::new();
    let mut rest = s;
    let same = |a: char, b: char| {
        a == b || (matches!(a, '/' | '\\') && b == '\\') || a.to_lowercase().eq(b.to_lowercase())
    };
    let mut any = false;
    while let Some(c) = rest.chars().next() {
        let mut here = rest.chars();
        if from
            .chars()
            .all(|f| here.next().is_some_and(|c| same(c, f)))
        {
            out.push_str(to);
            rest = here.as_str();
            any = true;
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    any.then_some(out)
}
