//! Options' lists as Custom Clean goes by them: what the person excluded and which cookies they keep,
//! for every item; what they included, as the item "Custom Files and Folders".

use mcl_cleaners::NotProtected;
use mcl_lists::{Disk, Lists, Look, Places, Ready};

use super::account::Account;

/// The row of the Windows tab that cleans what is on Options > Include.
pub const ROW: &str = "mcl/advanced/custom-files-and-folders";

/// What stands for that row's items until Analyze starts: they are made then.
pub const INCLUDE: &str = "person/include";

/// Whether `job` is the row's and `item` one of its items.
pub fn is_include(job: &str, item: &str) -> bool {
    job == INCLUDE
        && item
            .strip_prefix(INCLUDE)
            .is_some_and(|n| n.starts_with('/'))
}

/// The disk, for the lists.
pub const DISK: Disk = Disk(drive);

#[cfg(windows)]
fn drive(path: &str) -> Option<u32> {
    crate::win32::volume_serial(path)
}

#[cfg(not(windows))]
fn drive(_: &str) -> Option<u32> {
    // Not built for other systems yet: Mister Cleaner is Windows-only for now.
    None
}

/// The places that aren't cleaned, for `account`. When Mister Cleaner's own can't be told, no place is
/// known to be safe. Asks the disk where they really are: not on the window's thread.
pub fn places(account: &Account) -> Places {
    match crate::own_places::own_places() {
        Ok(own) => {
            let own = own.paths().iter().map(|p| p.display().to_string());
            places_of(account, own.collect(), &DISK)
        }
        Err(_) => Places::default(),
    }
}

/// [`places`], with Mister Cleaner's `own` and the disk given.
pub fn places_of(account: &Account, own: Vec<String>, look: &dyn Look) -> Places {
    Places::new(&account.env, account.folders.as_ref(), own, look)
}

/// `lists` for Analyze. The disk is asked about what is included: not on the window's thread.
pub fn ready(lists: &Lists, account: &Account) -> Result<Ready, NotProtected> {
    let places = match lists.include.known().next() {
        Some(_) => places(account),
        None => Places::default(),
    };
    lists.ready(&account.env, &places, &DISK)
}

/// The person's exclusions as the change engine takes them; an error while they aren't sure. The
/// engine then refuses a change to them whatever asks for it. It has no kinds of files: those are the
/// plan's to leave out.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "for Run Cleaner, which hands them to the engine")
)]
pub fn for_engine(lists: &Lists) -> Result<mcl_changes::Exclusions, NotProtected> {
    use mcl_changes::RegRoot;
    use mcl_cleaners::Hive;
    lists.check()?;
    let keys = mcl_lists::exclude::keys(lists.exclude.known());
    Ok(mcl_changes::Exclusions {
        paths: mcl_lists::exclude::paths(lists.exclude.known())
            .into_iter()
            .map(Into::into)
            .collect(),
        keys: keys
            .into_iter()
            .map(|k| {
                let root = match k.hive {
                    Hive::CurrentUser => RegRoot::CurrentUser,
                    Hive::LocalMachine => RegRoot::LocalMachine,
                    Hive::Users => RegRoot::Users,
                    Hive::ClassesRoot => RegRoot::ClassesRoot,
                    Hive::CurrentConfig => RegRoot::CurrentConfig,
                };
                mcl_changes::RegKey::new(root, &k.path)
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use mcl_lists::{Exclusion, List};
    use serde_json::json;

    use super::*;

    #[test]
    fn the_row_is_one_of_the_pages_and_our_own_code_does_it() {
        let row = mcl_cleaners::page::PAGE_ITEMS.iter().find(|p| p.id == ROW);
        assert!(row.is_some_and(|p| p.definitions.is_empty()));
        assert!(mcl_cleaners::page::own_code(ROW).is_some());
        assert!(is_include(INCLUDE, "person/include/12"));
        assert!(!is_include(INCLUDE, "person/included"));
        assert!(!is_include("winapp2/A", "person/include/12"));
    }

    #[test]
    fn the_engine_gets_the_files_the_folders_and_every_name_of_a_key() {
        let mut lists = Lists::default();
        for e in [
            Exclusion::file(r"D:\a.txt"),
            Exclusion::folder(r"D:\b"),
            Exclusion::kinds("", "*.pst"),
            Exclusion::key(r"HKCU\Software\App", "Last"),
        ] {
            lists.exclude.add(e.unwrap()).unwrap();
        }
        let e = for_engine(&lists).unwrap();
        assert_eq!(e.paths.len(), 2);
        assert_eq!(e.keys.len(), 2, "{:?}", e.keys);
        lists.exclude = List::read(&json!([{ "type": "from tomorrow" }]));
        assert!(for_engine(&lists).is_err());
    }
}
