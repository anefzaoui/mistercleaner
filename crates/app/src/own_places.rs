//! This copy's own places, and the fixed ones every copy of this account's shares, listed once (#19,
//! #48): Analyze leaves them out ([`OwnPlaces::own_folders`]), and the change engine, which does the
//! cleaning, refuses them ([`OwnPlaces::paths`], its `Config::protected_paths`) again right before
//! each file goes. One list for both, so a place can't be in the one and missing in the other.
//!
//! A place that can't be told is an error, never a shorter list: nothing is analyzed or cleaned
//! then, and the page says why. A fixed place (in the profile, the administrators' folders) is listed
//! also when it isn't there or this run doesn't use it: another copy may.
//!
//! Not listed: the folder of a second copy that is somewhere else, such as a portable one in another
//! folder. Nothing tells this copy where that is; Analyze knows it by its marker when it meets it
//! ([`COPIES`], #239), and its plan names what it met for the change engine.

use std::path::{Path, PathBuf};

use mcl_cleaners::{Copies, NotProtected, OwnFolders};

/// A portable copy in any other folder: its marker, its `data` folder, and the names the zip has.
/// (The zip of the test version has no marker: unpacked, it is no portable copy.)
const COPIES: Copies = Copies {
    marker: mcl_ipc::PORTABLE_MARKER,
    others: &[
        "mistercleaner.exe",
        "data",
        "README.txt",
        "LICENSE.txt",
        "ATTRIBUTION.txt",
        "THIRD-PARTY.txt",
        "licences",
    ],
};

/// The change engine's folder for the person's own changes, in their Local AppData.
const PERSON_CHANGES: &str = "Mister Cleaner Changes";

/// Mister Cleaner's own places ([`own_places`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnPlaces {
    paths: Vec<PathBuf>,
    holding: Vec<PathBuf>,
    program_data_closed: Option<String>,
}

impl OwnPlaces {
    /// The places: full paths, there or not. The first is the program's folder.
    // For the tests, and the change engine once Run Cleaner opens it.
    #[cfg_attr(not(test), expect(dead_code))]
    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }

    /// The change engine's holding areas, each inside one of [`OwnPlaces::paths`]: what is in them
    /// was the person's.
    // As `paths`.
    #[cfg_attr(not(test), expect(dead_code))]
    pub fn holding(&self) -> &[PathBuf] {
        &self.holding
    }

    /// Why the whole `%ProgramData%` is among the places: the names of the administrators' folders
    /// in it couldn't be read. None as a rule.
    pub fn program_data_closed(&self) -> Option<&str> {
        self.program_data_closed.as_deref()
    }

    /// The places as Analyze takes them.
    pub fn own_folders(&self) -> Result<OwnFolders, NotProtected> {
        let (program, others) = self
            .paths
            .split_first()
            .ok_or_else(|| NotProtected("the program's own folder isn't known".into()))?;
        let links = crate::cleaning::account::hard_links();
        let own =
            OwnFolders::new(program, None, others.iter().cloned(), links)?.with_copies(COPIES);
        Ok(self
            .holding
            .iter()
            .fold(own, |own, dir| own.with_holding(dir.clone())))
    }
}

/// This copy's own places and the fixed ones every copy of this account's shares; an error when one
/// can't be told.
pub fn own_places() -> Result<OwnPlaces, NotProtected> {
    let places = Told::now().places()?;
    if let Some(why) = places.program_data_closed() {
        tracing::warn!("nothing in ProgramData is cleaned in this run: {why}");
    }
    Ok(places)
}

/// Where the change engine keeps the journal of the person's own changes and what it holds for an
/// undo, for a portable copy too. Only the path: nothing is made or looked at.
// For the tests, and the person's own changes once the app makes them.
#[cfg_attr(not(test), expect(dead_code))]
pub fn person_changes_dir() -> Result<PathBuf, NotProtected> {
    Ok(local_app_data().map_err(NotProtected)?.join(PERSON_CHANGES))
}

/// Local AppData as Windows gives it for this account, never from the environment; in a test copy
/// with a profile folder of its own (`MCL_PROFILE_DIR`), the one in there.
fn local_app_data() -> Result<PathBuf, String> {
    if let Some(profile) = mcl_ipc::test_profile_dir() {
        return Ok(local_in(&profile));
    }
    #[cfg(windows)]
    return crate::win32::local_app_data()
        .ok_or_else(|| "Windows doesn't say where this account's Local AppData is".into());
    #[cfg(not(windows))]
    Err("only Windows has a Local AppData".into())
}

/// This account's profile folder, as the machine's own record has it.
fn profile() -> Result<PathBuf, String> {
    if let Some(profile) = mcl_ipc::test_profile_dir() {
        return Ok(profile);
    }
    #[cfg(windows)]
    return crate::win32::profile_dir();
    #[cfg(not(windows))]
    Err("only Windows has a list of profiles".into())
}

/// Where Mister Cleaner keeps anything of this account's outside the program's folder, there or not:
/// settings, logs, crash reports, and the undo data of the person's own changes.
// Used on Windows only, by the remover (win32/removal.rs).
#[cfg_attr(not(windows), allow(dead_code))]
pub fn account_places() -> Result<Vec<PathBuf>, String> {
    Ok(once_each(account_places_in(&profile()?, local_app_data()?)))
}

/// [`account_places`] of the account with this profile folder and this Local AppData: both where the
/// profile has it and where Windows says, as it can be moved, back too.
fn account_places_in(profile: &Path, local: PathBuf) -> Vec<PathBuf> {
    let roaming = profile.join("AppData").join("Roaming");
    let mut places = vec![roaming.join(mcl_ipc::FOLDER)];
    for local in [local_in(profile), local] {
        places.push(local.join(mcl_ipc::FOLDER));
        places.push(local.join(PERSON_CHANGES));
    }
    places
}

fn local_in(profile: &Path) -> PathBuf {
    profile.join("AppData").join("Local")
}

/// The administrators' folders (win32/admin_home.rs), or why their names can't be read.
type Homes = Result<Vec<PathBuf>, String>;

/// What the computer says of each place; the list is made of it alone ([`Told::places`]).
struct Told {
    /// The program's folder.
    program: Result<PathBuf, String>,
    /// This run's data folder, wherever it is; a run may have none.
    data: Option<PathBuf>,
    /// The person's data folders, whichever this run uses: a portable copy's, then the profile's.
    person: Vec<PathBuf>,
    /// The places used when the data folder can't be written.
    beside: Vec<PathBuf>,
    /// This run's log, when it had to go elsewhere.
    log: Option<PathBuf>,
    profile: Result<PathBuf, String>,
    /// Local AppData as Windows gives it: elsewhere than in the profile when it was moved.
    local: Result<PathBuf, String>,
    homes: Homes,
    /// `%ProgramData%`.
    program_data: Result<PathBuf, String>,
}

impl Told {
    fn now() -> Told {
        let program = std::env::current_exe()
            .map_err(|e| e.to_string())
            .and_then(|exe| Ok(exe.parent().ok_or("it is in no folder")?.to_path_buf()));
        #[cfg(windows)]
        let (homes, program_data) = (
            crate::win32::admin_home::find().map(|found| found.all().cloned().collect()),
            crate::win32::admin_home::above(),
        );
        #[cfg(not(windows))]
        let (homes, program_data) = (Ok(Vec::new()), Err("only Windows has it".to_owned()));
        Told {
            program,
            data: mcl_ipc::data_dir(),
            person: mcl_ipc::person_places(),
            beside: mcl_ipc::writable::app_places(""),
            log: crate::startup::log_elsewhere(),
            profile: profile(),
            local: local_app_data(),
            homes,
            program_data,
        }
    }

    fn places(self) -> Result<OwnPlaces, NotProtected> {
        let not_known =
            |what: &str, why: String| NotProtected(format!("{what} isn't known ({why})"));
        let program = self
            .program
            .map_err(|e| not_known("the program's own folder", e))?;
        let profile = self
            .profile
            .map_err(|e| not_known("this account's profile folder", e))?;
        let local = self
            .local
            .map_err(|e| not_known("this account's Local AppData", e))?;

        let mut paths = vec![program];
        let mut holding = Vec::new();
        paths.extend(self.data);
        paths.extend(self.person);
        paths.extend(self.beside);
        paths.extend(self.log);
        for place in account_places_in(&profile, local) {
            if place.ends_with(PERSON_CHANGES) {
                holding.push(place.join(mcl_changes::HOLDING));
            }
            paths.push(place);
        }
        let mut program_data_closed = None;
        match self.homes {
            Ok(homes) => {
                for home in homes {
                    #[cfg(windows)]
                    holding.push(crate::win32::changes::holding(&home));
                    paths.push(home);
                }
            }
            // They are somewhere in it: then nothing in it is touched.
            Err(why) => {
                let all = self.program_data.map_err(|e| {
                    not_known(
                        "the administrators' folder",
                        format!("{why}; ProgramData: {e}"),
                    )
                })?;
                paths.push(all);
                program_data_closed = Some(why);
            }
        }
        if let Some(p) = paths.iter().find(|p| !p.is_absolute()) {
            return Err(NotProtected(format!("{} is not a full path", p.display())));
        }
        Ok(OwnPlaces {
            paths: once_each(paths),
            holding: once_each(holding),
            program_data_closed,
        })
    }
}

/// `paths` in their order, each once.
fn once_each(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    paths
        .into_iter()
        .filter(|p| seen.insert(p.clone()))
        .collect()
}

#[cfg(test)]
pub(crate) mod tests;
