//! What a release publishes, by name, and which of its files updates this copy.
//!
//! **These names are a contract forever.** Every installed copy looks for its update by the
//! exact name [`Install::assets_of`] gives, so a name, once a release has shipped it, never
//! changes: a renamed file is one every older copy fails to find. The installer and zip build
//! (tools/installer, to come) must name its files from here, and a test will tie the two
//! together, as Mister Download Manager's does.
//!
//! The scheme is Mister Download Manager's (`crates/tools/src/update.rs`, `assets_of`), with
//! Mister Cleaner's name: one Windows build line for Windows 7 SP1 to 11 (OpenGL only), so its
//! files carry no `win7` mark. x64's files have no processor in their name (`setup.exe`,
//! `portable.zip`, `x64.zip`); every other processor's do (`setup-x86.exe`, `portable-x86.zip`,
//! `x86.zip`). ARM64's names are reserved by the same rule; nothing is published for it yet
//! (x64 runs emulated there). If a second build line ever appears (say, one for Windows 10 and
//! later only), the plain names keep meaning this one, the build already installed.

use std::path::Path;

/// The checksum list every release publishes: `<sha256 hex>  <name>` lines, one per file.
pub const SUMS: &str = "SHA256SUMS.txt";
/// [`SUMS`]'s detached OpenPGP signature by the release key ([`crate::RELEASE_KEY`]), binary.
pub const SUMS_SIG: &str = "SHA256SUMS.txt.sig";
/// The start of every release file's name.
pub const PRODUCT: &str = "MisterCleaner";

/// How this copy of Mister Cleaner was installed: what an update replaces, and how.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Install {
    /// The setup program (it leaves its uninstaller, `unins000.exe`, beside the program).
    Installer,
    /// The portable zip (a `data` folder beside the program holds its settings).
    PortableZip,
    /// The plain zip.
    PlainZip,
    /// Built here (a debug build): never updated from a release.
    Source,
}

impl Install {
    pub const ALL: [Install; 4] = [
        Install::Installer,
        Install::PortableZip,
        Install::PlainZip,
        Install::Source,
    ];

    /// This copy's (found once): a debug build is [`Install::Source`]; otherwise
    /// [`Install::of`] the program's folder, in portable mode when its `data` folder is used
    /// ([`mcl_ipc::portable_dir`]).
    pub fn detect() -> Install {
        static FOUND: std::sync::OnceLock<Install> = std::sync::OnceLock::new();
        *FOUND.get_or_init(|| {
            if cfg!(debug_assertions) {
                return Install::Source;
            }
            match std::env::current_exe() {
                Ok(exe) => Install::of(
                    exe.parent().unwrap_or(Path::new(".")),
                    mcl_ipc::portable_dir().is_some(),
                ),
                Err(_) => Install::Source,
            }
        })
    }

    /// A release build's kind, from its folder `program_dir`: portable when it runs in portable
    /// mode, the installer's when the installer's uninstaller is beside it, else the plain zip.
    pub fn of(program_dir: &Path, portable: bool) -> Install {
        if portable {
            Install::PortableZip
        } else if program_dir.join("unins000.exe").is_file() {
            Install::Installer
        } else {
            Install::PlainZip
        }
    }

    /// As a bug report names it ("Installed with").
    pub fn label(self) -> &'static str {
        match self {
            Install::Installer => "The installer (setup.exe)",
            Install::PortableZip => "The portable zip",
            Install::PlainZip => "The plain zip",
            Install::Source => "Built from source",
        }
    }

    /// The release files of `version` that replace this kind of copy on this build's processor
    /// ([`Arch::THIS`]): see [`Install::assets_of`].
    pub fn assets(self, version: &str) -> Vec<String> {
        self.assets_of(Arch::THIS, version)
    }

    /// The release files of `version` that replace this kind of copy built for `arch`, the one
    /// to take first first (one today; a list so a renamed file could be looked for under its
    /// old name too). None for a build from source, or for a processor nothing is built for
    /// (`None`, see [`Arch::THIS`]).
    pub fn assets_of(self, arch: Option<Arch>, version: &str) -> Vec<String> {
        let Some(arch) = arch else {
            return Vec::new();
        };
        let named = |kind: &str| match arch {
            Arch::X64 => kind.to_owned(),
            other => format!("{kind}-{}", other.name()),
        };
        let (tail, ext) = match self {
            Install::Installer => (named("setup"), "exe"),
            Install::PortableZip => (named("portable"), "zip"),
            Install::PlainZip => (arch.name().to_owned(), "zip"),
            Install::Source => return Vec::new(),
        };
        vec![format!("{PRODUCT}-{version}-{tail}.{ext}")]
    }
}

/// The processor a release file is built for, as its name says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Arch {
    /// 64-bit Intel and AMD (x86-64).
    X64,
    /// 32-bit Intel and AMD.
    X86,
    /// 64-bit ARM: reserved, nothing published yet.
    Arm64,
}

impl Arch {
    /// The processors a release publishes files for.
    pub const PUBLISHED: [Arch; 2] = [Arch::X64, Arch::X86];

    /// This build's processor. A copy built for x64 and run emulated on an ARM PC says x64: it
    /// updates to the x64 files. None for a processor nothing is built for (a build from source
    /// on RISC-V, ...): it never updates itself.
    pub const THIS: Option<Arch> = if cfg!(target_arch = "x86_64") {
        Some(Arch::X64)
    } else if cfg!(target_arch = "x86") {
        Some(Arch::X86)
    } else if cfg!(target_arch = "aarch64") {
        Some(Arch::Arm64)
    } else {
        None
    };

    /// `x64`, `x86`, `arm64`.
    pub fn name(self) -> &'static str {
        match self {
            Arch::X64 => "x64",
            Arch::X86 => "x86",
            Arch::Arm64 => "arm64",
        }
    }
}

/// Every file a release of `version` publishes that updates use: each published processor's
/// setup, portable zip and plain zip, then [`SUMS`] and [`SUMS_SIG`]. The release workflow's
/// list to check before it publishes.
pub fn published(version: &str) -> Vec<String> {
    let mut names: Vec<String> = Arch::PUBLISHED
        .iter()
        .flat_map(|&arch| {
            [Install::Installer, Install::PortableZip, Install::PlainZip]
                .into_iter()
                .flat_map(move |install| install.assets_of(Some(arch), version))
        })
        .collect();
    names.extend([SUMS.to_owned(), SUMS_SIG.to_owned()]);
    names
}

/// The version in the name of a file that updates some kind of copy, for some processor; none for
/// any other name.
pub fn version_in(name: &str) -> Option<&str> {
    let rest = name.strip_prefix(PRODUCT)?.strip_prefix('-')?;
    [Arch::X64, Arch::X86, Arch::Arm64]
        .into_iter()
        .flat_map(|arch| Install::ALL.map(|install| install.assets_of(Some(arch), "")))
        .flatten()
        .filter_map(|tail| rest.strip_suffix(tail.strip_prefix(PRODUCT)?.strip_prefix('-')?))
        .find(|version| mcl_version::Version::parse(version).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names, written out: once a release ships them, these lines never change.
    #[test]
    fn the_release_file_names_are_these_forever() {
        assert_eq!(
            published("1.2.3"),
            [
                "MisterCleaner-1.2.3-setup.exe",
                "MisterCleaner-1.2.3-portable.zip",
                "MisterCleaner-1.2.3-x64.zip",
                "MisterCleaner-1.2.3-setup-x86.exe",
                "MisterCleaner-1.2.3-portable-x86.zip",
                "MisterCleaner-1.2.3-x86.zip",
                "SHA256SUMS.txt",
                "SHA256SUMS.txt.sig",
            ]
        );
        // A pre-release's version is in the name as it is.
        assert_eq!(
            Install::Installer.assets_of(Some(Arch::X64), "0.2.0-pre.1"),
            ["MisterCleaner-0.2.0-pre.1-setup.exe"]
        );
        // ARM64's, reserved by the same rule.
        assert_eq!(
            [Install::Installer, Install::PortableZip, Install::PlainZip]
                .map(|i| i.assets_of(Some(Arch::Arm64), "1.0.0").remove(0)),
            [
                "MisterCleaner-1.0.0-setup-arm64.exe",
                "MisterCleaner-1.0.0-portable-arm64.zip",
                "MisterCleaner-1.0.0-arm64.zip",
            ]
        );
    }

    /// Each kind and processor has a name of its own, so no copy takes another's file; a build
    /// from source and an unknown processor take none.
    #[test]
    fn each_kind_and_processor_updates_to_its_own_file() {
        let mut seen = std::collections::HashMap::new();
        for arch in [Arch::X64, Arch::X86, Arch::Arm64] {
            for install in Install::ALL {
                for name in install.assets_of(Some(arch), "1.0.0") {
                    if let Some(other) = seen.insert(name.clone(), (install, arch)) {
                        panic!("{name}: {other:?} and {:?}", (install, arch));
                    }
                }
            }
        }
        assert_eq!(seen.len(), 9);
        for install in Install::ALL {
            assert!(install.assets_of(None, "1.0.0").is_empty());
        }
        assert!(Install::Source.assets_of(Arch::THIS, "1.0.0").is_empty());
        assert_eq!(
            Install::Installer.assets("1.0.0"),
            Install::Installer.assets_of(Arch::THIS, "1.0.0")
        );
        let labels: std::collections::HashSet<_> = Install::ALL.iter().map(|i| i.label()).collect();
        assert_eq!(labels.len(), Install::ALL.len());
    }

    #[test]
    fn a_copy_knows_how_it_was_installed() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Install::of(dir.path(), false), Install::PlainZip);
        assert_eq!(Install::of(dir.path(), true), Install::PortableZip);
        std::fs::write(dir.path().join("unins000.exe"), b"").unwrap();
        assert_eq!(Install::of(dir.path(), false), Install::Installer);
        // Portable mode wins: a data folder beside the program is what the user chose.
        assert_eq!(Install::of(dir.path(), true), Install::PortableZip);
        // A debug build (as tests usually are) is built here: never updated.
        if cfg!(debug_assertions) {
            assert_eq!(Install::detect(), Install::Source);
        }
    }

    #[test]
    fn a_files_version_is_read_from_its_name_and_no_others() {
        for version in ["1.2.3", "0.2.0-pre.1"] {
            for arch in [Arch::X64, Arch::X86, Arch::Arm64] {
                for install in Install::ALL {
                    for name in install.assets_of(Some(arch), version) {
                        assert_eq!(version_in(&name), Some(version), "{name}");
                    }
                }
            }
        }
        for other in [
            "MisterCleaner-1.2.3-notes.zip",
            "MisterCleaner--x64.zip",
            "MisterCleaner-1.2-x64.zip",
            "Holiday-1.2.3-x64.zip",
            "SHA256SUMS.txt",
            "",
        ] {
            assert_eq!(version_in(other), None, "{other}");
        }
    }
}
