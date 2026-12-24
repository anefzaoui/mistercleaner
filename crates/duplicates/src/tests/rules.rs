//! What is left out: the person's folders, and Windows' and programs' own.

use super::*;

#[test]
fn a_folder_left_out_is_not_looked_into() {
    let disk = || {
        FakeDisk::new()
            .file(r"D:\Docs\a", "12345")
            .file(r"D:\Docs\Private\b", "12345")
            .file(r"D:\Docs\Private\Deep\c", "12345")
            .file(r"D:\Docs\Private 2\d", "12345")
            .link(r"D:\Way", r"D:\Docs\Private")
    };
    // By its path in any spelling, and through a link that leads to it.
    for exclude in [
        r"D:\Docs\Private",
        r"d:\docs\PRIVATE\",
        r"D:/Docs/Private",
        r"D:\Docs\Private. ",
        r"\\?\D:\Docs\Private",
        r"D:\Way",
    ] {
        let disk = disk();
        let mut s = by_content(&[r"D:\Docs"]);
        s.exclude = vec![exclude.into()];
        let found = find(&disk, &s);
        assert_eq!(
            paths(&found),
            [[r"D:\Docs\Private 2\d", r"D:\Docs\a"]],
            "{exclude}"
        );
        assert!(!disk.listed().contains(&r"D:\Docs\Private".into()));
    }
}

/// Also when the search is asked to start inside it.
#[test]
fn a_search_doesnt_start_inside_a_folder_left_out() {
    let disk = FakeDisk::new()
        .file(r"D:\Private\In\a", "12345")
        .file(r"D:\Private\In\b", "12345");
    let mut s = by_content(&[r"D:\Private\In"]);
    s.exclude = vec![r"D:\Private".into()];
    assert_eq!(find(&disk, &s).files, 0);
}

/// One that isn't there leaves nothing out; one that can't be opened stops the search.
#[test]
fn a_folder_left_out_has_to_be_told_apart() {
    let disk = FakeDisk::new()
        .file(r"D:\a", "12345")
        .file(r"D:\b", "12345")
        .folder(r"D:\Private")
        .closed(r"D:\Private", Fail::Unread);
    let mut s = by_content(&[r"D:\"]);
    s.exclude = vec![r"D:\Gone".into()];
    assert_eq!(find(&disk, &s).groups.len(), 1);
    s.exclude = vec![r"D:\Private".into()];
    let stopped = search(&disk, &s, &[], &mut |_| true);
    assert_eq!(stopped, Err(Stop::Excluded(r"D:\Private".into())));
    assert!(disk.opened().len() <= 4, "nothing more was opened");
}

#[test]
fn windows_and_programs_own_folders_are_never_searched() {
    let own = [
        r"C:\Windows\System32\a.dll",
        r"C:\Program Files\App\a.dll",
        r"C:\Program Files (x86)\App\a.dll",
        r"C:\ProgramData\App\a.dll",
        r"C:\Users\someone\AppData\Local\Browser\User Data\Default\a.dll",
        r"E:\Users\someone\AppData\Roaming\a.dll",
        r"C:\$Recycle.Bin\S-1-5-21\a.dll",
        r"C:\System Volume Information\a.dll",
        r"C:\Windows.old\Users\a.dll",
        r"D:\Program Files\App\a.dll",
        r"D:\Games\SteamApps\common\a.dll",
        r"D:\Code\.git\objects\a.dll",
    ];
    let mut disk = FakeDisk::new()
        .file(r"C:\Users\someone\Documents\a.dll", "12345")
        .file(r"D:\Windows pictures\a.dll", "12345");
    for path in own {
        disk = disk.file(path, "12345");
        assert!(is_programs(Path::new(path)), "{path}");
    }
    let found = find(&disk, &by_content(&[r"C:\", r"D:\"]));
    assert_eq!(
        paths(&found),
        [[
            r"C:\Users\someone\Documents\a.dll",
            r"D:\Windows pictures\a.dll"
        ]]
    );
    assert_eq!(found.left_out.own, own.len() as u64);
    // Nor when the search is asked to start in one, or below it.
    for path in own {
        let folder = Path::new(path).parent().unwrap().to_str().unwrap();
        let found = find(&disk, &by_content(&[folder]));
        assert_eq!((found.files, found.left_out.own), (0, 1), "{folder}");
        assert!(!opened(&disk, path), "{path}");
    }
}

/// The folders the app knows of: an install folder anywhere, by its text, its identity, and
/// through a link.
#[test]
fn a_programs_registered_folder_is_never_searched() {
    let disk = FakeDisk::new()
        .file(r"D:\Apps\Editor\a", "12345")
        .file(r"D:\Apps\Editor\b", "12345")
        .file(r"D:\Mine\c", "12345")
        .link(r"D:\Old way", r"D:\Apps\Editor");
    for own in [r"D:\Apps\Editor", r"d:\apps\editor\", r"D:\Old way"] {
        let found = search(&disk, &by_content(&[r"D:\"]), &[own.into()], &mut |_| true).unwrap();
        assert!(found.groups.is_empty(), "{own}");
        assert_eq!(found.left_out.own, 1);
        let inside = by_content(&[r"D:\Apps\Editor"]);
        let found = search(&disk, &inside, &[own.into()], &mut |_| true).unwrap();
        assert_eq!(found.files, 0, "{own}");
    }
}

#[test]
fn a_search_needs_something_to_match_and_a_folder() {
    let good = by_content(&[r"D:\"]);
    assert_eq!(good.problem(), None);
    let mut s = good.clone();
    s.by.content = false;
    assert_eq!(s.problem(), Some(Problem::NothingToMatch));
    let mut s = good.clone();
    s.include.clear();
    assert_eq!(s.problem(), Some(Problem::NoFolder));
    let mut s = good;
    (s.ignore.under, s.ignore.over) = (Some(10), Some(9));
    assert_eq!(s.problem(), Some(Problem::NoSizeLeft));
    let disk = FakeDisk::new();
    let stopped = search(&disk, &s, &[], &mut |_| true);
    assert_eq!(stopped, Err(Stop::Problem(Problem::NoSizeLeft)));
}

#[test]
fn a_path_is_a_full_one_on_a_drive() {
    for good in [r"C:\", r"C:\Docs", "d:/docs/more", r"C:\Docs\"] {
        assert!(is_plain(Path::new(good)), "{good}");
    }
    for bad in [
        "",
        "C:",
        "C:Docs",
        r"\Docs",
        "Docs",
        r"\\server\share",
        r"\\?\C:\Docs",
        r"C:\Docs\..\Windows",
        r"C:\Docs\.",
        r"C:\Docs\... ",
        r"C:\Docs:stream",
    ] {
        assert!(!is_plain(Path::new(bad)), "{bad}");
    }
}

/// What programs register as their folder may be wrong: it never hides the person's own files.
#[test]
fn an_install_folder_is_never_the_persons_own() {
    let personal = [
        PathBuf::from(r"C:\Users\someone"),
        PathBuf::from(r"E:\Mine\Documents"),
    ];
    let registered = [
        r"D:\Apps\Editor\",
        "\"D:\\Apps\\Player\"",
        r"C:\Users\someone\Documents\Tool",
        r"D:\Apps\Editor\",
        r"D:\",
        "D:",
        "",
        r"C:\Users",
        r"C:\Users\Someone\",
        r"E:\Mine",
        r"E:\mine\documents",
        r"\\server\share\App",
        r"Apps\Editor",
        r"D:\Apps\..\Mine",
    ]
    .map(String::from);
    assert_eq!(
        crate::rules::install_folders(&registered, &personal),
        [
            PathBuf::from(r"D:\Apps\Editor\"),
            PathBuf::from(r"D:\Apps\Player"),
            PathBuf::from(r"C:\Users\someone\Documents\Tool"),
        ]
    );
}
