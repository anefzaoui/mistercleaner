//! Tools > Browser Plugins (#23): what `mcl-plugins` asks of a PC, answered through [`Pc`], and
//! what the page shows of what it found: text made fit for one line, each browser's and each
//! extension's own icon, and the browser's own page for its extensions.

use std::path::{Path, PathBuf};

use mcl_plugins::{Browser, By, Extension, Family, File, Icon, Why};

use super::plain::plain;
use super::startup::exact::Contents;
use super::{Data, Found, Hive, Look, Pc, is_misread, local_dir, local_file, variables};
use crate::appicons::{Kind, Known};

pub mod demo;

/// A PC as `mcl-plugins` asks it.
pub struct Asked<'a> {
    pub pc: &'a dyn Pc,
    /// Whether its registry may be asked: a test profile has none of its own for this.
    pub registry: bool,
}

fn hive(h: mcl_plugins::Hive) -> Hive {
    match h {
        mcl_plugins::Hive::Account => Hive::Account,
        mcl_plugins::Hive::Machine => Hive::Machine,
        mcl_plugins::Hive::Machine32 => Hive::Machine32,
    }
}

impl Asked<'_> {
    fn may_ask(&self, h: mcl_plugins::Hive) -> bool {
        self.registry && (h != mcl_plugins::Hive::Machine32 || self.pc.has_32_bit_view())
    }

    fn data(&self, h: mcl_plugins::Hive, key: &str, value: &str) -> Option<Data> {
        if !self.may_ask(h) {
            return None;
        }
        let all = self.pc.values(hive(h), key).ok()?;
        let found = all.into_iter().find(|v| v.name.eq_ignore_ascii_case(value));
        found.map(|v| v.data)
    }
}

impl mcl_plugins::Pc for Asked<'_> {
    fn folder(&self, path: &Path) -> Option<PathBuf> {
        local_dir(path, self.pc)
    }

    fn folders(&self, dir: &Path) -> Option<Vec<String>> {
        let names = self.pc.raw_names(dir).ok()?;
        let names = names.iter().filter_map(|n| String::from_utf16(n).ok());
        let real = |n: &String| !is_misread(n.as_ref()) && self.pc.look(&dir.join(n)) == Look::Dir;
        Some(names.filter(real).collect())
    }

    fn read(&self, path: &Path, most: u64) -> File {
        match local_file(path, self.pc) {
            // The path itself: a link on the way led elsewhere, and nothing says it is the
            // browser's.
            Found::File(real) if real == path => {}
            Found::Missing | Found::Folder => return File::Nothing,
            _ => return File::Closed,
        }
        match self.pc.raw_file(path, most) {
            Contents::Whole(b) => File::Whole(b),
            Contents::TooLong => File::TooLarge,
            Contents::NoFile => File::Nothing,
            Contents::Unread => File::Closed,
        }
    }

    fn keys(&self, h: mcl_plugins::Hive, key: &str) -> Vec<String> {
        if !self.may_ask(h) {
            return Vec::new();
        }
        self.pc.keys(hive(h), key).unwrap_or_default()
    }

    fn values(&self, h: mcl_plugins::Hive, key: &str) -> Vec<String> {
        if !self.may_ask(h) {
            return Vec::new();
        }
        let all = self.pc.values(hive(h), key).unwrap_or_default();
        all.into_iter().map(|v| v.name).collect()
    }

    fn text(&self, h: mcl_plugins::Hive, key: &str, value: &str) -> Option<String> {
        match self.data(h, key, value)? {
            Data::Text(t) => Some(t),
            _ => None,
        }
    }

    fn number(&self, h: mcl_plugins::Hive, key: &str, value: &str) -> Option<u32> {
        match self.data(h, key, value)? {
            Data::Number(n) => Some(n),
            _ => None,
        }
    }

    fn expand(&self, s: &str) -> String {
        variables(s, self.pc).unwrap_or_default()
    }

    fn company(&self, path: &Path) -> Option<String> {
        match local_file(path, self.pc) {
            Found::File(p) => self.pc.company(&p),
            _ => None,
        }
    }
}

/// A browser as the page shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Tab {
    pub name: String,
    pub family: Family,
    pub icon: Known,
    /// Its program, when it was found.
    pub program: Option<PathBuf>,
    /// Its own page for its extensions.
    pub address: &'static str,
    pub profiles: usize,
    pub rows: Vec<Row>,
    /// What couldn't be read, a sentence for each.
    pub unread: Vec<String>,
    pub cut: bool,
}

/// An extension as the page shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Its own id, which stays with it from one reading to the next.
    pub id: String,
    pub name: String,
    pub version: String,
    pub publisher: String,
    pub profile: String,
    pub file: String,
    pub on: Option<bool>,
    pub off: Option<&'static str>,
    pub by: By,
    pub icon: Known,
}

/// The program's name of a browser that Windows knows by it (App Paths), and its own page for its
/// extensions. Any Chromium browser knows `chrome://extensions`.
fn known(b: &Browser) -> (Option<&'static str>, &'static str) {
    match b.name.as_str() {
        "Google Chrome" => (Some("chrome.exe"), "chrome://extensions"),
        "Microsoft Edge" => (Some("msedge.exe"), "edge://extensions"),
        "Brave" => (Some("brave.exe"), "brave://extensions"),
        "Vivaldi" => (Some("vivaldi.exe"), "vivaldi://extensions"),
        "Opera" => (Some("opera.exe"), "opera://extensions"),
        "Firefox" => (Some("firefox.exe"), "about:addons"),
        "LibreWolf" => (Some("librewolf.exe"), "about:addons"),
        "Waterfox" => (Some("waterfox.exe"), "about:addons"),
        "Zen" => (Some("zen.exe"), "about:addons"),
        "Internet Explorer" => (Some("iexplore.exe"), ""),
        _ if b.family == Family::Firefox => (None, "about:addons"),
        _ => (None, "chrome://extensions"),
    }
}

/// What is known of `b`'s program, for its icon and to start it. `entry` is its Uninstall
/// entry's `DisplayIcon` and `InstallLocation`.
pub fn program(b: &Browser, entry: Option<(Option<String>, Option<String>)>) -> Known {
    let (display_icon, install_location) = entry.unwrap_or_default();
    Known {
        name: b.name.clone(),
        kind: Kind::Browser,
        app_path: known(b).0.map(str::to_string),
        display_icon,
        install_location,
        ..Known::default()
    }
}

impl Tab {
    /// `b` with what is known of its program, and the program itself.
    pub fn new(b: &Browser, icon: Known, program: Option<PathBuf>) -> Tab {
        let unread = b
            .unread
            .iter()
            .map(|u| {
                let what = format!("{} {}", u.file, Why::words(u.why));
                match plain(&u.profile) {
                    // Internet Explorer has no profile to name.
                    p if p.is_empty() => what,
                    p => format!("{p}: {what}"),
                }
            })
            .collect();
        Tab {
            name: plain(&b.name),
            family: b.family,
            icon,
            program,
            address: known(b).1,
            profiles: b.profiles,
            rows: b.extensions.iter().map(Row::new).collect(),
            unread,
            cut: b.cut,
        }
    }
}

impl Row {
    fn new(e: &Extension) -> Row {
        let mut icon = Known {
            name: plain(&e.name),
            ..Known::default()
        };
        match &e.icon {
            Icon::Folder { profile, id } => icon.extension = Some((profile.clone(), id.clone())),
            Icon::Packed { file, icons } => icon.packed = Some((file.clone(), icons.clone())),
            Icon::Program(p) => icon.files = vec![(p.clone(), 0)],
            Icon::None => {}
        }
        let or_id = |s: String| if s.is_empty() { plain(&e.id) } else { s };
        Row {
            id: format!("{}\n{}", e.profile_folder.display(), e.id),
            name: or_id(plain(&e.name)),
            version: e.version.as_deref().map(plain).unwrap_or_default(),
            publisher: e.publisher.as_deref().map(plain).unwrap_or_default(),
            profile: plain(&e.profile),
            file: e
                .file
                .as_ref()
                .map(|f| plain(&f.to_string_lossy()))
                .unwrap_or_default(),
            on: e.on,
            off: e.off,
            by: e.by,
            icon,
        }
    }

    /// The "Added by" column.
    pub fn added(&self) -> &'static str {
        match self.by {
            By::Person => "You",
            By::Policy => "A policy",
            By::Program => "A program",
            By::Browser => "The browser",
            By::Developer => "A folder",
        }
    }

    /// The same as a sentence, for the row's note.
    pub fn added_means(&self) -> &'static str {
        match self.by {
            By::Person => "Added in the browser, or by its sync",
            By::Policy => {
                "Added or set by a policy of this PC or of an organisation: the browser keeps it so"
            }
            By::Program => "Added by a program on this PC",
            By::Browser => "Came with the browser",
            By::Developer => "Loaded from a folder, as developers do",
        }
    }
}

/// Reads this PC's browsers on the reading's own thread; `tell` is given all tabs known so far, and
/// says `false` once nobody listens.
#[cfg(windows)]
pub fn read(tell: &dyn Fn(Vec<Tab>) -> bool) {
    use crate::cleaning::account::Account;
    use crate::cleaning::icons;
    use crate::win32::{plugins, programs::ThisPc};

    let account = Account::current();
    let asked = Asked {
        pc: &ThisPc,
        registry: account.own,
    };
    let installed = icons::installed(&account);
    let mut programs: Vec<(String, Known, Option<PathBuf>)> = Vec::new();
    let windows = (account.windows.0, account.windows.1);
    let language = plugins::language();
    mcl_plugins::read(&asked, &account.env, &language, windows, &mut |all| {
        let tabs = all.iter().map(|b| {
            if !programs.iter().any(|p| p.0 == b.name) {
                // Another edition has an entry of its own: never the ordinary one's.
                let base = mcl_plugins::places::name_of(&b.heading) == b.name;
                let entry = if base {
                    icons::browser_installed_as(&installed, &b.heading, Some(&b.folder))
                } else {
                    icons::installed_as(&installed, &b.name)
                };
                let entry = entry.map(|e| (e.display_icon.clone(), e.install_location.clone()));
                let mut icon = program(b, entry);
                if !account.own {
                    icon.app_path = None;
                }
                let file = start_with(b, &icon, &ThisPc);
                programs.push((b.name.clone(), icon, file));
            }
            let p = programs.iter().find(|p| p.0 == b.name);
            let (icon, file) = p.map(|p| (p.1.clone(), p.2.clone())).unwrap_or_default();
            Tab::new(b, icon, file)
        });
        tell(tabs.collect())
    });
}

#[cfg(not(windows))]
pub fn read(tell: &dyn Fn(Vec<Tab>) -> bool) {
    // Only Windows has these places.
    tell(Vec::new());
}

/// `b`'s program, to be started: among what its icon may come from, only a file with the browser's own
/// name. An Uninstall entry may name an uninstaller or a setup program instead.
#[cfg_attr(not(windows), allow(dead_code))]
fn start_with(b: &Browser, icon: &Known, sys: &dyn crate::appicons::System) -> Option<PathBuf> {
    let own = known(b).0?;
    crate::appicons::resolve(icon, sys)
        .into_iter()
        .find_map(|s| match s {
            crate::appicons::Source::File { path, .. } => path
                .file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case(own))
                .then_some(path),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::fake::FakePc;
    use mcl_plugins::Pc as _;

    const DATA: &str = r"C:\Users\someone\AppData\Local\Google\Chrome\User Data";

    #[test]
    fn a_link_below_the_browsers_folder_is_not_followed() {
        let pc = FakePc::new()
            .holding(&format!(r"{DATA}\Default\Preferences"), b"{}".to_vec())
            .holding(r"C:\Secret\manifest.json", b"{}".to_vec())
            .link(&format!(r"{DATA}\Default\Away"), r"C:\Secret")
            .link(r"C:\Moved", DATA);
        let asked = Asked {
            pc: &pc,
            registry: false,
        };
        let read = |p: &str| asked.read(Path::new(p), 100);
        assert_eq!(
            read(&format!(r"{DATA}\Default\Preferences")),
            File::Whole(b"{}".to_vec())
        );
        assert_eq!(read(&format!(r"{DATA}\Default\None")), File::Nothing);
        assert_eq!(
            read(&format!(r"{DATA}\Default\Away\manifest.json")),
            File::Closed
        );
        assert_eq!(read(r"\\server\x\manifest.json"), File::Closed);
        assert_eq!(
            asked.read(Path::new(&format!(r"{DATA}\Default\Preferences")), 1),
            File::TooLarge
        );
        // The browser's whole folder may be a link: it is judged once, at its real place.
        assert_eq!(asked.folder(Path::new(r"C:\Moved")), Some(DATA.into()));
        assert_eq!(
            asked.folders(&Path::new(DATA).join("Default")),
            Some(vec![]),
            "a link is no folder of its own"
        );
    }

    /// Only the browser's own program is ever started: not the uninstaller its entry names.
    #[test]
    fn only_the_browsers_own_program_is_started() {
        let own = r"C:\Program Files\Google\Chrome\Application\chrome.exe";
        let setup = r"C:\Program Files\Google\Chrome\Installer\setup.exe";
        let pc = FakePc::new().file(own).file(setup);
        let mut b = Browser {
            name: "Google Chrome".into(),
            heading: "Google Chrome".into(),
            family: Family::Chromium,
            folder: DATA.into(),
            profiles: 1,
            extensions: vec![],
            unread: vec![],
            cut: false,
        };
        let with = |b: &Browser, icon: &str| {
            let k = program(b, Some((Some(icon.to_string()), None)));
            start_with(b, &k, &pc)
        };
        assert_eq!(with(&b, &format!("{own},0")), Some(own.into()));
        assert_eq!(with(&b, setup), None);
        b.name = "Example Browser".into();
        assert_eq!(with(&b, own), None, "its program's name isn't known");
    }

    /// Text and files written by anybody: one line each, nothing turned around.
    #[test]
    fn odd_text_is_made_fit_to_read() {
        let e = Extension {
            id: "x".into(),
            name: "a\nb\u{202E}c".into(),
            version: Some("1\t0".into()),
            publisher: None,
            on: None,
            off: None,
            by: By::Policy,
            profile: "Home\r\n".into(),
            profile_folder: "C:\\p".into(),
            file: None,
            icon: Icon::None,
        };
        let r = Row::new(&e);
        assert_eq!((r.name.as_str(), r.version.as_str()), ("a bc", "1 0"));
        assert_eq!(r.profile, "Home");
        let nameless = Extension {
            name: "\u{200B}".into(),
            ..e
        };
        assert_eq!(Row::new(&nameless).name, "x");
    }

    #[test]
    fn the_registry_is_asked_only_where_it_may_be() {
        let key = r"Software\Example";
        let pc = FakePc::new().text(Hive::Account, key, "Name", "yes");
        let h = mcl_plugins::Hive::Account;
        let ask = |registry| Asked { pc: &pc, registry }.text(h, key, "name");
        assert_eq!(ask(true).as_deref(), Some("yes"));
        assert_eq!(ask(false), None);
    }
}
