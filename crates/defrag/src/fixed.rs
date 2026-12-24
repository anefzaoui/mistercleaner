//! The files that stay where they are, by their path on the drive. Moving is refused for more files
//! than these by Windows itself; these are the ones Mister Cleaner doesn't even plan to move.

/// Why a file stays where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Still {
    /// The page file or the swap file: Windows has it open and in use.
    PageFile,
    /// Holds the memory while the PC sleeps; Windows writes it past the file system.
    Hibernation,
    /// NTFS' file table and the copy of its start.
    FileTable,
    /// Another file of the file system's own.
    FileSystem,
    /// Restore points and shadow copies.
    RestorePoints,
    /// Starts Windows, or another system; some are found by their place on the drive.
    Boot,
}

/// NTFS' own files in the drive's first folder. `$Recycle.Bin` and Windows' setup folders also start
/// with a dollar sign and are ordinary ones, so each is named.
const OWN: [&str; 9] = [
    "$logfile", "$volume", "$attrdef", "$bitmap", "$boot", "$badclus", "$secure", "$upcase",
    "$extend",
];

const BOOT_FILES: [&str; 8] = [
    "bootmgr",
    "bootnxt",
    "bootsect.bak",
    "ntldr",
    "ntdetect.com",
    "bootfont.bin",
    "grldr",
    "ldlinux.sys",
];

/// Why the file at `path` stays where it is; none for one that may be moved. `path` is from the
/// drive's first folder on: `\Users\someone\a.txt`.
pub fn still(path: &str) -> Option<Still> {
    let path = path.trim_start_matches('\\').to_ascii_lowercase();
    let (first, alone) = match path.split_once('\\') {
        Some((first, _)) => (first, false),
        None => (path.as_str(), true),
    };
    // A stream of one of NTFS' own files ("$Secure:$SDS").
    let own = first.split(':').next().unwrap_or_default();
    Some(match first {
        "pagefile.sys" | "swapfile.sys" if alone => Still::PageFile,
        "hiberfil.sys" if alone => Still::Hibernation,
        "system volume information" => Still::RestorePoints,
        "boot" | "efi" if !alone => Still::Boot,
        _ if alone && BOOT_FILES.contains(&first) => Still::Boot,
        _ if own == "$mft" || own == "$mftmirr" => Still::FileTable,
        _ if OWN.contains(&own) => Still::FileSystem,
        _ => return None,
    })
}
