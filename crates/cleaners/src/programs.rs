//! Which program Winapp2's entries belong to. Winapp2 names none, so a clean couldn't see that one
//! runs; its file isn't edited, and what is known of the most common entries is told here, beside it.
//!
//! A file's name is in this list only when the program's own source, or a page of its maker, has it. For
//! programs BleachBit names too, its names are taken.
//! A program with a name that isn't listed would count as not running, so one of which only a part is
//! known stays out: [`Item::program_unknown`] then says that nobody can tell.

use std::collections::HashMap;

use crate::model::Item;
use crate::sources::Source;

/// Where a program's file names are from.
enum Exes {
    /// The files, and the page or source that names them.
    Named(
        &'static [&'static str],
        #[cfg_attr(not(test), expect(dead_code, reason = "for whoever checks the names"))]
        &'static str,
    ),
    /// The same as in this BleachBit file, which names the program to close itself.
    As(&'static str),
}

use Exes::{As, Named};

/// A Winapp2 entry by its name, the program it belongs to, and that one's files.
#[rustfmt::skip]
const ENTRIES: &[(&str, &str, Exes)] = &[
    ("7-Zip", "7-Zip", Named(&["7zFM.exe", "7zG.exe"],
        "https://github.com/ip7z/7zip: CPP/7zip/UI/FileManager/makefile and UI/GUI/makefile")),
    ("Adobe Acrobat", "Adobe Acrobat", Named(&["Acrobat.exe"],
        "https://helpx.adobe.com/acrobat/kb/collect-logs-crash-freeze.html")),
    ("Adobe Acrobat Reader", "Adobe Acrobat Reader", Named(&["AcroRd32.exe", "Acrobat.exe"],
        "https://helpx.adobe.com/acrobat/kb/collect-logs-crash-freeze.html")),
    ("Anthropic Claude", "Claude", As("claude")),
    ("AnyDesk", "AnyDesk", Named(&["AnyDesk.exe"],
        "https://support.anydesk.com/docs/command-line-interface-for-windows")),
    ("Audacity", "Audacity", Named(&["audacity.exe"],
        "https://github.com/audacity/audacity: au3/win/Inno_Setup_Wizard/audacity.iss.in")),
    ("Blender", "Blender", Named(&["blender.exe"],
        "https://projects.blender.org/blender/blender: source/creator/blender_launcher_win32.c")),
    ("Discord", "Discord", As("discord")),
    ("FileZilla", "FileZilla", As("filezilla")),
    ("GitHub Desktop", "GitHub Desktop", Named(&["GitHubDesktop.exe"],
        "https://github.com/desktop/desktop: script/dist-info.ts")),
    ("GOG Galaxy", "GOG Galaxy", Named(&["GalaxyClient.exe"],
        "https://support.gog.com/hc/en-us/articles/360006856257")),
    ("HandBrake", "HandBrake", Named(&["HandBrake.exe"],
        "https://github.com/HandBrake/HandBrake: win/CS/HandBrake.Nsis.Installer/Installer64.nsi")),
    ("Kodi", "Kodi", Named(&["Kodi.exe"],
        "https://github.com/xbmc/xbmc: project/Win32BuildSetup/AppxManifest.xml.in")),
    ("LibreOffice", "LibreOffice", Named(&["soffice.exe", "soffice.bin"],
        "https://github.com/LibreOffice/core: desktop/Executable_soffice_exe.mk and Executable_soffice_bin.mk")),
    ("Microsoft OneDrive", "Microsoft OneDrive", Named(&["OneDrive.exe"],
        "https://support.microsoft.com/en-us/onedrive/reset-onedrive")),
    ("Microsoft Teams", "Microsoft Teams", Named(&["ms-teams.exe", "Teams.exe"],
        "https://learn.microsoft.com/en-us/troubleshoot/microsoftteams/teams-administration/include-exclude-teams-from-antivirus-dlp")),
    ("Notepad++", "Notepad++", Named(&["notepad++.exe"],
        "https://github.com/notepad-plus-plus/notepad-plus-plus: PowerEditor/installer/nppSetup.nsi")),
    ("OBS Studio", "OBS Studio", Named(&["obs64.exe", "obs32.exe"],
        "https://github.com/obsproject/bouf: extra/nsis/mp-installer.nsi")),
    ("qBittorrent", "qBittorrent", Named(&["qbittorrent.exe"],
        "https://github.com/qbittorrent/qBittorrent: dist/windows/installer.nsh")),
    ("Signal Messenger", "Signal", Named(&["Signal.exe"],
        "https://github.com/signalapp/Signal-Desktop: package.json (productName)")),
    ("Slack", "Slack", As("slack")),
    ("Steam", "Steam", Named(&["steam.exe", "steamwebhelper.exe"], STEAM)),
    ("Steam Games", "Steam", Named(&["steam.exe", "steamwebhelper.exe"], STEAM)),
    ("Steam Installers", "Steam", Named(&["steam.exe", "steamwebhelper.exe"], STEAM)),
    ("Steam Packages", "Steam", Named(&["steam.exe", "steamwebhelper.exe"], STEAM)),
    ("TeamViewer", "TeamViewer", Named(&["TeamViewer.exe"],
        "https://www.teamviewer.com/en/global/support/knowledge-base/teamviewer-remote/deployment/mass-deployment-user-guide/assign-a-device-via-command-line-8-10/")),
    ("Telegram Desktop", "Telegram", Named(&["Telegram.exe"],
        "https://github.com/telegramdesktop/tdesktop: Telegram/build/setup.iss")),
    ("VLC Media Player", "VLC media player", As("vlc")),
    ("WinRAR", "WinRAR", Named(&["WinRAR.exe"], "https://www.rarlab.com/WhatsNew.txt")),
];

const STEAM: &str = "https://partner.steamgames.com/doc/store/testing and \
                     https://help.steampowered.com/en/faqs/view/1E45-57ED-9153-7EF4";

/// Winapp2's headings of one program each: every entry under one is that program's.
#[rustfmt::skip]
const HEADINGS: &[(&str, &str, Exes)] = &[
    ("Brave Web Browser", "Brave", As("brave")),
    ("Chromium Web Browser", "Chromium", As("chromium")),
    ("Google Chrome Web Browser", "Google Chrome", As("google_chrome")),
    ("Helium Web Browser", "Helium", As("helium")),
    ("LibreWolf Web Browser", "LibreWolf", As("librewolf")),
    ("Microsoft Edge Web Browser", "Microsoft Edge", As("microsoft_edge")),
    ("Mozilla Firefox Web Browser", "Firefox", As("firefox")),
    ("Opera Web Browser", "Opera", As("opera")),
    ("Pale Moon Web Browser", "Pale Moon", As("palemoon")),
    ("Thunderbird Email Client", "Thunderbird", As("thunderbird")),
    ("Vivaldi Web Browser", "Vivaldi", As("vivaldi")),
    ("Waterfox Web Browser", "Waterfox", As("waterfox")),
    ("Zen Web Browser", "Zen", As("zen")),
];

/// What is Windows' own, by the item's application: no program of the person's to close.
const WINDOWS: [&str; 3] = ["Windows", "Windows Explorer", "Windows Defender"];

/// Gives Winapp2's entries the programs known of them.
pub(crate) fn name_them(items: &mut [Item]) {
    let mut others: HashMap<String, Vec<String>> = HashMap::new();
    for i in items.iter().filter(|i| i.source == Source::BleachBit) {
        if let Some(file) = i.id.split('/').nth(1) {
            others.insert(file.into(), i.close_first.clone());
        }
    }
    for item in items.iter_mut().filter(|i| i.source == Source::Winapp2) {
        let entry = ENTRIES.iter().find(|(entry, ..)| *entry == item.name);
        let known = entry.or_else(|| HEADINGS.iter().find(|(h, ..)| *h == item.application));
        let Some((_, program, exes)) = known else {
            continue;
        };
        item.close_first = match exes {
            Named(all, _) => all.iter().map(|exe| (*exe).into()).collect(),
            As(file) => others.get(*file).cloned().unwrap_or_default(),
        };
        item.program = Some((*program).into());
    }
}

impl Item {
    /// The program it belongs to, by its name; of an entry nobody knows the program of, the entry's.
    pub fn program_name(&self) -> &str {
        if let Some(name) = &self.program {
            return name;
        }
        const BROWSER: &str = " web browser";
        let app = &self.application;
        if self.source != Source::Winapp2 {
            return app;
        }
        let cut = app.len().saturating_sub(BROWSER.len());
        match app.get(cut..) {
            Some(end) if end.eq_ignore_ascii_case(BROWSER) => &app[..cut],
            _ => &self.name,
        }
    }

    /// Nobody can see whether the program it belongs to runs: its files' names aren't known.
    pub fn program_unknown(&self) -> bool {
        self.close_first.is_empty() && !WINDOWS.contains(&self.application.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each line of the lists is about an entry or a heading that is there and offered, says where its
    /// names are from, and names a program's files.
    #[test]
    fn every_line_names_a_program_of_an_offered_entry() {
        let defs = crate::definitions();
        let winapp2 = || defs.items.iter().filter(|i| i.source == Source::Winapp2);
        for (entry, program, exes) in ENTRIES {
            let item = winapp2().find(|i| i.name == *entry);
            let item = item.unwrap_or_else(|| panic!("{entry} isn't offered"));
            assert_eq!(item.program_name(), *program, "{entry}");
            assert!(!item.program_unknown(), "{entry}");
            if let Named(_, source) = exes {
                assert!(source.starts_with("https://"), "{entry}");
            }
        }
        for (heading, program, _) in HEADINGS {
            let mut all = winapp2().filter(|i| i.application == *heading).peekable();
            assert!(all.peek().is_some(), "{heading}");
            assert!(all.all(|i| i.program_name() == *program && !i.program_unknown()));
        }
        let named = winapp2().filter(|i| !i.close_first.is_empty());
        for exe in named.flat_map(|i| &i.close_first) {
            assert!(exe.ends_with(".exe") || exe.ends_with(".bin"), "{exe}");
        }
    }

    /// Of all others it is said that nobody can tell, by a name the person knows; what is Windows' own
    /// has no program to close.
    #[test]
    fn a_program_nobody_knows_is_said_to_be_unknown() {
        let defs = crate::definitions();
        let of = |id: &str| defs.get(id).unwrap_or_else(|| panic!("{id}"));
        let evernote = of("winapp2/Evernote");
        assert!(evernote.program_unknown());
        assert_eq!(evernote.program_name(), "Evernote");
        let gx = of("winapp2/Opera GX Caches");
        assert!(gx.program_unknown());
        assert_eq!(gx.program_name(), "Opera GX");
        assert!(!of("winapp2/Windows Temporary Files").program_unknown());
        assert!(!of("bleachbit/windows_explorer/run").program_unknown());
        assert!(!of("bleachbit/firefox/cache").program_unknown());
        assert_eq!(of("bleachbit/firefox/cache").program_name(), "Firefox");
    }
}
