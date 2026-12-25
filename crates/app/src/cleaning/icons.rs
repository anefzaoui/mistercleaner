//! Each Custom Clean row's icon (#87): what the page knows of the program or Windows item a row
//! names, as appicons.rs's [`Known`], which finds that thing's own icon on the loader's thread.
//!
//! - A group naming a program (Microsoft Edge, Internet Explorer, Windows Explorer, Firefox,
//!   Google Chrome, another browser) shows the program's icon; a group of a kind (System,
//!   Utilities, Games) keeps our drawn group icon.
//! - An application found by its Winapp2 entry shows its own icon; a Windows item shows Windows'
//!   own stock or program icon where one fits it (the Recycle Bin, the thumbnails).
//! - A part of a program's group (Firefox's Cookies, a browser heading's caches) shows none: its
//!   program's icon is above it.
//!
//! On a test profile (`MCL_TEST_PROFILE`) only what is in the profile is used: its files, never
//! this PC's App Paths or Uninstall entries. Windows' own programs and items are this Windows'.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use mcl_cleaners::{Env, Item, Limits};

use super::account::Account;
use super::catalog::{self, Row};
use crate::appicons::{self, Kind, Known, Stock, System};

/// A program of Windows' own, by the group it names on the Windows tab. Its App Paths name is
/// read only on the account this copy runs as (`own`), never for a test profile.
fn windows_group(name: &str, own: bool) -> Option<Known> {
    let program = |kind: Kind, app_path: Option<&str>, exe: &str, stock: Option<Stock>| Known {
        name: name.into(),
        kind,
        app_path: app_path.filter(|_| own).map(Into::into),
        exe: Some(exe.into()),
        stock,
        ..Default::default()
    };
    Some(match name {
        "Microsoft Edge" => program(
            Kind::Browser,
            Some("msedge.exe"),
            r"%ProgramFiles(x86)%\Microsoft\Edge\Application\msedge.exe",
            None,
        ),
        // Windows 11 has no Internet Explorer: the internet's stock icon then.
        "Internet Explorer" => program(
            Kind::Browser,
            Some("IEXPLORE.EXE"),
            r"%ProgramFiles%\Internet Explorer\iexplore.exe",
            Some(Stock::World),
        ),
        "Windows Explorer" => program(
            Kind::SystemTool,
            None,
            r"%SystemRoot%\explorer.exe",
            Some(Stock::Folder),
        ),
        _ => return None,
    })
}

/// A Windows item's own icon: the icon of the Windows program that shows the same thing, or of
/// Windows' own picture of it in `shell32.dll` (by resource id, the same from Windows 7 on where
/// it has it), with the shell's stock icon that fits it for where that program or picture isn't
/// there; or the stock icon alone. Every item of the Windows tab has one.
fn windows_item(label: &str) -> Option<Known> {
    let stock = |s: Stock| Known {
        name: label.into(),
        kind: Kind::SystemTool,
        stock: Some(s),
        ..Default::default()
    };
    let program = |exe: &str, s: Stock| Known {
        exe: Some(exe.into()),
        ..stock(s)
    };
    let shell32 = |id: i32, s: Stock| Known {
        display_icon: Some(format!(r"%SystemRoot%\System32\shell32.dll,-{id}")),
        ..stock(s)
    };
    // shell32.dll's pictures, by resource id.
    const RUN: i32 = 25;
    const RECENT: i32 = 21;
    const DESKTOP: i32 = 35;
    const TASKBAR_AND_START: i32 = 40;
    const CLIPBOARD: i32 = 16763;
    const WINDOWS: i32 = 16782;
    Some(match label {
        // Windows Explorer's items.
        "Recent Documents" => stock(Stock::Document),
        "Run (in Start Menu)" => shell32(RUN, Stock::Application),
        "Other Explorer MRUs" => shell32(RECENT, Stock::Folder),
        "Thumbnail Cache" => stock(Stock::ImageFiles),
        "Taskbar Jump Lists" => shell32(TASKBAR_AND_START, Stock::Application),
        "Network Passwords" => stock(Stock::Key),
        // System's.
        "Empty Recycle Bin" => stock(Stock::RecycleBin),
        "Temporary Files" => program(r"%SystemRoot%\System32\cleanmgr.exe", Stock::Folder),
        "Clipboard" => shell32(CLIPBOARD, Stock::Document),
        "Memory Dumps" => stock(Stock::DriveRam),
        "Chkdsk File Fragments" => stock(Stock::DriveFixed),
        "Windows Log Files" => program(r"%SystemRoot%\System32\eventvwr.exe", Stock::Document),
        "Windows Error Reporting" => program(r"%SystemRoot%\System32\wercon.exe", Stock::Warning),
        "DNS Cache" => stock(Stock::World),
        "Font Cache" => program(r"%SystemRoot%\System32\fontview.exe", Stock::Document),
        "Start Menu Shortcuts" => shell32(TASKBAR_AND_START, Stock::Folder),
        "Desktop Shortcuts" => shell32(DESKTOP, Stock::Folder),
        // Advanced.
        "Windows Event Logs" => program(r"%SystemRoot%\System32\eventvwr.exe", Stock::Document),
        "Old Prefetch data" => stock(Stock::Folder),
        "Menu Order Cache" => shell32(TASKBAR_AND_START, Stock::Folder),
        "Tray Notifications Cache" => shell32(TASKBAR_AND_START, Stock::Application),
        "Window Size/Location Cache" => stock(Stock::Application),
        "Environment Path" => program(
            r"%SystemRoot%\System32\SystemPropertiesAdvanced.exe",
            Stock::Settings,
        ),
        "User Assist History" => stock(Stock::Users),
        "IIS Log Files" => program(r"%SystemRoot%\System32\inetsrv\InetMgr.exe", Stock::Folder),
        "Old Windows Installation" => shell32(WINDOWS, Stock::DriveFixed),
        "Custom Files and Folders" => stock(Stock::Folder),
        "Wipe Free Space" => stock(Stock::DriveFixed),
        _ => return None,
    })
}

/// Gives the Windows tab's rows their icons: Windows' own programs' groups and every Windows
/// item. Their paths keep their `%Variables%`: this Windows' own, expanded when the icon is
/// looked for. `own`: the rows are for the account this copy runs as, not a test profile.
pub fn windows(rows: &mut [Row], own: bool) {
    for row in rows {
        match row {
            Row::Group { name, icon, .. } => *icon = windows_group(name, own),
            Row::Item {
                group, label, icon, ..
            } => {
                // Edge's and Internet Explorer's items are parts of them: their group shows the
                // icon.
                if !matches!(group.as_str(), "Microsoft Edge" | "Internet Explorer") {
                    *icon = windows_item(label);
                }
            }
        }
    }
}

/// A program the Applications tab has a group of its own for (the page's browsers): its App
/// Paths name, where it installs, and its name in the Uninstall entries.
struct Program {
    group: &'static str,
    app_path: &'static str,
    exes: &'static [&'static str],
    installed_as: &'static str,
}

const PROGRAMS: &[Program] = &[
    Program {
        group: "Firefox",
        app_path: "firefox.exe",
        exes: &[r"%ProgramFiles%\Mozilla Firefox\firefox.exe"],
        installed_as: "Mozilla Firefox",
    },
    Program {
        group: "Google Chrome",
        app_path: "chrome.exe",
        exes: &[
            r"%ProgramFiles%\Google\Chrome\Application\chrome.exe",
            r"%LocalAppData%\Google\Chrome\Application\chrome.exe",
        ],
        installed_as: "Google Chrome",
    },
];

/// An installed program as its Uninstall entry has it.
#[derive(Clone, Debug, Default)]
pub struct Installed {
    pub name: String,
    pub display_icon: Option<String>,
    pub install_location: Option<String>,
}

/// The programs this PC's Uninstall entries list (win32.rs `icon::uninstall_icons`): read only
/// for the account this copy runs as ([`Account::own`]), never for a test profile.
pub fn installed(account: &Account) -> Vec<Installed> {
    if !account.own {
        return Vec::new();
    }
    #[cfg(windows)]
    let all = crate::win32::icon::uninstall_icons()
        .into_iter()
        .map(|u| Installed {
            name: u.name,
            display_icon: u.display_icon,
            install_location: u.install_location,
        })
        .collect();
    #[cfg(not(windows))]
    let all = Vec::new();
    all
}

/// A name's words, lower case: "7-Zip 23.01 (x64)" is `7 zip 23 01 x64`.
fn words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// Whether the words left after a program's name in an Uninstall entry's name say only which
/// build it is: versions (`2025.9.0`, `v3`), architectures (`(x64)`, `x86`, `64-bit`) and
/// locales (`en-US`). "Mullvad VPN" isn't a build of "Mullvad", nor "After Effects" of "Adobe".
fn only_build(rest: &[String]) -> bool {
    let digits = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit());
    let letters2 = |w: &str| w.len() == 2 && w.chars().all(|c| c.is_ascii_alphabetic());
    let mut i = 0;
    while i < rest.len() {
        let w = rest[i].as_str();
        // A locale is a language and a region: `en us`.
        if letters2(w) && rest.get(i + 1).is_some_and(|n| letters2(n)) {
            i += 2;
            continue;
        }
        let build = digits(w)
            || w.strip_prefix('v').is_some_and(digits)
            || matches!(
                w,
                "x64" | "x86" | "x32" | "amd64" | "arm64" | "ia64" | "win64" | "win32" | "bit"
            );
        if !build {
            return false;
        }
        i += 1;
    }
    true
}

/// The Uninstall entry of the program called `name`: one whose name is `name` word for word,
/// else one whose name is `name` followed only by its build ([`only_build`]: "VLC Media Player"
/// is "VLC media player 3.0.20", "7-Zip" is "7-Zip 23.01 (x64)"). None for a name too short to
/// tell, and for a name that is only the start of another program's ("CCleaner" isn't
/// "CCleaner Browser"): that row gets our own icon, never a neighbour's.
pub fn installed_as<'a>(installed: &'a [Installed], name: &str) -> Option<&'a Installed> {
    let want = words(name);
    if want.concat().len() < 3 {
        return None;
    }
    let rest = |i: &Installed| {
        let w = words(&i.name);
        w.starts_with(&want).then(|| w[want.len()..].to_vec())
    };
    installed
        .iter()
        .find(|i| rest(i).is_some_and(|r| r.is_empty()))
        .or_else(|| {
            installed
                .iter()
                .find(|i| rest(i).is_some_and(|r| only_build(&r)))
        })
}

/// The folder names of a path as an Uninstall entry or a detection has it (quotes and an icon's
/// `,index` aside), lower case.
fn folder_names(s: &str) -> Vec<String> {
    s.trim()
        .trim_matches('"')
        .split(['\\', '/'])
        .map(|c| c.trim_matches('"').to_lowercase())
        .filter(|c| !c.is_empty())
        .collect()
}

/// The Uninstall entry of the browser a Winapp2 heading names: by the heading itself, then as
/// "<name> Browser" and "<name> Web Browser" ("Mullvad Web Browser" is "Mullvad Browser", never
/// "Mullvad VPN"), and only then by its bare name ("Brave Web Browser" is "Brave"). The bare
/// name can be another program's ("CCleaner" for "CCleaner Web Browser"), so that entry counts
/// only when its files sit in a folder named for the browser that its detection found too
/// (`detected`: Brave's data is in `BraveSoftware\Brave-Browser`, as its program is); never
/// without a detected path.
pub fn browser_installed_as<'a>(
    installed: &'a [Installed],
    heading: &str,
    detected: Option<&Path>,
) -> Option<&'a Installed> {
    let name = program_name(heading);
    let named = [
        heading.to_string(),
        format!("{name} Browser"),
        format!("{name} Web Browser"),
    ]
    .iter()
    .find_map(|n| installed_as(installed, n));
    if named.is_some() {
        return named;
    }
    let entry = installed_as(installed, name)?;
    let name_words: Vec<String> = words(name).into_iter().filter(|w| w.len() >= 3).collect();
    // The detected path's folders named for the browser.
    let ours: Vec<String> = folder_names(&detected?.display().to_string())
        .into_iter()
        .filter(|f| name_words.iter().any(|w| f.contains(w.as_str())))
        .collect();
    let mut theirs = [&entry.display_icon, &entry.install_location]
        .into_iter()
        .flatten()
        .flat_map(|s| folder_names(s));
    theirs.any(|f| ours.contains(&f)).then_some(entry)
}

/// The kind of program an application is, for our own icon when the system has none of its own:
/// by its heading, else by words of its name.
pub fn kind_of(heading: &str, name: &str) -> Kind {
    let name = name.to_lowercase();
    let has = |ws: &[&str]| ws.iter().any(|w| name.contains(w));
    if catalog::kind_of(heading) == catalog::Kind::Browser {
        Kind::Browser
    } else if has(&["zip", "rar", "archive", "compress"]) {
        Kind::Archiver
    } else if heading == "Games" || has(&["game", "steam", "origin", "epic", "battle.net"]) {
        Kind::GameLauncher
    } else if heading == "Multimedia" || has(&["player", "media", "music", "video"]) {
        Kind::MediaPlayer
    } else if has(&[
        "office",
        "word",
        "excel",
        "powerpoint",
        "outlook",
        "onenote",
        "acrobat",
        "reader",
        "pdf",
    ]) {
        Kind::Office
    } else if has(&[
        "visual studio",
        "code",
        "git",
        "python",
        "java",
        "node",
        "sdk",
    ]) {
        Kind::Developer
    } else if matches!(heading, "Utilities" | "Windows") {
        Kind::SystemTool
    } else {
        Kind::App
    }
}

/// `s` with its `%Variables%` given the account's values (its first value of each), so a test
/// profile's paths stay inside it; an unknown variable stays as written (and gives no file).
fn expand(s: &str, env: &Env) -> String {
    appicons::expand(s, &|n| env.get(n).and_then(|v| v.first().cloned()))
}

/// The first of `paths` that is a file, its variables the account's. A path that isn't local
/// (a variable redirected to a network share) is never touched ([`appicons::is_local`]).
fn first_file(paths: &[&str], env: &Env, sys: &dyn System) -> Option<String> {
    paths
        .iter()
        .map(|p| expand(p, env))
        .find(|p| appicons::is_local(Path::new(p), sys) && sys.is_file(Path::new(p)))
}

/// A browser's or other program's name from its Winapp2 heading: "Brave Web Browser" is Brave,
/// "Thunderbird Email Client" Thunderbird (the names their Uninstall entries start with).
pub fn program_name(heading: &str) -> &str {
    [
        " Web Browser",
        " Web browser",
        " Email Client",
        " Internet Suite",
        " Browser",
    ]
    .iter()
    .find_map(|s| heading.strip_suffix(s))
    .filter(|n| !n.trim().is_empty())
    .unwrap_or(heading)
}

/// What is known of a program on `account`: its Uninstall entry (the account's own only), and a
/// file found for it, which comes first ([`appicons::resolve`]).
fn program(name: &str, kind: Kind, detected: Option<PathBuf>, entry: Option<&Installed>) -> Known {
    Known {
        name: name.into(),
        kind,
        display_icon: entry.and_then(|e| e.display_icon.clone()),
        install_location: entry.and_then(|e| e.install_location.clone()),
        detect_file: detected.map(|p| p.display().to_string()),
        ..Default::default()
    }
}

/// Gives the Applications tab's rows their icons, on `account`, from the definitions `defs` the
/// rows were made from: the page's browsers' groups (their App Paths names and install paths on
/// the account's own PC, their Uninstall entries), other browsers' headings and each application
/// found (the file or folder its detection found, its Uninstall entry). Reads files and the
/// registry: on the background thread that finds the applications, never the window's.
pub fn applications(rows: &mut [Row], defs: &[Item], account: &Account, installed: &[Installed]) {
    let by_id: HashMap<&str, &Item> = defs.iter().map(|d| (d.id.as_str(), d)).collect();
    let limits = Limits::default();
    let found = |id: &str| -> Option<PathBuf> {
        let d = by_id.get(id)?;
        mcl_cleaners::detected_paths(d, &account.env, &limits, 1)
            .into_iter()
            .next()
    };
    // The detected file of each item row, for its heading's group above it too.
    let mut first_found: HashMap<String, PathBuf> = HashMap::new();
    for row in rows.iter_mut() {
        if let Row::Item {
            group,
            label,
            defs: ids,
            icon,
            ..
        } = row
            && !PROGRAMS.iter().any(|p| p.group == group)
            && let [id] = ids.as_slice()
        {
            let detected = found(id);
            if let Some(d) = &detected {
                first_found
                    .entry(group.clone())
                    .or_insert_with(|| d.clone());
            }
            // A browser's entries are parts of it (its caches, its cookies): the browser's icon
            // is on their heading, as on the page's own browser groups.
            if catalog::kind_of(group) != catalog::Kind::Browser {
                let entry = installed_as(installed, label);
                *icon = Some(program(label, kind_of(group, label), detected, entry));
            }
        }
    }
    for row in rows.iter_mut() {
        let Row::Group { name, kind, icon } = row else {
            continue;
        };
        if let Some(p) = PROGRAMS.iter().find(|p| p.group == name) {
            let entry = installed_as(installed, p.installed_as);
            let mut k = program(p.installed_as, Kind::Browser, None, entry);
            k.name = name.clone();
            if account.own {
                k.app_path = Some(p.app_path.into());
            }
            k.exe = first_file(p.exes, &account.env, &appicons::Live);
            *icon = Some(k);
        } else if *kind == catalog::Kind::Browser {
            let detected = first_found.get(name.as_str()).cloned();
            let entry = browser_installed_as(installed, name, detected.as_deref());
            let mut k = program(program_name(name), Kind::Browser, detected, entry);
            k.name = name.clone();
            *icon = Some(k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cleaning::account::{memory_registry, test_env};
    use std::sync::{Arc, Mutex};

    /// A PC that notes every path and App Paths name it is asked about; every file is there
    /// (`files`) or none is.
    #[derive(Default)]
    struct Spy {
        files: bool,
        asked: Mutex<Vec<String>>,
    }

    impl Spy {
        fn note(&self, s: String) {
            self.asked.lock().unwrap().push(s);
        }
        fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
    }

    impl System for Spy {
        fn env(&self, name: &str) -> Option<String> {
            let v = match name.to_ascii_uppercase().as_str() {
                "SYSTEMROOT" => r"C:\Windows",
                "PROGRAMFILES" => r"C:\Program Files",
                "PROGRAMFILES(X86)" => r"C:\Program Files (x86)",
                _ => return None,
            };
            Some(v.into())
        }
        fn is_file(&self, p: &Path) -> bool {
            self.note(p.display().to_string());
            self.files
        }
        fn is_dir(&self, p: &Path) -> bool {
            self.note(p.display().to_string());
            false
        }
        fn app_path(&self, exe: &str) -> Option<String> {
            self.note(format!("App Paths: {exe}"));
            None
        }
        fn exes_in(&self, p: &Path) -> Vec<(PathBuf, u64)> {
            self.note(p.display().to_string());
            Vec::new()
        }
        fn local_drive(&self, _: char) -> bool {
            true
        }
    }

    /// Every row's icon, in order.
    fn icons(rows: &[Row]) -> Vec<Option<Known>> {
        rows.iter()
            .map(|r| match r {
                Row::Group { icon, .. } | Row::Item { icon, .. } => icon.clone(),
            })
            .collect()
    }

    fn entry(name: &str, icon: &str) -> Installed {
        Installed {
            name: name.into(),
            display_icon: Some(icon.into()),
            install_location: None,
        }
    }

    #[test]
    fn an_application_is_found_among_the_installed_by_its_names_words() {
        let installed = [
            entry("7-Zip 23.01 (x64)", r"C:\7z\7zFM.exe"),
            entry("VLC media player", r"C:\VLC\vlc.exe,0"),
            entry("Steam", r"C:\Steam\steam.exe"),
        ];
        let icon = |n: &str| installed_as(&installed, n).and_then(|i| i.display_icon.clone());
        assert_eq!(icon("7-Zip").as_deref(), Some(r"C:\7z\7zFM.exe"));
        assert_eq!(
            icon("VLC Media Player").as_deref(),
            Some(r"C:\VLC\vlc.exe,0")
        );
        assert_eq!(icon("Steam").as_deref(), Some(r"C:\Steam\steam.exe"));
        // Not a word-for-word start: not it.
        assert_eq!(icon("Zip"), None);
        assert_eq!(icon("Steam Cleaner Pro"), None);
        // Too short to tell.
        assert_eq!(icon("Go"), None);
    }

    /// Only a version, an architecture or a locale may follow the name; anything else is another
    /// program.
    #[test]
    fn only_a_build_may_follow_a_programs_name() {
        let builds = [
            "Mozilla Firefox (x64 en-US)",
            "Mozilla Firefox 2025.9.0",
            "Mozilla Firefox v3",
            "Mozilla Firefox (64-bit)",
            "Mozilla Firefox x86 fr-FR 140.0.1",
        ];
        for name in builds {
            let installed = [entry(name, r"C:\Firefox\firefox.exe")];
            assert!(
                installed_as(&installed, "Mozilla Firefox").is_some(),
                "{name}"
            );
        }
        let others = [
            "Mozilla Firefox ESR",
            "Mozilla Firefox Developer Edition",
            "Mozilla Firefox en",
            "Mozilla Maintenance Service",
        ];
        for name in others {
            let installed = [entry(name, r"C:\Firefox\firefox.exe")];
            assert!(
                installed_as(&installed, "Mozilla Firefox").is_none(),
                "{name}"
            );
        }
        // The name itself, word for word, before a build of it.
        let installed = [
            entry("Steam 2.10", r"C:\Old\steam.exe"),
            entry("Steam", r"C:\Steam\steam.exe"),
        ];
        assert_eq!(
            installed_as(&installed, "Steam").map(|i| i.name.as_str()),
            Some("Steam")
        );
    }

    /// A row named like the start of another program's name gets that other program's icon
    /// never: CCleaner's browser isn't CCleaner, Mullvad's browser isn't Mullvad VPN, and Adobe's
    /// row isn't After Effects.
    #[test]
    fn a_row_never_takes_a_neighbours_icon() {
        let account = Account {
            env: test_env(Path::new(r"C:\profile")),
            registry: Arc::new(memory_registry("")),
            windows: mcl_cleaners::WinVer(10, 0),
            protected: crate::cleaning::account::protect(
                &std::env::temp_dir().join("Mister Cleaner tests, not made"),
            ),
            own: false,
            left_out: Vec::new(),
        };
        let group = |name: &str, kind| Row::Group {
            name: name.into(),
            kind,
            icon: None,
        };
        let rows = |installed: &[Installed]| {
            let mut rows = vec![
                group("CCleaner Web Browser", catalog::Kind::Browser),
                group("Mullvad Web Browser", catalog::Kind::Browser),
                group("Adobe", catalog::Kind::Applications),
                Row::Item {
                    id: "winapp2/adobe".into(),
                    group: "Adobe".into(),
                    label: "Adobe".into(),
                    default_on: false,
                    loses: None,
                    note: None,
                    unread: false,
                    defs: vec!["winapp2/adobe".into()],
                    reach: mcl_cleaners::reach::Reach::Whole,
                    icon: None,
                },
            ];
            applications(&mut rows, &[], &account, installed);
            rows.into_iter()
                .map(|r| match r {
                    Row::Group { icon, .. } | Row::Item { icon, .. } => icon,
                })
                .collect::<Vec<_>>()
        };
        let shown = |k: &Option<Known>| k.as_ref().and_then(|k| k.display_icon.clone());
        let all = [
            entry("CCleaner", r"C:\CCleaner\CCleaner64.exe"),
            entry("CCleaner Browser", r"C:\CCleaner Browser\browser.exe"),
            entry("Mullvad VPN", r"C:\Mullvad VPN\Mullvad VPN.exe"),
            entry("Mullvad Browser", r"C:\Mullvad Browser\mullvadbrowser.exe"),
            entry("Adobe After Effects 2024", r"C:\Adobe\AfterFX.exe"),
        ];
        let icons = rows(&all);
        assert_eq!(
            shown(&icons[0]).as_deref(),
            Some(r"C:\CCleaner Browser\browser.exe")
        );
        assert_eq!(
            shown(&icons[1]).as_deref(),
            Some(r"C:\Mullvad Browser\mullvadbrowser.exe")
        );
        assert!(
            icons[2].is_none(),
            "a heading of a kind keeps our group icon"
        );
        let adobe = icons[3].clone().unwrap();
        assert_eq!(adobe.display_icon, None, "Adobe isn't After Effects");
        assert_eq!(adobe.install_location, None);
        // Without the browsers' own entries: our browser icon, never the cleaner's or the
        // VPN's.
        let icons = rows(&[all[0].clone(), all[2].clone(), all[4].clone()]);
        assert_eq!(shown(&icons[0]), None);
        assert_eq!(shown(&icons[1]), None);
        assert_eq!(icons[1].as_ref().map(|k| k.kind), Some(Kind::Browser));
        assert_eq!(
            appicons::resolve(icons[1].as_ref().unwrap(), &appicons::Live),
            [appicons::Source::Bundled(Kind::Browser)]
        );
    }

    #[test]
    fn a_browsers_heading_names_its_program() {
        assert_eq!(program_name("Brave Web Browser"), "Brave");
        assert_eq!(program_name("Genspark Web browser"), "Genspark");
        assert_eq!(program_name("Thunderbird Email Client"), "Thunderbird");
        assert_eq!(
            program_name("360 Secure Browser Web Browser"),
            "360 Secure Browser"
        );
        assert_eq!(program_name("Games"), "Games");
        assert_eq!(program_name(" Browser"), " Browser");
        let installed = [entry("Brave", r"C:\Brave\brave.exe,0")];
        assert!(installed_as(&installed, program_name("Brave Web Browser")).is_some());
    }

    /// A browser heading's bare name counts only when the entry's files sit in a folder named
    /// for the browser that its detection found too: Brave's do, CCleaner's (the cleaner's)
    /// don't for CCleaner's browser.
    #[test]
    fn a_browsers_bare_name_counts_only_beside_what_its_detection_found() {
        let brave = [entry(
            "Brave",
            r#""C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",0"#,
        )];
        let data = Path::new(r"C:\Profile\AppData\Local\BraveSoftware\Brave-Browser\User Data");
        assert!(browser_installed_as(&brave, "Brave Web Browser", Some(data)).is_some());
        assert!(browser_installed_as(&brave, "Brave Web Browser", None).is_none());
        let elsewhere = Path::new(r"C:\Profile\AppData\Local\Other\User Data");
        assert!(browser_installed_as(&brave, "Brave Web Browser", Some(elsewhere)).is_none());
        let cleaner = [entry(
            "CCleaner",
            r"C:\Program Files\CCleaner\CCleaner64.exe",
        )];
        let browser_data = Path::new(r"C:\Profile\AppData\Local\CCleaner Browser\User Data");
        assert!(
            browser_installed_as(&cleaner, "CCleaner Web Browser", Some(browser_data)).is_none()
        );
        // Its own entry, by its name, needs no detected path.
        let both = [
            cleaner[0].clone(),
            entry("CCleaner Browser", r"C:\CCB\browser.exe"),
        ];
        assert_eq!(
            browser_installed_as(&both, "CCleaner Web Browser", None).map(|e| e.name.as_str()),
            Some("CCleaner Browser")
        );
    }

    #[test]
    fn kinds_come_from_the_heading_then_the_name() {
        assert_eq!(kind_of("Some Web Browser", "Cache"), Kind::Browser);
        assert_eq!(kind_of("Utilities", "7-Zip"), Kind::Archiver);
        assert_eq!(kind_of("Multimedia", "Winamp"), Kind::MediaPlayer);
        assert_eq!(kind_of("Games", "Old Game"), Kind::GameLauncher);
        assert_eq!(kind_of("Applications", "Adobe Acrobat"), Kind::Office);
        assert_eq!(kind_of("Applications", "Visual Studio"), Kind::Developer);
        assert_eq!(kind_of("Utilities", "Defender"), Kind::SystemTool);
        assert_eq!(kind_of("Internet", "Downloader"), Kind::App);
    }

    /// The Windows tab: Windows' own programs' groups, the items with an icon that fits, and
    /// none for the parts of a browser or for a group of a kind.
    #[test]
    fn the_windows_tab_names_windows_own_programs_and_items() {
        let rows = catalog::windows_rows(true);
        let icon_of = |want: &str| {
            rows.iter()
                .find_map(|r| match r {
                    Row::Group { name, icon, .. } if name == want => Some(icon.clone()),
                    Row::Item { label, icon, .. } if label == want => Some(icon.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{want} isn't a row"))
        };
        let edge = icon_of("Microsoft Edge").unwrap();
        assert_eq!(edge.app_path.as_deref(), Some("msedge.exe"));
        assert_eq!(edge.kind, Kind::Browser);
        let explorer = icon_of("Windows Explorer").unwrap();
        assert_eq!(explorer.exe.as_deref(), Some(r"%SystemRoot%\explorer.exe"));
        assert_eq!(
            icon_of("Empty Recycle Bin").unwrap().stock,
            Some(Stock::RecycleBin)
        );
        assert_eq!(
            icon_of("Thumbnail Cache").unwrap().stock,
            Some(Stock::ImageFiles)
        );
        assert!(icon_of("System").is_none());
        assert!(icon_of("Advanced").is_none());
        // Edge's Cookies are Edge's: no icon of their own.
        let parts = rows.iter().filter(|r| {
            matches!(r, Row::Item { group, icon: Some(_), .. }
                if group == "Microsoft Edge" || group == "Internet Explorer")
        });
        assert_eq!(parts.count(), 0);
    }

    /// Every item of the Windows tab (but a browser's parts, under their browser's icon) shows
    /// Windows' own icon: its program's or its picture's where they are there, else the shell's
    /// stock icon that fits; never our generic drawing (none of `GENERIC_USES` is the Windows
    /// tab's).
    #[test]
    fn every_windows_item_shows_windows_own_icon() {
        let rows = catalog::windows_rows(true);
        let (with, without) = (
            Spy {
                files: true,
                ..Default::default()
            },
            Spy::default(),
        );
        let mut items = 0;
        for row in &rows {
            let Row::Item {
                group, label, icon, ..
            } = row
            else {
                continue;
            };
            if matches!(group.as_str(), "Microsoft Edge" | "Internet Explorer") {
                continue;
            }
            items += 1;
            let k = icon
                .as_ref()
                .unwrap_or_else(|| panic!("{label} has no icon"));
            let first = |sys: &Spy| appicons::resolve(k, sys)[0].clone();
            // Without its program or picture: the stock icon, never ours.
            assert!(
                matches!(first(&without), appicons::Source::Stock(_)),
                "{label}"
            );
            // With them: theirs, a file of Windows' own.
            if k.exe.is_some() || k.display_icon.is_some() {
                let appicons::Source::File { path, .. } = first(&with) else {
                    panic!("{label}");
                };
                assert!(path.starts_with(r"C:\Windows\System32"), "{label}");
            }
        }
        assert_eq!(items, 28);
        // The groups that name a program show it, Internet Explorer's and Explorer's with a
        // stock icon where the program isn't there.
        for name in ["Internet Explorer", "Windows Explorer"] {
            let k = icons(&rows)
                .into_iter()
                .zip(&rows)
                .find_map(|(k, r)| {
                    matches!(r, Row::Group { name: n, .. } if n == name).then_some(k)
                })
                .flatten()
                .unwrap();
            assert!(matches!(
                appicons::resolve(&k, &without)[0],
                appicons::Source::Stock(_)
            ));
        }
    }

    /// A test profile's Windows tab never asks for this PC's App Paths; the account's own does.
    #[test]
    fn a_test_profile_never_reads_app_paths() {
        let spy = Spy::default();
        for k in icons(&catalog::windows_rows(false)).iter().flatten() {
            appicons::resolve(k, &spy);
        }
        let asked = spy.asked();
        assert!(!asked.is_empty());
        assert!(
            !asked.iter().any(|a| a.starts_with("App Paths")),
            "{asked:?}"
        );
        let spy = Spy::default();
        for k in icons(&catalog::windows_rows(true)).iter().flatten() {
            appicons::resolve(k, &spy);
        }
        assert!(spy.asked().contains(&"App Paths: msedge.exe".to_string()));
    }

    /// A browser's install path under a variable redirected to a network share (HKCU\Environment
    /// can point `LocalAppData` anywhere) is never touched; the local ones still are.
    #[test]
    fn a_variable_redirected_to_a_share_is_never_touched() {
        let chrome = PROGRAMS
            .iter()
            .find(|p| p.group == "Google Chrome")
            .unwrap();
        let spy = Spy::default();
        let env = Env::new()
            .with("ProgramFiles", r"C:\Program Files")
            .with("LocalAppData", r"\\203.0.113.5\share");
        assert_eq!(first_file(chrome.exes, &env, &spy), None);
        assert_eq!(
            spy.asked(),
            [r"C:\Program Files\Google\Chrome\Application\chrome.exe"]
        );
        let spy = Spy {
            files: true,
            ..Default::default()
        };
        let env = Env::new()
            .with("ProgramFiles", "//203.0.113.5/share")
            .with("LocalAppData", r"\\?\UNC\203.0.113.5\share");
        assert_eq!(first_file(chrome.exes, &env, &spy), None);
        assert!(spy.asked().is_empty());
    }

    /// The Applications tab on a test profile: each application's icon starts from the file its
    /// detection found in the profile, nothing from this PC (no App Paths name, no Uninstall
    /// entry), and the page's browsers' install paths are the profile's.
    #[test]
    fn the_applications_tab_on_a_test_profile_uses_only_the_profile() {
        let tmp = tempfile::tempdir().unwrap();
        let root = mcl_cleaners::real_path(tmp.path()).unwrap();
        let account = Account {
            env: test_env(&root),
            registry: Arc::new(memory_registry("")),
            windows: mcl_cleaners::WinVer(10, 0),
            protected: crate::cleaning::account::protect(
                &std::env::temp_dir().join("Mister Cleaner tests, not made"),
            ),
            own: false,
            left_out: Vec::new(),
        };
        let seven = root.join(r"Program Files\7-Zip");
        std::fs::create_dir_all(&seven).unwrap();
        std::fs::write(seven.join("7zFM.exe"), b"MZ").unwrap();
        let firefox = root.join(r"Program Files\Mozilla Firefox\firefox.exe");
        std::fs::create_dir_all(firefox.parent().unwrap()).unwrap();
        std::fs::write(&firefox, b"MZ").unwrap();
        let ini = "[7-Zip *]\nLangSecRef=3024\nDetectFile=%ProgramFiles%\\7-Zip\nFileKey1=%AppData%\\7z|*.log\n\
                   [Brave Cache *]\nSection=Brave Browser\nDetectFile=%LocalAppData%\\Brave\nFileKey1=%LocalAppData%\\Brave|*.tmp\n";
        let defs = mcl_cleaners::winapp2::parse("fixture.ini", ini).items;
        let mut rows = vec![
            Row::Group {
                name: "Firefox".into(),
                kind: catalog::Kind::Browser,
                icon: None,
            },
            Row::Item {
                id: "mcl/firefox/cookies".into(),
                group: "Firefox".into(),
                label: "Cookies".into(),
                default_on: true,
                loses: None,
                note: None,
                unread: false,
                defs: vec!["bleachbit/firefox/cookies".into()],
                reach: mcl_cleaners::reach::Reach::Whole,
                icon: None,
            },
            Row::Group {
                name: "Brave Browser".into(),
                kind: catalog::Kind::Browser,
                icon: None,
            },
            Row::Item {
                id: defs[1].id.clone(),
                group: "Brave Browser".into(),
                label: "Brave Cache".into(),
                default_on: false,
                loses: None,
                note: None,
                unread: false,
                defs: vec![defs[1].id.clone()],
                reach: mcl_cleaners::reach::Reach::Whole,
                icon: None,
            },
            Row::Group {
                name: "Utilities".into(),
                kind: catalog::Kind::Utilities,
                icon: None,
            },
            Row::Item {
                id: defs[0].id.clone(),
                group: "Utilities".into(),
                label: "7-Zip".into(),
                default_on: true,
                loses: None,
                note: None,
                unread: false,
                defs: vec![defs[0].id.clone()],
                reach: mcl_cleaners::reach::Reach::Whole,
                icon: None,
            },
        ];
        // Installed programs are passed, but a test profile never reads them (`installed`).
        assert!(installed(&account).is_empty());
        applications(&mut rows, &defs, &account, &[]);
        let icons: Vec<Option<Known>> = rows
            .iter()
            .map(|r| match r {
                Row::Group { icon, .. } | Row::Item { icon, .. } => icon.clone(),
            })
            .collect();
        let ff = icons[0].clone().unwrap();
        assert_eq!(ff.app_path, None, "no App Paths on a test profile");
        assert_eq!(
            ff.exe.as_deref(),
            Some(firefox.display().to_string().as_str())
        );
        assert_eq!(ff.kind, Kind::Browser);
        assert!(icons[1].is_none(), "Firefox's Cookies are Firefox's");
        // Brave isn't in the profile: our browser icon, nothing of this PC's; its entries are
        // its parts, under its icon.
        let brave = icons[2].clone().unwrap();
        assert_eq!((brave.kind, brave.detect_file), (Kind::Browser, None));
        assert!(icons[3].is_none(), "Brave's caches are Brave's");
        assert!(
            icons[4].is_none(),
            "a heading of a kind keeps our group icon"
        );
        let seven_zip = icons[5].clone().unwrap();
        assert_eq!(seven_zip.kind, Kind::Archiver);
        assert_eq!(
            seven_zip.detect_file.as_deref(),
            Some(seven.display().to_string().as_str())
        );
        assert_eq!(seven_zip.display_icon, None);
        // Resolved on the loader's thread: the profile's own program, then ours.
        assert_eq!(
            appicons::resolve(&seven_zip, &appicons::Live),
            [
                appicons::Source::File {
                    path: seven.join("7zFM.exe"),
                    index: 0
                },
                appicons::Source::Bundled(Kind::Archiver),
            ]
        );
    }
}
