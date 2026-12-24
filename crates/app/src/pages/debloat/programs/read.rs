//! What the tab knows of this PC's programs: found on a thread of its own once per visit, then
//! measured. Only reads.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use mcl_debloat::programs::{Cloud, Facts as Programs, Online};
use mcl_sysinfo::summary::Got;

use super::look::Read;
use crate::pages::debloat::read::size_of;
use crate::pages::sysinfo::{Once, Slot};

/// How long the programs may take before the page says Windows didn't answer.
const LIMIT: Duration = Duration::from_secs(40);
/// How long measuring may take; what isn't measured then has no size.
const MEASURE: Duration = Duration::from_secs(60);
/// The page waits a little longer than the measuring gives itself.
const MEASURED: Duration = Duration::from_secs(75);

/// Where the page's facts come from: this PC, or made-up ones.
#[derive(Clone, Copy)]
pub struct Source {
    pub read: fn() -> Read,
    pub measure: fn(&Read) -> Programs,
}

impl Default for Source {
    fn default() -> Self {
        if let Some(demo) = super::demo::source() {
            return demo;
        }
        // A test never reads the PC it runs on: it gives its own source.
        #[cfg(all(windows, not(test)))]
        {
            Source {
                read: || {
                    let running = crate::win32::desktop_apps::running();
                    super::look::read(&crate::win32::programs::ThisPc, running.as_deref())
                },
                measure: |read| measure(read, Instant::now() + MEASURE),
            }
        }
        #[cfg(any(not(windows), test))]
        {
            Source {
                read: Read::default,
                measure: |read| measure(read, Instant::now() + MEASURE),
            }
        }
    }
}

/// The programs as the page takes them.
#[derive(Clone)]
pub enum Now {
    Reading,
    /// And whether they have been measured.
    Read(Arc<Programs>, bool),
    TimedOut,
    /// The reader broke; the log says why.
    Failed,
}

/// The tab's facts.
#[derive(Default)]
pub struct Facts {
    source: Source,
    found: Once<Read>,
    measured: Once<Programs>,
    /// The window's frame the tab was last in: a later one without it means it was left, and the
    /// next time is a new visit.
    drawn: Option<u64>,
}

impl Facts {
    #[cfg(test)]
    pub fn from(source: Source) -> Facts {
        Facts {
            source,
            ..Facts::default()
        }
    }

    /// The tab is drawn now: reads what isn't read yet on this visit, and says what is.
    pub fn now(&mut self, ctx: &egui::Context) -> Now {
        let frame = ctx.cumulative_pass_nr();
        if self.drawn.is_some_and(|last| frame > last + 1) {
            self.found.forget(LIMIT);
            self.measured.forget(MEASURED);
        }
        self.drawn = Some(frame);
        let Source { read, measure } = self.source;
        self.found.start(ctx, "Edge, OneDrive and others", read);
        let slot = self.found.now();
        let read = match (slot.got(LIMIT), &slot) {
            (Got::Reading, _) => {
                // The limit passes without anything else to wake the window.
                ctx.request_repaint_after(Duration::from_secs(1));
                return Now::Reading;
            }
            (Got::TimedOut, _) => return Now::TimedOut,
            (Got::Read(_), Slot::Read(read)) => read.clone(),
            _ => return Now::Failed,
        };
        let own = read.clone();
        self.measured
            .start(ctx, "their sizes", move || measure(&own));
        let slot = self.measured.now();
        match (slot.got(MEASURED), &slot) {
            (Got::Reading, _) => {
                ctx.request_repaint_after(Duration::from_secs(1));
                Now::Read(read.facts.clone(), false)
            }
            (Got::Read(_), Slot::Read(all)) => Now::Read(all.clone(), true),
            // Without sizes, the rest is still true.
            _ => Now::Read(read.facts.clone(), true),
        }
    }
}

/// The programs with their sizes, and how many of OneDrive's files are only in the cloud.
fn measure(read: &Read, end: Instant) -> Programs {
    let mut all = read.facts.as_ref().clone();
    // Office's products share a folder.
    let mut sizes: HashMap<PathBuf, Option<u64>> = HashMap::new();
    for (program, folder) in all.programs.iter_mut().zip(&read.folders) {
        if let Some(dir) = folder.as_ref().filter(|_| program.size.is_none()) {
            let size = sizes.entry(dir.clone());
            program.size = *size.or_insert_with(|| size_of(dir, end));
        }
    }
    if !read.cloud.is_empty() {
        let mut sum = Online {
            files: 0,
            more: read.cloud_missed,
        };
        for dir in &read.cloud {
            let own = online_only(dir, end);
            sum.files += own.files;
            sum.more |= own.more;
        }
        all.onedrive.cloud = Cloud::Counted(sum);
    }
    all
}

/// Whether a file or folder with these attributes is kept only in the cloud: reading it would
/// download it (`FILE_ATTRIBUTE_OFFLINE`, `_RECALL_ON_OPEN`, `_RECALL_ON_DATA_ACCESS`).
fn away(attributes: u32) -> bool {
    attributes & (0x1000 | 0x4_0000 | 0x40_0000) != 0
}

/// How many files under `dir` are only in the cloud, by their attributes alone: no file is
/// opened, and a folder that is itself only in the cloud isn't listed, which would fetch it.
fn online_only(dir: &Path, end: Instant) -> Online {
    let mut out = Online {
        files: 0,
        more: false,
    };
    let mut left = vec![dir.to_path_buf()];
    while let Some(dir) = left.pop() {
        let Ok(entries) = std::fs::read_dir(dir) else {
            out.more = true;
            continue;
        };
        for entry in entries {
            if Instant::now() > end {
                out.more = true;
                return out;
            }
            // Of the entry itself, as its folder lists it.
            let Ok((entry, about)) = entry.and_then(|e| e.metadata().map(|m| (e, m))) else {
                out.more = true;
                continue;
            };
            if about.file_type().is_symlink() {
                continue;
            }
            match (about.is_dir(), away(attributes(&about))) {
                (true, true) => out.more = true,
                (true, false) => left.push(entry.path()),
                (false, true) => out.files += 1,
                (false, false) => {}
            }
        }
    }
    out
}

#[cfg(windows)]
fn attributes(about: &std::fs::Metadata) -> u32 {
    use std::os::windows::fs::MetadataExt;
    about.file_attributes()
}

#[cfg(not(windows))]
fn attributes(_: &std::fs::Metadata) -> u32 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcl_debloat::programs::{Program, Scope, Which};

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    fn office(name: &str) -> Program {
        Program {
            which: Which::Office,
            name: name.into(),
            scope: Scope::Pc,
            version: None,
            size: None,
            running: None,
            uninstaller: true,
            no_remove: false,
            icon: None,
        }
    }

    #[test]
    fn a_program_gets_its_folders_size_and_keeps_one_it_has() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a"), [0; 1000]).unwrap();
        let mut sized = office("Two");
        sized.size = Some(7);
        let folder = Some(dir.path().to_path_buf());
        let read = Read {
            facts: Arc::new(Programs {
                programs: vec![office("One"), sized, office("Three")],
                ..Programs::default()
            }),
            folders: vec![folder.clone(), folder, None],
            ..Read::default()
        };
        let all = measure(&read, soon());
        let sizes: Vec<_> = all.programs.iter().map(|p| p.size).collect();
        assert_eq!(sizes, [Some(1000), Some(7), None]);
        assert_eq!(all.onedrive.cloud, Cloud::Unread);
    }

    #[test]
    fn a_count_without_one_of_the_folders_isnt_whole() {
        let dir = tempfile::tempdir().unwrap();
        for cloud_missed in [false, true] {
            let read = Read {
                cloud: vec![dir.path().to_path_buf()],
                cloud_missed,
                ..Read::default()
            };
            let counted = Cloud::Counted(Online {
                files: 0,
                more: cloud_missed,
            });
            assert_eq!(measure(&read, soon()).onedrive.cloud, counted);
        }
    }

    #[test]
    fn only_these_attributes_mean_the_cloud() {
        for a in [0x1000, 0x4_0000, 0x40_0000, 0x40_0020] {
            assert!(away(a), "{a:x}");
        }
        // Archive, a reparse point, kept on this PC (pinned).
        for a in [0, 0x20, 0x400, 0x8_0000] {
            assert!(!away(a), "{a:x}");
        }
    }

    #[test]
    fn files_on_this_pc_arent_counted_and_a_stopped_count_says_so() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("b")).unwrap();
        std::fs::write(dir.path().join("b/c"), "x").unwrap();
        let none = Online {
            files: 0,
            more: false,
        };
        assert_eq!(online_only(dir.path(), soon()), none);
        let past = Instant::now() - Duration::from_millis(1);
        assert!(online_only(dir.path(), past).more);
        assert!(online_only(&dir.path().join("gone"), soon()).more);
    }

    /// A file can be made with the mark that it is kept elsewhere.
    #[cfg(windows)]
    #[test]
    fn a_file_kept_elsewhere_is_counted() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let mut made = std::fs::OpenOptions::new();
        made.write(true).create_new(true).attributes(0x1000);
        drop(made.open(dir.path().join("cloud.txt")).unwrap());
        assert_eq!(online_only(dir.path(), soon()).files, 1);
    }
}
