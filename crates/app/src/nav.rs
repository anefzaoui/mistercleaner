//! The window's sections and their sub-pages: ids used on the command line (`--section`),
//! labels, and order.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Health,
    Custom,
    Registry,
    Tools,
    Debloat,
    SysInfo,
    Options,
    Recover,
}

/// Whether the window has the Recover section (#60): only in a build that asks for it
/// (`--features recover`), until a step of it is released.
pub const RECOVER: bool = cfg!(feature = "recover");

impl Section {
    /// The sections of this build, in the window's order.
    pub const ALL: [Section; 7 + RECOVER as usize] = {
        const EVERY: [Section; 8] = [
            Section::Health,
            Section::Custom,
            Section::Registry,
            Section::Tools,
            Section::Debloat,
            Section::SysInfo,
            Section::Recover,
            Section::Options,
        ];
        let mut all = [Section::Health; 7 + RECOVER as usize];
        let (mut i, mut n) = (0, 0);
        while i < EVERY.len() {
            if RECOVER || !matches!(EVERY[i], Section::Recover) {
                all[n] = EVERY[i];
                n += 1;
            }
            i += 1;
        }
        all
    };

    pub fn id(self) -> &'static str {
        match self {
            Section::Health => "health",
            Section::Custom => "custom",
            Section::Registry => "registry",
            Section::Tools => "tools",
            Section::Debloat => "debloat",
            Section::SysInfo => "sysinfo",
            Section::Options => "options",
            Section::Recover => "recover",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Section::Health => "Health Check",
            Section::Custom => "Custom Clean",
            Section::Registry => "Registry",
            Section::Tools => "Tools",
            Section::Debloat => "Debloat",
            Section::SysInfo => "System Info",
            Section::Options => "Options",
            Section::Recover => "Recover",
        }
    }

    pub fn from_id(id: &str) -> Option<Section> {
        Section::ALL.into_iter().find(|s| s.id() == id)
    }

    /// Whether a page of the section asks this PC's devices something when it is shown: System
    /// Info's Summary and Storage pages ask the drives while they show, and Debloat's Apps page
    /// reads every Store app's folder, on whichever drive it is, for its size; Recover searches
    /// drives. A start never opens
    /// such a section by itself ([`reopened`]): a drive that is failing or asleep is asked only
    /// when the person goes there. No `_` arm: a new section has to answer, and so has a section
    /// whose pages come to ask.
    pub fn asks_devices(self) -> bool {
        match self {
            Section::SysInfo | Section::Debloat | Section::Recover => true,
            Section::Health
            | Section::Custom
            | Section::Registry
            | Section::Tools
            | Section::Options => false,
        }
    }

    /// The second-level list a section shows on its left, if any.
    pub fn pages(self) -> &'static [Page] {
        match self {
            Section::Tools => TOOLS,
            Section::Debloat => DEBLOAT,
            Section::Options => OPTIONS,
            Section::SysInfo => SYSINFO,
            _ => &[],
        }
    }
}

/// A section named on the command line or by a second launch (`registry`, `tools/startup`): the
/// section, when it is one of [`Section::ALL`], and the sub-page, when it is one of its pages.
pub fn target(id: &str) -> Option<(Section, Option<String>)> {
    let (s, page) = match id.split_once('/') {
        Some((s, p)) => (s, Some(p)),
        None => (id, None),
    };
    let section = Section::from_id(s)?;
    let page = page.filter(|p| section.pages().iter().any(|x| x.id == *p));
    Some((section, page.map(str::to_owned)))
}

/// [`target`] for the section saved in the settings, whoever wrote it there: none when it
/// [asks devices](Section::asks_devices).
pub fn reopened(id: &str) -> Option<(Section, Option<String>)> {
    target(id).filter(|(s, _)| !s.asks_devices())
}

/// A sub-page of a section: its command-line id and label.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Page {
    pub id: &'static str,
    pub label: &'static str,
}

const fn p(id: &'static str, label: &'static str) -> Page {
    Page { id, label }
}

pub const TOOLS: &[Page] = &[
    p("uninstall", "Uninstall"),
    p("updater", "Software Updater"),
    p("startup", "Startup"),
    p("plugins", "Browser Plugins"),
    p("analyzer", "Disk Analyzer"),
    p("duplicates", "Duplicate Finder"),
    p("restore", "System Restore"),
    p("wiper", "Drive Wiper"),
];

/// The 13 pages agreed on #143 (docs/debloat.md), in its order. Their ids stay when a label
/// changes. Apps is built; the others say what they will hold (pages/debloat.rs).
pub const DEBLOAT: &[Page] = &[
    p("apps", "Apps"),
    p("components", "Windows Components"),
    p("privacy", "Privacy"),
    p("ai", "AI Features"),
    p("programs", "Edge and Others"),
    p("updates", "Update Settings"),
    p("performance", "Performance"),
    p("services", "Services and Tasks"),
    p("network", "Network"),
    p("security", "Security"),
    p("taskbar", "Taskbar and Start"),
    p("explorer", "File Explorer"),
    p("desktop", "Desktop and Input"),
];

pub const OPTIONS: &[Page] = &[
    p("settings", "Settings"),
    p("cookies", "Cookies"),
    p("include", "Include"),
    p("exclude", "Exclude"),
    p("scheduling", "Scheduling"),
    p("smart", "Smart Cleaning"),
    p("users", "Users"),
    p("updates", "Updates"),
    p("advanced", "Advanced"),
    p("privacy", "Privacy"),
    p("about", "About"),
];

pub const SYSINFO: &[Page] = &[
    p("summary", "Summary"),
    p("os", "Operating System"),
    p("cpu", "CPU"),
    p("ram", "RAM"),
    p("motherboard", "Motherboard"),
    p("graphics", "Graphics"),
    p("storage", "Storage"),
    p("optical", "Optical Drives"),
    p("audio", "Audio"),
    p("peripherals", "Peripherals"),
    p("network", "Network"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_that_asks_devices_is_never_reopened() {
        for s in Section::ALL {
            let wanted = !s.asks_devices();
            assert_eq!(reopened(s.id()).is_some(), wanted, "{s:?}");
            for p in s.pages() {
                let id = format!("{}/{}", s.id(), p.id);
                assert_eq!(reopened(&id).is_some(), wanted, "{id}");
            }
        }
        assert_eq!(reopened("sysinfo/storage"), None);
        assert_eq!(reopened("sysinfo/nothing"), None);
    }

    /// Hidden means not reachable by its name either.
    #[test]
    fn recover_is_there_only_in_a_build_that_asks_for_it() {
        assert_eq!(Section::ALL.contains(&Section::Recover), RECOVER);
        assert_eq!(target("recover").is_some(), RECOVER);
        assert_eq!(Section::ALL.last(), Some(&Section::Options));
    }

    #[test]
    fn a_target_is_a_known_section_and_page() {
        assert_eq!(target("registry"), Some((Section::Registry, None)));
        assert_eq!(
            target("tools/startup"),
            Some((Section::Tools, Some("startup".into())))
        );
        // An unknown page: the section alone.
        assert_eq!(target("tools/nothing"), Some((Section::Tools, None)));
        assert_eq!(target("registry/startup"), Some((Section::Registry, None)));
        for unknown in ["", "nothing", "Registry", "../registry", "tools\\startup"] {
            assert_eq!(target(unknown), None, "{unknown:?}");
        }
    }
}
