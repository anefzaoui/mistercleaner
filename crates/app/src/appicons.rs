//! The own icons of what MCL lists that isn't MCL's: programs, browsers, Windows items, devices,
//! packaged apps and browser extensions (#87). Anything that needs an icon has its own.
//!
//! - A [`Source`] says where one icon comes from. [`resolve`] turns what a page knows about an
//!   item (an Uninstall entry's `DisplayIcon` and `InstallLocation`, a detected program, its App
//!   Paths entry, a Winapp2 `DetectFile`, a package, a device...) into the item's sources, best
//!   first, in #87's order; the last is always our own icon for its [`Kind`]. It reads files and
//!   the registry, so it runs on the loader's own thread, never the window's.
//! - [`load`] reads one source at one size in physical pixels (win32.rs `icon` makes the
//!   Windows calls), on the loader's thread too. A program's file is read by `mcl-iconfile`,
//!   which takes the stored size that shows best and believes nothing the file says.
//! - [`draw`] takes a [`Known`] as the page has it and shows the first of its sources that has
//!   an icon, from caches keyed by item and by source and size, so a change of display scale
//!   loads the new size; one texel per physical pixel, snapped to the grid, as `icons::draw`
//!   draws ours.
//! - A page that lists something new says what each row is with [`Known::of`]; the shared table
//!   (`pages/table.rs`) draws it.
//!
//! The thread gives a read ten seconds, then goes on without it ([`PATIENCE`]); a program that
//! changed on the disk is read again when its list is next shown ([`RECHECK`]).
//!
//! A generic icon is the last resort: [`GENERIC_USES`] lists where one is still used.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use egui::{Color32, Rect, TextureHandle, TextureOptions, Ui, pos2, vec2};

use crate::icons;

pub use mcl_iconfile::{Pixels, fit};

/// Where one icon comes from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// An icon in a file by its index (negative: a resource id): an Uninstall entry's
    /// `DisplayIcon`, a program's first icon. Programs, libraries and `.ico` files.
    File { path: PathBuf, index: i32 },
    /// The shell's icon for a path, as Explorer shows it: a file of any kind, a folder.
    Shell(PathBuf),
    /// One of the shell's stock icons: the Recycle Bin, folders, drives...
    Stock(Stock),
    /// A device class's icon, by its class GUID.
    DeviceClass(u128),
    /// A device's own icon, by its instance id; its class's when it has none.
    Device(String),
    /// A packaged (Store) app's logo, by its family name, full name or install folder.
    Package(String),
    /// A browser extension's icon, from its `manifest.json`: the browser profile's folder it
    /// is in, and its id. Its folder is `<profile>\\Extensions\\<id>` (Chrome, Edge), or its
    /// package `<profile>\\extensions\\<id>.xpi` (Firefox).
    Extension { profile: PathBuf, id: String },
    /// The icon this computer has for files of a type, by its ending (`pdf`).
    FileType(String),
    /// Our own icon for a kind of program, where the system has none of the program's own.
    Bundled(Kind),
}

/// The shell's stock icons MCL's lists use: Windows' own items and drives. The ones no list
/// shows yet say which list will.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stock {
    RecycleBin,
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the Recycle Bin's row while it holds files, once the page knows (#87)"
        )
    )]
    RecycleBinFull,
    Folder,
    DriveFixed,
    DriveRemovable,
    DriveCd,
    DriveNet,
    /// A RAM drive's chip: memory.
    DriveRam,
    #[cfg_attr(not(test), expect(dead_code, reason = "System Info's printers (#87)"))]
    Printer,
    #[cfg_attr(not(test), expect(dead_code, reason = "System Info's network (#87)"))]
    Network,
    /// A window: a program.
    Application,
    Users,
    Settings,
    /// A warning sign: a problem.
    Warning,
    /// A document of no particular kind.
    Document,
    /// Pictures.
    ImageFiles,
    /// A key: passwords.
    Key,
    /// The world: the internet.
    World,
    /// A shield: security (an antivirus with no program file to read its icon from).
    Shield,
}

impl Stock {
    /// Its SHSTOCKICONID number (shellapi.h; win32.rs's tests check them against Windows').
    pub fn siid(self) -> i32 {
        match self {
            Stock::RecycleBin => 31,
            Stock::RecycleBinFull => 32,
            Stock::Folder => 3,
            Stock::DriveFixed => 8,
            Stock::DriveRemovable => 7,
            Stock::DriveCd => 11,
            Stock::DriveNet => 9,
            Stock::DriveRam => 12,
            Stock::Printer => 16,
            Stock::Network => 17,
            Stock::Application => 2,
            Stock::Users => 96,
            // Windows 8 and later; Windows 7 answers no icon and the next source is used.
            Stock::Settings => 106,
            Stock::Document => 0,
            Stock::ImageFiles => 72,
            Stock::Key => 81,
            Stock::World => 13,
            Stock::Warning => 78,
            Stock::Shield => 77,
        }
    }
}

/// A kind of program, for our own icon when the system has none of the program's own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    Browser,
    GameLauncher,
    Archiver,
    MediaPlayer,
    Office,
    Developer,
    SystemTool,
    /// A browser's extension.
    Addon,
    /// Any other program: the generic icon.
    #[default]
    App,
}

impl Kind {
    #[cfg(test)]
    pub const ALL: [Kind; 9] = [
        Kind::Browser,
        Kind::GameLauncher,
        Kind::Archiver,
        Kind::MediaPlayer,
        Kind::Office,
        Kind::Developer,
        Kind::SystemTool,
        Kind::Addon,
        Kind::App,
    ];

    /// Our drawing for this kind (icons.rs `kinds`).
    pub fn icon(self) -> &'static icons::Icon {
        use icons::kinds as k;
        match self {
            Kind::Browser => k::BROWSER,
            Kind::GameLauncher => &k::GAME,
            Kind::Archiver => &k::ARCHIVE,
            Kind::MediaPlayer => &k::MEDIA,
            Kind::Office => &k::OFFICE,
            Kind::Developer => &k::DEVELOPER,
            Kind::SystemTool => &k::SYSTEM,
            Kind::Addon => &k::ADDON,
            Kind::App => &k::APP,
        }
    }
}

/// Where a list still shows a bundled or generic icon instead of the item's own, and why. It
/// can only shrink: a test holds its length, so a new use has to be argued in review (REVIEW.md).
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "a list for review, held by a test")
)]
pub const GENERIC_USES: &[(&str, &str)] = &[
    (
        "a program found by a registry key alone, with no file to read",
        "Bundled(kind): the system has no icon of the program's own",
    ),
    (
        "System Info's drive letters",
        "the shell's stock icon for the kind of drive: a drive's own icon comes from its \
         folder, whose autorun.inf may point anywhere, and the shell is never asked for a \
         folder's icon",
    ),
    (
        "System Info's processor",
        "its device class's icon: Windows gives processors no icon of their own, so the class's \
         is the one Device Manager shows for each",
    ),
    (
        "System Info's memory modules",
        "the Memory device class's icon: a memory module is no device to Windows (the firmware \
         lists it, Plug and Play doesn't), so it has no icon of its own; the class's is the one \
         Windows has for memory",
    ),
    (
        "System Info's built-in devices Windows lists no device for",
        "the device class's icon for the device's kind (sound, network, storage...): the \
         firmware names a device that Windows doesn't list at its address (turned off, or no \
         driver), so there is no device to take an icon from; the class's is the one Device \
         Manager shows for that kind",
    ),
    (
        "System Info's network connections Windows lists no device for",
        "the network adapters' class icon: the loopback interface and dial-up connections are \
         made by Windows itself, with no device to take an icon from; the class's is the one \
         Device Manager shows for that kind",
    ),
    (
        "System Info's antivirus without a program file",
        "the shell's shield: Security Center names each product's program, but an old or \
         broken product may name none, or a file that isn't there, leaving no icon to read",
    ),
    (
        "a startup entry with no icon to read",
        "our drawing for a program: its file is gone or can't be looked at, isn't on this PC's \
         drives (never opened), is kept online only, or Windows didn't answer in time; it holds no \
         icon itself (a script, a document, a folder: Windows takes theirs from settings any \
         program can point anywhere); or the entry names no file (a shortcut to a thing of \
         Windows' own, without an icon) or is too long to be a command",
    ),
    (
        "Debloat's apps without a picture in their package",
        "Bundled(kind): some hidden parts of Windows (dialogs, first-run pages) name a logo that \
         isn't in their folder, or is an empty picture, so there is none to read",
    ),
];

// ---- What a page knows, and the sources it gives. ----

/// What a page knows about one item, as it has it (quotes, `%Variables%`): every field but the
/// name and kind is optional. Owned, so a page hands it over and the loader's thread resolves it
/// (files and the registry are read there, never on the window's thread).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Known {
    /// The item's name, to pick the main program of an install folder.
    pub name: String,
    /// What kind of program it is, for our own icon when the system has none.
    pub kind: Kind,
    /// Files the page has found and judged itself, best first, each with the index of its icon: the
    /// paths are taken as they are (a `%` in one is part of its name).
    pub files: Vec<(PathBuf, i32)>,
    /// An Uninstall entry's `DisplayIcon`.
    pub display_icon: Option<String>,
    /// An Uninstall entry's `InstallLocation`.
    pub install_location: Option<String>,
    /// A program file found for the item (a running program, a known path).
    pub exe: Option<String>,
    /// The program's App Paths name (`firefox.exe`).
    pub app_path: Option<String>,
    /// A Winapp2 entry's `DetectFile` (a file or a folder).
    pub detect_file: Option<String>,
    /// A packaged app's family name or full name (never a path).
    pub package: Option<String>,
    /// A browser extension: its browser profile's folder and its id.
    pub extension: Option<(PathBuf, String)>,
    /// A file's type, by its ending (`pdf`), for the icon this computer has for such files.
    pub file_type: Option<String>,
    /// A Windows item's stock icon.
    pub stock: Option<Stock>,
    /// A device's instance id.
    pub device: Option<String>,
    /// A device class's GUID.
    pub device_class: Option<u128>,
}

/// What one row of a list is, for [`Known::of`].
#[allow(dead_code, reason = "each page takes the ones its rows are (#87)")]
#[derive(Clone, Copy, Debug)]
pub enum Item<'a> {
    /// A program: its name, and its file or an icon's place as its entry writes it
    /// (`"C:\\Apps\\a.exe",0`), when there is one.
    Program(&'a str, Option<&'a str>),
    /// One of Windows' own programs, by its path under the Windows folder
    /// (`System32\\rstrui.exe`): a restore point is that one's.
    Windows(&'a str),
    /// A Store app, by its package's family or full name.
    App(&'a str),
    /// A browser extension: its browser profile's folder and its id.
    Extension(&'a Path, &'a str),
    /// A file: a program shows its own icon, any other the one of its type. It needn't be there
    /// any more (a deleted file).
    File(&'a Path),
    Folder,
    /// A drive, by its kind (`Stock::DriveFixed`).
    Drive(Stock),
}

#[allow(dead_code, reason = "each page takes the ones its rows are (#87)")]
impl Known {
    /// What row `item` needs to show its own icon. Made once, with the page's rows:
    ///
    /// ```ignore
    /// row.icon = Known::of(Item::File(&path));
    /// // then, in the table's `Rows`:
    /// fn icon(&self, id: usize) -> Option<&Known> { Some(&self.rows[id].icon) }
    /// // or, in a list of the page's own (16 x 16 points): appicons::draw(ui, &row.icon, square);
    /// ```
    pub fn of(item: Item) -> Known {
        let known = Known::default();
        match item {
            Item::Program(name, file) => Known {
                name: name.into(),
                display_icon: file.map(Into::into),
                ..known
            },
            Item::Windows(file) => Known {
                kind: Kind::SystemTool,
                exe: Some(format!(r"%SystemRoot%\{file}")),
                stock: Some(Stock::Application),
                ..known
            },
            Item::App(package) => Known {
                package: Some(package.into()),
                ..known
            },
            Item::Extension(profile, id) => Known {
                kind: Kind::Addon,
                extension: Some((profile.into(), id.into())),
                ..known
            },
            Item::File(path) => {
                let program = has_type(path, &["exe"]);
                Known {
                    // Only a file that holds icons is ever opened for one ([`file_source`]):
                    // thousands of rows of other types share their type's.
                    files: has_type(path, &ICON_FILES)
                        .then(|| (path.to_path_buf(), 0))
                        .into_iter()
                        .collect(),
                    // Programs have no icon as a type, only their own.
                    file_type: path
                        .extension()
                        .filter(|_| !program)
                        .map(|e| e.to_string_lossy().to_lowercase()),
                    stock: Some(if program {
                        Stock::Application
                    } else {
                        Stock::Document
                    }),
                    ..known
                }
            }
            Item::Folder => Known {
                stock: Some(Stock::Folder),
                ..known
            },
            Item::Drive(kind) => Known {
                stock: Some(kind),
                ..known
            },
        }
    }
}

/// What the resolver asks of the system; a test gives its own.
pub trait System {
    /// An environment variable (`ProgramFiles`), by name in any case.
    fn env(&self, name: &str) -> Option<String>;
    fn is_file(&self, p: &Path) -> bool;
    fn is_dir(&self, p: &Path) -> bool;
    /// A program's App Paths entry (its default value, as stored).
    fn app_path(&self, exe: &str) -> Option<String>;
    /// The `.exe` files directly in `dir`, with their sizes.
    fn exes_in(&self, dir: &Path) -> Vec<(PathBuf, u64)>;
    /// Whether drive `letter` (upper case) is on this PC, not a network drive.
    fn local_drive(&self, letter: char) -> bool;
}

/// This PC.
pub struct Live;

impl System for Live {
    fn env(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }
    fn is_file(&self, p: &Path) -> bool {
        p.is_file()
    }
    fn is_dir(&self, p: &Path) -> bool {
        p.is_dir()
    }
    fn app_path(&self, exe: &str) -> Option<String> {
        app_path(exe)
    }
    fn local_drive(&self, letter: char) -> bool {
        #[cfg(windows)]
        let local = crate::win32::icon::is_local_drive(letter);
        #[cfg(not(windows))]
        let local = letter.is_ascii_alphabetic();
        local
    }
    fn exes_in(&self, dir: &Path) -> Vec<(PathBuf, u64)> {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return Vec::new();
        };
        rd.flatten()
            .filter_map(|e| {
                let p = e.path();
                let exe = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe"));
                let md = e.metadata().ok()?;
                (exe && md.is_file()).then_some((p, md.len()))
            })
            .collect()
    }
}

// ---- Only local paths. ----

/// Whether `p` may be read: an absolute path on a local drive (`C:\…`), checked after its
/// variables are expanded. Never a network path (`\\host\share`, `//host`, `\\?\UNC\…`), a
/// `\\?\` or `\\.\` device path, a relative path, a path with a second `:` (a stream), or a
/// path on a network drive. An unelevated program writes the values these paths come from (its
/// DisplayIcon and InstallLocation, its App Paths entry, its browser's extension folders); MCL
/// runs elevated, and opening a network path would connect to that computer with the account's
/// credentials, and could hang the read for a long time.
pub fn is_local(p: &Path, sys: &dyn System) -> bool {
    let s = p.as_os_str().to_string_lossy();
    let mut c = s.chars();
    let (Some(letter), Some(colon), Some(sep)) = (c.next(), c.next(), c.next()) else {
        return false;
    };
    letter.is_ascii_alphabetic()
        && colon == ':'
        && matches!(sep, '\\' | '/')
        && !s[2..].contains(':')
        && sys.local_drive(letter.to_ascii_uppercase())
}

/// Whether `s` is a packaged app's family or full name (letters, digits, `.`, `-`, `_`, `~`),
/// never a path.
pub fn is_package_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 256
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '~'))
}

/// Whether `s` is a browser extension's id (Chrome's and Edge's are 32 letters), a folder's
/// plain name, never a path. Firefox's may be a number in braces.
pub fn is_extension_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.starts_with('.')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '@' | '{' | '}'))
}

/// Whether `s` is a file's ending, never more of a path or of a registry key.
fn is_file_type(s: &str) -> bool {
    (1..=32).contains(&s.len())
        && s.chars()
            .all(|c| c.is_alphanumeric() || "-_+~#".contains(c))
}

/// A Firefox extension's package in its profile's folder.
fn package_file(profile: &Path, id: &str) -> PathBuf {
    profile.join("extensions").join(format!("{id}.xpi"))
}

/// Whether `s` is a program's file name as App Paths keys them (`firefox.exe`), never a path.
fn is_program_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 255 && !s.contains(['\\', '/', ':']) && s != "." && s != ".."
}

/// `%Name%` replaced by the variable's value; an unknown one is left as it is.
pub fn expand(s: &str, env: &dyn Fn(&str) -> Option<String>) -> String {
    expand_within(s, env, usize::MAX).unwrap_or_default()
}

/// [`expand`], for a text anyone may have written: none when it comes to more than `most`
/// characters, and no more than that is kept while it is worked out (a few variables with long
/// values could otherwise fill the memory).
pub fn expand_within(s: &str, env: &dyn Fn(&str) -> Option<String>, most: usize) -> Option<String> {
    let mut out = String::new();
    let mut left = most;
    let mut put = |t: &str| -> Option<()> {
        left = left.checked_sub(t.chars().count())?;
        out.push_str(t);
        Some(())
    };
    let mut rest = s;
    while let Some(start) = rest.find('%') {
        put(&rest[..start])?;
        let after = &rest[start + 1..];
        match after.find('%') {
            Some(end) if end > 0 => match env(&after[..end]) {
                Some(v) => {
                    put(&v)?;
                    rest = &after[end + 1..];
                }
                None => {
                    put("%")?;
                    rest = after;
                }
            },
            _ => {
                put("%")?;
                rest = after;
            }
        }
    }
    put(rest)?;
    Some(out)
}

/// A path as the registry may hold it: spaces and surrounding quotes taken off.
fn unquote(s: &str) -> &str {
    let s = s.trim();
    let s = s.strip_prefix('"').unwrap_or(s);
    s.strip_suffix('"').unwrap_or(s).trim()
}

/// An icon location as an Uninstall entry's `DisplayIcon` or a class's `IconPath` holds it:
/// `"C:\…\app.exe",0`, `C:\…\app.exe,-101`, `%ProgramFiles%\…\app.ico`: its file, variables
/// expanded, and its index (negative: a resource id; none: 0). None when there is no file in it
/// (empty, or an indirect `@{…}` string).
pub fn parse_icon_location(
    s: &str,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<(PathBuf, i32)> {
    let s = s.trim();
    if s.is_empty() || s.starts_with('@') {
        return None;
    }
    let (path, index) = if let Some(q) = s.strip_prefix('"') {
        match q.find('"') {
            Some(end) => {
                let rest = q[end + 1..].trim();
                let index = rest
                    .strip_prefix(',')
                    .and_then(|i| i.trim().parse().ok())
                    .unwrap_or(0);
                (&q[..end], index)
            }
            None => (q, 0),
        }
    } else {
        match s.rsplit_once(',') {
            Some((p, i)) if i.trim().parse::<i32>().is_ok() => (p, i.trim().parse().unwrap_or(0)),
            _ => (s, 0),
        }
    };
    let path = expand(unquote(path), env);
    (!path.is_empty()).then(|| (PathBuf::from(path), index))
}

/// The kinds of file the shell's own icon is asked for ([`Source::Shell`]): ones whose icon is
/// inside them. Never a shortcut, an internet shortcut, a library or a search connector (their
/// icon is wherever they point, which may be another computer), nor a folder (its `desktop.ini`
/// may point anywhere too).
const SHELL_FILES: [&str; 4] = ["exe", "dll", "cpl", "ico"];

/// The kinds of file that hold their icons themselves.
const ICON_FILES: [&str; 8] = ["exe", "dll", "ico", "icl", "cpl", "ocx", "scr", "mun"];

fn has_type(path: &Path, types: &[&str]) -> bool {
    path.extension().is_some_and(|x| {
        let x = x.to_string_lossy();
        types.iter().any(|e| x.eq_ignore_ascii_case(e))
    })
}

/// A file's own icon, read from the file itself: only for a file that holds icons (a program,
/// a library, an icon file). Any other file's icon would come from its type's settings, which
/// an unelevated program may point anywhere, so it gives none.
fn file_source(path: PathBuf, index: i32) -> Option<Source> {
    has_type(&path, &ICON_FILES).then_some(Source::File { path, index })
}

/// Words of a program file's name that say it isn't the program itself.
const NOT_THE_PROGRAM: [&str; 11] = [
    "unins", "uninst", "setup", "update", "crash", "report", "helper", "install", "elevat",
    "notif", "repair",
];

/// The main program of an install folder: one named like the item (a word of its name in the
/// file's), else the largest; never its uninstaller, updater or crash reporter.
pub fn main_program(exes: &[(PathBuf, u64)], name: &str) -> Option<PathBuf> {
    let words: Vec<String> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3)
        .map(str::to_lowercase)
        .collect();
    exes.iter()
        .filter_map(|(p, size)| {
            let stem = p.file_stem()?.to_string_lossy().to_lowercase();
            if NOT_THE_PROGRAM.iter().any(|w| stem.contains(w)) {
                return None;
            }
            let named = words.iter().any(|w| stem.contains(w.as_str()));
            Some(((named, *size), p))
        })
        .max_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.cmp(a.1)))
        .map(|(_, p)| p.clone())
}

/// The item's icon sources, best first, in #87's order: a device's own icon from the system, a
/// package's or extension's logo; then a program's own icon from the files found for the item
/// itself (its detected program, its `DetectFile`), then from what names it elsewhere (an
/// Uninstall entry's `DisplayIcon`, its App Paths entry, its install folder's main program), each
/// only when its file is there; then a Windows item's stock icon (alone, or where its Windows
/// program isn't there); and last, always, our own icon for its kind. What was found for the
/// item comes before an Uninstall entry, which is matched by name and can be a neighbour's.
/// Every path is checked to be local ([`is_local`]) before anything touches it. Blocking (files
/// and the registry): it runs on the loader's thread, which [`draw`] hands the item to; the dump
/// and the tests call it directly.
pub fn resolve(k: &Known, sys: &dyn System) -> Vec<Source> {
    let env = |n: &str| sys.env(n);
    // A path as written, expanded, and only when local: nothing is asked about any other.
    let path = |s: &str| Some(PathBuf::from(expand(unquote(s), &env))).filter(|p| is_local(p, sys));
    let mut out = Vec::new();
    if let Some(d) = k.device.as_deref().filter(|d| !d.trim().is_empty()) {
        out.push(Source::Device(d.trim().to_string()));
    }
    if let Some(c) = k.device_class {
        out.push(Source::DeviceClass(c));
    }
    if let Some(p) = k
        .package
        .as_deref()
        .map(str::trim)
        .filter(|p| is_package_name(p))
    {
        out.push(Source::Package(p.to_string()));
    }
    if let Some((profile, id)) = k.extension.as_ref().filter(|(profile, id)| {
        is_local(profile, sys)
            && is_extension_id(id)
            && (sys.is_dir(&profile.join("Extensions").join(id))
                || sys.is_file(&package_file(profile, id)))
    }) {
        out.push(Source::Extension {
            profile: profile.clone(),
            id: id.clone(),
        });
    }
    for (p, i) in &k.files {
        if is_local(p, sys) && sys.is_file(p) {
            out.extend(file_source(p.clone(), *i));
        }
    }
    if let Some(p) = k.exe.as_deref().and_then(path).filter(|p| sys.is_file(p)) {
        out.extend(file_source(p, 0));
    }
    // A DetectFile with wildcards names no one file.
    if let Some(p) = k
        .detect_file
        .as_deref()
        .filter(|d| !d.contains(['*', '?']))
        .and_then(path)
    {
        if sys.is_file(&p) {
            out.extend(file_source(p, 0));
        } else if sys.is_dir(&p)
            && let Some(exe) = main_program(&sys.exes_in(&p), &k.name)
        {
            out.extend(file_source(exe, 0));
        }
    }
    if let Some((p, i)) = k
        .display_icon
        .as_deref()
        .and_then(|d| parse_icon_location(d, &env))
        && is_local(&p, sys)
        && sys.is_file(&p)
    {
        out.extend(file_source(p, i));
    }
    if let Some(p) = k
        .app_path
        .as_deref()
        .filter(|a| is_program_name(a))
        .and_then(|a| sys.app_path(a))
        .and_then(|a| path(&a))
        .filter(|p| sys.is_file(p))
    {
        out.extend(file_source(p, 0));
    }
    if let Some(dir) = k
        .install_location
        .as_deref()
        .and_then(path)
        .filter(|d| sys.is_dir(d))
        && let Some(exe) = main_program(&sys.exes_in(&dir), &k.name)
    {
        out.extend(file_source(exe, 0));
    }
    if let Some(t) = k.file_type.as_deref().filter(|t| is_file_type(t)) {
        out.push(Source::FileType(t.to_lowercase()));
    }
    if let Some(s) = k.stock {
        out.push(Source::Stock(s));
    }
    out.push(Source::Bundled(k.kind));
    // The same file reached two ways is read once.
    let mut seen = Vec::new();
    out.retain(|s| {
        let new = !seen.contains(s);
        if new {
            seen.push(s.clone());
        }
        new
    });
    out
}

// ---- Reading files: packaged apps' logos and browser extensions' icons. ----

/// The largest manifest read (`AppxManifest.xml`, `manifest.json`): real ones are a few KiB.
const MAX_MANIFEST: u64 = mcl_iconfile::addon::MOST_MANIFEST;
/// The largest image file read: a 1024 px PNG is well under it.
const MAX_IMAGE_FILE: u64 = 4 << 20;
/// The largest package of a Firefox extension opened. Only its list of files, its manifest and its
/// icon are read of it.
const MAX_PACKAGE: u64 = 512 << 20;

/// A folder whose files are read (a package's, a browser extension's): the files under it, and
/// only those. Its own path, links resolved, is taken once ([`Root::new`]); each file is then
/// opened first and checked on the open handle (win32.rs `icon::open_under`), and read from that
/// handle, so a link swapped in anywhere on the way, at any time before the open, leads out of
/// the folder and is refused.
pub struct Root {
    /// The folder as given, to join names to.
    dir: PathBuf,
    /// Its final path, as Windows gives it.
    real: PathBuf,
}

impl Root {
    /// `dir`, when it is a plain folder reached through no link the account's unelevated
    /// programs made or could change (win32.rs `icon::real_dir`).
    pub fn new(dir: &Path) -> Option<Root> {
        Some(Root {
            dir: dir.to_path_buf(),
            real: real_dir(dir)?,
        })
    }

    /// The folder as given.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The file at `path`, open to be read: a plain file under this folder, of at most `cap`
    /// bytes.
    fn open(&self, path: &Path, cap: u64) -> Option<std::fs::File> {
        let f = open_under(&self.real, path)?;
        (f.metadata().ok()?.len() <= cap).then_some(f)
    }

    /// The bytes of the file at `path` under this folder, or None when it is larger than `cap`
    /// (or can't be read, or isn't under it): nothing reads a file without bound.
    pub fn read(&self, path: &Path, cap: u64) -> Option<Vec<u8>> {
        use std::io::Read;
        let mut out = Vec::new();
        self.open(path, cap)?
            .take(cap + 1)
            .read_to_end(&mut out)
            .ok()?;
        (out.len() as u64 <= cap).then_some(out)
    }

    /// An image file's width and height, from its header only (the rest isn't read).
    fn dimensions(&self, path: &Path) -> Option<(u32, u32)> {
        let f = self.open(path, MAX_IMAGE_FILE)?;
        image::ImageReader::new(std::io::BufReader::new(f))
            .with_guessed_format()
            .ok()?
            .into_dimensions()
            .ok()
    }

    /// A manifest's text, its size capped, a byte-order mark taken off.
    pub fn manifest(&self, path: &Path) -> Option<String> {
        let bytes = self.read(path, MAX_MANIFEST)?;
        let text = String::from_utf8_lossy(&bytes);
        Some(text.trim_start_matches('\u{feff}').to_string())
    }
}

#[cfg(windows)]
fn real_dir(dir: &Path) -> Option<PathBuf> {
    crate::win32::icon::real_dir(dir)
}

#[cfg(not(windows))]
fn real_dir(_: &Path) -> Option<PathBuf> {
    None
}

#[cfg(windows)]
fn open_under(root: &Path, path: &Path) -> Option<std::fs::File> {
    crate::win32::icon::open_under(root, path)
}

#[cfg(not(windows))]
fn open_under(_: &Path, _: &Path) -> Option<std::fs::File> {
    None
}

/// `rel`, a path a manifest names relative to its folder, joined to `dir`; None when it could
/// lead out of it as written: an absolute path or a drive, a UNC or device prefix, a `:` (a
/// drive or a stream), a `..`. One leading `/` is allowed (Chrome's "/icons/a.png" means the
/// extension's own root). Where links on the way lead is checked when the file is opened
/// ([`Root`]), on the handle it is read from.
pub fn inside(dir: &Path, rel: &str) -> Option<PathBuf> {
    let rel = rel.trim();
    let rel = rel.strip_prefix(['/', '\\']).unwrap_or(rel);
    if rel.is_empty()
        || rel.starts_with(['/', '\\'])
        || rel.contains(':')
        || rel.split(['/', '\\']).any(|c| c == "..")
    {
        return None;
    }
    Some(dir.join(rel))
}

/// The value of the first `name="…"` attribute in `xml` (a whole attribute name, not the end of
/// a longer one).
pub fn attribute<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let pat = format!("{name}=\"");
    let mut from = 0;
    while let Some(i) = xml[from..].find(&pat) {
        let at = from + i;
        let whole = xml[..at]
            .chars()
            .next_back()
            .is_some_and(char::is_whitespace);
        let start = at + pat.len();
        if whole {
            let end = xml[start..].find('"')?;
            return Some(&xml[start..start + end]);
        }
        from = start;
    }
    None
}

/// The logo a packaged app's `AppxManifest.xml` names for its list icon: the 44 px app list
/// logo (Windows 10 and 11), the 30 px one (8.1), the small logo (8), else the tile or the
/// package's logo. A relative path, as the manifest has it.
pub fn manifest_logo(xml: &str) -> Option<String> {
    for name in [
        "Square44x44Logo",
        "Square30x30Logo",
        "SmallLogo",
        "Square150x150Logo",
        "Logo",
    ] {
        if let Some(v) = attribute(xml, name).filter(|v| !v.trim().is_empty()) {
            return Some(v.trim().to_string());
        }
    }
    let start = xml.find("<Logo>")? + "<Logo>".len();
    let end = xml[start..].find("</Logo>")?;
    Some(xml[start..start + end].trim().to_string()).filter(|s| !s.is_empty())
}

/// One variant of a packaged app's logo and how well it fits.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Fit {
    /// Made to show without the tile's coloured plate (full colour), not a plate's glyph.
    unplated: bool,
    /// At least the size asked (so only ever reduced).
    big_enough: bool,
    /// The nearer the size asked, the better.
    nearness: std::cmp::Reverse<u32>,
}

/// The file of `logo` (a path relative to the package's folder, as its manifest names it) that
/// best fits `px` pixels: Windows keeps each logo in qualified variants beside the plain name
/// (`Logo.targetsize-48_altform-unplated.png`, `Logo.scale-200.png`); a full-colour one, the
/// smallest at least `px` wide, else the largest. High-contrast variants are left out.
pub fn package_asset(root: &Root, logo: &str, px: u32) -> Option<PathBuf> {
    // The plain name needn't exist (only its variants may), so its folder is the one checked.
    let rel = logo.trim().replace('\\', "/");
    let (sub, name) = rel.rsplit_once('/').unwrap_or(("", &rel));
    let dir = if sub.is_empty() {
        root.dir().to_path_buf()
    } else {
        inside(root.dir(), sub)?
    };
    if name.contains(':') || name == ".." {
        return None;
    }
    let file = dir.join(name);
    let stem = file.file_stem()?.to_string_lossy().to_lowercase();
    let ext = file.extension()?.to_string_lossy().to_lowercase();
    let mut best: Option<(Fit, PathBuf)> = None;
    for e in std::fs::read_dir(&dir).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_lowercase();
        let Some(middle) = name
            .strip_prefix(&format!("{stem}."))
            .and_then(|n| n.strip_suffix(&format!(".{ext}")))
            .or_else(|| (name == format!("{stem}.{ext}")).then_some(""))
        else {
            continue;
        };
        // A plain file of a sane size: never a link (it could lead anywhere) or a huge file.
        let Ok(md) = std::fs::symlink_metadata(e.path()) else {
            continue;
        };
        if !md.is_file() || md.len() > MAX_IMAGE_FILE {
            continue;
        }
        let q: Vec<&str> = middle.split('_').filter(|q| !q.is_empty()).collect();
        if q.iter()
            .any(|q| q.starts_with("contrast-") && *q != "contrast-standard")
        {
            continue;
        }
        let Some((w, h)) = root.dimensions(&e.path()) else {
            continue;
        };
        let size = w.min(h);
        let fit = Fit {
            unplated: q.contains(&"altform-unplated"),
            big_enough: size >= px,
            nearness: std::cmp::Reverse(size.abs_diff(px)),
        };
        if best.as_ref().is_none_or(|(b, _)| fit > *b) {
            best = Some((fit, e.path()));
        }
    }
    best.map(|(_, p)| p)
}

/// A packaged app's logo file for `px` pixels, from its install folder.
pub fn package_logo(root: &Root, px: u32) -> Option<PathBuf> {
    let xml = root.manifest(&root.dir().join("AppxManifest.xml"))?;
    package_asset(root, &manifest_logo(&xml)?, px)
}

/// A browser extension's folder (`<profile>\\Extensions\\<id>`) to read its icon from: its
/// id a plain name, its profile local and reached through no link a user's program made
/// ([`Root::new`]), and the extension's own folder, links resolved, still under that profile (a
/// link put in its place leads elsewhere and gives no icon).
pub fn extension_root(profile: &Path, id: &str) -> Option<Root> {
    if !is_local(profile, &Live) || !is_extension_id(id) {
        return None;
    }
    let p = Root::new(profile)?;
    let r = Root::new(&profile.join("Extensions").join(id))?;
    r.real.starts_with(&p.real).then_some(r)
}

/// Dotted numbers compared as numbers (`1.10.0_0` after `1.9.2_0`).
fn version_key(name: &str) -> Vec<u64> {
    name.split(['.', '_'])
        .map(|p| p.parse().unwrap_or(0))
        .collect()
}

/// A browser extension's icon file for `px` pixels. `root` is its version folder (holding
/// `manifest.json`) or its id folder holding version folders (Chrome's and Edge's
/// `Extensions\<id>\<version>`; the newest is read). The manifest's `icons` entry that fits
/// best and is there ([`mcl_iconfile::addon::named`]), else its action's `default_icon`.
pub fn extension_icon(root: &Root, px: u32) -> Option<PathBuf> {
    let dir = root.dir();
    let dir = if dir.join("manifest.json").is_file() {
        dir.to_path_buf()
    } else {
        // Real folders only: a link among them could lead anywhere.
        std::fs::read_dir(dir)
            .ok()?
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .map(|e| e.path())
            .filter(|p| p.join("manifest.json").is_file())
            .max_by_key(|p| version_key(&p.file_name().unwrap_or_default().to_string_lossy()))?
    };
    let text = root.manifest(&dir.join("manifest.json"))?;
    mcl_iconfile::addon::named(&text, px)
        .iter()
        .filter_map(|name| inside(&dir, name))
        .find(|file| root.open(file, MAX_IMAGE_FILE).is_some())
}

/// A Firefox extension's icon for `px` pixels, out of its package.
fn package_icon(profile: &Path, id: &str, px: u32) -> Option<Pixels> {
    if !is_local(profile, &Live) || !is_extension_id(id) {
        return None;
    }
    // Checked as an extension's folder is ([`extension_root`]).
    let root = Root::new(&profile.join("extensions"))?;
    let mut file = root.open(&package_file(profile, id), MAX_PACKAGE)?;
    mcl_iconfile::addon::icon(&mut file, px).ok()
}

// ---- Pixels: decoded, fitted to the size asked. ----

/// A PNG file's pixels, read from under `root`: only a file of at most [`MAX_IMAGE_FILE`] bytes,
/// its size read from its header before anything is decoded.
fn png_file(root: &Root, path: &Path) -> Option<Pixels> {
    mcl_iconfile::png(&root.read(path, MAX_IMAGE_FILE)?)
}

/// One source's icon at `px` x `px` physical pixels, read from the system; None when it has
/// none. Slow (files, the shell, SetupAPI): only on the loader's thread or in a test. Bundled
/// icons aren't read here: [`draw`] draws them as `icons::draw` does.
pub fn load(source: &Source, px: u32) -> Option<Pixels> {
    let px = px.clamp(1, 256);
    let local = |p: &Path| is_local(p, &Live);
    let p = match source {
        Source::Bundled(_) => None,
        // A name only: Windows says where the package is, and that place is checked too.
        Source::Package(name) if is_package_name(name) => package_folder(name)
            .filter(|f| local(f))
            .and_then(|f| Root::new(&f))
            .and_then(|r| png_file(&r, &package_logo(&r, px)?)),
        Source::Package(_) => None,
        Source::Extension { profile, id } => extension_root(profile, id)
            .and_then(|r| png_file(&r, &extension_icon(&r, px)?))
            .or_else(|| package_icon(profile, id, px)),
        Source::FileType(t) if !is_file_type(t) => None,
        Source::File { path, .. } if !local(path) => None,
        Source::Shell(path) if !local(path) || !has_type(path, &SHELL_FILES) => None,
        _ => system_icon(source, px),
    };
    p.filter(|p| p.w > 0 && p.h > 0 && p.rgba.iter().skip(3).step_by(4).any(|&a| a > 0))
        .map(|p| fit(p, px))
}

#[cfg(windows)]
fn app_path(exe: &str) -> Option<String> {
    crate::win32::icon::app_path(exe)
}

#[cfg(not(windows))]
fn app_path(_: &str) -> Option<String> {
    None
}

#[cfg(windows)]
fn package_folder(name: &str) -> Option<PathBuf> {
    crate::win32::icon::package_folder(name)
}

#[cfg(not(windows))]
fn package_folder(_: &str) -> Option<PathBuf> {
    None
}

/// The sources only Windows itself can read. A file gives only the icons it holds (never the
/// shell's generic program icon for one without), so the next source still gets its turn.
#[cfg(windows)]
fn system_icon(source: &Source, px: u32) -> Option<Pixels> {
    use crate::win32::icon as w;
    // A location the shell or a device class names is read only when it is local too.
    let located = |loc: Option<(PathBuf, i32)>| {
        loc.filter(|(f, _)| is_local(f, &Live))
            .and_then(|(f, i)| file_icon(&f, i, px))
    };
    match source {
        // A program's entry may name an icon the program no longer has: its first one then.
        Source::File { path, index } => file_icon(path, *index, px).or_else(|| {
            let another = *index != 0 && has_type(path, &["exe"]);
            another.then(|| file_icon(path, 0, px)).flatten()
        }),
        Source::FileType(t) => {
            let env = |n: &str| std::env::var(n).ok();
            located(w::type_icon(t).and_then(|l| parse_icon_location(&l, &env)))
        }
        Source::Shell(path) => w::shell_image(path, px)
            .or_else(|| located(w::shell_icon_location(path)))
            .or_else(|| w::shell_large_icon(path)),
        Source::Stock(s) => {
            located(w::stock_location(s.siid())).or_else(|| w::stock_large_icon(s.siid()))
        }
        Source::DeviceClass(c) => class_icon(*c, px),
        Source::Device(id) => {
            let (own, class) = w::device_icon(id, px);
            own.or_else(|| class.and_then(|c| class_icon(c, px)))
        }
        Source::Package(_) | Source::Extension { .. } | Source::Bundled(_) => None,
    }
}

/// Icon `index` of `file`, from the stored size that shows best at `px` ([`mcl_iconfile::icon`]).
/// Windows' own reader takes the nearest size instead, which it makes larger or smaller roughly:
/// it is asked only for what ours doesn't know, a 16-bit icon library, or a file of Windows' own.
#[cfg(windows)]
fn file_icon(file: &Path, index: i32, px: u32) -> Option<Pixels> {
    use crate::win32::icon as w;
    use mcl_iconfile::NoIcon;
    let read = |f: &Path| {
        let mut open = w::open_here(f).ok_or(NoIcon::Broken)?;
        mcl_iconfile::icon(&mut open, index, px)
    };
    let why = match read(file) {
        Ok(p) => return Some(p),
        Err(why) => why,
    };
    let root = PathBuf::from(std::env::var_os("SystemRoot")?);
    let of_windows = under(file, &root);
    // Windows 10 and 11 keep their libraries' icons in files of their own.
    if of_windows
        && why == NoIcon::NotThere
        && let Some(name) = file.file_name()
    {
        let mut kept = name.to_os_string();
        kept.push(".mun");
        if let Ok(p) = read(&root.join("SystemResources").join(kept)) {
            return Some(p);
        }
    }
    (of_windows || why == NoIcon::OtherKind)
        .then(|| w::from_file(file, index, px))
        .flatten()
}

/// Whether `file` is written as a path under `folder`, in any case. Only to choose who reads it: it
/// decides nothing about what may be opened.
#[cfg(windows)]
fn under(file: &Path, folder: &Path) -> bool {
    let parts = |p: &Path| -> Vec<String> {
        let text = |c: std::path::Component| c.as_os_str().to_string_lossy().to_lowercase();
        p.components().map(text).collect()
    };
    parts(file).starts_with(&parts(folder))
}

/// What tells that a source changed since it was read: its file's time and length, or its package's
/// place. 0 for what can't change, and for what isn't there.
fn stamp(source: &Source) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let of = |p: &Path| {
        let md = std::fs::metadata(p).ok()?;
        Some((p.to_path_buf(), md.modified().ok(), md.len()))
    };
    let seen = match source {
        Source::File { path, .. } => of(path),
        Source::Package(name) if is_package_name(name) => package_folder(name)
            .filter(|f| is_local(f, &Live))
            .and_then(|f| of(&f.join("AppxManifest.xml"))),
        // A new version is a new folder in the extension's own.
        Source::Extension { profile, id } => {
            of(&profile.join("Extensions").join(id)).or_else(|| of(&package_file(profile, id)))
        }
        _ => None,
    };
    seen.map_or(0, |seen| {
        let mut h = DefaultHasher::new();
        seen.hash(&mut h);
        h.finish().max(1)
    })
}

/// A device class's icon: its IconPath entries at the size asked, else SetupAPI's.
#[cfg(windows)]
fn class_icon(class: u128, px: u32) -> Option<Pixels> {
    use crate::win32::icon as w;
    let env = |n: &str| std::env::var(n).ok();
    w::device_class_icon_paths(class)
        .iter()
        .filter_map(|p| parse_icon_location(p, &env))
        .filter(|(f, _)| is_local(f, &Live))
        .find_map(|(f, i)| file_icon(&f, i, px))
        .or_else(|| w::device_class_icon(class))
}

#[cfg(not(windows))]
fn system_icon(_: &Source, _: u32) -> Option<Pixels> {
    None
}

/// A bundled icon's pixels at `px` (the kind icons, resampled as icons.rs does).
pub fn bundled(kind: Kind, px: u32) -> Pixels {
    let im = icons::pixels(kind.icon(), px);
    Pixels {
        w: im.size[0] as u32,
        h: im.size[1] as u32,
        rgba: im
            .pixels
            .iter()
            .flat_map(|c| c.to_srgba_unmultiplied())
            .collect(),
    }
}

/// COM on this thread while the guard lives (win32.rs `icon::Com`).
#[cfg(windows)]
fn com() -> crate::win32::icon::Com {
    crate::win32::icon::Com::init()
}

#[cfg(not(windows))]
fn com() {}

// ---- The cache and the loader's thread. ----

/// One icon in the cache: a source at a size in physical pixels.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub source: Source,
    pub px: u32,
}

/// Where one icon is.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// Asked for, not read yet.
    Loading,
    /// Read: the source has no icon.
    Missing,
    /// Read.
    Ready,
}

enum Slot {
    Loading,
    Missing,
    /// The pixels until the window makes them a texture, then the texture.
    Ready {
        pixels: Option<Arc<Pixels>>,
        texture: Option<TextureHandle>,
    },
}

struct Entry {
    slot: Slot,
    /// When it was last asked for (the clock below), for dropping the oldest first.
    used: u64,
    bytes: usize,
    /// It is read again when next asked for, and shown as it was until then: its file changed
    /// since, or it was never read because nothing was ([`MOST_STUCK`]).
    changed: bool,
    /// Its read was given up and hasn't come back: the answer still counts, however late, and it
    /// isn't read a second time meanwhile.
    late: bool,
}

/// An item's sources, once its `Known` is resolved on the loader's thread.
struct Chain {
    sources: Option<Arc<Vec<Source>>>,
    /// Each source's [`stamp`] when it was resolved.
    stamps: Vec<u64>,
    used: u64,
    /// When it was resolved, or last asked for again.
    at: Instant,
    /// When a list last showed it.
    shown: Instant,
    /// Its look at the files was given up and hasn't come back, as [`Entry::late`].
    late: bool,
}

/// The loader thread's work: an item to resolve, or one icon to read.
#[derive(Clone)]
enum Job {
    /// Boxed: a `Known` is several times the size of a `Key`.
    Resolve(Box<Known>),
    Load(Key),
}

#[derive(Default)]
struct State {
    entries: HashMap<Key, Entry>,
    chains: HashMap<Known, Chain>,
    queue: VecDeque<Job>,
    bytes: usize,
    clock: u64,
    worker: bool,
    /// The job the thread is at, and since when.
    busy: Option<(Job, Instant)>,
    /// The number of the thread at work: one that was given up has an older one.
    thread: u64,
    /// Threads given up that haven't come back.
    stuck: u32,
    /// Reads and resolves done, for the tests.
    loads: u64,
    resolves: u64,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

/// Starts the loader's thread with `work`; Err when no thread can be made.
pub type Spawn = fn(Box<dyn FnOnce() + Send>) -> std::io::Result<()>;

/// The icons read so far and the thread that reads them, shared by every list of the window.
/// The thread holds only a weak reference: when the window's memory lets go of the loader, the
/// thread ends.
#[derive(Clone)]
pub struct Loader {
    shared: Arc<Shared>,
    load: fn(&Source, u32) -> Option<Pixels>,
    resolve: fn(&Known) -> Vec<Source>,
    spawn: Spawn,
    /// The most bytes of pixels kept; the least recently used go first.
    budget: usize,
    /// The most icons kept, and the most items' sources (an icon a source doesn't have costs no
    /// pixels, but is bounded too).
    max_entries: usize,
}

/// 32 MiB: about 500 icons at 128 px (64 px at 200 %), thousands at list sizes.
pub const BUDGET: usize = 32 << 20;

/// How long one read may take. A drive that is failing, or a program of the shell's that hangs, would
/// else keep every other icon away: the item shows its next source and a new thread goes on. A drive
/// that was only slow to wake still answers, and its icon is shown then.
const PATIENCE: Duration = Duration::from_secs(10);

/// The most threads given up at one time. Then nothing more is read, and what isn't there yet shows
/// our own icons, until one of them comes back.
const MOST_STUCK: u32 = 4;

/// How old what is known of an item may be, when a list shows it again, before its files are looked
/// at again: a program that was updated, installed or removed meanwhile.
const RECHECK: Duration = Duration::from_secs(30);

/// How long a list mustn't have shown an item for it to count as shown again. A page that is drawn
/// all the time (live values) never looks at the files again, which could keep a drive awake.
const PAUSE: Duration = Duration::from_secs(5);

/// How often a list is drawn again while a read that was given up may still answer. Shorter than
/// [`PAUSE`], so this drawing alone never counts as showing an item again.
const LATE_POLL: Duration = Duration::from_secs(2);

/// How often a list with an icon still being read is drawn again: the thread never wakes the
/// window itself (holding the window would keep both alive).
const POLL: Duration = Duration::from_millis(50);

impl Default for Loader {
    fn default() -> Self {
        Loader::new(load, BUDGET, 8192)
    }
}

/// An item's sources on this PC.
fn resolve_live(k: &Known) -> Vec<Source> {
    resolve(k, &Live)
}

/// The loader's thread, named for the log.
fn spawn_thread(work: Box<dyn FnOnce() + Send>) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("mcl-icons".into())
        .spawn(work)
        .map(drop)
}

impl Loader {
    pub fn new(
        load: fn(&Source, u32) -> Option<Pixels>,
        budget: usize,
        max_entries: usize,
    ) -> Self {
        Loader {
            shared: Arc::new(Shared {
                state: Mutex::new(State::default()),
                wake: Condvar::new(),
            }),
            load,
            resolve: resolve_live,
            spawn: spawn_thread,
            budget,
            max_entries,
        }
    }

    /// The same loader resolving items with `resolve` (tests).
    #[cfg(test)]
    pub fn resolving_with(mut self, resolve: fn(&Known) -> Vec<Source>) -> Self {
        self.resolve = resolve;
        self
    }

    /// The same loader starting its thread with `spawn` (tests).
    #[cfg(test)]
    pub fn spawning_with(mut self, spawn: Spawn) -> Self {
        self.spawn = spawn;
        self
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Queues `job`, starting the thread if it isn't running: never while holding the lock (a
    /// failed start takes it again).
    fn enqueue(&self, mut s: MutexGuard<'_, State>, job: Job) {
        s.queue.push_back(job);
        let start = !s.worker;
        s.worker = true;
        drop(s);
        if start {
            self.start();
        }
        self.shared.wake.notify_one();
    }

    fn start(&self) {
        let weak = Arc::downgrade(&self.shared);
        let (load, resolve) = (self.load, self.resolve);
        let (budget, max_entries) = (self.budget, self.max_entries);
        let number = self.lock().thread;
        let work = Box::new(move || work(weak, number, load, resolve, budget, max_entries));
        if let Err(e) = (self.spawn)(work) {
            // No thread: nothing will be read. Every item shows its bundled icon instead of
            // waiting forever; the next ask tries to start the thread again.
            tracing::error!("the icon loader's thread didn't start ({e}): lists show our icons");
            let mut s = self.lock();
            s.worker = false;
            s.without_reading(false);
        }
    }

    /// Goes on without the read the thread is at, when it takes longer than `patience`: called as
    /// the window asks for icons, so it needs no thread that watches.
    fn check(&self, patience: Duration) {
        let mut s = self.lock();
        if s.busy
            .as_ref()
            .is_none_or(|(_, at)| at.elapsed() < patience)
        {
            return;
        }
        let Some((job, _)) = s.busy.take() else {
            return;
        };
        let what = match &job {
            Job::Resolve(_) => "an item's files".to_string(),
            Job::Load(key) => kind_of(&key.source),
        };
        tracing::warn!("the icon loader gave up a read that didn't end ({what})");
        s.give_up(&job, true, false);
        s.thread += 1;
        s.stuck += 1;
        if s.stuck >= MOST_STUCK {
            tracing::error!("{} icon reads didn't end: lists show our icons", s.stuck);
            s.worker = false;
            s.without_reading(true);
            return;
        }
        drop(s);
        self.start();
    }

    /// The sources of item `k` once resolved; the first ask queues it for the loader's thread
    /// (it reads files and the registry, which the window's thread never does).
    pub fn sources(&self, k: &Known) -> Option<Arc<Vec<Source>>> {
        self.check(PATIENCE);
        self.sources_known_for(k, RECHECK, PAUSE)
    }

    /// [`Loader::sources`], resolved again when older than `recheck` and not shown for `pause`;
    /// until that is done, as they were.
    fn sources_known_for(
        &self,
        k: &Known,
        recheck: Duration,
        pause: Duration,
    ) -> Option<Arc<Vec<Source>>> {
        let mut s = self.lock();
        s.clock += 1;
        let now = s.clock;
        let reads = s.stuck < MOST_STUCK;
        if let Some(c) = s.chains.get_mut(k) {
            c.used = now;
            let sources = c.sources.clone();
            let again = std::mem::replace(&mut c.shown, Instant::now()).elapsed() >= pause;
            if reads && again && !c.late && sources.is_some() && c.at.elapsed() >= recheck {
                c.at = Instant::now();
                self.enqueue(s, Job::Resolve(Box::new(k.clone())));
            }
            return sources;
        }
        if !reads {
            return Some(Arc::new(vec![Source::Bundled(k.kind)]));
        }
        s.chains.insert(
            k.clone(),
            Chain {
                sources: None,
                stamps: Vec::new(),
                used: now,
                at: Instant::now(),
                shown: Instant::now(),
                late: false,
            },
        );
        self.enqueue(s, Job::Resolve(Box::new(k.clone())));
        None
    }

    /// Where `key` is; a key not asked for yet is queued for the loader's thread.
    pub fn status(&self, key: &Key) -> Status {
        self.check(PATIENCE);
        let mut s = self.lock();
        s.clock += 1;
        let now = s.clock;
        let reads = s.stuck < MOST_STUCK;
        if let Some(e) = s.entries.get_mut(key) {
            e.used = now;
            let status = match e.slot {
                Slot::Loading => Status::Loading,
                Slot::Missing => Status::Missing,
                Slot::Ready { .. } => Status::Ready,
            };
            if reads && !e.late && std::mem::take(&mut e.changed) {
                self.enqueue(s, Job::Load(key.clone()));
            }
            return status;
        }
        if !reads {
            return Status::Missing;
        }
        s.entries.insert(
            key.clone(),
            Entry {
                slot: Slot::Loading,
                used: now,
                bytes: 0,
                changed: false,
                late: false,
            },
        );
        self.enqueue(s, Job::Load(key.clone()));
        Status::Loading
    }

    /// When to draw a list again for an answer that may still come: none when nothing is being
    /// read. The thread can't wake the window itself ([`POLL`]).
    fn waiting(&self) -> Option<Duration> {
        let s = self.lock();
        if s.busy.is_some() || !s.queue.is_empty() {
            Some(POLL)
        } else {
            (s.stuck > 0).then_some(LATE_POLL)
        }
    }

    /// The pixels of a key that is ready and not yet made a texture (tests).
    #[cfg(test)]
    pub fn pixels(&self, key: &Key) -> Option<Arc<Pixels>> {
        match &self.lock().entries.get(key)?.slot {
            Slot::Ready { pixels, .. } => pixels.clone(),
            _ => None,
        }
    }

    /// How many reads the thread has done (tests).
    #[cfg(test)]
    pub fn loads(&self) -> u64 {
        self.lock().loads
    }

    /// How many items the thread has resolved (tests).
    #[cfg(test)]
    pub fn resolves(&self) -> u64 {
        self.lock().resolves
    }

    /// The bytes of pixels kept now (tests).
    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        self.lock().bytes
    }

    /// Waits until nothing is queued or being read (tests); false on timeout.
    #[cfg(test)]
    pub fn settle(&self, timeout: Duration) -> bool {
        let end = std::time::Instant::now() + timeout;
        loop {
            {
                let s = self.lock();
                let busy = s.entries.values().any(|e| matches!(e.slot, Slot::Loading))
                    || s.chains.values().any(|c| c.sources.is_none())
                    || !s.queue.is_empty()
                    || s.busy.is_some();
                if !busy {
                    return true;
                }
            }
            if std::time::Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The texture of a ready key, made on first use (on the window's thread).
    fn texture(&self, ctx: &egui::Context, key: &Key) -> Option<TextureHandle> {
        let mut s = self.lock();
        let Slot::Ready { pixels, texture } = &mut s.entries.get_mut(key)?.slot else {
            return None;
        };
        if texture.is_none() {
            let p = pixels.take()?;
            let im =
                egui::ColorImage::from_rgba_unmultiplied([p.w as usize, p.h as usize], &p.rgba);
            *texture = Some(ctx.load_texture(
                format!("appicon {} {}", kind_of(&key.source), key.px),
                im,
                TextureOptions::LINEAR,
            ));
        }
        texture.clone()
    }
}

impl State {
    /// `job` ended without an answer: an icon not read yet is missing, an item not resolved yet
    /// shows ours. What was read before stays. `late`: a thread is still at it and may answer.
    /// `again`: an icon never tried is read when next asked for (an item is looked at again when
    /// its list is, [`RECHECK`]).
    fn give_up(&mut self, job: &Job, late: bool, again: bool) {
        match job {
            Job::Resolve(k) => {
                if let Some(c) = self.chains.get_mut(&**k) {
                    c.late = late;
                    c.sources
                        .get_or_insert_with(|| Arc::new(vec![Source::Bundled(k.kind)]));
                }
            }
            Job::Load(key) => {
                if let Some(e) = self.entries.get_mut(key) {
                    e.late = late;
                    e.changed |= again;
                    if matches!(e.slot, Slot::Loading) {
                        e.slot = Slot::Missing;
                    }
                }
            }
        }
    }

    /// Nothing is read for now: every job waiting ends without an answer.
    fn without_reading(&mut self, again: bool) {
        for job in std::mem::take(&mut self.queue) {
            self.give_up(&job, false, again);
        }
    }

    /// Thread `number` is back from its read: whether it is still the one at work. One that was
    /// given up gives its answer to what still waits for it, then ends: a newer one is at work.
    fn back(&mut self, number: u64) -> bool {
        if self.thread == number {
            self.busy = None;
            return true;
        }
        self.stuck = self.stuck.saturating_sub(1);
        false
    }
}

/// The loader's thread, number `number`: does queued jobs one at a time, outside the lock; ends once
/// the loader is gone (it holds only a weak reference, so it never keeps the loader alive), or once
/// it was given up ([`Loader::check`]).
fn work(
    shared: Weak<Shared>,
    number: u64,
    load: fn(&Source, u32) -> Option<Pixels>,
    resolve: fn(&Known) -> Vec<Source>,
    budget: usize,
    max_entries: usize,
) {
    // A program listed on a removable or optical drive with no media in it fails quietly,
    // never with Windows' "No Disk" box (#101).
    #[cfg(windows)]
    crate::win32::quiet_thread_errors();
    // COM for the shell's calls, from the thread's start until its work returns: on this stack,
    // so it ends here and not in a thread-local's destructor.
    let _com = com();
    loop {
        let job = {
            let Some(sh) = shared.upgrade() else {
                return;
            };
            let mut s = sh.state.lock().unwrap_or_else(|e| e.into_inner());
            match s.queue.pop_front() {
                Some(j) => {
                    s.busy = Some((j.clone(), Instant::now()));
                    j
                }
                None => {
                    let (s, _) = sh
                        .wake
                        .wait_timeout(s, Duration::from_millis(500))
                        .unwrap_or_else(|e| e.into_inner());
                    drop(s);
                    continue;
                }
            }
        };
        // A read that panics (a damaged file deep in a system call's wrapper) counts as having
        // no icon, said in the log; the thread goes on.
        match job {
            Job::Resolve(k) => {
                let got = std::panic::catch_unwind(|| resolve(&k)).unwrap_or_else(|_| {
                    tracing::error!("resolving an item's icon panicked: our own icon is shown");
                    vec![Source::Bundled(k.kind)]
                });
                let stamps: Vec<u64> = got.iter().map(stamp).collect();
                let Some(sh) = shared.upgrade() else {
                    return;
                };
                let mut s = sh.state.lock().unwrap_or_else(|e| e.into_inner());
                let at_work = s.back(number);
                s.resolves += 1;
                let mut changed = Vec::new();
                if let Some(c) = s.chains.get_mut(&*k).filter(|c| at_work || c.late) {
                    c.late = false;
                    let before = c.sources.iter().flat_map(|b| b.iter()).zip(&c.stamps);
                    let before: HashMap<&Source, &u64> = before.collect();
                    changed.extend(got.iter().zip(&stamps).filter_map(|(source, now)| {
                        let was = before.get(source)?;
                        (*was != now).then(|| source.clone())
                    }));
                    c.stamps = stamps;
                    c.sources = Some(Arc::new(got));
                    c.at = Instant::now();
                }
                if !changed.is_empty() {
                    let entries = s.entries.iter_mut();
                    for (_, e) in entries.filter(|(key, _)| changed.contains(&key.source)) {
                        e.changed = true;
                    }
                }
                evict(&mut s, budget, max_entries, None);
                if !at_work {
                    return;
                }
            }
            Job::Load(key) => {
                let got =
                    std::panic::catch_unwind(|| load(&key.source, key.px)).unwrap_or_else(|_| {
                        tracing::error!(
                            "reading an icon panicked ({} at {} px): shown as having none",
                            kind_of(&key.source),
                            key.px
                        );
                        None
                    });
                let Some(sh) = shared.upgrade() else {
                    return;
                };
                let mut s = sh.state.lock().unwrap_or_else(|e| e.into_inner());
                let at_work = s.back(number);
                s.loads += 1;
                let bytes = got.as_ref().map_or(0, |p| p.rgba.len());
                if let Some(e) = s.entries.get_mut(&key).filter(|e| at_work || e.late) {
                    e.late = false;
                    e.slot = match got {
                        Some(p) => Slot::Ready {
                            pixels: Some(Arc::new(p)),
                            texture: None,
                        },
                        None => Slot::Missing,
                    };
                    let before = std::mem::replace(&mut e.bytes, bytes);
                    s.bytes = s.bytes - before + bytes;
                }
                evict(&mut s, budget, max_entries, Some(&key));
                if !at_work {
                    return;
                }
            }
        }
    }
}

/// Drops the least recently used read icons until their pixels fit `budget` and their number
/// `max_entries`, and the least recently used resolved items over `max_entries`; never one
/// still being read, nor `keep` (just read, about to be drawn).
fn evict(s: &mut State, budget: usize, max_entries: usize, keep: Option<&Key>) {
    while s.bytes > budget || s.entries.len() > max_entries {
        let oldest = s
            .entries
            .iter()
            .filter(|(k, e)| !matches!(e.slot, Slot::Loading) && Some(*k) != keep)
            .min_by_key(|(_, e)| e.used)
            .map(|(k, _)| k.clone());
        let Some(k) = oldest else {
            break;
        };
        if let Some(e) = s.entries.remove(&k) {
            s.bytes -= e.bytes;
        }
    }
    while s.chains.len() > max_entries {
        let oldest = s
            .chains
            .iter()
            .filter(|(_, c)| c.sources.is_some())
            .min_by_key(|(_, c)| c.used)
            .map(|(k, _)| k.clone());
        let Some(k) = oldest else {
            break;
        };
        s.chains.remove(&k);
    }
}

/// The window's loader (one per window, kept in egui's memory).
fn loader(ctx: &egui::Context) -> Loader {
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Loader>(egui::Id::NULL).clone())
}

/// Where an icon over `r` (a square, in points) is drawn at `ppp` physical pixels per point, and
/// its size in pixels: its corner snapped to the physical pixel grid and its side whole pixels,
/// so each texel of a `px` x `px` texture lands on one pixel (as text.rs `place` does for text).
fn place(r: Rect, ppp: f32) -> (Rect, u32) {
    let px = (r.width() * ppp).round().clamp(1.0, 256.0) as u32;
    let min = pos2((r.min.x * ppp).round(), (r.min.y * ppp).round()) / ppp;
    (
        Rect::from_min_size(min, vec2(px as f32, px as f32) / ppp),
        px,
    )
}

/// Draws item `k`'s icon over `r` (a square, in points): the first of its sources that has one,
/// made at `r`'s exact size in physical pixels and `r` snapped to whole pixels, so each texel
/// lands on one pixel of the screen. The page only says what it knows: the item is resolved and
/// its icons read on the loader's thread, never this one. While that runs nothing is drawn there
/// (no stand-in flashing first) and the window is drawn again shortly; a source without an icon
/// passes to the next; our own bundled icon ends every list.
pub fn draw(ui: &Ui, k: &Known, r: Rect) {
    let ctx = ui.ctx();
    let (at, px) = place(r, ctx.pixels_per_point());
    let loader = loader(ctx);
    let Some(sources) = loader.sources(k) else {
        ctx.request_repaint_after(POLL);
        return;
    };
    // An answer on its way while something else is shown (a changed program, a slow drive) is drawn
    // without waiting for the person to move the mouse. Asked right after each look, so none that
    // comes between two is missed.
    let wake = || {
        if let Some(soon) = loader.waiting() {
            ctx.request_repaint_after(soon);
        }
    };
    wake();
    for source in sources.iter() {
        if let Source::Bundled(kind) = source {
            icons::draw(ui, kind.icon(), r, Color32::WHITE);
            return;
        }
        let key = Key {
            source: source.clone(),
            px,
        };
        let status = loader.status(&key);
        wake();
        match status {
            Status::Loading => {
                ctx.request_repaint_after(POLL);
                return;
            }
            Status::Missing => continue,
            Status::Ready => {
                if let Some(tex) = loader.texture(ctx, &key) {
                    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                    ui.painter().image(tex.id(), at, uv, Color32::WHITE);
                }
                return;
            }
        }
    }
}

/// A source's kind, for the log and the dump's report (never its path: both may be shown).
fn kind_of(s: &Source) -> String {
    match s {
        Source::File { .. } => "file icon".into(),
        Source::Shell(_) => "shell image".into(),
        Source::Stock(k) => format!("stock icon {k:?}"),
        Source::DeviceClass(_) => "device class".into(),
        Source::Device(_) => "device".into(),
        Source::Package(_) => "package logo".into(),
        Source::Extension { .. } => "extension icon".into(),
        Source::FileType(_) => "file type".into(),
        Source::Bundled(k) => format!("bundled {k:?}"),
    }
}

// ---- The developer's proof: `--dump-icons <folder>` (debug and `dev` builds). ----

/// The scales the dump writes: 100 %, 125 %, 150 % and 200 %.
pub const DUMP_SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];

/// Disk drives' device class (devguid.h).
pub const DISK_DRIVES: u128 = 0x4d36e967_e325_11ce_bfc1_08002be10318;

/// Writes the icons of a fixed list of programs and Windows items to `dir` as PNG files, at 16
/// and 32 px times each of [`DUMP_SCALES`], with two contact sheets (`sheet-windows.png`: only
/// Windows' own items; `sheet-all.png`) and `report.txt` (which source gave each icon). No
/// window. Its files show what is installed on the PC it runs on: they stay on that PC.
#[cfg(windows)]
pub fn dump(dir: &Path) -> std::io::Result<String> {
    std::fs::create_dir_all(dir)?;
    let _com = com();
    let sys = Live;
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let file = |p: String| {
        vec![Source::File {
            path: p.into(),
            index: 0,
        }]
    };
    // (name, one of Windows' own, sources)
    let mut items: Vec<(String, bool, Vec<Source>)> = Vec::new();
    let browser = |exe: &str, extra: Option<&str>| {
        resolve(
            &Known {
                app_path: Some(exe.into()),
                exe: extra.map(Into::into),
                kind: Kind::Browser,
                ..Default::default()
            },
            &sys,
        )
    };
    items.push(("edge".into(), true, browser("msedge.exe", None)));
    items.push((
        "internet-explorer".into(),
        false,
        browser(
            "IEXPLORE.EXE",
            Some(r"%ProgramFiles%\Internet Explorer\iexplore.exe"),
        ),
    ));
    for (name, exe) in [("firefox", "firefox.exe"), ("chrome", "chrome.exe")] {
        let s = browser(exe, None);
        // Only when installed: more than our own bundled icon.
        if s.len() > 1 {
            items.push((name.into(), false, s));
        }
    }
    items.push(("notepad".into(), true, file(format!(r"{root}\notepad.exe"))));
    items.push((
        "explorer".into(),
        true,
        vec![Source::Shell(format!(r"{root}\explorer.exe").into())],
    ));
    items.push((
        "calculator".into(),
        true,
        vec![Source::Package(
            "Microsoft.WindowsCalculator_8wekyb3d8bbwe".into(),
        )],
    ));
    items.push((
        "recycle-bin".into(),
        true,
        vec![Source::Stock(Stock::RecycleBin)],
    ));
    items.push((
        "disk-drives".into(),
        true,
        vec![Source::DeviceClass(DISK_DRIVES)],
    ));
    if let Some(id) = crate::win32::icon::present_devices(DISK_DRIVES)
        .into_iter()
        .next()
    {
        items.push(("a-disk-drive".into(), false, vec![Source::Device(id)]));
    }
    let entry = crate::win32::icon::uninstall_icons()
        .into_iter()
        .find_map(|u| {
            let s = resolve(
                &Known {
                    name: u.name,
                    display_icon: u.display_icon,
                    install_location: u.install_location,
                    ..Default::default()
                },
                &sys,
            );
            (s.len() > 1).then_some(s)
        });
    if let Some(s) = entry {
        items.push(("an-uninstall-entry".into(), false, s));
    }

    let sizes: Vec<u32> = [16.0f32, 32.0]
        .iter()
        .flat_map(|b| DUMP_SCALES.map(|z| (b * z).round() as u32))
        .collect();
    // 16 px at 200 % is 32 px at 100 %: each size once.
    let mut sizes = sizes;
    sizes.sort_unstable();
    sizes.dedup();
    let mut report = String::new();
    let mut rows: Vec<(bool, Vec<Pixels>)> = Vec::new();
    for (name, own, sources) in &items {
        let mut row = Vec::new();
        for &px in &sizes {
            let (p, from) = sources
                .iter()
                .find_map(|s| match s {
                    Source::Bundled(k) => Some((bundled(*k, px), s)),
                    _ => load(s, px).map(|p| (p, s)),
                })
                .map_or((None, "nothing".to_string()), |(p, s)| {
                    (Some(p), kind_of(s))
                });
            report.push_str(&format!("{name} {px}px: {from}\n"));
            if let Some(p) = p {
                save_png(&dir.join(format!("{name}-{px}.png")), &p)?;
                row.push(p);
            }
        }
        rows.push((*own, row));
    }
    let own: Vec<&Vec<Pixels>> = rows.iter().filter(|r| r.0).map(|r| &r.1).collect();
    let all: Vec<&Vec<Pixels>> = rows.iter().map(|r| &r.1).collect();
    save_png(&dir.join("sheet-windows.png"), &sheet(&own))?;
    save_png(&dir.join("sheet-all.png"), &sheet(&all))?;
    std::fs::write(dir.join("report.txt"), &report)?;
    Ok(report)
}

#[cfg(windows)]
fn save_png(path: &Path, p: &Pixels) -> std::io::Result<()> {
    image::RgbaImage::from_raw(p.w, p.h, p.rgba.clone())
        .ok_or_else(|| std::io::Error::other("pixels of the wrong length"))?
        .save(path)
        .map_err(std::io::Error::other)
}

/// Rows of icons side by side, each on a light and on a dark background.
#[cfg(windows)]
fn sheet(rows: &[&Vec<Pixels>]) -> Pixels {
    const PAD: u32 = 8;
    let cell = |p: &Pixels| p.w + PAD;
    let half = rows
        .iter()
        .map(|r| r.iter().map(cell).sum::<u32>())
        .max()
        .unwrap_or(0)
        + PAD;
    let heights: Vec<u32> = rows
        .iter()
        .map(|r| r.iter().map(|p| p.h).max().unwrap_or(0) + PAD)
        .collect();
    let (w, h) = (half * 2, heights.iter().sum::<u32>() + PAD);
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let bg = if x < half { 255 } else { 32 };
            let i = ((y * w + x) * 4) as usize;
            out[i..i + 4].copy_from_slice(&[bg, bg, bg, 255]);
        }
    }
    let mut y0 = PAD;
    for (row, rh) in rows.iter().zip(&heights) {
        for side in [0, half] {
            let mut x0 = side + PAD;
            for p in row.iter() {
                for y in 0..p.h {
                    for x in 0..p.w {
                        let s = ((y * p.w + x) * 4) as usize;
                        let d = (((y0 + y) * w + x0 + x) * 4) as usize;
                        let a = p.rgba[s + 3] as u32;
                        for c in 0..3 {
                            let (f, b) = (p.rgba[s + c] as u32, out[d + c] as u32);
                            out[d + c] = ((f * a + b * (255 - a) + 127) / 255) as u8;
                        }
                    }
                }
                x0 += cell(p);
            }
        }
        y0 += rh;
    }
    Pixels { w, h, rgba: out }
}

#[cfg(test)]
pub(crate) mod tests;
