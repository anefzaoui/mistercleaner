//! The programs with a newer version, and why there may be no list.

/// An installed program as winget describes it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Program {
    /// winget's id for it (`Example.Chat`), in the source it was matched with.
    pub id: String,
    pub name: String,
    pub publisher: Option<String>,
    /// The installed version as winget gives it: nothing, or "Unknown", when the program doesn't
    /// tell.
    pub installed: Option<String>,
    /// The version winget offers as an update; none when it offers none.
    pub offered: Option<String>,
    /// A version newer than the installed one that the source has but winget doesn't offer.
    pub withheld: Option<String>,
    /// The source's name: "winget".
    pub source: String,
    /// Where its icon is, as far as it is known.
    pub icon: IconAt,
}

/// What is known of where a program's icon is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IconAt {
    /// The family name of its package, for a packaged app.
    pub package: Option<String>,
    /// Its Uninstall entry's `DisplayIcon` and `InstallLocation`.
    pub display_icon: Option<String>,
    pub folder: Option<String>,
}

/// What there is to say about a program with something newer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// winget offers a newer version.
    Newer,
    /// winget offers a version, but the installed one isn't known: the offered one may be the same.
    Unknown,
    /// There is a newer version, but winget doesn't offer it: the program is pinned, or no
    /// installer fits this PC. winget's interface doesn't say which.
    Held,
}

/// A row of the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub program: Program,
    pub kind: Kind,
    /// The new version.
    pub new: String,
    /// It is known to update itself.
    pub itself: bool,
}

/// `s` without blanks around it; none when nothing is left.
fn said(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

/// The installed version, unless it is winget's word for "not known" (never translated).
pub fn known(version: Option<&str>) -> Option<&str> {
    said(version).filter(|v| !v.eq_ignore_ascii_case("unknown"))
}

impl Update {
    /// The row for `program`; none when there is nothing newer.
    pub fn of(program: Program) -> Option<Update> {
        let installed = known(program.installed.as_deref());
        let (kind, new) = match (
            said(program.offered.as_deref()),
            said(program.withheld.as_deref()),
        ) {
            // The same version again is no update, whatever winget calls it.
            (Some(new), _) if installed == Some(new) => return None,
            (Some(new), _) if installed.is_some() => (Kind::Newer, new),
            (Some(new), _) => (Kind::Unknown, new),
            (None, Some(new)) if installed.is_some_and(|i| i != new) => (Kind::Held, new),
            _ => return None,
        };
        Some(Update {
            kind,
            new: new.to_owned(),
            itself: updates_itself(&program.id),
            program,
        })
    }

    /// Whether it can be ticked: only what winget offers can be updated.
    pub fn can(&self) -> bool {
        self.kind != Kind::Held
    }

    /// Whether it is ticked before the person ticks anything: only where the update is surely one,
    /// and nobody else does it.
    pub fn at_first(&self) -> bool {
        self.kind == Kind::Newer && !self.itself
    }

    /// The installed version as the page shows it.
    pub fn installed(&self) -> &str {
        known(self.program.installed.as_deref()).unwrap_or("Not known")
    }

    /// The Note column: a few words.
    pub fn short(&self) -> &'static str {
        match (self.kind, self.itself) {
            (Kind::Held, _) => "Held back",
            (Kind::Unknown, _) => "Installed version not known",
            (Kind::Newer, true) => "Updates itself",
            (Kind::Newer, false) => "",
        }
    }

    /// The whole of it, for the row's tip and for screen readers.
    pub fn long(&self) -> Option<&'static str> {
        Some(match (self.kind, self.itself) {
            (Kind::Held, _) => {
                "winget knows this newer version but doesn't offer it: the program is pinned in \
                 winget, or no installer fits this PC"
            }
            (Kind::Unknown, _) => {
                "The program doesn't tell its version, so nobody can say whether this one is newer"
            }
            (Kind::Newer, true) => {
                "This program is known to update itself, so it may do this without your help"
            }
            (Kind::Newer, false) => return None,
        })
    }
}

/// winget's answer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub updates: Vec<Update>,
    /// How many installed programs winget compared with its source.
    pub known: usize,
    /// How many it couldn't read.
    pub unread: usize,
}

impl Found {
    /// The rows of `programs`, by name; `unread` more couldn't be read.
    pub fn new(programs: Vec<Program>, unread: usize) -> Found {
        let known = programs.len();
        let mut updates: Vec<Update> = programs.into_iter().filter_map(Update::of).collect();
        updates.sort_by_cached_key(|u| (u.program.name.to_lowercase(), u.program.id.clone()));
        Found {
            updates,
            known,
            unread,
        }
    }
}

/// Terms a source wants accepted before it is asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Terms {
    pub label: String,
    pub text: String,
    pub url: String,
}

/// Why there is no list. A number is the error code winget or Windows gave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoList {
    /// This Windows is older than winget.
    OldWindows,
    /// Windows can have it, but it isn't there for this account.
    NoWinget,
    /// Mister Cleaner runs as administrator. Windows then takes a program's registration only when
    /// an administrator made it, and winget's is the account's own.
    Administrator,
    /// The description of winget's interface isn't beside this copy of Mister Cleaner.
    NoInterface,
    /// The PC's administrator switched winget, or its source, off.
    SwitchedOff,
    /// The source has terms the person hasn't accepted.
    Terms(Vec<Terms>),
    /// The source couldn't be opened: mostly no connection.
    Source(i32),
    /// No answer in time.
    Slow,
    Failed(i32),
}

/// winget needs Windows 10 1809 (Microsoft's documentation of winget).
const FIRST_BUILD: u32 = 17763;

/// Whether winget exists for this Windows version (major, minor, build). With a version that isn't
/// known it may: asking tells.
pub fn has_winget((major, _, build): (u32, u32, u32)) -> bool {
    major == 0 || major > 10 || major == 10 && build >= FIRST_BUILD
}

/// An error code as Microsoft's pages write it.
pub fn code(n: i32) -> String {
    format!("0x{n:08X}")
}

impl NoList {
    /// winget's or Windows' error `n`, met while winget was started or asked.
    pub fn of(n: i32) -> NoList {
        match n as u32 {
            // The class isn't registered.
            0x8004_0154 => NoList::NoWinget,
            // Windows found no description of the interface ("no package identity").
            0x8007_3D54 => NoList::NoInterface,
            // Blocked by policy, winget's own and Windows'.
            0x8A15_003A | 0x8007_04EC => NoList::SwitchedOff,
            _ => NoList::Failed(n),
        }
    }

    /// What the page says: what happened, then what to do.
    pub fn words(&self) -> [String; 2] {
        let [what, then] = match self {
            NoList::OldWindows => [
                "This Windows has no winget, the package manager this page asks.",
                "It exists from Windows 10 version 1809 on. Nothing was asked.",
            ],
            NoList::NoWinget => [
                "winget, Windows' package manager, isn't there for this account.",
                "It comes with App Installer, which is free in the Microsoft Store.",
            ],
            NoList::Administrator => [
                "Mister Cleaner runs as administrator, and winget can't be asked safely that way.",
                "Close it and start it without administrator rights to use this page.",
            ],
            NoList::NoInterface => [
                "This copy of Mister Cleaner can't ask winget yet.",
                "It lacks Microsoft's description of winget's interface. Nothing is wrong with \
                 your PC.",
            ],
            NoList::SwitchedOff => [
                "winget is switched off on this PC.",
                "Whoever manages the PC has set that by a policy.",
            ],
            NoList::Terms(_) => [
                "winget's source has terms to accept first. Mister Cleaner never accepts them for \
                 you.",
                "In a command prompt, winget upgrade shows the terms, and then its own list.",
            ],
            NoList::Slow => [
                "winget didn't answer in time.",
                "Check the internet connection, then try again.",
            ],
            NoList::Source(n) => {
                return [
                    "winget couldn't reach its source.".into(),
                    format!(
                        "Check the internet connection, then try again. winget's error: {}",
                        code(*n)
                    ),
                ];
            }
            NoList::Failed(n) => {
                return [
                    "winget couldn't give the list.".into(),
                    format!("Its error: {}", code(*n)),
                ];
            }
        };
        [what.into(), then.into()]
    }
}

/// Programs that bring their own updater, by winget's id (also of their other editions:
/// `Mozilla.Firefox.ESR`). winget doesn't say it of a program, so this list is ours; one that is
/// missing is only ticked at first.
const UPDATE_THEMSELVES: &[&str] = &[
    "Brave.Brave",
    "Discord.Discord",
    "Dropbox.Dropbox",
    "ElectronicArts.EADesktop",
    "EpicGames.EpicGamesLauncher",
    "GOG.Galaxy",
    "Google.Chrome",
    "Google.GoogleDrive",
    "Microsoft.Edge",
    "Microsoft.EdgeWebView2Runtime",
    "Microsoft.Office",
    "Microsoft.OneDrive",
    "Microsoft.Teams",
    "Microsoft.VisualStudioCode",
    "Mozilla.Firefox",
    "Mozilla.Thunderbird",
    "OpenWhisperSystems.Signal",
    "Opera.Opera",
    "SlackTechnologies.Slack",
    "Spotify.Spotify",
    "Telegram.TelegramDesktop",
    "Ubisoft.Connect",
    "Valve.Steam",
    "Vivaldi.Vivaldi",
    "Zoom.Zoom",
];

/// Whether the program `id` is known to update itself.
pub fn updates_itself(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    UPDATE_THEMSELVES.iter().any(|one| {
        id.strip_prefix(&one.to_ascii_lowercase())
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    })
}

/// `version` as text that sorts by its numbers: 1.10 after 1.9.
pub fn sort_text(version: &str) -> String {
    /// As long as a 64-bit number; a longer run of digits sorts as text.
    const WIDTH: usize = 20;
    let mut out = String::new();
    let mut digits = String::new();
    let flush = |digits: &mut String, out: &mut String| {
        if !digits.is_empty() {
            let short = digits.trim_start_matches('0');
            out.extend(std::iter::repeat_n('0', WIDTH.saturating_sub(short.len())));
            out.push_str(short);
            digits.clear();
        }
    };
    for c in version.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else {
            flush(&mut digits, &mut out);
            out.extend(c.to_lowercase());
        }
    }
    flush(&mut digits, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn program(installed: &str, offered: &str, withheld: &str) -> Program {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        Program {
            id: "Example.Chat".into(),
            name: "Example Chat".into(),
            installed: some(installed),
            offered: some(offered),
            withheld: some(withheld),
            source: "winget".into(),
            ..Program::default()
        }
    }

    fn kind(installed: &str, offered: &str, withheld: &str) -> Option<Kind> {
        Update::of(program(installed, offered, withheld)).map(|u| u.kind)
    }

    #[test]
    fn a_row_is_what_winget_says_and_no_more() {
        assert_eq!(kind("1.2", "1.3", ""), Some(Kind::Newer));
        // Nothing newer, or the same again.
        assert_eq!(kind("1.2", "", ""), None);
        assert_eq!(kind("1.2", "1.2", ""), None);
        assert_eq!(kind("1.2", " ", "1.2"), None);
        // The program doesn't tell its version, in winget's word or by saying nothing.
        for none in ["Unknown", "unknown", " ", ""] {
            assert_eq!(kind(none, "1.3", ""), Some(Kind::Unknown), "{none:?}");
            // Then nobody knows that the source's is newer.
            assert_eq!(kind(none, "", "1.3"), None, "{none:?}");
        }
        assert_eq!(kind("1.2", "", "1.3"), Some(Kind::Held));
        // What is offered goes before what is held back.
        let u = Update::of(program("1.2", "1.3", "2.0")).unwrap();
        assert_eq!((u.kind, u.new.as_str()), (Kind::Newer, "1.3"));
    }

    #[test]
    fn only_a_sure_update_is_ticked_at_first() {
        let first = |p: Program| {
            let u = Update::of(p).unwrap();
            (u.can(), u.at_first(), u.short())
        };
        assert_eq!(first(program("1", "2", "")), (true, true, ""));
        assert_eq!(
            first(program("Unknown", "2", "")),
            (true, false, "Installed version not known")
        );
        assert_eq!(first(program("1", "", "2")), (false, false, "Held back"));
        let itself = Program {
            id: "Mozilla.Firefox.ESR".into(),
            ..program("1", "2", "")
        };
        assert_eq!(first(itself), (true, false, "Updates itself"));
    }

    /// What a few words say is said whole somewhere.
    #[test]
    fn every_short_note_has_a_long_one() {
        for (p, id) in [
            (program("1", "2", ""), "A.B"),
            (program("1", "2", ""), "Google.Chrome"),
            (program("", "2", ""), "A.B"),
            (program("1", "", "2"), "Google.Chrome"),
        ] {
            let u = Update::of(Program { id: id.into(), ..p }).unwrap();
            assert_eq!(u.short().is_empty(), u.long().is_none(), "{u:?}");
        }
    }

    #[test]
    fn a_program_that_updates_itself_is_known_by_its_whole_id() {
        for (id, itself) in [
            ("Google.Chrome", true),
            ("google.chrome", true),
            ("Google.Chrome.Beta", true),
            ("Google.ChromeRemoteDesktop", false),
            ("Example.Chat", false),
            ("", false),
        ] {
            assert_eq!(updates_itself(id), itself, "{id}");
        }
        assert!(UPDATE_THEMSELVES.is_sorted(), "sorted, each once");
    }

    #[test]
    fn the_rows_come_by_name_and_the_rest_is_counted() {
        let named = |name: &str, offered: &str| Program {
            name: name.into(),
            ..program("1", offered, "")
        };
        let found = Found::new(
            vec![named("lamp", "2"), named("Boat", "3"), named("Anvil", "")],
            4,
        );
        let names: Vec<&str> = found
            .updates
            .iter()
            .map(|u| u.program.name.as_str())
            .collect();
        assert_eq!(names, ["Boat", "lamp"]);
        assert_eq!((found.known, found.unread), (3, 4));
    }

    #[test]
    fn winget_exists_from_windows_10_1809() {
        for (version, there) in [
            ((6, 1, 7601), false),
            ((6, 3, 9600), false),
            ((10, 0, 17134), false),
            ((10, 0, 17763), true),
            ((10, 0, 26100), true),
            // Not known: the page mustn't say that this Windows has none.
            ((0, 0, 0), true),
        ] {
            assert_eq!(has_winget(version), there, "{version:?}");
        }
    }

    #[test]
    fn an_error_is_said_as_what_it_means() {
        for (n, want) in [
            (0x8004_0154_u32, NoList::NoWinget),
            (0x8007_3D54, NoList::NoInterface),
            (0x8A15_003A, NoList::SwitchedOff),
            (0x8000_4005, NoList::Failed(0x8000_4005_u32 as i32)),
        ] {
            assert_eq!(NoList::of(n as i32), want);
        }
        let n = 0x8A15_000F_u32 as i32;
        for no in [NoList::Source(n), NoList::Failed(n)] {
            assert!(no.words()[1].ends_with("0x8A15000F"), "{no:?}");
        }
    }

    #[test]
    fn versions_sort_by_their_numbers() {
        let sorted = [
            "1.2",
            "1.9.1",
            "1.10",
            "1.10.0-beta",
            "02.0",
            "10",
            "2024.1",
        ];
        assert!(sorted.is_sorted_by_key(|v| sort_text(v)), "{sorted:?}");
        // A run longer than any number neither stops nor breaks it.
        assert_eq!(sort_text(&"9".repeat(30)), "9".repeat(30));
        assert_eq!(sort_text(""), "");
    }
}
