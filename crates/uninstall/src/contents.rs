//! What is in a folder, all the way down: how much it takes, and whether a person's kind of file is
//! in it. A folder that can't be looked through to its end says nothing about itself.

use std::collections::BTreeSet;

use crate::{Kind, Left, Pc};

/// The most files and folders looked at in one folder, and how deep.
const MOST: usize = 50_000;
const DEEPEST: usize = 40;

/// The endings of files a person makes or keeps, whichever program made them.
const PERSONAL: [&str; 96] = [
    "3gp", "7z", "aac", "accdb", "ai", "aif", "ape", "avi", "avif", "bak", "blend", "bmp", "cdr",
    "cr2", "cr3", "csv", "dng", "doc", "docm", "docx", "dwg", "dxf", "eml", "epub", "fig", "flac",
    "flv", "gif", "gpx", "heic", "ics", "indd", "ipynb", "jpeg", "jpg", "kdb", "kdbx", "key",
    "kra", "m4a", "m4v", "max", "mbox", "mdb", "mid", "midi", "mkv", "mobi", "mov", "mp3", "mp4",
    "mpg", "msg", "nef", "numbers", "odp", "ods", "odt", "ogg", "one", "opus", "orf", "ost",
    "ovpn", "pages", "pdf", "pem", "pfx", "png", "ppt", "pptx", "prproj", "psd", "pst", "rar",
    "raw", "rtf", "sav", "save", "sketch", "stl", "svg", "tif", "tiff", "vcf", "vdi", "vhd",
    "vhdx", "vmdk", "wav", "webm", "webp", "wma", "wmv", "xls", "xlsx",
];

/// The same for folders, by their whole name.
const PERSONAL_FOLDERS: [&str; 24] = [
    "backup",
    "backups",
    "documents",
    "downloads",
    "exports",
    "mail",
    "movies",
    "music",
    "my games",
    "notes",
    "photos",
    "pictures",
    "playlists",
    "profiles",
    "projects",
    "recordings",
    "save",
    "saved games",
    "savegames",
    "saves",
    "screenshots",
    "sessions",
    "videos",
    "workspaces",
];

/// The endings of files nobody misses once their program is gone: logs, crash dumps, temporary files
/// and compiled scripts. Any other file may be a person's, and its folder is then not ticked.
const WORTHLESS: [&str; 8] = ["dmp", "etl", "log", "mdmp", "pyc", "pyo", "temp", "tmp"];

/// Files that run.
const PROGRAMS: [&str; 7] = ["exe", "dll", "sys", "com", "scr", "ocx", "msi"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Contents {
    pub files: usize,
    pub size: u64,
    pub programs: bool,
    pub links: bool,
    /// Neither a program nor of a kind that is known to be worth nothing.
    pub unknown: bool,
    /// Each file and folder in it, by its path from here in lower case.
    pub names: BTreeSet<String>,
}

/// The ending of a file's name, in lower case.
fn ending(name: &str) -> String {
    let ending = name.rsplit_once('.').map_or("", |(_, e)| e);
    ending.trim_end().to_lowercase()
}

/// Looks through `folder`. `Ok(Err(..))`: it isn't to be listed, and why. `Err`: stopped.
pub fn look(
    pc: &dyn Pc,
    folder: &str,
    go_on: &dyn Fn() -> bool,
) -> Result<Result<Contents, Left>, crate::Why> {
    let mut out = Contents::default();
    let mut to_do = vec![(String::new(), 0)];
    while let Some((inside, depth)) = to_do.pop() {
        if !go_on() {
            return Err(crate::Why::Stopped);
        }
        let Ok(items) = pc.list(&format!("{folder}{inside}")) else {
            return Ok(Err(Left::NotLookedThrough));
        };
        for item in items {
            let at = format!("{inside}\\{}", item.name);
            let low = item.name.to_lowercase();
            let personal = match item.kind {
                Kind::Folder => PERSONAL_FOLDERS.contains(&low.as_str()),
                Kind::File => PERSONAL.contains(&ending(&item.name).as_str()),
                // What is kept online belongs to a person's synchronised files.
                Kind::Online => true,
                Kind::Link => false,
            };
            if personal {
                return Ok(Err(Left::Personal(item.name)));
            }
            out.names.insert(at.to_lowercase());
            if out.names.len() > MOST || depth > DEEPEST {
                return Ok(Err(Left::NotLookedThrough));
            }
            match item.kind {
                Kind::Folder => to_do.push((at, depth + 1)),
                Kind::Link => out.links = true,
                Kind::File | Kind::Online => {
                    out.files += 1;
                    out.size = out.size.saturating_add(item.size);
                    let ending = ending(&item.name);
                    let runs = PROGRAMS.contains(&ending.as_str());
                    out.programs |= runs;
                    out.unknown |= !runs && !WORTHLESS.contains(&ending.as_str());
                }
            }
        }
    }
    Ok(Ok(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::FakePc;

    fn at(pc: &FakePc, folder: &str) -> Result<Contents, Left> {
        look(pc, folder, &|| true).unwrap()
    }

    #[test]
    fn the_whole_folder_is_counted() {
        let mut pc = FakePc::new();
        pc.file(r"C:\F\a.log", 5);
        pc.file(r"C:\F\In\Deep\b.dat", 7);
        let c = at(&pc, r"C:\F").unwrap();
        assert_eq!(
            (c.files, c.size, c.programs, c.links),
            (2, 12, false, false)
        );
        assert!(c.unknown && c.names.contains(r"\in\deep\b.dat"));
        pc.file(r"C:\F\In\x.DLL", 1);
        pc.link(r"C:\F\Link", r"C:\Else");
        let c = at(&pc, r"C:\F").unwrap();
        assert!(c.programs && c.links);
    }

    #[test]
    fn a_persons_file_anywhere_is_found() {
        for file in [
            r"C:\F\a\b\c\Letter.DOCX",
            r"C:\F\Saves\1.dat",
            r"C:\F\x.tar.7z",
        ] {
            let mut pc = FakePc::new();
            pc.file(file, 1);
            assert!(matches!(at(&pc, r"C:\F"), Err(Left::Personal(_))), "{file}");
        }
        let mut pc = FakePc::new();
        pc.online(r"C:\F\a.dat");
        assert!(matches!(at(&pc, r"C:\F"), Err(Left::Personal(_))));
    }

    #[test]
    fn half_a_look_is_none() {
        let mut pc = FakePc::new();
        pc.file(r"C:\F\In\a.log", 5);
        pc.cant_look(r"C:\F\In");
        assert_eq!(at(&pc, r"C:\F"), Err(Left::NotLookedThrough));
        let stopped = look(&pc, r"C:\F", &|| false);
        assert_eq!(stopped, Err(crate::Why::Stopped));
        let mut deep = String::from(r"C:\G");
        for _ in 0..DEEPEST + 3 {
            deep.push_str(r"\x");
        }
        pc.file(&format!(r"{deep}\a.log"), 1);
        assert_eq!(at(&pc, r"C:\G"), Err(Left::NotLookedThrough));
    }

    #[test]
    fn the_lists_are_in_order() {
        assert!(PERSONAL.is_sorted() && PERSONAL_FOLDERS.is_sorted() && WORTHLESS.is_sorted());
    }
}
