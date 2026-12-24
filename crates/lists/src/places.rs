//! Which files and folders a person may put on the list to clean, and which are refused: what
//! Windows, the programs and the person live from. A wrong entry here deletes everything in a folder
//! each time, so what can't be made sure of is refused.
//!
//! Judged when an entry is added, and again at each analysis: the settings are a file any program of
//! the account can write, and a folder can become a link. The places to refuse are compared by where
//! they really are too, as Windows' and the person's own can lie behind links.

use std::path::Path;

use mcl_cleaners::Env;

use crate::paths::{self, Lies, is_root, lies, split};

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
    /// More is in the folder than is looked through for a program.
    TooMuch,
    /// Another drive has the letter now than when the entry was added.
    OtherDrive,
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
            Refused::TooMuch => {
                "There is too much in this folder to make sure that it holds no program. Choose \
                 folders in it."
            }
            Refused::OtherDrive => {
                "This was added on another drive than the one that has this letter now, or the drive \
                 was formatted since. Remove the entry, and add it again if this is the right place."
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
    /// Whether a program is in this folder: a library beside an `.exe`, or an uninstaller. With
    /// `deep`, in the folders in it too, down to the last one.
    fn programs(&self, folder: &str, deep: bool) -> Programs;
    /// The number the volume of `path`'s drive letter was given when it was formatted; none when
    /// that can't be told. Asked only of a place that was looked at before.
    fn drive(&self, path: &str) -> Option<u32>;
}

/// Whether there is a program in a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Programs {
    None,
    Some,
    /// More is in it than is looked through.
    TooMany,
    /// A folder couldn't be listed.
    Unread,
}

/// What an entry stands for on the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Is {
    File,
    /// A folder, without the folders in it.
    Folder,
    /// A folder with everything below it.
    Tree,
}

/// The disk itself, with what tells a volume's number ([`Look::drive`]): Windows is only called by the
/// app.
pub struct Disk(pub fn(&str) -> Option<u32>);

/// How many files and folders are looked through for a program; a folder with more is refused.
const MOST_LOOKED_AT: usize = 50_000;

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

    fn programs(&self, folder: &str, deep: bool) -> Programs {
        programs_in(Path::new(folder), deep, MOST_LOOKED_AT)
    }

    fn drive(&self, path: &str) -> Option<u32> {
        (self.0)(path)
    }
}

/// [`Look::programs`], through `most` files and folders.
fn programs_in(folder: &Path, deep: bool, most: usize) -> Programs {
    let mut open = vec![folder.to_path_buf()];
    let mut left = most;
    while let Some(dir) = open.pop() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            return Programs::Unread;
        };
        let mut names = Vec::new();
        for entry in read {
            let Ok(entry) = entry else {
                return Programs::Unread;
            };
            if left == 0 {
                return Programs::TooMany;
            }
            left -= 1;
            // A link counts as no folder: a clean goes through none.
            if deep && entry.file_type().is_ok_and(|t| t.is_dir()) {
                open.push(entry.path());
            }
            names.push(entry.file_name().to_string_lossy().into_owned());
        }
        if is_program_folder(names.into_iter()) {
            return Programs::Some;
        }
    }
    Programs::None
}

/// Whether a program is told by the names in the folder. An `.exe` alone doesn't count: downloads and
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
    /// The profile, as it is named and where it really is.
    homes: Vec<String>,
    /// What has to be known is known.
    sure: bool,
}

/// Where Windows itself says that the account's folders are, in the profile or not. Not the variables
/// of a clean: those leave out what lies outside the profile, which is what has to be refused here.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folders {
    /// Documents, Desktop, Downloads...: refused as a whole.
    pub personal: Vec<String>,
    /// Where programs keep their settings and data: refused with everything in them.
    pub data: Vec<String>,
}

/// The account's own folders, by their names in the profile, where they are if nobody moved them.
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

/// What the folders of programs that keep files on the internet are called, perhaps with an account's
/// name after a space ("OneDrive - Work").
const CLOUDS: [&str; 7] = [
    "onedrive",
    "dropbox",
    "google drive",
    "icloud drive",
    "iclouddrive",
    "nextcloud",
    "owncloud",
];

/// Whether `path` is such a folder, or one of the main folders in it: OneDrive keeps Desktop, Documents
/// and Pictures there, also after its backup of them was switched off.
fn is_cloud(path: &str) -> bool {
    let cloud = |name: &str| {
        let name = name.to_lowercase();
        CLOUDS.iter().any(|c| {
            name.strip_prefix(c)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
        })
    };
    let mut names = path[3..].rsplit('\\');
    let last = names.next().unwrap_or_default();
    let main = PERSONAL
        .iter()
        .any(|p| last.to_lowercase() == p.to_lowercase());
    cloud(last) || (main && names.next().is_some_and(cloud))
}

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
    /// From the account's variables, as Custom Clean has them, where Windows says the account's
    /// `folders` are (none when it doesn't: everything is refused then), and Mister Cleaner's `own`.
    pub fn new(
        env: &Env,
        folders: Option<&Folders>,
        own: impl IntoIterator<Item = String>,
        look: &dyn Look,
    ) -> Places {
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
            sure: !windows.is_empty()
                && !profile.is_empty()
                && !programs.is_empty()
                && folders.is_some(),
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
        if let Some(folders) = folders {
            add(folders.data.clone(), Reach::Whole, Refused::Programs);
            add(folders.personal.clone(), Reach::Itself, Refused::Personal);
        }
        add(of("Public"), Reach::Whole, Refused::OtherAccount);
        if let Some(home) = profile.first() {
            let home = home.trim_end_matches('\\');
            let personal = PERSONAL.iter().map(|n| format!("{home}\\{n}")).collect();
            add(personal, Reach::Itself, Refused::Personal);
            let data = vec![format!("{home}\\AppData")];
            add(data, Reach::Whole, Refused::Programs);
            places.homes.push(home.to_owned());
        }
        places.find(look);
        places
    }

    /// Adds where each place really is, when that is elsewhere than its name says: a junction in the
    /// profile can lead to another drive.
    fn find(&mut self, look: &dyn Look) {
        let mut real = Vec::new();
        for (place, reach, why) in &self.all {
            // One on another computer isn't asked for, and nothing there is cleaned.
            if paths::path(place).is_err() {
                continue;
            }
            match look.real(place) {
                Some(at) if lies(&at, place) == Lies::Same => {}
                Some(at) => real.push((at, *reach, *why)),
                None if look.at(place) == At::Nothing => {}
                // It is there, and could be any place.
                None => self.sure = false,
            }
        }
        let homes = real.iter().filter(|(.., why)| *why == Refused::Profile);
        self.homes.extend(homes.map(|(at, ..)| at.clone()));
        self.all.extend(real);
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
        if is_cloud(path) {
            return Err(Refused::Personal);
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
            return Ok(());
        }
        // The folder the profiles are in (`C:\Users`).
        let mut around = self.homes.iter().filter_map(|home| split(home));
        let beside = around.any(|(top, _)| lies(path, top) == Lies::Below);
        // Another Windows' accounts, on another drive.
        if beside || first == "users" {
            return Err(Refused::OtherAccount);
        }
        Ok(())
    }

    /// The first name of `path` inside the account's profile.
    fn in_profile<'a>(&self, path: &'a str) -> Option<&'a str> {
        let home = self
            .homes
            .iter()
            .find(|home| lies(path, home) == Lies::Below)?;
        // The profile has no `\` at its end, and the same length in any letter case but for a few
        // letters: counted in names, not in bytes.
        let depth = home.split('\\').count();
        path.split('\\').nth(depth)
    }

    /// Why what is at `path` isn't cleaned, by what it is on the disk too.
    pub fn look(&self, path: &str, is: Is, look: &dyn Look) -> Result<(), Refused> {
        self.judge(path)?;
        let folder = is != Is::File;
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
        if !folder {
            return Ok(());
        }
        match look.programs(path, is == Is::Tree) {
            Programs::None => Ok(()),
            Programs::Some => Err(Refused::HoldsProgram),
            Programs::TooMany => Err(Refused::TooMuch),
            Programs::Unread => Err(Refused::Unreadable),
        }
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

    #[test]
    fn a_program_is_found_in_the_folders_below_and_a_folder_too_full_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path();
        std::fs::create_dir_all(at.join(r"tools\game")).unwrap();
        for name in ["a.txt", r"tools\game\game.exe", r"tools\game\engine.dll"] {
            std::fs::write(at.join(name), b"x").unwrap();
        }
        assert_eq!(programs_in(at, false, 100), Programs::None);
        assert_eq!(programs_in(at, true, 100), Programs::Some);
        // a.txt, tools, and game in it; then its two files are too many.
        assert_eq!(programs_in(at, true, 3), Programs::TooMany);
        assert_eq!(programs_in(at, false, 1), Programs::TooMany);
        assert_eq!(programs_in(&at.join("gone"), true, 9), Programs::Unread);
    }
}
