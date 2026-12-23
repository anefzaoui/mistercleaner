use super::*;

/// The administrators' folder in a made-up `%ProgramData%`, and an earlier one.
const HOMES: [&str; 2] = [
    "Mister Cleaner-0123456789abcdef",
    "Mister Cleaner-fedcba9876543210",
];

/// What a made-up computer under `root` says: an installed copy, or a `portable` one, whose Local
/// AppData was moved out of the profile.
fn told(root: &Path, portable: bool) -> Told {
    let program = root.join(if portable { "Stick" } else { "Program" });
    let profile = root.join("Profile");
    let roaming = profile.join(r"AppData\Roaming").join(mcl_ipc::FOLDER);
    let mut person = vec![roaming.clone(), local_in(&profile).join(mcl_ipc::FOLDER)];
    if portable {
        person.insert(0, program.join("data"));
    }
    let program_data = root.join("ProgramData");
    Told {
        program: Ok(program),
        data: Some(person[0].clone()),
        person,
        beside: vec![root.join(r"Temp").join(mcl_ipc::FOLDER)],
        log: Some(root.join(r"Temp\MisterCleaner-0011223344556677")),
        profile: Ok(profile),
        local: Ok(root.join("Moved")),
        homes: Ok(HOMES.map(|h| program_data.join(h)).to_vec()),
        program_data: Ok(program_data),
    }
}

/// Every place of [`told`]'s computer, written out by hand.
fn wanted(root: &Path, portable: bool) -> Vec<PathBuf> {
    let mut all = vec![
        r"Profile\AppData\Roaming\MisterCleaner",
        r"Profile\AppData\Local\MisterCleaner",
        r"Profile\AppData\Local\Mister Cleaner Changes",
        r"Moved\MisterCleaner",
        r"Moved\Mister Cleaner Changes",
        r"Temp\MisterCleaner",
        r"Temp\MisterCleaner-0011223344556677",
        r"ProgramData\Mister Cleaner-0123456789abcdef",
        r"ProgramData\Mister Cleaner-fedcba9876543210",
    ];
    all.extend(match portable {
        true => &["Stick", r"Stick\data"][..],
        false => &["Program"][..],
    });
    all.into_iter().map(|p| root.join(p)).collect()
}

/// A made-up computer's places under `root`, each made with a file in it (`own.log`), for the
/// tests of what cleans; and those files.
#[cfg(windows)]
pub(crate) fn made_up(root: &Path, portable: bool) -> (OwnPlaces, Vec<PathBuf>) {
    let files = wanted(root, portable)
        .iter()
        .map(|dir| {
            std::fs::create_dir_all(dir).unwrap();
            let file = dir.join("own.log");
            std::fs::write(&file, b"x").unwrap();
            file
        })
        .collect();
    (told(root, portable).places().unwrap(), files)
}

fn any_root() -> PathBuf {
    std::env::temp_dir().join("a made-up computer")
}

#[test]
fn every_place_is_listed_once() {
    let root = any_root();
    for portable in [false, true] {
        let places = told(&root, portable).places().unwrap();
        let (mut got, mut want) = (places.paths().to_vec(), wanted(&root, portable));
        got.sort();
        want.sort();
        assert_eq!(got, want, "portable: {portable}");
        assert_eq!(places.program_data_closed(), None);
        for dir in places.holding() {
            let own = |p: &PathBuf| dir.starts_with(p) && dir.ends_with("holding");
            assert!(places.paths().iter().any(own), "{}", dir.display());
        }
        #[cfg(windows)]
        assert_eq!(places.holding().len(), 4, "{:?}", places.holding());
        let own = places.own_folders().unwrap();
        assert_eq!(own.paths(), places.paths());
        assert_eq!(own.holding(), places.holding());
    }
}

/// A run with no data folder lists every place it could be, and goes on.
#[test]
fn a_run_without_a_data_folder_lists_every_place_it_could_be() {
    let root = any_root();
    let mut none = told(&root, true);
    none.data = None;
    assert_eq!(none.places(), told(&root, true).places());
}

#[test]
fn a_place_that_cant_be_told_is_an_error() {
    let root = any_root();
    let no = || "no answer".to_owned();
    type Spoil = fn(&mut Told, String);
    let cases: [(&str, Spoil); 5] = [
        ("the program's own folder", |t, e| t.program = Err(e)),
        ("profile folder", |t, e| t.profile = Err(e)),
        ("Local AppData", |t, e| t.local = Err(e)),
        ("the administrators' folder", |t, e| {
            t.homes = Err(e.clone());
            t.program_data = Err(e);
        }),
        ("not a full path", |t, _| {
            t.beside.push("MisterCleaner".into())
        }),
    ];
    for (what, spoil) in cases {
        let mut t = told(&root, false);
        spoil(&mut t, no());
        let e = t.places().expect_err(what);
        assert!(e.0.contains(what), "{what}: {e}");
    }
}

/// The administrators' folders are somewhere in `%ProgramData%`, under names that can't be read:
/// all of it is left alone, and the list says why.
#[test]
fn names_that_cant_be_read_close_the_whole_program_data() {
    let root = any_root();
    let mut t = told(&root, false);
    t.homes = Err("the names can't be read".into());
    let places = t.places().unwrap();
    assert!(places.paths().contains(&root.join("ProgramData")));
    assert_eq!(
        places.program_data_closed(),
        Some("the names can't be read")
    );
}

/// This computer's own places: what the app hands to Analyze and to the change engine.
#[cfg(windows)]
#[test]
fn this_computers_places_are_told() {
    let places = own_places().unwrap();
    let mut wanted = vec![
        std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .to_owned(),
        person_changes_dir().unwrap(),
        std::env::temp_dir().join(mcl_ipc::FOLDER),
    ];
    wanted.extend(mcl_ipc::data_dir());
    wanted.extend(mcl_ipc::person_places());
    let homes = crate::win32::admin_home::find().unwrap();
    wanted.extend(homes.all().cloned());
    for dir in wanted {
        assert!(places.paths().contains(&dir), "{}", dir.display());
    }
    assert!(person_changes_dir().unwrap().ends_with(PERSON_CHANGES));
}

/// The copy that runs keeps its folder without a marker too: the zip of the test version has none,
/// and someone may unpack it in Temp and clean from there.
#[cfg(windows)]
#[test]
fn the_running_copy_needs_no_marker() {
    let tmp = tempfile::tempdir().unwrap();
    let root = mcl_cleaners::real_path(tmp.path()).unwrap();
    let unpacked = root.join(r"Temp\unpacked");
    for name in COPIES.others {
        let at = unpacked.join(name);
        let file = if name.contains('.') {
            at
        } else {
            at.join("x.txt")
        };
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, b"x").unwrap();
    }
    std::fs::write(root.join(r"Temp\theirs.tmp"), b"x").unwrap();
    let ini = "[A *]\nLangSecRef=3021\nFileKey1=%AppData%\\Temp|*|RECURSE\n";
    let items = mcl_cleaners::winapp2::parse("t.ini", ini).items;
    let env = mcl_cleaners::Env::new().with("AppData", root.display().to_string());
    let listed = |program: PathBuf| {
        let mut t = told(&root, false);
        t.program = Ok(program);
        let own = t.places().unwrap().own_folders().unwrap();
        let nothing = mcl_cleaners::NoRegistry;
        let options = Default::default();
        let found = mcl_cleaners::analyze(&[&items[0]], &env, &nothing, &own, &options).unwrap();
        found.items[0].targets.len()
    };
    assert_eq!(listed(unpacked), 1);
    // The same files, when the program runs from elsewhere.
    assert_eq!(listed(root.join("Program")), 1 + COPIES.others.len());
}

/// Analyze over the whole made-up computer finds the other programs' files and nothing in any of
/// the places, by their own path, through a junction, a short name or a second name of a file, nor in a
/// second copy's data folder.
#[cfg(windows)]
#[test]
fn analyze_finds_nothing_in_any_of_them() {
    use crate::win32::tests::junction;
    for portable in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let root = mcl_cleaners::real_path(tmp.path()).unwrap();
        let (places, files) = made_up(&root, portable);
        let other = root.join("Other");
        std::fs::create_dir(&other).unwrap();
        std::fs::write(other.join("theirs.log"), b"x").unwrap();
        // A second, portable copy where nobody told of: its marker says so (#239).
        let second = root.join(r"Temp\unpacked\data\logs");
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(second.join("mcl.log"), b"x").unwrap();
        let marker = root.join(r"Temp\unpacked").join(mcl_ipc::PORTABLE_MARKER);
        std::fs::write(marker, b"").unwrap();
        for (i, file) in files.iter().enumerate() {
            junction(&root.join(format!("to{i}")), file.parent().unwrap());
            std::fs::hard_link(file, other.join(format!("second{i}.log"))).unwrap();
        }
        let short = root.join(r"Moved\MISTER~1");
        if !short.is_dir() {
            use std::io::Write;
            let note = "note: a short name: NOT CHECKED, this disk makes none";
            let _ = writeln!(std::io::stderr(), "{note}");
        }
        let mut ini = String::from("[A *]\nLangSecRef=3021\nFileKey1=%AppData%|*.log|RECURSE\n");
        let mut direct: Vec<PathBuf> = files.iter().map(|f| f.parent().unwrap().into()).collect();
        direct.extend((0..files.len()).map(|i| root.join(format!("to{i}"))));
        direct.push(short);
        for (i, dir) in direct.iter().enumerate() {
            let below = dir.strip_prefix(&root).unwrap().display();
            ini += &format!("FileKey{}=%AppData%\\{below}|*.log\n", i + 2);
        }
        let items = mcl_cleaners::winapp2::parse("t.ini", &ini).items;
        let env = mcl_cleaners::Env::new().with("AppData", root.display().to_string());
        let (own, options) = (places.own_folders().unwrap(), Default::default());
        let nothing = mcl_cleaners::NoRegistry;
        let found = mcl_cleaners::analyze(&[&items[0]], &env, &nothing, &own, &options).unwrap();
        assert_eq!(found.files(), 1, "{:?}", found.items[0].targets);
        assert!(found.items[0].skipped.protected >= files.len() as u64);
    }
}
