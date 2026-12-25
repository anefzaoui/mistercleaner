//! The program a command line starts: what the Run keys, a shortcut or a scheduled task hold,
//! read as Windows reads it, without starting or asking anything outside this PC.

use std::path::{Path, PathBuf};

use super::{Found, Pc, file_to_start, is_device, local_file, variables};

/// How a path is judged: [`local_file`] for a list, [`file_to_start`] for a start.
type Judge = fn(&Path, &dyn Pc) -> Found;

/// The file endings a command's program may have; without one, `.exe` is meant.
const PROGRAMS: [&str; 7] = ["exe", "com", "bat", "cmd", "scr", "msc", "lnk"];

/// How far into a command line without quotes Windows looks for the end of its program's path.
const MOST_PATH: usize = 260;

/// The file that a command line starts. For `rundll32` it is the library it is given: that is
/// whose entry it is; `rundll32` itself only carries it.
pub fn program(command: &str, pc: &dyn Pc) -> Found {
    let Some(command) = variables(command, pc) else {
        return Found::TooLong;
    };
    let (found, args) = first(command.trim(), pc, local_file);
    carried(found, args, pc)
}

/// What a shortcut to `target` starts, its variables already in place: a `%` left in it is part
/// of the path.
pub fn of_shortcut(target: &str, arguments: &str, pc: &dyn Pc) -> Found {
    let arguments = variables(arguments, pc).unwrap_or_default();
    carried(in_windows(target, pc, local_file), &arguments, pc)
}

/// `found`, or for `rundll32` the library in its arguments.
fn carried(found: Found, args: &str, pc: &dyn Pc) -> Found {
    if let Found::File(p) = &found
        && p.file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("rundll32.exe"))
        && let Some(lib) = library(args)
    {
        // A library that isn't there says more than the carrier that is.
        return match in_windows(&lib, pc, local_file) {
            Found::NoFile => found,
            other => other,
        };
    }
    found
}

/// What a command line gives for starting it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    /// The program, every link on the way resolved, and its arguments as they stand there.
    One(PathBuf, String),
    /// It has no quotes, and more than one program fits: which one is meant can't be told.
    Several,
    /// No program to start, and why.
    Not(Found),
}

/// The program `command` starts, to start it: `rundll32` itself, not its library, and only when
/// no other can be meant. [`program`] says whose a line is; this is stricter.
pub fn to_start(command: &str, pc: &dyn Pc) -> Line {
    let Some(command) = variables(command, pc) else {
        return Line::Not(Found::TooLong);
    };
    let command = command.trim();
    let one = |p: PathBuf, args: &str| Line::One(p, args.trim_start().to_string());
    if command.starts_with('"') {
        return match first(command, pc, file_to_start) {
            (Found::File(p), args) => one(p, args),
            (other, _) => Line::Not(other),
        };
    }
    let mut found: Option<(PathBuf, &str)> = None;
    let mut unclear = None;
    for cut in cuts(command) {
        let (path, args) = command.split_at(cut);
        match in_windows(path, pc, file_to_start) {
            Found::File(p) => match &found {
                // A second blank after the program names it again.
                Some((is, _)) if *is == p => {}
                Some(_) => return Line::Several,
                None => found = Some((p, args)),
            },
            // It may be a program, and Windows would start that one.
            other @ (Found::Unread | Found::Online | Found::Misread) => unclear = Some(other),
            _ => {}
        }
    }
    match (unclear, found) {
        (Some(why), _) => Line::Not(why),
        (None, Some((p, args))) => one(p, args),
        (None, None) => Line::Not(first(command, pc, file_to_start).0),
    }
}

/// Where the program's path may end in a line without quotes: at each blank, and at its end.
fn cuts(command: &str) -> impl Iterator<Item = usize> {
    command
        .char_indices()
        .take(MOST_PATH)
        .filter(|(_, c)| c.is_whitespace())
        .map(|(i, _)| i)
        .chain([command.len()])
}

/// The program at the start of `command`, and what follows it.
fn first<'a>(command: &'a str, pc: &dyn Pc, judge: Judge) -> (Found, &'a str) {
    if command.is_empty() {
        return (Found::NoFile, "");
    }
    if let Some(rest) = command.strip_prefix('"') {
        let (path, args) = rest.split_once('"').unwrap_or((rest, ""));
        return (in_windows(path, pc, judge), args);
    }
    // Without quotes, Windows tries the text up to each blank in turn: `C:\Program Files\a.exe -x`
    // is "C:\Program", then "C:\Program Files\a.exe".
    let mut nothing = Found::Missing;
    for (n, cut) in cuts(command).enumerate() {
        let (path, args) = command.split_at(cut);
        match in_windows(path, pc, judge) {
            Found::Missing | Found::NoFile | Found::TooLong => {}
            // The program may be there, whatever the longer cuts say.
            Found::Unread => {
                if nothing != Found::Elsewhere {
                    nothing = Found::Unread;
                }
            }
            Found::NoSuchName => {
                if n == 0 {
                    nothing = Found::NoSuchName;
                }
            }
            // A folder named by a part of the line says nothing of its program.
            Found::Folder => {
                if cut == command.len() && nothing == Found::Missing {
                    nothing = Found::Folder;
                }
            }
            // The first cut tells which computer the command is on; a longer one may hold a
            // second path (`C:\gone.exe \\server\x`), which isn't the program's.
            Found::Elsewhere => {
                let whole = path.starts_with(['\\', '/'])
                    || path.get(1..2) == Some(":")
                    || is_device(path.as_ref());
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
/// (its App Paths entry, System32, the Windows folder, the folders of `PATH`). Without an ending,
/// `.exe` is tried too.
fn in_windows(path: &str, pc: &dyn Pc, judge: Judge) -> Found {
    let path = path.trim();
    if path.is_empty() {
        return Found::NoFile;
    }
    let bare = !path.contains(['\\', '/', ':']);
    let named = |p: &Path| -> Found {
        let found = judge(p, pc);
        if has_ending(p) || !matches!(found, Found::Missing | Found::Folder | Found::Unread) {
            return found;
        }
        let mut exe = p.as_os_str().to_os_string();
        exe.push(".exe");
        match judge(Path::new(&exe), pc) {
            Found::Missing | Found::Folder => found,
            other => other,
        }
    };
    if !bare {
        return named(Path::new(path));
    }
    if path == "." || path == ".." {
        return Found::NoFile;
    }
    if is_device(path.as_ref()) {
        return Found::Elsewhere;
    }
    let with_exe = if has_ending(Path::new(path)) {
        path.to_string()
    } else {
        format!("{path}.exe")
    };
    if let Some(p) = pc
        .app_path(&with_exe)
        .and_then(|p| variables(p.trim().trim_matches('"'), pc))
    {
        let found = judge(Path::new(&p), pc);
        if !matches!(found, Found::Missing | Found::Folder) {
            return found;
        }
    }
    let Some(root) = pc.env("SystemRoot").map(PathBuf::from) else {
        return Found::Unread;
    };
    let path_folders = pc.env("PATH").unwrap_or_default();
    let folders = path_folders
        .split(';')
        .map(|d| PathBuf::from(d.trim().trim_matches('"')))
        .filter(|d| d.is_absolute());
    let mut unread = false;
    for dir in [root.join("System32"), root].into_iter().chain(folders) {
        match named(&dir.join(path)) {
            Found::Missing | Found::Folder => {}
            // It may be there: a folder on another computer, or one that can't be looked at.
            Found::Unread | Found::Elsewhere => unread = true,
            found => return found,
        }
    }
    if unread {
        Found::Unread
    } else {
        Found::NoSuchName
    }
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
            ("nothing.exe", Found::NoSuchName),
            ("nothing.exe /x y", Found::NoSuchName),
            ("COM1 /x", Found::Elsewhere),
            (r"\\server\share\app.exe /x", Found::Elsewhere),
            (r#""\\server\share\app.exe" /x"#, Found::Elsewhere),
            (r"N:\app.exe", Found::Elsewhere),
            (r"\\?\C:\Windows\explorer.exe", Found::Elsewhere),
            (r"C:\Windows", Found::Folder),
            (r"C:\Program Files", Found::Folder),
            (r"C:\Windows /x", Found::Missing),
        ]);
    }

    /// A program that may be there is never told as gone.
    #[test]
    fn a_program_that_cant_be_looked_at_isnt_gone() {
        let pc = FakePc::new()
            .file(r"C:\Windows\explorer.exe")
            .denied(r"C:\Program Files\Locked")
            .denied(r"C:\Tools\tray.exe")
            .file(r"D:\Bin\helper.exe")
            .variable("PATH", r#"relative;;"D:\Bin";D:\Gone"#);
        for (command, want) in [
            (r"C:\Program Files\Locked\a.exe -x", Found::Unread),
            (r"C:\Tools\tray", Found::Unread),
            ("helper --tray", file(r"D:\Bin\helper.exe")),
            ("other", Found::NoSuchName),
        ] {
            assert_eq!(program(command, &pc), want, "{command:?}");
        }
        // A folder of PATH that isn't looked at: the program may be in it.
        let pc = pc
            .network_drive('N')
            .variable("PATH", r"N:\bin;\\server\bin");
        assert_eq!(program("other", &pc), Found::Unread);
        pc.only_local_paths_were_asked();
    }

    /// Variables that make a line longer than any command: told so, and nothing is looked at.
    #[test]
    fn a_line_that_grows_too_long_is_not_read() {
        let pc = pc().variable("long", &"x".repeat(2000));
        assert_eq!(program(&"%long%".repeat(5000), &pc), Found::TooLong);
        assert_eq!(program(&"x".repeat(40_000), &pc), Found::TooLong);
        assert_eq!(pc.asked(), Vec::<PathBuf>::new());
        assert_eq!(
            program(r"C:\Windows\explorer.exe %long%", &pc),
            file(r"C:\Windows\explorer.exe")
        );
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
