//! The window's sections and their sub-pages: ids used on the command line (`--section`),
//! labels, and order.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Health,
    Custom,
    Registry,
    Tools,
    SysInfo,
    Options,
}

impl Section {
    pub const ALL: [Section; 6] = [
        Section::Health,
        Section::Custom,
        Section::Registry,
        Section::Tools,
        Section::SysInfo,
        Section::Options,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Section::Health => "health",
            Section::Custom => "custom",
            Section::Registry => "registry",
            Section::Tools => "tools",
            Section::SysInfo => "sysinfo",
            Section::Options => "options",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Section::Health => "Health Check",
            Section::Custom => "Custom Clean",
            Section::Registry => "Registry",
            Section::Tools => "Tools",
            Section::SysInfo => "System Info",
            Section::Options => "Options",
        }
    }

    pub fn from_id(id: &str) -> Option<Section> {
        Section::ALL.into_iter().find(|s| s.id() == id)
    }

    /// The second-level list a section shows on its left, if any.
    pub fn pages(self) -> &'static [Page] {
        match self {
            Section::Tools => TOOLS,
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
