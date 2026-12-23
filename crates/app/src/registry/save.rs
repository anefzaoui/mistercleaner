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
    for n in 1..1000 {
        let name = match n {
            1 => format!("{NAME}.txt"),
            _ => format!("{NAME} ({n}).txt"),
        };
        let path = folder.join(name);
        match File::create_new(&path) {
            Ok(mut file) => {
                // Marked as UTF-8, for Windows 7's Notepad.
                file.write_all(b"\xEF\xBB\xBF")?;
                file.write_all(text.as_bytes())?;
                file.sync_all()?;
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
