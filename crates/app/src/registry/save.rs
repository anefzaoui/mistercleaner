//! The issues as a text file in the account's Documents folder, never over another file.

use std::fs::File;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicUsize;
use std::time::Instant;

use super::{Issue, counted_in};
use crate::tools::plain::plain;
use crate::tools::reading::{News, Reading, Stands};

/// The saves that haven't ended, those left behind among them.
static SAVES: AtomicUsize = AtomicUsize::new(0);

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

/// A save on a thread of its own: Documents can be on another computer, and that one may not answer.
pub struct Saving(Reading<String, ()>);

impl Saving {
    /// What the page says until the save has ended.
    pub const RUNS: &str = "Saving the list...";

    /// Starts to write `text` to a new file in the folder that `folder` gives; `wake` is called at
    /// the end. None when there is no thread for it.
    pub fn start(
        text: String,
        folder: impl FnOnce() -> Option<PathBuf> + Send + 'static,
        wake: impl Fn() + Send + 'static,
    ) -> Option<Saving> {
        let work = move |tell: &dyn Fn(News<String, ()>) -> bool| {
            tell(News::Rows(save(&text, folder())));
        };
        Reading::start(counted_in(&SAVES), Instant::now(), work, wake).map(Saving)
    }

    /// What became of the save by `now`, for the person; none while it runs.
    pub fn look(&mut self, now: Instant) -> Option<String> {
        let (news, stands) = self.0.look(now);
        for n in news {
            if let News::Rows(said) = n {
                return Some(said);
            }
        }
        match stands {
            Stands::Reading => None,
            Stands::Late => {
                Some("Your Documents folder doesn't answer: the list may not be there.".into())
            }
            Stands::Done | Stands::Failed => Some(FAILED.into()),
        }
    }
}

/// What the page says when the save broke or couldn't start.
pub const FAILED: &str = "The list couldn't be saved; the log has the details.";

/// Writes `text` to a new file in `folder` and says what became of it.
fn save(text: &str, folder: Option<PathBuf>) -> String {
    match folder.map(|f| write(&f, text)) {
        Some(Ok(path)) => format!("Saved as {}", path.display()),
        Some(Err(e)) => {
            tracing::warn!("Registry: the list couldn't be saved: {}", e.kind());
            "The list couldn't be saved in your Documents folder.".into()
        }
        None => "The list wasn't saved: Windows didn't say where your Documents are.".into(),
    }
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
