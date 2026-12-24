//! How sure it is that something may go: the one place that decides what is ticked. Each proof
//! allows a level at most, and each doubt lowers it; nothing raises one.

/// How sure it is that something is the program's alone and may go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    LookYourself,
    Likely,
    /// The only one that is ticked at first.
    Sure,
}

impl Level {
    pub fn word(self) -> &'static str {
        match self {
            Level::Sure => "Sure",
            Level::Likely => "Likely",
            Level::LookYourself => "Look yourself",
        }
    }
}

/// Why something is taken for the program's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Proof {
    /// The program's entry said that it is installed in this folder.
    SaysInstalled,
    /// Its uninstaller, or the file its entry takes the icon from, was in this folder, which has
    /// the program's name.
    HeldItsFile,
    /// It starts a file in the program's folder.
    LeadsThere,
    /// It has the program's name, and names the program's folder.
    NamesItsFolder,
    /// It has the program's name, and is in the one with the publisher's.
    PublisherAndName,
    /// It has the program's name, and nothing else says so.
    NameOnly,
}

impl Proof {
    fn most(self) -> Level {
        match self {
            Proof::SaysInstalled
            | Proof::HeldItsFile
            | Proof::LeadsThere
            | Proof::NamesItsFolder => Level::Sure,
            Proof::PublisherAndName => Level::Likely,
            Proof::NameOnly => Level::LookYourself,
        }
    }

    pub fn reason(self) -> &'static str {
        match self {
            Proof::SaysInstalled => "The program's entry said that it is installed here.",
            Proof::HeldItsFile => "The program's uninstaller or main file was here.",
            Proof::LeadsThere => "It starts a file in the program's folder.",
            Proof::NamesItsFolder => "It has the program's name and names its folder.",
            Proof::PublisherAndName => "It has the program's name, under its publisher's.",
            Proof::NameOnly => "It has the program's name.",
        }
    }
}

/// What speaks against taking it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Doubt {
    /// Something that isn't the program's starts from it.
    InUse,
    /// The file it starts is still there.
    StillWorks,
    /// It wasn't there, or was another, before the uninstall.
    New,
    /// The folder's name isn't the program's.
    OtherName,
    /// It isn't in one of the places programs are installed in.
    OddPlace,
    /// A program of the same publisher, or with a name like this one's, doesn't say where it is.
    SilentSibling,
    /// The program was installed for one account, and this is everyone's.
    OtherAccounts,
    /// A link is in it.
    HoldsLink,
    /// Its name could be the publisher's too.
    PublishersName,
    /// Programs are in it.
    HoldsPrograms,
    /// Files are in it that weren't there before the uninstall.
    Grown,
    /// Files are in it that aren't known to be worth nothing.
    UnknownFiles,
    /// Windows may have kept tasks from this account that start something in it.
    TasksHidden,
    /// It may hold settings the person wants to keep.
    Settings,
}

impl Doubt {
    pub const ALL: [Doubt; 14] = [
        Doubt::InUse,
        Doubt::StillWorks,
        Doubt::New,
        Doubt::OtherName,
        Doubt::OddPlace,
        Doubt::SilentSibling,
        Doubt::OtherAccounts,
        Doubt::HoldsLink,
        Doubt::PublishersName,
        Doubt::HoldsPrograms,
        Doubt::Grown,
        Doubt::UnknownFiles,
        Doubt::TasksHidden,
        Doubt::Settings,
    ];

    fn most(self) -> Level {
        match self {
            Doubt::InUse
            | Doubt::StillWorks
            | Doubt::New
            | Doubt::OtherName
            | Doubt::OddPlace
            | Doubt::SilentSibling
            | Doubt::OtherAccounts
            | Doubt::HoldsLink => Level::LookYourself,
            Doubt::PublishersName
            | Doubt::HoldsPrograms
            | Doubt::Grown
            | Doubt::UnknownFiles
            | Doubt::TasksHidden
            | Doubt::Settings => Level::Likely,
        }
    }

    pub fn reason(self) -> &'static str {
        match self {
            Doubt::InUse => "Something still starts a program in it.",
            Doubt::StillWorks => "The file it starts is still there.",
            Doubt::New => "It wasn't like this before the uninstall.",
            Doubt::OtherName => "The program's folder has another name than the program.",
            Doubt::OddPlace => "The program's folder isn't where programs usually are.",
            Doubt::SilentSibling => {
                "Another program that could share it doesn't say where it is installed."
            }
            Doubt::OtherAccounts => "Other accounts of this PC may use it.",
            Doubt::HoldsLink => "A link to another place is in it.",
            Doubt::PublishersName => {
                "It could be the folder or key of all its publisher's programs."
            }
            Doubt::HoldsPrograms => "Program files are still in it.",
            Doubt::Grown => "Files were added to it since the uninstall began.",
            Doubt::UnknownFiles => "Files are in it that you may want to keep.",
            Doubt::TasksHidden => {
                "Windows shows all scheduled tasks only to an administrator: one may still use it."
            }
            Doubt::Settings => "It may hold settings or a licence you want to keep.",
        }
    }
}

/// The level a proof has with these doubts.
pub fn of(proof: Proof, doubts: &[Doubt]) -> Level {
    let caps = doubts.iter().map(|d| d.most());
    caps.fold(proof.most(), Ord::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_doubt_unticks_and_none_raises() {
        let strong = [
            Proof::SaysInstalled,
            Proof::HeldItsFile,
            Proof::LeadsThere,
            Proof::NamesItsFolder,
        ];
        for proof in strong {
            assert_eq!(of(proof, &[]), Level::Sure);
            for doubt in Doubt::ALL {
                assert!(of(proof, &[doubt]) < Level::Sure, "{proof:?} {doubt:?}");
            }
        }
        for doubt in Doubt::ALL {
            assert!(of(Proof::PublisherAndName, &[doubt]) <= Level::Likely);
            assert_eq!(of(Proof::NameOnly, &[doubt]), Level::LookYourself);
        }
        let both = [Doubt::Settings, Doubt::New];
        assert_eq!(of(Proof::SaysInstalled, &both), Level::LookYourself);
    }
}
