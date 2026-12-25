//! What the arguments of an uninstaller name (#21): the library `rundll32` is given, the files of the
//! old uninstallers in the Windows folder, and, for a start with an administrator's rights, every file
//! and folder. A program reads its arguments as it likes, so what can't be told for sure counts against
//! the start.

use std::path::{Component, Path};

use super::super::super::{Found, Look, Pc, file_to_start, is_misread};
use super::Cant;
use crate::appicons::is_local;

/// Between two arguments, and between `rundll32`'s library and its function.
const BLANKS: [char; 2] = [' ', '\t'];
const AFTER_LIBRARY: [char; 3] = [',', ' ', '\t'];

/// The library `rundll32` is given, as it stands there, and its function. That has to go by its name: a
/// number (`#1`) doesn't say what it does.
pub fn library(arguments: &str) -> Result<(&str, &str), Cant> {
    let all = arguments.trim_start();
    let (library, rest) = match all.strip_prefix('"') {
        Some(rest) => rest.split_once('"').ok_or(Cant::NoProgram)?,
        None => all.split_at(all.find(AFTER_LIBRARY).unwrap_or(all.len())),
    };
    if library.is_empty() || library.starts_with(['/', '-']) {
        return Err(Cant::NoProgram);
    }
    let function = rest.trim_start_matches(AFTER_LIBRARY);
    let named = function.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    if rest.starts_with(AFTER_LIBRARY) && named {
        Ok((library, function.split(BLANKS).next().unwrap_or_default()))
    } else {
        Err(Cant::Script)
    }
}

/// What the old uninstallers in the Windows folder itself are told. Each follows a file that says what
/// to remove (`-f` before its path, `-n`, or the path alone); InstallShield's also loads a library
/// (`-c`), and doesn't ask with `-y` or `-a`. What they name is on this PC, and the library is one, by
/// its full path. What the file says isn't read.
pub fn of_an_old_one(arguments: &str, pc: &dyn Pc) -> Result<(), Cant> {
    // Another computer's, however it is written.
    if arguments.contains(r"\\") || arguments.contains("//") {
        return Err(Cant::Elsewhere);
    }
    let words = words(arguments).ok_or(Cant::NoProgram)?;
    let mut words = words.iter().map(String::as_str);
    while let Some(word) = words.next() {
        let option = word.strip_prefix(['-', '/']).map(str::to_lowercase);
        if option.is_some_and(|o| !o.is_empty() && o.chars().all(|c| matches!(c, 'y' | 'a'))) {
            return Err(Cant::Silent);
        }
        if let Some(library) = word
            .strip_prefix(['-', '/'])
            .and_then(|o| o.strip_prefix(['c', 'C']))
        {
            let library = match library {
                "" => words.next().ok_or(Cant::NoProgram)?,
                here => here,
            };
            let library = Path::new(library);
            let ending = library.extension();
            if !library.is_absolute() || !ending.is_some_and(|e| e.eq_ignore_ascii_case("dll")) {
                return Err(Cant::NoProgram);
            }
            match file_to_start(library, pc) {
                Found::File(_) => continue,
                other => return Err(other.into()),
            }
        }
        // A path may be cut here where it has a blank: its drive is what counts.
        if let Some(colon) = word.find(':') {
            let path = word.get(colon.saturating_sub(1)..).unwrap_or_default();
            if !is_local(Path::new(path), pc) {
                return Err(Cant::Elsewhere);
            }
        }
    }
    Ok(())
}

/// Whether only administrators can change (`only_administrators`) every file and folder that these
/// arguments name to a program started in `folder`. An argument that can't be judged counts as no.
pub fn all_kept(
    arguments: &str,
    folder: &Path,
    pc: &dyn Pc,
    only_administrators: &dyn Fn(&Path) -> bool,
) -> bool {
    let kept = |word: String| {
        // A full path, by itself or after an option: `/log=C:\x`.
        let colon = [r":\", ":/"].iter().filter_map(|c| word.find(c)).min();
        let start = colon.map_or(word.len(), |at| at.saturating_sub(1));
        let Some((option, path)) = word.split_at_checked(start) else {
            return false;
        };
        let option = match (path, option.strip_suffix(['=', ':'])) {
            ("", _) => option,
            (_, Some(name)) => name,
            // The path begins in the middle of something: `http://`.
            (_, None) if !option.is_empty() => return false,
            (_, None) => "",
        };
        (path.is_empty() || path_kept(Path::new(path), pc, only_administrators))
            && names_kept(option, folder, pc, only_administrators)
    };
    words(arguments).is_some_and(|all| all.into_iter().all(kept))
}

/// The arguments one by one, without their quotes; none when programs read these quotes differently.
fn words(arguments: &str) -> Option<Vec<String>> {
    if arguments.contains(r#"\""#) || !arguments.matches('"').count().is_multiple_of(2) {
        return None;
    }
    let mut quoted = false;
    let words = arguments.split(|c: char| {
        quoted ^= c == '"';
        !quoted && BLANKS.contains(&c)
    });
    let words = words.map(|w| w.replace('"', ""));
    Some(words.filter(|w| !w.is_empty()).collect())
}

/// A full path on this PC, with nothing in it that leads elsewhere than it says.
fn path_kept(path: &Path, pc: &dyn Pc, only_administrators: &dyn Fn(&Path) -> bool) -> bool {
    let plain = |c: Component| match c {
        Component::ParentDir => false,
        Component::Normal(name) => !is_misread(name),
        _ => true,
    };
    is_local(path, pc) && path.components().all(plain) && only_administrators(path)
}

/// An argument without a full path. Each name in it may be a file in the program's own folder, which
/// is judged already: nobody else puts one there, but one that is there may be open to all. With a
/// `/` in front it may also be one in the drive's own folder.
fn names_kept(
    word: &str,
    folder: &Path,
    pc: &dyn Pc,
    only_administrators: &dyn Fn(&Path) -> bool,
) -> bool {
    let slash = word.strip_prefix('/');
    let name = slash.unwrap_or(word);
    // A path from some other folder, another computer's, a stream, a pattern.
    if name.contains(['\\', '/', ':', '*', '?', '<', '>', '|']) {
        return false;
    }
    let drive = slash.and(folder.ancestors().last());
    let mut names = name
        .split(['=', ',', ';', '@', '+'])
        .map(|n| n.trim_start_matches('-'))
        .chain([name])
        .filter(|n| !n.is_empty());
    names.all(|n| {
        let mut places = [Some(folder), drive].into_iter().flatten();
        !is_misread(n.as_ref())
            && places.all(|dir| {
                let at = dir.join(n);
                pc.look(&at) == Look::Nothing || only_administrators(&at)
            })
    })
}
