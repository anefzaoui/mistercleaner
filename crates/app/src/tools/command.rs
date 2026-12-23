//! The program a command line starts: what the Run keys, a shortcut or a scheduled task hold,
//! read as Windows reads it, without starting or asking anything outside this PC.

use std::path::{Path, PathBuf};

use super::{Found, Pc, local_file};
use crate::appicons::expand;

/// The file endings a command's program may have; without one, `.exe` is meant.
const PROGRAMS: [&str; 7] = ["exe", "com", "bat", "cmd", "scr", "msc", "lnk"];

/// The most places a command line without quotes is cut at to find its program.
const MOST_CUTS: usize = 64;

/// The file that a command line starts. For `rundll32` it is the library it is given: that is
/// whose entry it is; `rundll32` itself only carries it.
pub fn program(command: &str, pc: &dyn Pc) -> Found {
    let command = expand(command, &|n| pc.env(n));
    let command = command.trim();
    let (found, args) = first(command, pc);
    if let Found::File(p) = &found
        && p.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("rundll32.exe"))
        && let Some(lib) = library(args)
    {
        // A library that isn't there says more than the carrier that is.
        return match in_windows(&lib, pc) {
            Found::NoFile => found,
            other => other,
        };
    }
    found
}

/// The program at the start of `command`, and what follows it.
fn first<'a>(command: &'a str, pc: &dyn Pc) -> (Found, &'a str) {
    if command.is_empty() {
        return (Found::NoFile, "");
    }
    if let Some(rest) = command.strip_prefix('"') {
        let (path, args) = rest.split_once('"').unwrap_or((rest, ""));
        return (in_windows(path, pc), args);
    }
    // Without quotes, Windows tries the text up to each blank in turn: `C:\Program Files\a.exe -x`
    // is "C:\Program", then "C:\Program Files\a.exe".
    let cuts = command
        .char_indices()
        .filter(|(_, c)| c.is_whitespace())
        .map(|(i, _)| i)
        .take(MOST_CUTS)
        .chain([command.len()]);
    let mut nothing = Found::Missing;
    for (n, cut) in cuts.enumerate() {
        let (path, args) = command.split_at(cut);
        match in_windows(path, pc) {
            Found::Missing | Found::NoFile => {}
            // The first cut tells which computer the command is on; a longer one may hold a
            // second path (`C:\gone.exe \\server\x`), which isn't the program's.
            Found::Elsewhere => {
                let whole = path.starts_with(['\\', '/']) || path.get(1..2) == Some(":");
                if n == 0 && whole {
                    nothing = Found::Elsewhere;
                }
            }
            found => return (found, args),
        }
    }
    (nothing, "")
}

/// The file `path` names: a whole path, or a program's bare name, looked for where Windows looks
/// (its App Paths entry, System32, the Windows folder). Without an ending, `.exe` is tried too.
fn in_windows(path: &str, pc: &dyn Pc) -> Found {
    let path = path.trim();
    if path.is_empty() {
        return Found::NoFile;
    }
    let bare = !path.contains(['\\', '/', ':']);
    let named = |p: &Path| -> Found {
        match local_file(p, pc) {
            Found::Missing if !has_ending(p) => {
                let mut exe = p.as_os_str().to_os_string();
                exe.push(".exe");
                local_file(Path::new(&exe), pc)
            }
            other => other,
        }
    };
    if !bare {
        return named(Path::new(path));
    }
    if path == "." || path == ".." {
        return Found::NoFile;
    }
    let with_exe = if has_ending(Path::new(path)) {
        path.to_string()
    } else {
        format!("{path}.exe")
    };
    if let Some(p) = pc.app_path(&with_exe) {
        let p = expand(p.trim().trim_matches('"'), &|n| pc.env(n));
        let found = local_file(Path::new(&p), pc);
        if found != Found::Missing {
            return found;
        }
    }
    let Some(root) = pc.env("SystemRoot").map(PathBuf::from) else {
        return Found::Missing;
    };
    for dir in [root.join("System32"), root] {
        let found = named(&dir.join(path));
        if found != Found::Missing {
            return found;
        }
    }
    Found::Missing
}

fn has_ending(p: &Path) -> bool {
    p.extension().is_some_and(|x| {
        let x = x.to_string_lossy();
        PROGRAMS.iter().any(|e| x.eq_ignore_ascii_case(e)) || x.eq_ignore_ascii_case("dll")
    })
}

/// The library `rundll32` is given: `"C:\a b\x.dll",Entry`, `x.dll,Entry` or `x.dll Entry`.
fn library(args: &str) -> Option<String> {
    let args = args.trim_start();
    let lib = match args.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        None => args.split([',', ' ', '\t']).next()?,
    };
    let lib = lib.trim();
    (!lib.is_empty() && !lib.starts_with(['/', '-'])).then(|| lib.to_string())
}

#[cfg(test)]
mod tests {
    use super::super::fake::FakePc;
    use super::*;

    fn pc() -> FakePc {
        FakePc::new()
            .file(r"C:\Program Files\Example\Example Sync.exe")
            .file(r"C:\Program Files\Example\hook.dll")
            .file(r"C:\Windows\System32\rundll32.exe")
            .file(r"C:\Windows\System32\ctfmon.exe")
            .file(r"C:\Windows\explorer.exe")
            .file(r"D:\Tools\player.exe")
            .app_path_of("player.exe", "\"D:\\Tools\\player.exe\"")
            .network_drive('N')
    }

    fn check(rows: &[(&str, Found)]) {
        let pc = pc();
        for (command, want) in rows {
            assert_eq!(program(command, &pc), *want, "{command:?}");
        }
        pc.only_local_paths_were_asked();
    }

    fn file(p: &str) -> Found {
        Found::File(p.into())
    }

    #[test]
    fn the_program_of_a_command_line() {
        let sync = || file(r"C:\Program Files\Example\Example Sync.exe");
        check(&[
            (
                r#""C:\Program Files\Example\Example Sync.exe" /start "a b""#,
                sync(),
            ),
            (r"C:\Program Files\Example\Example Sync.exe -x C:\y", sync()),
            (r"C:\Program Files\Example\Example Sync -x", sync()),
            (r#""%ProgramFiles%\Example\Example Sync.exe"#, sync()),
            (r"  %programfiles%\Example\Example Sync.exe  ", sync()),
            ("ctfmon", file(r"C:\Windows\System32\ctfmon.exe")),
            ("ctfmon.exe /n", file(r"C:\Windows\System32\ctfmon.exe")),
            ("\"explorer.exe\"", file(r"C:\Windows\explorer.exe")),
            ("player.exe --tray", file(r"D:\Tools\player.exe")),
        ]);
    }

    #[test]
    fn rundll32_stands_for_its_library() {
        let hook = || file(r"C:\Program Files\Example\hook.dll");
        check(&[
            (
                r#"rundll32.exe "C:\Program Files\Example\hook.dll",Start"#,
                hook(),
            ),
            (
                r#"C:\Windows\System32\rundll32.exe "%ProgramFiles%\Example\hook.dll",#1"#,
                hook(),
            ),
            (r"rundll32 C:\gone\hook.dll,Start", Found::Missing),
            (r"rundll32 \\server\share\hook.dll,Start", Found::Elsewhere),
            ("rundll32", file(r"C:\Windows\System32\rundll32.exe")),
            ("rundll32 /x", file(r"C:\Windows\System32\rundll32.exe")),
        ]);
    }

    #[test]
    fn what_isnt_there_or_isnt_here() {
        check(&[
            (r"C:\gone.exe \\server\share\a.txt", Found::Missing),
            ("", Found::NoFile),
            ("   ", Found::NoFile),
            ("\"\"", Found::NoFile),
            (r"C:\gone\app.exe /x", Found::Missing),
            ("nothing.exe", Found::Missing),
            (r"\\server\share\app.exe /x", Found::Elsewhere),
            (r#""\\server\share\app.exe" /x"#, Found::Elsewhere),
            (r"N:\app.exe", Found::Elsewhere),
            (r"\\?\C:\Windows\explorer.exe", Found::Elsewhere),
            (r"C:\Windows", Found::Missing),
        ]);
    }

    /// Anything at all: an answer, and nothing outside this PC asked for.
    #[test]
    fn odd_command_lines_get_an_answer() {
        let pc = pc();
        let long = "a ".repeat(40_000);
        for c in [
            long.as_str(),
            "%",
            "%%%",
            "%nothing%",
            "\"",
            "\\",
            "/",
            ":",
            "C:",
            "é:\\x",
            "é",
            "..\\..\\x",
            "\u{0}\u{1}",
            "http://example.com/a.exe",
            "\"C:\\",
        ] {
            program(c, &pc);
        }
        pc.only_local_paths_were_asked();
    }
}
