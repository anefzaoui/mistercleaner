//! The lists' rules on made-up places and files: nothing of this PC is read but the tests' own
//! temporary folder and the made-up databases beside this crate's tests.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mcl_cleaners::{
    Env, Exclude, HardLinks, Hive, KeepsFile, Links, NoRegistry, Options, OwnFolders, RegKey,
    Target, real_path,
};
use serde_json::{Value, json};

use crate::cookies::{Jar, Keep, NotRead, files, found, hosts};
use crate::paths::{Wrong, hint, kinds, path};
use crate::places::{At, Is, Programs};
use crate::schedule::{Often, Plan, When};
use crate::*;

// ---- paths ----

#[test]
fn a_path_is_whole_and_plain_or_refused() {
    for (text, wanted) in [
        (r"C:\Folder\a.txt", r"C:\Folder\a.txt"),
        ("  \"c:\\Folder\\a b.txt\" ", r"C:\Folder\a b.txt"),
        ("d:/one//two/", r"D:\one\two"),
        (r"E:\", r"E:\"),
        // Ordinary names, whatever they mean elsewhere.
        (
            r"C:\100%\[x]\%TEMP%\.gitignore",
            r"C:\100%\[x]\%TEMP%\.gitignore",
        ),
        (r"C:\consoles\com10.txt", r"C:\consoles\com10.txt"),
    ] {
        assert_eq!(path(text).as_deref(), Ok(wanted), "{text}");
    }
    for (text, why) in [
        ("", Wrong::Empty),
        ("  \"\" ", Wrong::Empty),
        ("*", Wrong::NotFull),
        ("C:", Wrong::NotFull),
        ("C:Windows", Wrong::NotFull),
        (r"\Windows", Wrong::NotFull),
        ("folder", Wrong::NotFull),
        ("%TEMP%", Wrong::NotFull),
        (r"\\server\share\x", Wrong::Network),
        ("//server/share", Wrong::Network),
        (r"\\?\C:\x", Wrong::Device),
        (r"\\.\PhysicalDrive0", Wrong::Device),
        (r"\??\C:\x", Wrong::Device),
        (r"C:\a\..\Windows", Wrong::Dots),
        (r"C:\a\.\b", Wrong::Dots),
        (r"C:\a\...", Wrong::Dots),
        (r"C:\Windows.", Wrong::LooseEnd),
        (r"C:\Windows \x", Wrong::LooseEnd),
        (r"C:\a\*", Wrong::Wildcard),
        (r"C:\a?\b", Wrong::Wildcard),
        (r"C:\a.txt:stream", Wrong::Reserved),
        ("C:\\a\nb", Wrong::Reserved),
        (r"C:\a\NUL", Wrong::DeviceName),
        (r"C:\a\com1.log", Wrong::DeviceName),
        (r"C:\Lpt9\x", Wrong::DeviceName),
    ] {
        assert_eq!(path(text), Err(why), "{text}");
    }
    assert_eq!(
        path(&format!("C:\\{}", "x".repeat(40_000))),
        Err(Wrong::TooLong)
    );
}

#[test]
fn kinds_of_files_are_names_without_a_folder() {
    assert_eq!(
        kinds("*.tmp; *.LOG;*.log ;; notes.txt;*.*").unwrap(),
        ["*.tmp", "*.LOG", "notes.txt", "*"]
    );
    assert_eq!(kinds(" ; "), Err(Wrong::Empty));
    assert_eq!(kinds(r"sub\*.tmp"), Err(Wrong::KindWithFolder));
    assert_eq!(kinds(".."), Err(Wrong::Dots));
    assert_eq!(kinds("*.t|p"), Err(Wrong::Reserved));
    let many: Vec<String> = (0..51).map(|n| format!("*.{n}")).collect();
    assert_eq!(kinds(&many.join(";")), Err(Wrong::TooManyKinds));
}

#[test]
fn a_kind_without_its_star_is_pointed_out() {
    let said = |text: &str| hint(&kinds(text).unwrap());
    for text in ["docx", "*.tmp; PST", ".log"] {
        let said = said(text).unwrap_or_else(|| panic!("{text}"));
        assert!(said.contains("exactly this name"), "{said}");
    }
    assert!(said("docx").unwrap().contains("*.docx"));
    assert_eq!(said("*.docx; notes.txt; Makefile; *"), None);
}

// ---- which places are refused ----

/// A disk with these files and folders; everything above them is a folder.
#[derive(Default)]
struct Made {
    at: BTreeMap<String, At>,
    real: BTreeMap<String, String>,
    programs: Vec<String>,
    /// The number of each drive that isn't 1.
    drives: BTreeMap<char, u32>,
}

impl Made {
    fn with(mut self, path: &str, at: At) -> Made {
        let mut up = path.to_lowercase();
        self.at.insert(up.clone(), at);
        while let Some((top, _)) = up.clone().rsplit_once('\\') {
            self.at.entry(top.to_owned()).or_insert(At::Folder);
            up = top.to_owned();
        }
        self
    }
}

impl Look for Made {
    fn at(&self, path: &str) -> At {
        *self.at.get(&path.to_lowercase()).unwrap_or(&At::Nothing)
    }
    fn real(&self, path: &str) -> Option<String> {
        match self.real.get(&path.to_lowercase()) {
            Some(real) => Some(real.clone()),
            None => (self.at(path) != At::Nothing).then(|| path.to_owned()),
        }
    }
    fn programs(&self, folder: &str, deep: bool) -> Programs {
        let holds = |p: &String| {
            p.eq_ignore_ascii_case(folder) || (deep && paths::lies(p, folder) == paths::Lies::Below)
        };
        match self.programs.iter().any(holds) {
            true => Programs::Some,
            false => Programs::None,
        }
    }
    fn drive(&self, path: &str) -> Option<u32> {
        let letter = path.chars().next()?;
        Some(self.drives.get(&letter).copied().unwrap_or(1))
    }
}

fn env() -> Env {
    Env::new()
        .with("WinDir", r"C:\Windows")
        .with("ProgramFiles", r"C:\Program Files")
        .with("ProgramFiles(x86)", r"C:\Program Files (x86)")
        .with("ProgramData", r"C:\ProgramData")
        .with("UserProfile", r"C:\Users\someone")
        .with("AppData", r"C:\Users\someone\AppData\Roaming")
        .with("LocalAppData", r"C:\Users\someone\AppData\Local")
        .with("Documents", r"D:\My papers")
}

fn places() -> Places {
    let own = [r"D:\Tools\Cleaner data".to_owned()];
    Places::new(&env(), Some(&Folders::default()), own, &Made::default())
}

#[test]
fn windows_programs_and_the_persons_main_folders_are_refused() {
    let places = places();
    for (path, why) in [
        (r"C:\", Refused::Drive),
        (r"D:\", Refused::Drive),
        (r"C:\Windows", Refused::Windows),
        (r"c:\WINDOWS\Temp\x", Refused::Windows),
        (r"C:\$Recycle.Bin", Refused::Windows),
        (r"D:\System Volume Information\x", Refused::Windows),
        // Another Windows on another disk.
        (r"E:\Windows\System32", Refused::Windows),
        (r"E:\Users\someone\Desktop", Refused::OtherAccount),
        (r"C:\Program Files", Refused::Programs),
        (r"C:\Program Files (x86)\App\logs", Refused::Programs),
        (r"C:\ProgramData\App", Refused::Programs),
        (r"C:\Users", Refused::Profile),
        (r"C:\Users\Someone", Refused::Profile),
        (r"C:\Users\someone\AppData", Refused::Programs),
        (r"C:\Users\someone\AppData\Local\Temp", Refused::Programs),
        (r"C:\Users\someone\NTUSER.DAT", Refused::Windows),
        (r"C:\Users\someone\.ssh\old", Refused::Programs),
        (r"C:\Users\someone\Desktop", Refused::Personal),
        (r"C:\Users\someone\downloads", Refused::Personal),
        (r"C:\Users\someone\OneDrive - Work", Refused::Personal),
        // Where OneDrive keeps the main folders it backs up.
        (r"C:\Users\someone\OneDrive\Desktop", Refused::Personal),
        (
            r"C:\Users\someone\onedrive - work\documents",
            Refused::Personal,
        ),
        (r"D:\OneDrive\Pictures", Refused::Personal),
        (r"D:\Dropbox", Refused::Personal),
        // Set to another place by the person.
        (r"D:\My papers", Refused::Personal),
        (r"C:\Users\Public\Documents\x", Refused::OtherAccount),
        (r"C:\Users\someone else\x", Refused::OtherAccount),
        // Mister Cleaner's own, and what holds them.
        (r"D:\Tools\Cleaner data\undo", Refused::Own),
        (r"D:\Tools", Refused::Own),
    ] {
        assert_eq!(places.judge(path), Err(why), "{path}");
    }
    for path in [
        r"C:\Users\someone\Downloads\old",
        r"C:\Users\someone\OneDrive - Work\exports",
        r"C:\Users\someone\OneDrive\Desktop\old",
        r"C:\Users\someone\onedrive-client\build",
        r"D:\My papers\drafts",
        r"C:\Users\someone\builds",
        r"D:\Tools\Other",
        r"C:\Windowsill",
        r"C:\temp\out",
    ] {
        assert_eq!(places.judge(path), Ok(()), "{path}");
    }
}

/// Without knowing where Windows and the profile are, no place is known to be safe.
#[test]
fn unknown_places_refuse_everything() {
    for name in ["WinDir", "UserProfile", "ProgramFiles"] {
        let mut env = env();
        env.set(name, []);
        let known = Folders::default();
        let places = Places::new(&env, Some(&known), [], &Made::default());
        assert_eq!(places.judge(r"D:\old"), Err(Refused::Unsure), "{name}");
    }
    // Windows didn't say where Documents and the others are.
    let places = Places::new(&env(), None, [], &Made::default());
    assert_eq!(places.judge(r"D:\old"), Err(Refused::Unsure));
}

/// The account's folders outside its profile, which its variables don't name.
#[test]
fn a_main_folder_is_refused_wherever_windows_says_it_is() {
    let folders = Folders {
        personal: vec![r"E:\Data\Papers".to_owned(), r"\\server\music".to_owned()],
        data: vec![r"E:\Roaming".to_owned()],
    };
    let places = Places::new(&env(), Some(&folders), [], &Made::default());
    for (path, wanted) in [
        (r"E:\Data\Papers", Err(Refused::Personal)),
        (r"E:\Data", Err(Refused::Personal)),
        (r"E:\Roaming\App\cache", Err(Refused::Programs)),
        (r"E:\Data\Papers\old", Ok(())),
        (r"E:\Data\Other", Ok(())),
    ] {
        assert_eq!(places.judge(path), wanted, "{path}");
    }
}

/// `C:\Users\someone\Documents` is a junction to another drive: the place it leads to is refused too.
/// One that can't be followed could lead anywhere.
#[test]
fn a_main_folder_behind_a_link_is_refused_where_it_really_is() {
    let documents = r"C:\Users\someone\Documents";
    let mut disk = Made::default().with(documents, At::Link);
    let known = Folders::default();
    let real = disk
        .real
        .insert(documents.to_lowercase(), r"D:\Archive\Papers".to_owned());
    assert_eq!(real, None);
    disk.real
        .insert(r"c:\users\someone".to_owned(), r"D:\Home\me".to_owned());
    let places = Places::new(&env(), Some(&known), [], &disk);
    for (path, wanted) in [
        (r"D:\Archive\Papers", Err(Refused::Personal)),
        (r"D:\Archive", Err(Refused::Personal)),
        (r"D:\Archive\Papers\old", Ok(())),
        // The profile's own rules hold where it really is.
        (r"D:\Home", Err(Refused::Profile)),
        (r"D:\Home\me\.ssh", Err(Refused::Programs)),
        (r"D:\Home\you", Err(Refused::OtherAccount)),
        (r"D:\Home\me\builds", Ok(())),
    ] {
        assert_eq!(places.judge(path), wanted, "{path}");
    }

    struct Closed(Made);
    impl Look for Closed {
        fn at(&self, path: &str) -> At {
            self.0.at(path)
        }
        fn real(&self, path: &str) -> Option<String> {
            let closed = path.eq_ignore_ascii_case(r"C:\Users\someone\Documents");
            self.0.real(path).filter(|_| !closed)
        }
        fn programs(&self, folder: &str, deep: bool) -> Programs {
            self.0.programs(folder, deep)
        }
        fn drive(&self, path: &str) -> Option<u32> {
            self.0.drive(path)
        }
    }
    let places = Places::new(&env(), Some(&known), [], &Closed(disk));
    assert_eq!(places.judge(r"D:\old"), Err(Refused::Unsure));
}

/// The same letter tomorrow can be another stick.
#[test]
fn an_entry_holds_on_the_drive_it_was_added_on_only() {
    let mut disk = Made::default().with(r"E:\old", At::Folder);
    let typed = Inclusion::folder(r"e:\old", "", true, false).unwrap();
    assert_eq!(
        typed.judge(&places(), &disk),
        Err(Refused::OtherDrive),
        "from a file that doesn't say which drive"
    );
    let entry = typed.found(&places(), &disk).unwrap();
    assert_eq!(entry.drive, Some(1));
    assert_eq!(entry.judge(&places(), &disk), Ok(()));
    let back = Inclusion::read(&entry.write()).unwrap();
    assert_eq!(back, entry);
    disk.drives.insert('E', 2);
    assert_eq!(back.judge(&places(), &disk), Err(Refused::OtherDrive));
    let mut strange = entry.write();
    strange["drive"] = json!("1");
    assert_eq!(Inclusion::read(&strange), None);
}

#[test]
fn links_missing_places_and_programs_are_refused() {
    let places = places();
    let mut disk = Made::default()
        .with(r"D:\old\logs", At::Folder)
        .with(r"D:\old\a.log", At::File)
        .with(r"D:\loose.txt", At::File)
        .with(r"D:\link", At::Link)
        .with(r"D:\link\in", At::Folder)
        .with(r"D:\closed", At::Unreadable)
        .with(r"D:\game", At::Folder)
        .with(r"D:\tools\old", At::Folder)
        .with(r"S:\deep", At::Folder)
        .with(r"D:\PROGRA~1", At::Folder)
        .with(r"D:\OLDLOG~1", At::Folder);
    // Adding what is in it made it a folder.
    disk.at.insert(r"d:\link".to_owned(), At::Link);
    disk.programs.push(r"D:\game".to_owned());
    disk.programs.push(r"D:\tools\old\app".to_owned());
    // `subst S: D:\old`, and a short name for a folder that is refused.
    disk.real
        .insert(r"s:\deep".to_owned(), r"D:\old\deep".to_owned());
    disk.real
        .insert(r"d:\progra~1".to_owned(), r"D:\Program Files".to_owned());
    disk.real
        .insert(r"d:\oldlog~1".to_owned(), r"D:\old logs".to_owned());
    for (path, is, wanted) in [
        (r"D:\old\logs", true, Ok(())),
        (r"D:\OLD\Logs", true, Ok(())),
        (r"D:\old\a.log", false, Ok(())),
        (r"D:\OLDLOG~1", true, Ok(())),
        (r"D:\loose.txt", false, Err(Refused::InRoot)),
        (r"D:\old\a.log", true, Err(Refused::OtherKind)),
        (r"D:\old\logs", false, Err(Refused::OtherKind)),
        (r"D:\link", true, Err(Refused::Link)),
        (r"D:\link\in", true, Err(Refused::Link)),
        (r"D:\old\gone", true, Err(Refused::Missing)),
        (r"D:\closed", true, Err(Refused::Unreadable)),
        (r"D:\game", true, Err(Refused::HoldsProgram)),
        (r"S:\deep", true, Err(Refused::Elsewhere)),
        (r"D:\PROGRA~1", true, Err(Refused::Windows)),
    ] {
        let is = if is { Is::Tree } else { Is::File };
        assert_eq!(places.look(path, is, &disk), wanted, "{path}");
    }
    // A program further down counts when what is there goes too.
    let below = r"D:\tools\old";
    assert_eq!(places.look(below, Is::Folder, &disk), Ok(()));
    assert_eq!(
        places.look(below, Is::Tree, &disk),
        Err(Refused::HoldsProgram)
    );
}

/// A drive of another computer: Windows' own answer isn't a place on a drive.
#[test]
fn a_place_without_a_real_path_here_is_refused() {
    struct Network;
    impl Look for Network {
        fn at(&self, _: &str) -> At {
            At::Folder
        }
        fn real(&self, _: &str) -> Option<String> {
            None
        }
        fn programs(&self, _: &str, _: bool) -> Programs {
            Programs::None
        }
        fn drive(&self, _: &str) -> Option<u32> {
            None
        }
    }
    assert_eq!(
        places().look(r"M:\share", Is::Tree, &Network),
        Err(Refused::Elsewhere)
    );
}

// ---- the lists in the settings ----

fn through<T: Kept + Clone + std::fmt::Debug>(entry: &T) {
    assert_eq!(T::read(&entry.write()).as_ref(), Some(entry));
}

#[test]
fn every_entry_comes_back_from_the_settings() {
    for e in [
        Exclusion::file(r"C:\a\b.txt").unwrap(),
        Exclusion::folder(r"D:\").unwrap(),
        Exclusion::kinds("", "*.pst;*.ost").unwrap(),
        Exclusion::kinds(r"D:\work", "*.tmp").unwrap(),
        Exclusion::key(r"Computer\HKEY_CURRENT_USER\Software\App\", "").unwrap(),
        Exclusion::key(r"hklm\Software\App", "Last").unwrap(),
    ] {
        through(&e);
    }
    through(&Inclusion::file(r"D:\old\a.log").unwrap());
    through(&Inclusion::folder(r"D:\old", "", true, true).unwrap());
    through(&Inclusion::folder(r"D:\old", "*.log", false, false).unwrap());
    through(&Site::new("https://www.Example.com:8080/page?x=1").unwrap());
}

#[test]
fn what_isnt_understood_stays_as_it_came() {
    let came = json!([
        { "type": "file", "path": r"C:\a\b.txt" },
        // A newer version's, and one that says more than is read.
        { "type": "drive", "letter": "D" },
        { "type": "folder", "path": r"C:\a", "older_than": 30 },
        { "type": "file", "path": r"\\server\x" },
        { "type": "kinds", "kinds": [] },
        7,
    ]);
    let mut list = List::<Exclusion>::read(&came);
    assert_eq!(list.known().count(), 1);
    assert!(list.has_unknown());
    assert_eq!(list.write(), came);
    // Another change keeps them too.
    assert_eq!(list.add(Exclusion::file(r"C:\c.txt").unwrap()), Ok(()));
    assert!(list.add(Exclusion::file(r"C:\c.txt").unwrap()).is_err());
    list.remove(&[0]);
    assert_eq!(list.write()[0]["type"], "drive");
    assert_eq!(list.write().as_array().unwrap().len(), 6);

    // Not a list at all, and one no person wrote.
    assert!(List::<Site>::read(&json!("example.com")).has_unknown());
    let long = Value::Array(vec![json!("a.example"); MOST_ENTRIES + 1]);
    // Another list's change leaves them as they came, and nothing goes beside them.
    for came in [json!("example.com"), long] {
        let mut list = List::<Site>::read(&came);
        assert!(list.0.len() == 1 && list.has_unknown());
        assert!(list.add(Site::new("b.example").unwrap()).is_err());
        assert_eq!(list.write(), came);
        list.remove(&[0]);
        assert_eq!(list.add(Site::new("b.example").unwrap()), Ok(()));
        assert_eq!(list.write(), json!(["b.example"]));
    }
    assert_eq!(List::<Site>::read(&Value::Null), List::default());
}

/// Something that isn't understood never makes a clean do more.
#[test]
fn an_unknown_exclusion_refuses_and_an_unknown_site_keeps_all() {
    let strange = json!([{ "type": "drive" }]);
    let lists = Lists {
        exclude: List::read(&strange),
        ..Lists::default()
    };
    let why = lists
        .ready(&env(), &places(), &Made::default())
        .unwrap_err();
    assert_eq!(why.0, UNREAD_EXCLUSION);
    // Nor do lists that may miss something.
    let unsure = Lists {
        unsure: true,
        ..Lists::default()
    };
    let why = unsure.ready(&env(), &places(), &Made::default());
    assert_eq!(why.unwrap_err().0, UNSURE);

    let keep = Keep::new(&List::read(&json!([7])));
    assert!(!keep.is_empty() && keep.keeps("any.example"));

    let lists = Lists {
        include: List::read(&strange),
        ..Lists::default()
    };
    let ready = lists.ready(&env(), &places(), &Made::default()).unwrap();
    assert!(ready.include.is_empty() && ready.refused.is_empty());
}

// ---- exclusions ----

#[test]
fn only_whole_keys_of_the_account_and_the_pc_are_taken() {
    assert_eq!(Exclusion::key("HKCU", ""), Err(Wrong::NotAKey));
    assert_eq!(Exclusion::key(r"Software\App", ""), Err(Wrong::NotAKey));
    assert_eq!(Exclusion::key(r"HKCU\Soft*", ""), Err(Wrong::NotAKey));
    assert_eq!(Exclusion::key("  ", ""), Err(Wrong::Empty));
    assert_eq!(
        Exclusion::key(r"HKEY_USERS\S-1-5-18\Software", ""),
        Err(Wrong::OtherHive)
    );
    assert_eq!(Exclusion::file(r"C:\"), Err(Wrong::NotFull));
}

/// Windows shows a key under several names; an exclusion holds under each.
#[test]
fn a_key_is_kept_under_every_name_it_has() {
    let names = |key: &str| {
        let e = [Exclusion::key(key, "").unwrap()];
        let mut all: Vec<String> = exclude::keys(e.iter())
            .iter()
            .map(RegKey::to_string)
            .collect();
        all.sort();
        all
    };
    let app = names(r"HKCU\Software\App");
    assert_eq!(
        app,
        [r"HKCU\Software\App", r"HKCU\Software\Wow6432Node\App"]
    );
    assert_eq!(names(r"HKCU\Software\Wow6432Node\App").len(), 2);
    let class = names(r"HKCR\.xyz");
    for wanted in [
        r"HKCR\.xyz",
        r"HKCU\Software\Classes\.xyz",
        r"HKLM\Software\Classes\.xyz",
        r"HKLM\Software\Wow6432Node\Classes\.xyz",
        r"HKCR\Wow6432Node\.xyz",
    ] {
        assert!(class.iter().any(|k| k == wanted), "{wanted} in {class:?}");
    }
    assert!(names(r"HKLM\Software\Classes\.xyz").contains(&r"HKCR\.xyz".to_owned()));
    // What holds the classes keeps all of them.
    let e = [Exclusion::key(r"HKLM\SOFTWARE", "").unwrap()];
    let all = exclude::keys(e.iter());
    assert!(
        all.iter()
            .any(|k| k.hive == Hive::ClassesRoot && k.path.is_empty())
    );
}

/// A person's path means itself, whatever a definition would read in it.
#[test]
fn a_path_never_goes_into_a_definitions_text() {
    let lists = Lists {
        exclude: List(vec![Entry::Known(
            Exclusion::folder(r"D:\100%\[a]").unwrap(),
        )]),
        ..Lists::default()
    };
    let ready = lists.ready(&env(), &places(), &Made::default()).unwrap();
    for e in &ready.person.excludes {
        let (Exclude::Tree { folder, .. } | Exclude::Files { folder, .. }) = e else {
            panic!("{e:?}");
        };
        assert!(folder.starts_with("%MclOwn"), "{folder}");
    }
    assert_eq!(
        ready.env.get("MclOwn1"),
        Some(&[r"D:\100%\[a]".to_owned()][..])
    );
}

// ---- through Analyze, on a temporary folder ----

struct OneName;

impl HardLinks for OneName {
    fn of(&self, _: &Path) -> Links {
        Links::One
    }
}

fn own() -> OwnFolders {
    let elsewhere = std::env::temp_dir().join("Mister Cleaner tests, not made");
    OwnFolders::new(&elsewhere, None, [], Arc::new(OneName)).unwrap()
}

/// The disk, of which only the test's own folder is looked at.
struct Within(PathBuf);

impl Within {
    fn has(&self, path: &str) -> bool {
        Path::new(path).starts_with(&self.0) || self.0.starts_with(path)
    }
}

impl Look for Within {
    fn at(&self, path: &str) -> At {
        match self.has(path) {
            true => Disk(|_| Some(1)).at(path),
            false => At::Nothing,
        }
    }
    fn real(&self, path: &str) -> Option<String> {
        self.has(path)
            .then(|| Disk(|_| Some(1)).real(path))
            .flatten()
    }
    fn programs(&self, folder: &str, deep: bool) -> Programs {
        Disk(|_| Some(1)).programs(folder, deep)
    }
    fn drive(&self, _: &str) -> Option<u32> {
        Some(1)
    }
}

struct Folder {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl Folder {
    fn new() -> Folder {
        let dir = tempfile::tempdir().unwrap();
        let root = real_path(dir.path()).unwrap();
        Folder { _dir: dir, root }
    }
    fn file(&self, rel: &str, bytes: &[u8]) -> PathBuf {
        let p = self.root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, bytes).unwrap();
        p
    }
    fn at(&self, rel: &str) -> String {
        self.root.join(rel).display().to_string()
    }
    /// What the lists' own item would delete, relative to the folder.
    fn listed(&self, lists: &Lists) -> Vec<String> {
        // The folder stands for the person's profile: what is in it may be chosen.
        let home = env()
            .with("UserProfile", self.root.display().to_string())
            .with("LocalAppData", self.at(r"AppData\Local"))
            .with("AppData", self.at(r"AppData\Roaming"));
        let look = Within(self.root.clone());
        let places = Places::new(&home, Some(&Folders::default()), [], &look);
        let ready = lists.ready(&home, &places, &look).unwrap();
        assert!(ready.refused.is_empty(), "{:?}", ready.refused);
        let items: Vec<&Item> = ready.include.iter().collect();
        let options = Options {
            person: ready.person,
            ..Options::default()
        };
        let got = mcl_cleaners::analyze(&items, &ready.env, &NoRegistry, &own(), &options);
        let mut all: Vec<String> = got
            .unwrap()
            .items
            .iter()
            .flat_map(|r| &r.targets)
            .filter_map(|t| match t {
                Target::File { path, .. } | Target::Folder { path } => {
                    let rel = path.strip_prefix(&self.root).unwrap();
                    Some(rel.display().to_string())
                }
                _ => None,
            })
            .collect();
        all.sort();
        all
    }
}

fn include(entries: Vec<Inclusion>, excludes: Vec<Exclusion>) -> Lists {
    let on = |entry: Inclusion| Inclusion {
        drive: Some(1),
        ..entry
    };
    Lists {
        include: List(entries.into_iter().map(on).map(Entry::Known).collect()),
        exclude: List(excludes.into_iter().map(Entry::Known).collect()),
        ..Lists::default()
    }
}

#[test]
fn an_included_folder_gives_what_was_asked_and_no_more() {
    let f = Folder::new();
    for rel in [
        r"100% [a]\one.log",
        r"100% [a]\two.txt",
        r"100% [a]\sub\three.log",
        "beside.log",
    ] {
        f.file(rel, b"x");
    }
    let dir = f.at("100% [a]");
    let folder =
        |kinds: &str, sub, itself| vec![Inclusion::folder(&dir, kinds, sub, itself).unwrap()];
    let at =
        |names: &[&str]| -> Vec<String> { names.iter().map(|n| format!("100% [a]{n}")).collect() };
    let listed = |entries, excludes| f.listed(&include(entries, excludes));
    assert_eq!(
        listed(folder("", true, true), vec![]),
        at(&["", r"\one.log", r"\sub", r"\sub\three.log", r"\two.txt"])
    );
    assert_eq!(
        listed(folder("", true, false), vec![]),
        at(&[r"\one.log", r"\sub", r"\sub\three.log", r"\two.txt"])
    );
    // Not its folders: they stay, and so does the folder, whatever was asked for it.
    assert_eq!(
        listed(folder("", false, true), vec![]),
        at(&[r"\one.log", r"\two.txt"])
    );
    assert_eq!(
        listed(folder("*.LOG", true, true), vec![]),
        at(&[r"\one.log", r"\sub\three.log"])
    );
    assert_eq!(
        listed(vec![Inclusion::file(&f.at("beside.log")).unwrap()], vec![]),
        ["beside.log"]
    );
    // An exclusion counts more than an inclusion.
    let sub = f.at(r"100% [a]\sub");
    assert_eq!(
        listed(
            folder("", true, true),
            vec![Exclusion::folder(&sub).unwrap()]
        ),
        at(&[r"\one.log", r"\two.txt"])
    );
    assert_eq!(
        listed(
            folder("", true, false),
            vec![Exclusion::kinds("", "*.log").unwrap()]
        ),
        at(&[r"\two.txt"])
    );
    assert_eq!(
        listed(
            folder("", false, false),
            vec![Exclusion::file(&f.at(r"100% [a]\one.log")).unwrap()]
        ),
        at(&[r"\two.txt"])
    );
}

/// Refused when added, and refused when the settings say it all the same.
#[test]
fn a_refused_place_in_the_settings_cleans_nothing() {
    let lists = Lists {
        include: List::read(&json!([
            { "type": "folder", "path": r"C:\Windows", "kinds": [], "subfolders": true, "itself": true },
            { "type": "folder", "path": r"C:\", "kinds": [], "subfolders": true, "itself": false },
        ])),
        ..Lists::default()
    };
    let ready = lists.ready(&env(), &places(), &Made::default()).unwrap();
    assert!(ready.include.is_empty());
    let why: Vec<Refused> = ready.refused.iter().map(|(_, why)| *why).collect();
    assert_eq!(why, [Refused::Windows, Refused::Drive]);
}

// ---- cookies ----

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

/// A copy of the made-up database `name` as `rel`, with its log when it has one.
fn copy(f: &Folder, name: &str, rel: &str) -> PathBuf {
    let to = f.file(rel, &fs::read(data(name)).unwrap());
    if let Ok(log) = fs::read(data(&format!("{name}-wal"))) {
        f.file(&format!("{rel}-wal"), &log);
    }
    to
}

#[test]
fn both_kinds_of_browser_databases_are_read_whole() {
    let f = Folder::new();
    let chromium = hosts(&copy(&f, "chromium.sqlite", r"a\Cookies")).unwrap();
    assert_eq!(chromium.len(), 119);
    let wanted: Vec<String> = (0..120)
        .filter(|n| *n != 7)
        .map(|n| format!("site{n:03}.example"))
        .collect();
    let mut sorted = chromium;
    sorted.sort();
    assert_eq!(sorted, wanted);
    // The log's changes count.
    let mut firefox = hosts(&copy(&f, "firefox.sqlite", r"b\cookies.sqlite")).unwrap();
    firefox.sort();
    assert_eq!(firefox, [".old.example", "new.example"]);
    assert_eq!(
        hosts(&copy(&f, "wide.sqlite", r"c\Extension Cookies")).unwrap(),
        ["bücher.example"]
    );
}

/// Cut short at any place, a database is refused or read whole, never in part, and never crashes.
#[test]
fn a_damaged_database_is_never_read_in_part() {
    let db = fs::read(data("chromium.sqlite")).unwrap();
    let all = sqlite::column(&db, &[], "cookies", "host_key").unwrap();
    for end in (0..db.len()).step_by(511) {
        if let Ok(got) = sqlite::column(&db[..end], &[], "cookies", "host_key") {
            assert_eq!(got, all, "cut at {end}");
        }
    }
    for at in (0..db.len()).step_by(97) {
        let mut hurt = db.clone();
        hurt[at] ^= 0xff;
        let _ = sqlite::column(&hurt, &[], "cookies", "host_key");
    }
    // A log that is cut: only its finished changes count, and the database's own rows stay.
    let db = fs::read(data("firefox.sqlite")).unwrap();
    let wal = fs::read(data("firefox.sqlite-wal")).unwrap();
    let got = sqlite::column(&db, &wal[..32], "moz_cookies", "host").unwrap();
    assert!(got.contains(&"gone.example".to_owned()));
    assert!(sqlite::column(&db, &wal[..20], "moz_cookies", "host").is_err());
}

fn keep(sites: &[&str]) -> List<Site> {
    List(
        sites
            .iter()
            .map(|s| Entry::Known(Site::new(s).unwrap()))
            .collect(),
    )
}

#[test]
fn a_kept_site_keeps_what_the_browser_sends_it() {
    let k = Keep::new(&keep(&["mail.example.com"]));
    for (host, stays) in [
        ("mail.example.com", true),
        (".mail.example.com", true),
        ("MAIL.Example.com", true),
        ("a.mail.example.com", true),
        // Sent to the sites below it too.
        (".example.com", true),
        ("example.com", false),
        ("other.example.com", false),
        (".other.example.com", false),
        ("notmail.example.com", false),
        ("mail.example.com.evil.example", false),
    ] {
        assert_eq!(k.keeps(host), stays, "{host}");
    }
    assert!(!Keep::new(&List::default()).keeps("example.com"));
    for bad in ["", "https://", "two words", "a..b", "<x>"] {
        assert!(Site::new(bad).is_err(), "{bad}");
    }
    // Written another way than browsers write it, it is the same site.
    for (typed, host) in [
        ("example.com.", "example.com"),
        ("www.example.com./start", "www.example.com"),
        ("bücher.example", "xn--bcher-kva.example"),
        ("https://BÜCHER.example/", ".xn--bcher-kva.example"),
        ("xn--bcher-kva.example", "bücher.example"),
        ("example.com", ".example.com."),
    ] {
        assert!(Keep::new(&keep(&[typed])).keeps(host), "{typed} {host}");
    }
    let site = Site::new("Bücher.example.").unwrap();
    assert_eq!(site.name(), "xn--bcher-kva.example");
    assert_eq!(site.shown(), "bücher.example");
    through(&site);
    assert_eq!(Site::new("*.Example.com").unwrap().name(), "example.com");
}

#[test]
fn a_file_with_a_kept_cookie_stays_with_the_files_beside_it() {
    let f = Folder::new();
    let db = copy(&f, "firefox.sqlite", r"p\cookies.sqlite");
    let wal = f.root.join(r"p\cookies.sqlite-wal");
    let jar = Jar::new(&keep(&["new.example"]));
    assert!(jar.asks_about(&db) && jar.asks_about(&wal));
    assert!(jar.keeps(&db) && jar.keeps(&wal));
    let other = Jar::new(&keep(&["other.example"]));
    assert!(!other.keeps(&db) && !other.keeps(&wal));

    // Not readable for what it is: kept.
    assert!(other.keeps(&f.file(r"q\Cookies", b"not a database")));
    assert!(other.keeps(&f.root.join(r"q\gone\Cookies")));
    // A change that was cut off.
    let cut = copy(&f, "chromium.sqlite", r"r\Cookies");
    assert!(!other.keeps(&cut));
    f.file(r"r\Cookies-journal", b"\xd9\xd5\x05\xf9");
    assert_eq!(hosts(&cut), Err(NotRead::NotUnderstood));
    assert!(other.keeps(&cut));

    let lines = "# a remark\n.old.example\tTRUE\t/\tFALSE\t0\tid\tv\n\
                 #HttpOnly_new.example\tFALSE\t/\tFALSE\t0\tid\tv\n";
    let lines = f.file("cookies.txt", lines.as_bytes());
    assert!(jar.keeps(&lines) && !other.keeps(&lines));
    let ie = "id\nv\nnew.example/\n1536\n1\n2\n3\n4\n*\n";
    let ie = f.file(r"INetCookies\Low\ABCD.txt", ie.as_bytes());
    assert!(jar.asks_about(&ie) && jar.keeps(&ie) && !other.keeps(&ie));
    assert!(other.keeps(&f.file(r"INetCookies\X.txt", b"id\nv\n")));
    for not in [
        r"p\places.sqlite",
        r"p\cookie recipes.txt",
        r"INetCookies\container.dat",
    ] {
        assert!(!jar.asks_about(&f.root.join(not)), "{not}");
    }
}

/// The page's list comes from the files the definitions name, each browser's under its name.
#[test]
fn the_sites_come_from_the_browsers_own_files() {
    let f = Folder::new();
    copy(
        &f,
        "chromium.sqlite",
        r"Local\Microsoft\Edge\User Data\Default\Network\Cookies",
    );
    let env = Env::new().with("LocalAppData", f.at("Local"));
    let defs = &mcl_cleaners::definitions().items;
    let all = files(defs, &env, &NoRegistry, &own()).unwrap();
    assert_eq!(all.len(), 1, "{all:?}");
    let steps = RefCell::new(0);
    let got = found(&all, &|| {
        *steps.borrow_mut() += 1;
        true
    });
    assert_eq!((got.sites.len(), got.not_read.len()), (119, 0));
    assert_eq!(got.sites[0].site.name(), "site000.example");
    assert_eq!(got.sites[0].browsers, ["Microsoft Edge"]);
    assert_eq!(*steps.borrow(), 1);
    assert_eq!(found(&all, &|| false), cookies::Found::default());
}

// ---- when ----

const NOW: When = When {
    year: 2026,
    month: 12,
    day: 24,
    hour: 9,
    minute: 30,
};

fn plan(often: Often) -> Plan {
    Plan {
        often,
        ..Plan::default()
    }
}

#[test]
fn the_next_times_follow_the_calendar() {
    let next = |p: Plan, now| -> Vec<String> { p.next(now, 3).iter().map(|w| w.says()).collect() };
    assert!(next(plan(Often::Never), NOW).is_empty());
    assert_eq!(
        next(plan(Often::Daily), NOW)[0],
        "Thursday, 24 December 2026, 12:00"
    );
    // The minute that is now is over.
    let noon = When {
        hour: 12,
        minute: 0,
        ..NOW
    };
    assert_eq!(
        next(plan(Often::Daily), noon)[0],
        "Friday, 25 December 2026, 12:00"
    );
    assert_eq!(
        next(plan(Often::Weekly(0)), NOW),
        [
            "Monday, 28 December 2026, 12:00",
            "Monday, 4 January 2027, 12:00",
            "Monday, 11 January 2027, 12:00"
        ]
    );
    assert_eq!(
        next(plan(Often::Monthly(1)), NOW)[2],
        "Monday, 1 March 2027, 12:00"
    );
    let leap = When {
        year: 2028,
        month: 1,
        day: 31,
        hour: 13,
        minute: 0,
    };
    assert_eq!(
        next(plan(Often::LastOfMonth), leap),
        [
            "Tuesday, 29 February 2028, 12:00",
            "Friday, 31 March 2028, 12:00",
            "Sunday, 30 April 2028, 12:00"
        ]
    );
}

#[test]
fn a_plan_that_isnt_understood_is_never() {
    for often in [
        Often::Never,
        Often::Daily,
        Often::Weekly(6),
        Often::Monthly(28),
        Often::LastOfMonth,
    ] {
        let p = Plan {
            hour: 23,
            minute: 59,
            on_battery: true,
            catch_up: false,
            ..plan(often)
        };
        assert_eq!(Plan::read(&p.write()), p);
        assert!(!Plan::is_unknown(&p.write()));
    }
    let good = plan(Often::Weekly(2)).write();
    for (key, bad) in [
        ("often", json!("hour")),
        ("day", json!(7)),
        ("hour", json!(24)),
        ("minute", json!(-1)),
        ("catch_up", json!("yes")),
        ("before", json!("a battery is low")),
    ] {
        let mut value = good.clone();
        value[key] = bad;
        assert_eq!(Plan::read(&value), Plan::default(), "{key}");
        assert!(Plan::is_unknown(&value), "{key}");
    }
    let day_zero = json!({ "often": "month", "day": 0, "hour": 1, "minute": 1,
        "on_battery": false, "catch_up": false });
    assert_eq!(Plan::read(&day_zero), Plan::default());
    assert!(!Plan::is_unknown(&Value::Null));
}

#[test]
fn the_task_has_no_more_rights_than_the_person_and_names_the_program_whole() {
    let exe = r#"C:\Tools & "more"\<x>\Mister Cleaner.exe"#;
    assert_eq!(plan(Often::Never).task(exe, NOW), None);
    let task = plan(Often::LastOfMonth).task(exe, NOW).unwrap();
    for part in [
        "<Command>C:\\Tools &amp; &quot;more&quot;\\&lt;x&gt;\\Mister Cleaner.exe</Command>",
        "<Arguments>--scheduled-clean</Arguments>",
        "<RunLevel>LeastPrivilege</RunLevel>",
        "<LogonType>InteractiveToken</LogonType>",
        "<StartBoundary>2026-12-31T12:00:00</StartBoundary>",
        "<Day>Last</Day>",
        "<DisallowStartIfOnBatteries>true</DisallowStartIfOnBatteries>",
        "<StartWhenAvailable>true</StartWhenAvailable>",
        "version=\"1.2\"",
    ] {
        assert!(task.contains(part), "{part} in {task}");
    }
    let weekly = plan(Often::Weekly(4)).task(exe, NOW).unwrap();
    assert!(weekly.contains("<Friday />"));
    let daily = Plan {
        on_battery: true,
        catch_up: false,
        ..plan(Often::Daily)
    };
    let daily = daily.task(exe, NOW).unwrap();
    assert!(daily.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
    assert!(daily.contains("<StartWhenAvailable>false</StartWhenAvailable>"));
}
