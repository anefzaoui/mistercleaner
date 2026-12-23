//! The issues as a text file in the account's Documents folder, never over another file.

use std::fs::File;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use super::Issue;
use crate::tools::plain::plain;

/// The file's name; a second one gets a number.
const NAME: &str = "Mister Cleaner registry issues";

/// The list as text: a line of titles, then each issue in the order given, its cells apart by
/// tabs.
pub fn text(issues: &[&Issue], cells: impl Fn(&Issue) -> [String; 4]) -> String {
    let mut out = String::from("Ticked\tProblem\tData\tRegistry Key\tUser\r\n");
    for issue in issues {
        let ticked = if issue.ticked { "Yes" } else { "No" };
        out += ticked;
        for cell in cells(issue) {
            out.push('\t');
            // An entry's text may hold anything: it stays on its line, in its column, and reads
            // as it does in the list.
            out += &plain(&cell);
        }
        out += "\r\n";
    }
    out
}

/// Writes `text` to a new file in `folder` and gives its path.
pub fn write(folder: &Path, text: &str) -> std::io::Result<PathBuf> {
    // Marked as UTF-8, for Windows 7's Notepad.
    new_file(folder, NAME, "txt", &[b"\xEF\xBB\xBF", text.as_bytes()])
}

/// Writes the `.reg` file of a fix, whole and on the disk, or none; `name` has no ending.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the engine's side writes it (#20)")
)]
pub fn backup(folder: &Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    new_file(folder, name, "reg", &[bytes])
}

/// A new file with `parts` in it, never over another: a name that is taken gets a number. One that
/// couldn't be written whole is removed again.
fn new_file(folder: &Path, name: &str, end: &str, parts: &[&[u8]]) -> std::io::Result<PathBuf> {
    for n in 1..1000 {
        let path = folder.join(match n {
            1 => format!("{name}.{end}"),
            _ => format!("{name} ({n}).{end}"),
        });
        match File::create_new(&path) {
            Ok(mut file) => {
                let mut written = parts.iter().try_for_each(|p| file.write_all(p));
                written = written.and_then(|()| file.sync_all());
                drop(file);
                if let Err(e) = written {
                    let _ = std::fs::remove_file(&path);
                    return Err(e);
                }
                return Ok(path);
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(ErrorKind::AlreadyExists.into())
}

/// Where the list is saved: Documents; for a made-up PC, Mister Cleaner's own data folder.
pub fn folder() -> Option<PathBuf> {
    if super::demo::asked_for().is_some() {
        return mcl_ipc::data_dir();
    }
    #[cfg(windows)]
    return crate::win32::shell_folder("Personal").map(PathBuf::from);
    #[cfg(not(windows))]
    None
}
