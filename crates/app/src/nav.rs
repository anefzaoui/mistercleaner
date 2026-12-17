//! The window's sections and their sub-pages: ids used on the command line (`--section`),
//! labels, and order.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Section {
    Health,
    Custom,
    Registry,
    Tools,
    Defrag,
    Recover,
    SysInfo,
    Options,
}

impl Section {
    pub const ALL: [Section; 8] = [
        Section::Health,
        Section::Custom,
        Section::Registry,
        Section::Tools,
        Section::Defrag,
        Section::Recover,
        Section::SysInfo,
        Section::Options,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Section::Health => "health",
            Section::Custom => "custom",
            Section::Registry => "registry",
            Section::Tools => "tools",
            Section::Defrag => "defrag",
            Section::Recover => "recover",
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
            Section::Defrag => "Defrag",
            Section::Recover => "Recover",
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
