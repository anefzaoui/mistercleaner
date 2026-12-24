//! Which files and folders a person may put on the list to clean, and which are refused: what
//! Windows, the programs and the person live from. A wrong entry here deletes everything in a folder
//! each time, so what can't be made sure of is refused.
//!
//! Judged when an entry is added, and again at each analysis: the settings are a file any program of
//! the account can write, and a folder can become a link.

use std::path::Path;

use mcl_cleaners::Env;

use crate::paths::{Lies, is_root, lies, split};

/// Why a file or folder isn't cleaned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A drive's root.
    Drive,
    /// A file straight in a drive's root.
    InRoot,
    Windows,
    /// The programs' folders, and where they keep their data.
    Programs,
    /// A folder that holds a program.
    HoldsProgram,
    /// The person's whole profile, or a folder around it.
    Profile,
    /// Documents, Pictures, Downloads...: the whole of one.
    Personal,
    OtherAccount,
    /// Mister Cleaner's own.
    Own,
    /// It is a link, or lies behind one.
    Link,
    /// Its drive stands for a folder elsewhere, or is another computer's.
    Elsewhere,
    Missing,
    /// It is a file, and the entry says folder, or the other way round.
    OtherKind,
    /// It can't be looked at.
    Unreadable,
    /// Windows didn't say where its folders or the account's are.
    Unsure,
}

impl Refused {
    /// What to tell the person.
    pub fn says(self) -> &'static str {
        match self {
            Refused::Drive => "This is a whole drive. Choose a folder on it.",
            Refused::InRoot => {
                "Windows keeps files of its own at the top of a drive. Choose a folder instead."
            }
            Refused::Windows => "This belongs to Windows, or holds something that does.",
            Refused::Programs => {
                "Programs, or their settings and data, are kept here. Custom Clean's own items \
                 clean the parts that are safe to clean."
            }
            Refused::HoldsProgram => {
                "There is a program in this folder. Cleaning it would break the program."
            }
            Refused::Profile => "This holds all of your files and settings. Choose a folder in it.",
            Refused::Personal => "This is one of your main folders. Choose a folder in it.",
            Refused::OtherAccount => "This belongs to another account of this PC.",
            Refused::Own => "Mister Cleaner keeps its own files here.",
            Refused::Link => {
                "This is a link, or lies behind one. Give the place it leads to instead."
            }
            Refused::Elsewhere => {
                "This drive stands for a place on another drive or computer. Mister Cleaner only \
                 cleans this PC's own drives."
            }
            Refused::Missing => "There is nothing at this place.",
            Refused::OtherKind => "This was a file and is a folder now, or the other way round.",
            Refused::Unreadable => "Windows doesn't let Mister Cleaner look at this.",
            Refused::Unsure => {
                "Windows didn't say where its folders or yours are, so nothing can be made sure of."
            }
        }
    }
}

/// What is at a path, a link not followed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum At {
    File,
    Folder,
    /// A link, a mount point or another file that stands for something elsewhere.
    Link,
    Nothing,
    Unreadable,
}

/// What is asked of the disk.
pub trait Look {
    fn at(&self, path: &str) -> At;
    /// The path as it really is: long names, no link, its own drive. None when it can't be told or
    /// isn't on a drive of this PC.
    fn real(&self, path: &str) -> Option<String>;
    /// Whether a program is straight in this folder: a library beside an `.exe`, or an uninstaller.
    /// True when the folder can't be listed.
    fn holds_program(&self, folder: &str) -> bool;
}

/// The disk itself.
pub struct Disk;

/// How many entries of a folder are looked at for a program. In a folder with more, only these count.
const MOST_LOOKED_AT: usize = 20_000;

impl Look for Disk {
    fn at(&self, path: &str) -> At {
        let meta = match std::fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return At::Nothing,
            Err(_) => return At::Unreadable,
        };
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
            if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return At::Link;
            }
        }
        if meta.file_type().is_symlink() {
            At::Link
        } else if meta.is_dir() {
            At::Folder
        } else {
            At::File
        }
    }

    fn real(&self, path: &str) -> Option<String> {
        let real = mcl_cleaners::real_path(Path::new(path))?;
        // A name that isn't text can't be compared.
        real.to_str().map(str::to_owned)
    }

    fn holds_program(&self, folder: &str) -> bool {
        let Ok(read) = std::fs::read_dir(folder) else {
            return true;
        };
        let names = read
            .take(MOST_LOOKED_AT)
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned());
        is_program_folder(names)
    }
}

/// [`Look::holds_program`] by the names in the folder. An `.exe` alone doesn't count: downloads and
/// installers are often what is to be cleaned.
fn is_program_folder(names: impl Iterator<Item = String>) -> bool {
    let (mut exe, mut library) = (false, false);
    for name in names {
        let name = name.to_ascii_lowercase();
        if name.ends_with(".exe") {
            if name.starts_with("unins") {
                return true;
            }
            exe = true;
        }
        library |= name.ends_with(".dll");
        if exe && library {
            return true;
        }
    }
    false
}

/// How much of a place is refused, besides everything that holds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    /// The place itself; what is in it may be cleaned.
    Itself,
    /// Everything in it too.
    Whole,
}

/// The places of this PC and of the account.
#[derive(Clone, Debug, Default)]
pub struct Places {
    all: Vec<(String, Reach, Refused)>,
    profile: String,
    /// The folder the profiles are in (`C:\Users`).
    profiles: String,
    /// What has to be known is known.
    sure: bool,
}

/// The account's own folders, by their names in the profile, where their place isn't set otherwise.
const PERSONAL: [&str; 14] = [
    "Desktop",
    "Documents",
    "Downloads",
    "Music",
    "Pictures",
    "Videos",
    "Saved Games",
    "Contacts",
    "Favorites",
    "Links",
    "Searches",
    "3D Objects",
    "OneDrive",
    "Dropbox",
];

/// Names straight on a drive that belong to a Windows, this one or another on a second disk.
const OF_WINDOWS: [&str; 13] = [
    "windows",
    "windows.old",
    "program files",
    "program files (x86)",
    "programdata",
    "system volume information",
    "recovery",
    "boot",
    "efi",
    "perflogs",
    "msocache",
    "config.msi",
    "documents and settings",
];

impl Places {
    /// From the account's variables, as Custom Clean has them, and Mister Cleaner's `own` folders.
    pub fn new(env: &Env, own: impl IntoIterator<Item = String>) -> Places {
        let of = |name: &str| -> Vec<String> {
            env.get(name)
                .unwrap_or_default()
                .iter()
                .filter(|v| !v.is_empty())
                .cloned()
                .collect()
        };
        let (windows, profile) = (of("WinDir"), of("UserProfile"));
        let programs = of("ProgramFiles");
        let mut places = Places {
            sure: !windows.is_empty() && !profile.is_empty() && !programs.is_empty(),
            ..Places::default()
        };
        let mut add = |all: Vec<String>, reach, why| {
            places
                .all
                .extend(all.into_iter().map(|place| (place, reach, why)));
        };
        // The order decides which reason is given.
        add(own.into_iter().collect(), Reach::Whole, Refused::Own);
        add(windows, Reach::Whole, Refused::Windows);
        for name in [
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "CommonProgramFiles",
            "ProgramData",
        ] {
            add(of(name), Reach::Whole, Refused::Programs);
        }
        add(profile.clone(), Reach::Itself, Refused::Profile);
        for name in ["AppData", "LocalAppData", "LocalLowAppData"] {
            add(of(name), Reach::Whole, Refused::Programs);
        }
        for name in ["Documents", "Music", "Pictures", "Video"] {
            add(of(name), Reach::Itself, Refused::Personal);
        }
        if let Some(home) = profile.first() {
            let home = home.trim_end_matches('\\');
            let personal = PERSONAL.iter().map(|n| format!("{home}\\{n}")).collect();
            add(personal, Reach::Itself, Refused::Personal);
            let data = vec![format!("{home}\\AppData")];
            add(data, Reach::Whole, Refused::Programs);
            places.profile = home.to_owned();
            places.profiles = split(home).map_or_else(String::new, |(top, _)| top.to_owned());
        }
        places
    }

    /// Why `path`, a full one, isn't cleaned, by its text alone.
    pub fn judge(&self, path: &str) -> Result<(), Refused> {
        if is_root(path) {
            return Err(Refused::Drive);
        }
        if !self.sure {
            return Err(Refused::Unsure);
        }
        for (place, reach, why) in &self.all {
            match lies(path, place) {
                Lies::Same | Lies::Above => return Err(*why),
                Lies::Below if *reach == Reach::Whole => return Err(*why),
                Lies::Below | Lies::Apart => {}
            }
        }
        let first = path[3..].split('\\').next().unwrap_or_default();
        let first = first.to_lowercase();
        if first.starts_with('$') || OF_WINDOWS.contains(&first.as_str()) {
            return Err(Refused::Windows);
        }
        if let Some(name) = self.in_profile(path) {
            let name = name.to_lowercase();
            // The account's registry, and the keys and settings of programs that keep them there.
            if name.starts_with("ntuser") {
                return Err(Refused::Windows);
            }
            if name.starts_with('.') {
                return Err(Refused::Programs);
            }
            // A second cloud folder ("OneDrive - Work"), the whole of it.
            if name.starts_with("onedrive") && lies(path, &self.profile) == Lies::Below {
                let whole =
                    split(path).is_some_and(|(top, _)| lies(top, &self.profile) == Lies::Same);
                if whole {
                    return Err(Refused::Personal);
                }
            }
            return Ok(());
        }
        let around = lies(path, &self.profiles);
        // Another Windows' accounts, on another drive.
        if around == Lies::Below || first == "users" {
            return Err(Refused::OtherAccount);
        }
        Ok(())
    }

    /// The first name of `path` inside the account's profile.
    fn in_profile<'a>(&self, path: &'a str) -> Option<&'a str> {
        if lies(path, &self.profile) != Lies::Below {
            return None;
        }
        // The profile has no `\` at its end, and the same length in any letter case but for a few
        // letters: counted in names, not in bytes.
        let depth = self.profile.split('\\').count();
        path.split('\\').nth(depth)
    }

    /// Why the file (`folder`: the folder) at `path` isn't cleaned, by what it is on the disk too.
    pub fn look(&self, path: &str, folder: bool, look: &dyn Look) -> Result<(), Refused> {
        self.judge(path)?;
        // Every folder on the way, from the drive down: none may be a link.
        let mut at = path[..3].to_owned();
        let names: Vec<&str> = path[3..].split('\\').collect();
        for (n, name) in names.iter().enumerate() {
            if n > 0 {
                at.push('\\');
            }
            at.push_str(name);
            let last = n + 1 == names.len();
            match look.at(&at) {
                At::Link => return Err(Refused::Link),
                At::Nothing => return Err(Refused::Missing),
                At::Unreadable => return Err(Refused::Unreadable),
                At::Folder if last && !folder => return Err(Refused::OtherKind),
                At::File if last && folder => return Err(Refused::OtherKind),
                // Not a folder, and something in it: gone meanwhile.
                At::File if !last => return Err(Refused::Missing),
                At::File | At::Folder => {}
            }
        }
        // Nothing on the way is a link, so another place than the one named is another drive's, and
        // another spelling a short name's.
        let real = look.real(path).ok_or(Refused::Elsewhere)?;
        let same_drive = real
            .get(..3)
            .is_some_and(|d| d.eq_ignore_ascii_case(&path[..3]));
        if !same_drive || real[3..].split('\\').count() != names.len() {
            return Err(Refused::Elsewhere);
        }
        self.judge(&real)?;
        // A file straight on a drive.
        if !folder && names.len() == 1 {
            return Err(Refused::InRoot);
        }
        if folder && look.holds_program(path) {
            return Err(Refused::HoldsProgram);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_told_by_what_lies_beside_it() {
        let holds = |names: &[&str]| is_program_folder(names.iter().map(|n| n.to_string()));
        assert!(holds(&["Game.EXE", "engine.dll"]));
        assert!(holds(&["engine.dll", "readme.txt", "game.exe"]));
        assert!(holds(&["unins000.exe"]));
        // Downloaded installers, and libraries of a build.
        assert!(!holds(&["Setup.exe", "Setup (1).exe", "notes.txt"]));
        assert!(!holds(&["a.dll", "b.dll"]));
        assert!(!holds(&[]));
    }
}
