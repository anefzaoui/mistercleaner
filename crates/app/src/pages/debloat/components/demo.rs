//! Made-up components for the page's published screenshots (`MCL_COMPONENTS_DEMO`, debug and
//! `dev` builds): what the PC a shot is taken on has turned on is nobody else's business.
//!
//! `MCL_COMPONENTS_DEMO` is `win11`, or a state of the page: `win10`, `win7`, `denied` (the
//! capabilities' states can't be read), `nofeatures` (Windows didn't answer for the features),
//! `none` (neither, on Windows 7), `reading`. `MCL_COMPONENTS_SEARCH` fills the search box.

use std::time::Duration;

use mcl_debloat::components::{Feature, Found, Package, Why};

use super::read::Source;
use crate::pages::debloat::demo::var;

/// The made-up source, when one is asked for.
pub fn source() -> Option<Source> {
    Some(match var("MCL_COMPONENTS_DEMO")?.as_str() {
        "win10" => || made_up(19045),
        "win7" => || made_up(7601),
        "denied" => || Found {
            packages: Err(Why::Denied),
            ..made_up(26100)
        },
        "nofeatures" => || Found {
            features: Err(Why::TimedOut),
            ..made_up(26100)
        },
        "none" => || Found {
            features: Err(Why::Failed),
            ..made_up(7601)
        },
        "reading" => || {
            std::thread::sleep(Duration::from_secs(3600));
            made_up(26100)
        },
        // Any other word too: a mistyped one never shows this PC's components.
        _ => || made_up(26100),
    })
}

/// What the search box holds when the page is first shown.
pub fn search() -> String {
    var("MCL_COMPONENTS_SEARCH").unwrap_or_default()
}

/// Windows' name, the name shown, the state, and the first build the made-up PC has it on.
#[rustfmt::skip]
const FEATURES: [(&str, &str, i64, u32); 20] = [
    ("TelnetClient", "Telnet Client", 2, 0),
    ("TFTP", "TFTP Client", 2, 0),
    ("WorkFolders-Client", "Work Folders Client", 1, 9600),
    ("SearchEngine-Client-Package", "Windows Search", 1, 0),
    ("LegacyComponents", "Legacy Components", 2, 10240),
    ("DirectPlay", "DirectPlay", 2, 10240),
    ("MediaPlayback", "Media Features", 1, 0),
    ("WindowsMediaPlayer", "Windows Media Player Legacy (App)", 1, 0),
    ("NetFx3", ".NET Framework 3.5 (includes .NET 2.0 and 3.0)", 3, 0),
    ("NetFx4-AdvSrvs", ".NET Framework 4.8 Advanced Services", 1, 9600),
    ("SMB1Protocol", "SMB 1.0/CIFS File Sharing Support", 2, 9600),
    ("Printing-PrintToPDFServices-Features", "Microsoft Print to PDF", 1, 10240),
    ("Printing-XPSServices-Features", "Microsoft XPS Document Writer", 2, 0),
    ("Printing-Foundation-Features", "Print and Document Services", 1, 0),
    ("Printing-Foundation-InternetPrinting-Client", "Internet Printing Client", 1, 0),
    ("Microsoft-Hyper-V-All", "Hyper-V", 2, 9600),
    ("VirtualMachinePlatform", "Virtual Machine Platform", 1, 19041),
    ("Containers-DisposableClientVM", "Windows Sandbox", 2, 19041),
    ("Microsoft-Windows-Subsystem-Linux", "Windows Subsystem for Linux", 1, 19041),
    ("MadeUp-Feature", "A feature this app doesn't know", 4, 0),
];

const PACKAGES: [(&str, u32); 14] = [
    ("OpenSSH-Client-Package", 0x70),
    ("OpenSSH-Server-Package", 0x60),
    ("Microsoft-Windows-InternetExplorer-Optional-Package", 0x70),
    ("Microsoft-Windows-StepsRecorder-Package", 0x05),
    ("Microsoft-Windows-PowerShell-ISE-FOD-Package", 0x70),
    ("Microsoft-Windows-WordPad-FoD-Package", 0x70),
    ("Microsoft-Windows-TabletPCMath-Package", 0x70),
    ("Microsoft-Windows-Printing-PMCPPC-FoD-Package", 0x70),
    ("Microsoft-Windows-Printing-WFS-FoD-Package", 0x70),
    ("Microsoft-Windows-WMIC-FoD-Package", 0x40),
    ("Microsoft-Windows-DNS-Tools-FoD-Package", 0x70),
    ("Microsoft-Windows-ServerManager-Tools-FoD-Package", 0x65),
    ("Microsoft-Windows-UserExperience-Desktop-Package", 0x70),
    ("Microsoft-Windows-SNMP-Client-Package", 0x50),
];

fn made_up(build: u32) -> Found {
    let features = FEATURES.iter().filter(|f| build >= f.3);
    let features = features.map(|(name, caption, state, _)| Feature {
        name: (*name).into(),
        caption: Some((*caption).into()),
        state: Some(*state),
    });
    // Those only an older Windows has.
    let old = ["WordPad", "UserExperience"];
    let packages = PACKAGES
        .iter()
        .filter(|(n, _)| build < 22000 || !old.iter().any(|o| n.contains(o)))
        .map(|(name, state)| Package {
            name: format!("{name}~31bf3856ad364e35~amd64~~10.0.{build}.1"),
            state: Some(*state),
        });
    Found {
        build,
        edition: Some("Professional".to_owned()),
        restart: false,
        features: Ok(features.collect()),
        packages: if build < 10240 {
            Err(Why::Missing)
        } else {
            Ok(packages.collect())
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcl_debloat::components::{Components, Group, State};

    /// The pictures show every group and every state between them.
    #[test]
    fn the_made_up_components_show_every_group_and_state() {
        let all: Vec<_> = [26100, 19045]
            .into_iter()
            .flat_map(|b| Components::new(made_up(b)).items)
            .collect();
        for g in Group::ALL {
            assert!(all.iter().any(|i| i.group == g), "{g:?}");
        }
        for s in [
            State::On,
            State::OnAfterRestart,
            State::Partly,
            State::OffAfterRestart,
            State::Off,
            State::Removed,
            State::NotAdded,
            State::NotKnown,
            State::NotHere,
        ] {
            assert!(all.iter().any(|i| i.state == s), "{s:?}");
        }
        let seven = Components::new(made_up(7601)).items;
        assert!(seven.iter().all(|i| i.group != Group::NotHere));
    }
}
