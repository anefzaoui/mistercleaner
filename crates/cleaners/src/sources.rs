//! Where the definitions come from: each source's project, the upstream commit its files were
//! copied at, its licence, and the files themselves, built into the program.
//!
//! The files in `data/` are kept exactly as upstream has them, each folder with its licence
//! beside it. To move a source to a newer commit: copy its files again (only the ones with
//! Windows items: the `every_vendored_file_has_windows_items` test says which), change its
//! `commit` here and its row in ATTRIBUTION.md, sort the options it brings (`kinds/`: the tests
//! name them, and those already sorted whose actions changed: read these again), and read the
//! counts the tests print.

/// A definition source.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Source {
    /// BleachBit's own cleaners (`cleaners/*.xml`).
    BleachBit,
    /// BleachBit's community cleaners (the `cleanerml` repository, `release/*.xml`).
    CleanerMl,
    /// The Winapp2 project's `Winapp2.ini` (its base flavour, `Non-CCleaner/Winapp2.ini`).
    Winapp2,
    /// Mister Cleaner's own definitions ([`crate::windows`]): no vendored file.
    Own,
}

/// A source's credits, as ATTRIBUTION.md gives them too.
#[derive(Clone, Copy, Debug)]
pub struct Upstream {
    pub project: &'static str,
    pub url: &'static str,
    pub commit: &'static str,
    pub licence: &'static str,
    /// The licence file beside the data, inside `data/`.
    pub licence_file: &'static str,
}

impl Source {
    /// The vendored ones, whose files are others' work.
    pub const ALL: [Source; 3] = [Source::BleachBit, Source::CleanerMl, Source::Winapp2];

    /// The first part of its items' ids.
    pub fn id(self) -> &'static str {
        match self {
            Source::BleachBit => "bleachbit",
            Source::CleanerMl => "cleanerml",
            Source::Winapp2 => "winapp2",
            Source::Own => "own",
        }
    }

    pub fn upstream(self) -> Upstream {
        match self {
            Source::BleachBit => Upstream {
                project: "BleachBit",
                url: "https://github.com/bleachbit/bleachbit",
                commit: "24de201258c6d79fb262a0f710c8c2021eb2d4ce",
                licence: "GPL-3.0-or-later",
                licence_file: "bleachbit/COPYING",
            },
            Source::CleanerMl => Upstream {
                project: "CleanerML (BleachBit's community cleaners)",
                url: "https://github.com/bleachbit/cleanerml",
                commit: "c48365810206ff337b8af6d11173ef6174edbfa5",
                licence: "GPL-3.0-or-later",
                licence_file: "cleanerml/COPYING",
            },
            Source::Winapp2 => Upstream {
                project: "Winapp2",
                url: "https://github.com/MoscaDotTo/Winapp2",
                commit: "f967330a5cf0e701954fb51726e85722d0d36487",
                licence: "CC-BY-SA-4.0",
                licence_file: "winapp2/License.md",
            },
            Source::Own => Upstream {
                project: "Mister Cleaner",
                url: "https://github.com/anefzaoui/mistercleaner",
                commit: "",
                licence: "GPL-3.0-or-later",
                licence_file: "",
            },
        }
    }
}

/// One vendored file: its source, its path inside `data/`, its text.
pub struct DataFile {
    pub source: Source,
    pub path: &'static str,
    pub text: &'static str,
}

macro_rules! file {
    ($source:ident, $path:literal) => {
        DataFile {
            source: Source::$source,
            path: $path,
            text: include_str!(concat!("../data/", $path)),
        }
    };
}

/// Every vendored definition file.
pub static FILES: &[DataFile] = &[
    file!(BleachBit, "bleachbit/adobe_reader.xml"),
    file!(BleachBit, "bleachbit/amule.xml"),
    file!(BleachBit, "bleachbit/android_studio.xml"),
    file!(BleachBit, "bleachbit/brave.xml"),
    file!(BleachBit, "bleachbit/chromium.xml"),
    file!(BleachBit, "bleachbit/claude.xml"),
    file!(BleachBit, "bleachbit/discord.xml"),
    file!(BleachBit, "bleachbit/docker.xml"),
    file!(BleachBit, "bleachbit/filezilla.xml"),
    file!(BleachBit, "bleachbit/firefox.xml"),
    file!(BleachBit, "bleachbit/flash.xml"),
    file!(BleachBit, "bleachbit/gimp.xml"),
    file!(BleachBit, "bleachbit/google_chrome.xml"),
    file!(BleachBit, "bleachbit/google_earth.xml"),
    file!(BleachBit, "bleachbit/gpodder.xml"),
    file!(BleachBit, "bleachbit/helium.xml"),
    file!(BleachBit, "bleachbit/hexchat.xml"),
    file!(BleachBit, "bleachbit/hippo_opensim_viewer.xml"),
    file!(BleachBit, "bleachbit/internet_explorer.xml"),
    file!(BleachBit, "bleachbit/java.xml"),
    file!(BleachBit, "bleachbit/libreoffice.xml"),
    file!(BleachBit, "bleachbit/librewolf.xml"),
    file!(BleachBit, "bleachbit/mc.xml"),
    file!(BleachBit, "bleachbit/microsoft_edge.xml"),
    file!(BleachBit, "bleachbit/microsoft_office.xml"),
    file!(BleachBit, "bleachbit/miro.xml"),
    file!(BleachBit, "bleachbit/openoffice.xml"),
    file!(BleachBit, "bleachbit/opera.xml"),
    file!(BleachBit, "bleachbit/paint.xml"),
    file!(BleachBit, "bleachbit/palemoon.xml"),
    file!(BleachBit, "bleachbit/pidgin.xml"),
    file!(BleachBit, "bleachbit/python.xml"),
    file!(BleachBit, "bleachbit/realplayer.xml"),
    file!(BleachBit, "bleachbit/safari_windows.xml"),
    file!(BleachBit, "bleachbit/secondlife_viewer.xml"),
    file!(BleachBit, "bleachbit/silverlight.xml"),
    file!(BleachBit, "bleachbit/skype.xml"),
    file!(BleachBit, "bleachbit/slack.xml"),
    file!(BleachBit, "bleachbit/smartftp.xml"),
    file!(BleachBit, "bleachbit/thunderbird.xml"),
    file!(BleachBit, "bleachbit/tortoisesvn.xml"),
    file!(BleachBit, "bleachbit/vim.xml"),
    file!(BleachBit, "bleachbit/vivaldi.xml"),
    file!(BleachBit, "bleachbit/vlc.xml"),
    file!(BleachBit, "bleachbit/vscode.xml"),
    file!(BleachBit, "bleachbit/vuze.xml"),
    file!(BleachBit, "bleachbit/warzone2100.xml"),
    file!(BleachBit, "bleachbit/waterfox.xml"),
    file!(BleachBit, "bleachbit/winamp.xml"),
    file!(BleachBit, "bleachbit/windows_defender.xml"),
    file!(BleachBit, "bleachbit/windows_explorer.xml"),
    file!(BleachBit, "bleachbit/windows_media_player.xml"),
    file!(BleachBit, "bleachbit/winrar.xml"),
    file!(BleachBit, "bleachbit/winzip.xml"),
    file!(BleachBit, "bleachbit/wordpad.xml"),
    file!(BleachBit, "bleachbit/yahoo_messenger.xml"),
    file!(BleachBit, "bleachbit/zen.xml"),
    file!(BleachBit, "bleachbit/zoom.xml"),
    file!(CleanerMl, "cleanerml/7zip.xml"),
    file!(CleanerMl, "cleanerml/akelpad.xml"),
    file!(CleanerMl, "cleanerml/dirmaster.xml"),
    file!(CleanerMl, "cleanerml/fbcim.xml"),
    file!(CleanerMl, "cleanerml/goldwave.xml"),
    file!(CleanerMl, "cleanerml/handbrake.xml"),
    file!(CleanerMl, "cleanerml/hots.xml"),
    file!(CleanerMl, "cleanerml/infrarecorder.xml"),
    file!(CleanerMl, "cleanerml/kchmviewer.xml"),
    file!(CleanerMl, "cleanerml/midori.xml"),
    file!(CleanerMl, "cleanerml/paintnet.xml"),
    file!(CleanerMl, "cleanerml/pokerth.xml"),
    file!(CleanerMl, "cleanerml/simutrans.xml"),
    file!(CleanerMl, "cleanerml/stuffit.xml"),
    file!(CleanerMl, "cleanerml/teracopy.xml"),
    file!(CleanerMl, "cleanerml/textsrch.xml"),
    file!(CleanerMl, "cleanerml/virtualdub.xml"),
    file!(Winapp2, "winapp2/Winapp2.ini"),
];
