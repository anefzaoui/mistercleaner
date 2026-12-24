//! A drive as the page lists it, and what may be done with it.

/// What kind of drive it is, as far as that matters for a wipe.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Kind {
    HardDisk,
    Ssd,
    /// A USB stick or a memory card: its medium comes out.
    Stick,
    /// Another drive on USB: never asked what is in it, as some enclosures reset on questions.
    Usb,
    #[default]
    Unknown,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::HardDisk => "Hard disk",
            Kind::Ssd => "SSD",
            Kind::Stick => "USB stick or card",
            Kind::Usb => "USB drive",
            Kind::Unknown => "Not known",
        }
    }

    /// Written over once, however often was asked for: the drive picks the place of each write
    /// itself, so a second time doesn't reach the first one's place and only wears the drive.
    pub fn once(self) -> bool {
        matches!(self, Kind::Ssd | Kind::Stick)
    }
}

/// What on this PC is on the drive; none where that couldn't be told, which counts as yes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Uses {
    /// Windows' own folder.
    pub windows: Option<bool>,
    /// What the PC starts from.
    pub starts: Option<bool>,
    /// A page file, in use now or set for the next start.
    pub page_file: Option<bool>,
    /// The program itself.
    pub app: Option<bool>,
    /// Mister Cleaner's data.
    pub data: Option<bool>,
    /// The profile of the account.
    pub profile: Option<bool>,
}

impl Uses {
    /// A drive with none of it, and that is known.
    pub const NOTHING: Uses = Uses {
        windows: Some(false),
        starts: Some(false),
        page_file: Some(false),
        app: Some(false),
        data: Some(false),
        profile: Some(false),
    };

    fn all(&self) -> [(Option<bool>, Never); 6] {
        [
            (self.windows, Never::Windows),
            (self.starts, Never::Starts),
            (self.page_file, Never::PageFile),
            (self.app, Never::App),
            (self.data, Never::Data),
            (self.profile, Never::Profile),
        ]
    }
}

/// Why a drive is never offered for wiping it whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Never {
    Windows,
    Starts,
    PageFile,
    App,
    Data,
    Profile,
    /// One of these couldn't be told.
    Unsure,
}

impl Never {
    pub fn text(self) -> &'static str {
        match self {
            Never::Windows => "Never: Windows runs from it",
            Never::Starts => "Never: this PC starts from it",
            Never::PageFile => "Never: it has a page file",
            Never::App => "Never: Mister Cleaner is on it",
            Never::Data => "Never: Mister Cleaner's data is on it",
            Never::Profile => "Never: your account's folders are on it",
            Never::Unsure => "Never: what is on it couldn't be told",
        }
    }
}

/// Why a drive's free space can't be wiped now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotNow {
    /// Windows didn't say what is on it.
    NotRead,
    ReadOnly,
    /// A file system this wasn't made for.
    FileSystem,
    NoRoom,
}

impl NotNow {
    pub fn text(self) -> &'static str {
        match self {
            NotNow::NotRead => "It couldn't be read",
            NotNow::ReadOnly => "It can't be written to",
            NotNow::FileSystem => "Its file system isn't supported",
            NotNow::NoRoom => "Too little free space to wipe any",
        }
    }
}

pub const MIB: u64 = 1 << 20;
pub const GIB: u64 = 1 << 30;

/// A drive: a volume with a letter or a folder it is mounted in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drive {
    /// The volume's own name, `\\?\Volume{...}\`: a letter can move to another drive.
    pub volume: String,
    /// `D:\`, or the folder it is mounted in.
    pub root: String,
    /// The name the person gave it; empty when it has none.
    pub label: String,
    /// `NTFS`; empty when it couldn't be read.
    pub file_system: String,
    pub total: u64,
    /// Free for this account.
    pub free: u64,
    pub read_only: bool,
    pub kind: Kind,
    /// Its medium can be taken out.
    pub removable: bool,
    pub uses: Uses,
}

impl Drive {
    /// `D:`, or the folder it is mounted in.
    pub fn place(&self) -> &str {
        self.root.trim_end_matches('\\')
    }

    /// `Photos (D:)`, as Windows names it.
    pub fn name(&self) -> String {
        let label = match (self.label.as_str(), self.removable) {
            ("", true) => "Removable drive",
            ("", false) => "Local disk",
            (label, _) => label,
        };
        format!("{label} ({})", self.place())
    }

    /// How full it is, 0 to 1; none when its size isn't known.
    pub fn used(&self) -> Option<f32> {
        let used = self.total.checked_sub(self.free)?;
        (self.total > 0).then(|| (used as f64 / self.total as f64) as f32)
    }

    /// Why it is never offered for wiping it whole; none when nothing speaks against it.
    pub fn never(&self) -> Option<Never> {
        let all = self.uses.all();
        let sure = all.iter().find(|(on, _)| *on == Some(true));
        let unsure = all.iter().any(|(on, _)| on.is_none());
        sure.map(|(_, why)| *why)
            .or(unsure.then_some(Never::Unsure))
    }

    /// The room that stays free while its free space is wiped, and isn't written over: more on a
    /// drive this PC works with (or may), where Windows and its page file need some at any time.
    pub fn reserve(&self) -> u64 {
        if self.never().is_some() {
            (self.total / 20).clamp(4 * GIB, 16 * GIB)
        } else {
            (self.total / 50).clamp(100 * MIB, 2 * GIB)
        }
    }

    /// The bytes that would be written over, or why none can be.
    pub fn free_space(&self) -> Result<u64, NotNow> {
        const KNOWN: [&str; 4] = ["NTFS", "exFAT", "FAT32", "FAT"];
        if self.file_system.is_empty() || self.total == 0 {
            return Err(NotNow::NotRead);
        }
        if self.read_only {
            return Err(NotNow::ReadOnly);
        }
        if !KNOWN
            .iter()
            .any(|k| k.eq_ignore_ascii_case(&self.file_system))
        {
            return Err(NotNow::FileSystem);
        }
        let blocks = self.free.saturating_sub(self.reserve()) / crate::fill::BLOCK;
        if blocks == 0 {
            return Err(NotNow::NoRoom);
        }
        Ok(blocks * crate::fill::BLOCK)
    }
}

/// The drives with a page file (`C:\`), from Windows' own two lists: the files in use now
/// (`ExistingPageFiles`: `\??\C:\pagefile.sys`) and the ones set for the next start (`PagingFiles`:
/// `C:\pagefile.sys 0 0`). None when a list is missing or has a line that isn't understood: no
/// drive is known to be without one then.
pub fn page_file_roots(existing: Option<&[String]>, set: Option<&[String]>) -> Option<Vec<String>> {
    let root = |line: &str| {
        let line = line.strip_prefix(r"\??\").unwrap_or(line);
        match line.as_bytes() {
            [letter, b':', b'\\', ..] if letter.is_ascii_alphabetic() => {
                Some(format!(r"{}:\", char::from(letter.to_ascii_uppercase())))
            }
            _ => None,
        }
    };
    let mut roots = Vec::new();
    for line in existing?.iter().chain(set?) {
        // Windows picks the drive itself: where it did is in the list of the files in use.
        if line.starts_with(r"?:\") {
            continue;
        }
        roots.push(root(line)?);
    }
    roots.sort();
    roots.dedup();
    Some(roots)
}
