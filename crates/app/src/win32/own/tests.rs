//! A stand-in for the app (this test program, copied to a folder of the test's own) starts a
//! helper from there while the test changes what is around it. Every file put there is Windows' own.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use super::super::tests::{ALL, Oplock, READING, Scratch, folders_have_oplocks, scratch};
use super::*;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// What the stand-in app says once it runs and has settled.
const READY: &str = "app: settled";
/// What the helper's one line begins with.
const HELPER: &str = "helper: ";
/// A DLL's name Windows' folder doesn't have.
const NOT_WINDOWS: &str = "mcl-not-windows-own.dll";

/// One of Windows' DLLs the programs import that isn't always loaded from Windows' folder.
const IMPORTED: &str = "version.dll";

fn system_dll() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join("System32")
        .join(IMPORTED)
}

fn one_test(exe: &Path, name: &str) -> Command {
    let mut cmd = Command::new(exe);
    cmd.args([
        "--exact",
        name,
        "--ignored",
        "--nocapture",
        "--test-threads=1",
    ])
    .stderr(Stdio::null())
    .creation_flags(CREATE_NO_WINDOW);
    cmd
}

/// The stand-in app, running from a copy of this test program.
struct App {
    child: Child,
    out: BufReader<ChildStdout>,
    exe: PathBuf,
    /// Last: emptied once the app has ended.
    dir: Scratch,
}

impl App {
    /// Started from `<scratch>\app\app.exe`, and settled.
    fn start() -> App {
        let (dir, exe) = App::copied();
        App::start_in(dir, &exe, &exe)
    }

    /// The copy it runs from, not started yet.
    fn copied() -> (Scratch, PathBuf) {
        let dir = scratch();
        let folder = dir.path().join("app");
        std::fs::create_dir(&folder).unwrap();
        let exe = folder.join("app.exe");
        std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
        (dir, exe)
    }

    /// `exe`, started by the path `by`.
    fn start_in(dir: Scratch, exe: &Path, by: &Path) -> App {
        let mut child = one_test(by, "win32::own::tests::stand_in_app")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let mut app = App {
            child,
            out,
            exe: exe.to_owned(),
            dir,
        };
        app.line(READY);
        app
    }

    fn folder(&self) -> &Path {
        self.exe.parent().unwrap()
    }

    /// What follows `begins` on the first line that has it.
    fn line(&mut self, begins: &str) -> String {
        let mut said = String::new();
        loop {
            let from = said.len();
            assert_ne!(self.out.read_line(&mut said).unwrap(), 0, "ended: {said}");
            if let Some((_, rest)) = said[from..].split_once(begins) {
                return rest.trim_end().to_owned();
            }
        }
    }

    /// Has the app start its helper; the helper's line. The app runs on until it is dropped.
    fn helper(&mut self) -> String {
        let stdin = self.child.stdin.as_mut().unwrap();
        stdin.write_all(b"go\n").unwrap();
        self.line(HELPER)
    }
}

impl Drop for App {
    fn drop(&mut self) {
        drop(self.child.stdin.take());
        let mut rest = Vec::new();
        let _ = self.out.read_to_end(&mut rest);
        let _ = self.child.wait();
    }
}

#[test]
#[ignore = "the tests here start it as a process of their own"]
fn stand_in_app() {
    super::super::quiet_errors();
    // The app's own first step, which has to settle.
    crate::startup::harden();
    println!("{READY}");
    let mut go = String::new();
    std::io::stdin().read_line(&mut go).unwrap();
    if go.is_empty() {
        return;
    }
    let said = match to_start() {
        Ok(exe) => one_test(&exe, "win32::own::tests::stand_in_helper")
            .stdin(Stdio::null())
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_else(|e| format!("not run: {e}")),
        Err(why) => format!("refused: {why}"),
    };
    match said.split_once(HELPER) {
        Some((_, line)) => println!("{HELPER}{}", line.lines().next().unwrap_or_default()),
        None => println!("{HELPER}none, but: {:?}", said.lines().next()),
    }
    // Until the test lets go: what it holds stays held while the test looks.
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
}

/// Whether this process has [`to_start`] refuse, and how often it did.
static REFUSES: AtomicBool = AtomicBool::new(false);
static REFUSED: AtomicU32 = AtomicU32::new(0);

pub(super) fn refuses() -> bool {
    let refuses = REFUSES.load(Ordering::Relaxed);
    if refuses {
        REFUSED.fetch_add(1, Ordering::Relaxed);
    }
    refuses
}

/// The crash monitor's start, where [`to_start`] refuses.
#[test]
#[ignore = "a test here starts it as a process of its own"]
fn stand_in_crash_start() {
    REFUSES.store(true, Ordering::Relaxed);
    let dir = scratch();
    let started = crate::crash::start(dir.path(), false);
    assert_eq!(
        started,
        Err("refused by the test".to_owned()),
        "a monitor started"
    );
    assert_eq!(REFUSED.load(Ordering::Relaxed), 1);
    println!("{READY}");
}

#[test]
fn the_crash_monitor_is_started_through_here() {
    let exe = std::env::current_exe().unwrap();
    let out = one_test(&exe, "win32::own::tests::stand_in_crash_start")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && said.contains(READY), "{said}");
}

/// Says where the DLL it imports and one it loads by name came from.
#[test]
#[ignore = "the stand-in app starts it"]
fn stand_in_helper() {
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleFileNameW, GetModuleHandleW, LoadLibraryW,
    };
    system_dlls_only();
    let own = std::env::current_exe().unwrap();
    let own = own.parent().unwrap().to_owned();
    let place = |name: &str, load: bool| {
        let name = super::super::wide(name);
        let mut path = vec![0u16; 1024];
        // SAFETY: NUL-terminated names; `path` holds its length.
        let n = unsafe {
            let module = if load {
                LoadLibraryW(name.as_ptr())
            } else {
                GetModuleHandleW(name.as_ptr())
            };
            if module.is_null() {
                return "nowhere";
            }
            GetModuleFileNameW(module, path.as_mut_ptr(), path.len() as u32)
        };
        if Path::new(&String::from_utf16_lossy(&path[..n as usize])).starts_with(&own) {
            "the program's folder"
        } else {
            "Windows"
        }
    };
    println!(
        "{HELPER}{IMPORTED} from {}, {NOT_WINDOWS} from {}",
        place(IMPORTED, false),
        place(NOT_WINDOWS, true)
    );
}

/// The helper's line when all is as it should be.
fn good() -> String {
    format!("{IMPORTED} from Windows, {NOT_WINDOWS} from nowhere")
}

#[test]
fn a_helper_starts() {
    assert_eq!(App::start().helper(), good());
}

#[test]
fn the_running_program_and_its_folders_stay_in_place() {
    let mut app = App::start();
    let moved = app.folder().join("moved.exe");
    let swapped = std::fs::rename(&app.exe, &moved);
    if swapped.is_ok() {
        // A harmless program in its place.
        std::fs::copy(system_dll().with_file_name("where.exe"), &app.exe).unwrap();
    }
    let folder = std::fs::rename(app.folder(), app.dir.path().join("elsewhere"));
    assert_eq!(app.helper(), good());
    assert!(swapped.is_err(), "the program was renamed");
    assert!(folder.is_err(), "its folder was renamed");
    // Nor deleted, nor replaced by a rename over it.
    let other = app.dir.path().join("other.exe");
    std::fs::write(&other, b"x").unwrap();
    assert!(std::fs::rename(&other, &app.exe).is_err());
    assert!(std::fs::remove_file(&app.exe).is_err());
    assert!(app.child.try_wait().unwrap().is_none(), "it still runs");
}

/// Another program has the file open at the start, and lets go before a helper is asked for.
#[test]
fn a_file_busy_at_the_start_is_held_later() {
    use windows_sys::Win32::Storage::FileSystem::DELETE;
    let (dir, exe) = App::copied();
    let busy = open_path(&exe, DELETE, super::super::SHARE_ALL, true).unwrap();
    let mut app = App::start_in(dir, &exe, &exe);
    drop(busy);
    assert_eq!(app.helper(), good());
    let moved = app.folder().join("moved.exe");
    assert!(std::fs::rename(&app.exe, &moved).is_err(), "not held");
}

/// A program that holds a lock on the running program's file, or its folder, and never answers keeps
/// no start waiting (#184). A copy that isn't elevated then starts its helpers as any program would;
/// an elevated one starts none and says why. The copy has run once before: Windows 10 and 11 don't get a
/// program they have never seen as far as its first line while its file is held. (Windows 7 does.)
#[test]
fn a_program_file_held_for_ever_keeps_no_start_waiting() {
    use windows_sys::Win32::Storage::FileSystem::DELETE;
    for folder in [false, true] {
        if folder && !folders_have_oplocks() {
            continue;
        }
        let (dir, exe) = App::copied();
        let once = one_test(&exe, "win32::own::tests::stand_in_helper").output();
        assert!(once.unwrap().status.success());
        let held = if folder { exe.parent().unwrap() } else { &exe };
        let oplock = Oplock::on(held, READING | DELETE, ALL, 1 | 2);
        // The app outlives the lock: emptying its folder would wait for the lock too.
        let (up, line, _app) =
            oplock.held_while(if folder { "the folder" } else { "the file" }, || {
                let began = std::time::Instant::now();
                let mut app = App::start_in(dir, &exe, &exe);
                let up = began.elapsed().as_secs();
                let line = app.helper();
                (up, line, app)
            });
        // It did wait, and not until the lock was let go (`held_while`).
        assert!(up >= 4, "folder {folder}: up after {up} s");
        if is_elevated() == Some(false) {
            assert_eq!(line, good(), "folder {folder}");
        } else {
            let why = "refused: another program holds the program's file and doesn't let go";
            assert!(line.contains("none, but") && line.contains(why), "{line}");
        }
    }
}

#[test]
fn dlls_put_in_the_programs_folder_are_not_loaded() {
    let mut app = App::start();
    std::fs::copy(system_dll(), app.folder().join(IMPORTED)).unwrap();
    std::fs::copy(system_dll(), app.folder().join(NOT_WINDOWS)).unwrap();
    assert_eq!(app.helper(), good());
}

#[test]
fn a_redirection_folder_beside_the_program_is_not_used() {
    let mut app = App::start();
    let folder = app.folder().join("app.exe.local");
    std::fs::create_dir(&folder).unwrap();
    std::fs::copy(system_dll(), folder.join(IMPORTED)).unwrap();
    assert_eq!(app.helper(), good());
}

#[test]
fn a_manifest_beside_the_program_is_not_used() {
    let mut app = App::start();
    let sub = app.folder().join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::copy(system_dll(), sub.join(IMPORTED)).unwrap();
    let manifest = format!(
        r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0"><file name="{IMPORTED}" loadFrom="sub\{IMPORTED}"/></assembly>"#
    );
    std::fs::write(app.folder().join("app.exe.manifest"), manifest).unwrap();
    // Windows remembers by the program's time that it had none: a new time makes it look again.
    std::fs::OpenOptions::new()
        .access_mode(windows_sys::Win32::Storage::FileSystem::FILE_WRITE_ATTRIBUTES)
        .open(&app.exe)
        .and_then(|f| f.set_modified(std::time::SystemTime::now()))
        .unwrap();
    assert_eq!(app.helper(), good());
}

/// Started through a junction that then leads elsewhere: the helper is started by the program's
/// real path.
#[test]
fn a_junction_on_the_way_changes_nothing() {
    let dir = scratch();
    let (real, link) = (dir.path().join("real"), dir.path().join("link"));
    std::fs::create_dir(&real).unwrap();
    let exe = real.join("app.exe");
    std::fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    super::super::tests::junction(&link, &real);
    let mut app = App::start_in(dir, &exe, &link.join("app.exe"));
    std::fs::remove_dir(&link).unwrap();
    std::fs::create_dir(&link).unwrap();
    std::fs::copy(
        system_dll().with_file_name("where.exe"),
        link.join("app.exe"),
    )
    .unwrap();
    assert_eq!(app.helper(), good());
}

#[test]
fn the_file_that_runs_is_told_from_a_copy_of_it() {
    let dir = scratch();
    let exe = std::env::current_exe().unwrap();
    let copy = dir.path().join("copy.exe");
    std::fs::copy(&exe, &copy).unwrap();
    assert!(runs_from(&hold(&exe).unwrap().file));
    assert!(!runs_from(&hold(&copy).unwrap().file));
}

/// Held by its real path, whatever way led to it.
#[test]
fn every_spelling_of_the_path_holds_the_same_file() {
    let dir = scratch();
    let folder = dir.path().join("A long folder name");
    std::fs::create_dir(&folder).unwrap();
    let exe = folder.join("A long program name.exe");
    std::fs::write(&exe, b"x").unwrap();
    let real = hold(&exe).unwrap().path;
    let text = real.to_str().unwrap().to_owned();
    for spelling in [
        text.to_uppercase(),
        text.replace('\\', "/"),
        format!(r"\\?\{text}"),
        format!("{text}. "),
    ] {
        assert_eq!(hold(Path::new(&spelling)).unwrap().path, real, "{spelling}");
    }
    assert!(hold(&folder).is_err(), "a folder is no program");
}

#[test]
fn an_elevated_copy_starts_a_helper_only_when_it_is_safe() {
    let path = Path::new(r"C:\x\app.exe");
    let why = "why".to_owned();
    let ask = |elevated, held: bool, system_first, admins| {
        State {
            elevated,
            held: if held { Ok(path) } else { Err(&why) },
            system_first,
        }
        .decide(|| admins)
    };
    for elevated in [false, true] {
        assert_eq!(ask(elevated, true, true, false), Some(Ok(path)));
        assert_eq!(ask(elevated, true, false, true), Some(Ok(path)));
    }
    assert_eq!(ask(false, true, false, false), Some(Ok(path)));
    assert_eq!(
        ask(true, true, false, false),
        Some(Err(CHANGEABLE_FOLDER.to_owned()))
    );
    // Not held: only a copy that isn't elevated goes on.
    assert_eq!(ask(true, false, true, true), Some(Err(why.clone())));
    assert_eq!(ask(false, false, true, true), None);
}

#[test]
fn a_folder_only_administrators_change_is_told_from_the_accounts_own() {
    let dir = scratch();
    let system = system_dll();
    let of = |p: &Path| only_admins_change(&open_dir(p, false).unwrap());
    assert!(of(system.parent().unwrap()));
    let own = dir.path().join("own");
    std::fs::create_dir(&own).unwrap();
    // Where every program of the account is an administrator's (CI's runner), its own folder may be
    // administrators' only (it depends on the owner Windows gave it): then it is given to the Users.
    if admin_without_split_token() {
        super::super::set_owner_restoring(&own, "S-1-5-32-545").unwrap();
    }
    assert!(!of(&own));
}

/// In a start that has one token on an account whose other programs have fewer rights (#104: a
/// scheduled task's, or one from another computer), what a normal program of the account made isn't
/// an administrator's: not its link, nor its folder. `MCL_VM_NORMAL`: a folder in which such a
/// program made the folder `folder` and the junction `link`.
#[test]
#[ignore = "test machines only: started from another computer, with a folder a normal program made"]
fn vm_a_normal_programs_link_is_refused_in_a_start_with_one_token() {
    let made = PathBuf::from(std::env::var_os("MCL_VM_NORMAL").expect("MCL_VM_NORMAL"));
    let (link, folder) = (made.join("link"), made.join("folder"));
    let own = user_sid();
    let owner = |h: &OwnedHandle| owner_of(h).unwrap();
    let opened = open_dir(&folder, false).unwrap();
    println!(
        "elevated {:?}, one token {}, all of the account's programs are administrators' {}",
        is_elevated(),
        super::super::one_token(),
        admin_without_split_token()
    );
    assert_eq!(is_elevated(), Some(true));
    assert!(super::super::one_token());
    assert_eq!(Some(owner(&opened)), own, "a normal program made it");
    let link_kept = super::super::link_kept_by_admin(&link);
    let folder_kept = only_admins_change(&opened);
    println!("an administrator's: the link {link_kept}, the folder {folder_kept}");
    assert!(!link_kept && !folder_kept);
    // Windows' own folder still is.
    assert!(only_admins_change(
        &open_dir(system_dll().parent().unwrap(), false).unwrap()
    ));
}
