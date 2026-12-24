//! Tools > Browser Plugins' own part (#23): the browsers on a PC, their profiles, and each
//! profile's extensions, read from the browsers' own files. It only reads. No call to Windows:
//! a PC is asked through [`Pc`], so a test gives a made-up one.
//!
//! - [`places`]: which browsers there are and where they keep their data, from the definitions
//!   Custom Clean uses (`mcl-cleaners`);
//! - [`chromium`]: Chrome, Edge, Brave, Opera, Vivaldi and the others built on Chromium;
//!   [`words`]: an extension's name in the person's language;
//! - [`firefox`]: Firefox and its relatives;
//! - [`explorer`]: Internet Explorer's add-ons, on Windows 7 to 8.1.
//!
//! Any program of the account can write these files: no text and no path in them is trusted. A
//! file that is broken, locked or too large is told ([`Unread`]) and the rest is still listed.

use std::path::{Path, PathBuf};

pub mod chromium;
pub mod explorer;
#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod firefox;
pub mod places;
pub mod words;

use mcl_cleaners::Env;

/// The largest file of a browser's settings read. Real ones are a few MB.
pub const MOST_SETTINGS: u64 = 16 << 20;
/// The largest file of one extension read (`manifest.json`, `messages.json`): real ones are KB.
pub const MOST_MANIFEST: u64 = 1 << 20;
/// The most extensions listed of one profile, and profiles of one browser.
pub const MOST_EXTENSIONS: usize = 2000;
pub const MOST_PROFILES: usize = 200;

/// A file, as far as it could be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum File {
    Whole(Vec<u8>),
    /// Surely nothing is there.
    Nothing,
    /// Larger than was asked for.
    TooLarge,
    /// It is there and can't be read, or may not be: another program holds it, no right to read
    /// it, a link, kept online only, not on this PC's drives.
    Closed,
}

/// A folder, as far as it could be looked at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dir {
    /// Where it really is, every link on the way followed.
    At(PathBuf),
    /// Surely nothing is there.
    Nothing,
    /// It is there and can't be looked at, or may be: no right to, not on this PC's drives.
    Closed,
}

/// What is in a folder; its files aren't named.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    pub folders: Vec<String>,
    pub links: Vec<String>,
    /// What can't be looked at: it may be a folder.
    pub closed: Vec<String>,
}

/// A registry key that is there and can't be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refused;

/// Whose registry, and which programs' view of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Hive {
    Account,
    Machine,
    /// The computer's, as 32-bit programs see it (64-bit Windows only).
    Machine32,
}

/// What is asked of a PC, for reading only.
pub trait Pc {
    /// The folder at `path`, when it is on this PC's drives.
    fn folder(&self, path: &Path) -> Dir;
    /// What is in a folder that [`Pc::folder`] gave. None when it can't be read.
    fn folders(&self, dir: &Path) -> Option<Names>;
    /// The file at `path`, when it has at most `most` bytes. No link on the way is followed.
    fn read(&self, path: &Path, most: u64) -> File;
    /// The names of the keys directly in a key; none in one that isn't there.
    fn keys(&self, hive: Hive, key: &str) -> Result<Vec<String>, Refused>;
    /// The names of a key's values.
    fn values(&self, hive: Hive, key: &str) -> Result<Vec<String>, Refused>;
    /// A value's text; its default one's by an empty name.
    fn text(&self, hive: Hive, key: &str, value: &str) -> Result<Option<String>, Refused>;
    fn number(&self, hive: Hive, key: &str, value: &str) -> Result<Option<u32>, Refused>;
    /// `s` with its `%Variables%` replaced.
    fn expand(&self, s: &str) -> String;
    /// The company a program file names.
    fn company(&self, path: &Path) -> Option<String>;
}

/// How a browser keeps its extensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Chromium,
    Firefox,
    InternetExplorer,
}

/// Why a file told nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Closed,
    TooLarge,
    /// It isn't what the browser writes, as far as is known: cut off, damaged, or newer.
    NotUnderstood,
    /// A link below a browser's folder: nothing says that what it leads to is the browser's.
    Link,
}

impl Why {
    pub fn words(self) -> &'static str {
        match self {
            Why::Closed => "couldn't be read",
            Why::TooLarge => "is too large to be read",
            Why::NotUnderstood => "couldn't be understood",
            Why::Link => "is a link, which isn't followed",
        }
    }
}

/// A place that told nothing: extensions, or whole browsers, may be missing from the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unread {
    /// The profile, by the name the person gave it; empty when it is about more than one.
    pub profile: String,
    /// The file, folder or key.
    pub file: String,
    pub why: Why,
}

impl Unread {
    pub(crate) fn new(profile: &str, file: &str, why: Why) -> Unread {
        Unread {
            profile: profile.into(),
            file: file.into(),
            why,
        }
    }
}

/// What the page is told: the browsers, and the places where one may be that couldn't be looked at.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub browsers: Vec<Browser>,
    pub unread: Vec<Unread>,
}

/// A browser on this PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Browser {
    /// "Google Chrome", "Brave". Never the same for two of them.
    pub name: String,
    /// What the definitions call it ("Brave Web Browser").
    pub heading: String,
    pub family: Family,
    /// Where it keeps its data; empty for Internet Explorer. No two have the same.
    pub folder: PathBuf,
    /// It is installed as a Store app is, its data in the app's own folder.
    pub packaged: bool,
    pub profiles: usize,
    pub extensions: Vec<Extension>,
    pub unread: Vec<Unread>,
    /// There are more profiles or extensions than are read.
    pub cut: bool,
}

/// Who added an extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum By {
    Person,
    /// A policy of the computer or of an organisation: the browser keeps it.
    Policy,
    /// A program on the PC.
    Program,
    /// It came with the browser.
    Browser,
    /// Loaded from a folder, as developers do.
    Developer,
    /// The browser's record doesn't say, or says something newer.
    Unknown,
}

/// Where an extension's own icon is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Icon {
    /// In its folder, `<profile>\Extensions\<id>` (a Chromium browser's).
    Folder {
        profile: PathBuf,
        id: String,
    },
    /// Packed in a file: the pictures there with their sizes.
    Packed {
        file: PathBuf,
        icons: Vec<(u32, String)>,
    },
    /// A program's or library's.
    Program(PathBuf),
    None,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Extension {
    /// The browser's own id for it.
    pub id: String,
    /// As its files tell it, in the person's language where they have it.
    pub name: String,
    pub version: Option<String>,
    pub publisher: Option<String>,
    /// None when the browser's record of it can't be understood.
    pub on: Option<bool>,
    /// Why it is off, when the browser's record says.
    pub off: Option<&'static str>,
    pub by: By,
    /// The profile's name, as the person gave it; empty for Internet Explorer.
    pub profile: String,
    /// The profile's folder.
    pub profile_folder: PathBuf,
    /// Its folder or file.
    pub file: Option<PathBuf>,
    pub icon: Icon,
}

/// A profile found: its name, as the person gave it, and its folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileAt {
    pub name: String,
    pub folder: PathBuf,
}

/// A browser's profiles.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profiles {
    pub all: Vec<ProfileAt>,
    pub unread: Vec<Unread>,
    /// There are more than are read.
    pub cut: bool,
}

/// What one profile's files told.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Profile {
    pub extensions: Vec<Extension>,
    pub unread: Vec<Unread>,
    pub cut: bool,
}

/// A path that a file of a browser names below `folder`, joined to it: none when it could lead out
/// of it as written (a drive, a share, a `..`, a stream).
pub(crate) fn below(folder: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = folder.to_path_buf();
    let mut any = false;
    for part in rel.split(['/', '\\']) {
        // Windows drops a dot or a space at a name's end: it would open another file.
        if part.is_empty() || part.contains(':') || part.ends_with(['.', ' ']) {
            return None;
        }
        out.push(part);
        any = true;
    }
    any.then_some(out)
}

/// A JSON file's content, whatever of it can be used.
pub(crate) fn json<T: serde::de::DeserializeOwned>(file: File) -> Result<Option<T>, Why> {
    match file {
        File::Nothing => Ok(None),
        File::TooLarge => Err(Why::TooLarge),
        File::Closed => Err(Why::Closed),
        File::Whole(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            serde_json::from_str(text.trim_start_matches('\u{feff}'))
                .map(Some)
                .map_err(|_| Why::NotUnderstood)
        }
    }
}

/// A text of a JSON object, when it has one that isn't empty.
pub(crate) fn text(v: &serde_json::Value, key: &str) -> Option<String> {
    let s = v.get(key)?.as_str()?.trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// Reads the browsers' data one profile after another. After each, `tell` is given all that is known
/// so far; it says `false` when nobody listens any more, and the reading ends. `language` is the
/// person's (`pt-BR`), `windows` this Windows' version (6.1: Windows 7).
pub fn read(
    pc: &dyn Pc,
    env: &Env,
    language: &str,
    windows: (u32, u32),
    tell: &mut dyn FnMut(&Found) -> bool,
) {
    let mut all = places::find(pc, env);
    if !tell(&all) {
        return;
    }
    for i in 0..all.browsers.len() {
        let (folder, family) = (all.browsers[i].folder.clone(), all.browsers[i].family);
        let profiles = match family {
            Family::Chromium => chromium::profiles(pc, &folder),
            Family::Firefox => firefox::profiles(pc, &folder),
            Family::InternetExplorer => continue,
        };
        all.browsers[i].cut |= profiles.cut;
        all.browsers[i].unread.extend(profiles.unread);
        for p in profiles.all {
            let read = match family {
                Family::Chromium => chromium::read(pc, &p, language),
                _ => firefox::read(pc, &p, language),
            };
            let Some(read) = read else { continue };
            let b = &mut all.browsers[i];
            b.profiles += 1;
            b.extensions.extend(read.extensions);
            b.unread.extend(read.unread);
            b.cut |= read.cut;
            if !tell(&all) {
                return;
            }
        }
    }
    // Later Windows has no window of Internet Explorer's to add anything to.
    if windows < (6, 4) {
        all.browsers.push(explorer::read(pc));
    }
    tell(&all);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::{FakePc, env};

    fn made_up() -> FakePc {
        let chrome = r"%local%\Google\Chrome\User Data";
        let one = br#"{"extensions":{"settings":{"a":{"manifest":{"name":"A"}}}}}"#;
        FakePc::new()
            .file(&format!(r"{chrome}\Default\Preferences"), one)
            .file(&format!(r"{chrome}\Profile 1\Preferences"), one)
            .file(
                r"%roaming%\Mozilla\Firefox\Profiles\x.main\extensions.json",
                br#"{"addons":[{"id":"f","type":"extension","active":true}]}"#,
            )
    }

    fn all(windows: (u32, u32)) -> Vec<Browser> {
        let mut last = Vec::new();
        read(&made_up(), &env(), "en", windows, &mut |b| {
            last = b.browsers.clone();
            true
        });
        last
    }

    #[test]
    fn every_browser_with_every_profile() {
        let got: Vec<(String, usize, usize)> = all((10, 0))
            .into_iter()
            .map(|b| (b.name, b.profiles, b.extensions.len()))
            .collect();
        assert_eq!(
            got,
            [("Firefox".into(), 1, 1), ("Google Chrome".into(), 2, 2)]
        );
        for (windows, there) in [((6, 1), true), ((6, 3), true), ((10, 0), false)] {
            let explorer = all(windows)
                .iter()
                .any(|b| b.family == Family::InternetExplorer);
            assert_eq!(explorer, there, "{windows:?}");
        }
    }

    /// Nobody listens any more: nothing further is read.
    #[test]
    fn it_ends_when_nobody_listens() {
        for stop in 1..=4 {
            let mut told = 0;
            read(&made_up(), &env(), "en", (10, 0), &mut |_| {
                told += 1;
                told < stop
            });
            assert_eq!(told, stop);
        }
    }

    #[test]
    fn a_path_stays_below_its_folder() {
        let base = Path::new(r"C:\a");
        assert_eq!(below(base, "b/c"), Some(PathBuf::from(r"C:\a\b\c")));
        for bad in ["", "..", r"b\..\c", r"\b", "C:\\x", "b:s", "b.", "b\\"] {
            assert_eq!(below(base, bad), None, "{bad}");
        }
    }
}
