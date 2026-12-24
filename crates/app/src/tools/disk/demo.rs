//! Made-up drives and files for tests and published pictures (`MCL_TOOLS_DEMO`, debug and `dev`
//! builds). The files go through the same walk as a PC's.
//!
//! `1` shows the drives; `kinds` and `folders` what a search found, `searching`, `stopped`, `empty`
//! and `unread` the page's other states.

use std::path::{Path, PathBuf};

use mcl_disk::{Entry, Kinds, LeftOut, Progress, Source, What};

use super::{Drive, End};
use crate::appicons::Stock;

const GB: u64 = 1 << 30;
const MB: u64 = 1 << 20;

pub fn drives() -> Vec<Drive> {
    let drive = |path: &str, label: &str, stock, space| Drive {
        path: path.into(),
        label: label.into(),
        stock,
        space,
    };
    vec![
        drive(
            "C:\\",
            "Windows",
            Stock::DriveFixed,
            Some((476 * GB, 121 * GB)),
        ),
        drive(
            "D:\\",
            "Data",
            Stock::DriveFixed,
            Some((1863 * GB, 1204 * GB)),
        ),
        drive("E:\\", "", Stock::DriveCd, None),
        drive(
            "F:\\",
            "Holiday",
            Stock::DriveRemovable,
            Some((58 * GB, 9 * GB)),
        ),
    ]
}

/// Folder, file, size in MB, and of that what it takes on the disk in percent.
const FILES: &[(&str, &str, u64, u64)] = &[
    (r"Videos\Holiday 2026", "Mountain walk.mp4", 8420, 100),
    (r"Videos\Holiday 2026", "Boat trip.mp4", 5310, 100),
    (r"Videos\Holiday 2026", "Evening market.mov", 3105, 100),
    (r"Videos\Films", "Old comedy.mkv", 4300, 100),
    (r"Videos\Films", "Space documentary.mkv", 6240, 100),
    (r"Videos", "Screen recording.wmv", 740, 100),
    (r"Pictures\Holiday 2026", "Panorama.tiff", 612, 100),
    (r"Pictures\Holiday 2026", "Mountain 001.nef", 48, 100),
    (r"Pictures\Holiday 2026", "Mountain 002.nef", 47, 100),
    (r"Pictures\Drawings", "Poster.psd", 1330, 100),
    (r"Pictures\Drawings", "Birthday card.xcf", 210, 100),
    (r"Pictures", "Wallpaper.png", 14, 100),
    (r"Music\Concert", "Whole evening.wav", 1980, 100),
    (r"Music\Concert", "First part.flac", 410, 100),
    (r"Music\Radio", "Night show.mp3", 118, 100),
    (r"Documents\Work", "Yearly report.pdf", 86, 100),
    (r"Documents\Work", "Presentation.pptx", 240, 100),
    (r"Documents\Work", "Numbers.xlsx", 35, 100),
    (r"Documents", "Letter.docx", 2, 100),
    (r"Documents\Mail", "Archive 2025.pst", 2890, 100),
    (r"Documents\Mail", "Archive 2026.pst", 1240, 100),
    (r"Downloads", "Example Editor setup.exe", 312, 100),
    (r"Downloads", "Old photos.zip", 2210, 100),
    (r"Downloads", "Fonts.7z", 96, 100),
    (r"Downloads", "Test system.iso", 5120, 100),
    (r"Machines", "Test machine.vhdx", 65536, 14),
    (r"Projects\Game", "World.pak", 1870, 62),
    (r"Projects\Game", "Game.exe", 64, 100),
    (r"Projects\Game", "Engine.dll", 41, 100),
];

/// Folders with nothing to list in them.
const ODD: &[(&str, &str, What, u64)] = &[
    (r"Documents", "Shared", What::Link, 0),
    (r"Documents", "Scans.pdf", What::OnlineFile, 480),
    (r"Pictures", "Phone.zip", What::OnlineFile, 3200),
];

const SHUT: &str = "System Volume Information";

struct Files(PathBuf);

impl Source for Files {
    fn list(&self, dir: &Path, each: &mut dyn FnMut(Entry) -> bool) -> Result<(), String> {
        let here = dir.strip_prefix(&self.0).map_err(|e| e.to_string())?;
        if here == Path::new(SHUT) {
            return Err("access denied".into());
        }
        let entry = |name: &std::ffi::OsStr, what, size, on_disk, days: u64| Entry {
            name: name.to_owned(),
            what,
            size,
            on_disk,
            // Some days before noon of 1 December 2026.
            modified: (13_440_600_000 - days * 86_400) * 10_000_000,
            id: None,
        };
        let mut folders: Vec<&std::ffi::OsStr> = Vec::new();
        if here == Path::new("") {
            folders.push(SHUT.as_ref());
        }
        for (i, (folder, name, mb, percent)) in FILES.iter().enumerate() {
            let folder = Path::new(folder);
            if folder == here {
                let (size, days) = (mb * MB + i as u64 * 7919, i as u64 * 9);
                let on_disk = (size * percent / 100).next_multiple_of(4096);
                each(entry(name.as_ref(), What::File, size, on_disk, days));
            } else if let Ok(rest) = folder.strip_prefix(here)
                && let Some(first) = rest.iter().next()
                && !folders.contains(&first)
            {
                folders.push(first);
            }
        }
        for (_, name, what, mb) in ODD.iter().filter(|o| Path::new(o.0) == here) {
            each(entry(name.as_ref(), *what, mb * MB, 0, 0));
        }
        for f in folders {
            each(entry(f, What::Folder, 0, 0, 0));
        }
        Ok(())
    }
}

/// What a search of `root` finds, whatever it is.
pub fn found(root: &Path, kinds: Kinds, left_out: Vec<LeftOut>, progress: &Progress) -> End {
    let files = Files(root.to_path_buf());
    super::through(&files, root.to_path_buf(), kinds, left_out, progress)
}
