use super::*;
use crate::protocol::{Freeze, Panic, Session};

/// Nothing to hide.
fn nobody() -> Homes {
    Homes::default()
}

/// The folders of an account whose home is `home`, beside other accounts' in `C:\Users`.
fn account(home: &str) -> Homes {
    let home = home.to_owned();
    Homes::from_vars(move |k| (k == "USERPROFILE").then(|| home.clone().into()))
}

fn frame(f: &str) -> Frame {
    Frame {
        function: Some(f.to_owned()),
        file: Some(r"D:\build\mcl\crates\app\src\registry.rs".to_owned()),
        line: Some(2088),
        module: Some("mistercleaner.exe".to_owned()),
        offset: 0x1234,
    }
}

fn frozen() -> Analysis {
    Analysis {
        requesting: Some(2),
        threads: vec![
            Thread {
                id: 1,
                name: Some("main".into()),
                frames: vec![
                    frame("parking_lot::raw_rwlock::RawRwLock::lock_exclusive_slow"),
                    frame("egui::context::Context::write<egui::memory::Memory>"),
                    frame("mistercleaner::registry::issue_list::{{closure}}"),
                    frame("mistercleaner::registry::Registry::show"),
                ],
            },
            Thread {
                id: 2,
                name: Some("watchdog".into()),
                frames: vec![frame("mcl_crash::client::dump")],
            },
        ],
        ..Default::default()
    }
}

#[test]
fn a_freeze_names_the_window_threads_own_frame() {
    let a = frozen();
    let input = Input {
        kind: Some(Kind::Freeze),
        time: "2026-11-01T04:00:00+00:00".into(),
        notes: Notes {
            freeze: Some(Freeze {
                ui_thread: 1,
                main: false,
                seconds: 9,
                busy: None,
                step: String::new(),
            }),
            session: Some(Session {
                version: "0.2.3".into(),
                exe: r"C:\Users\Someone\AppData\Local\Mister Cleaner\mistercleaner.exe".into(),
                started: 1_793_505_000,
                ..Default::default()
            }),
            ..Default::default()
        },
        analysis: Some(&a),
        ..Default::default()
    };
    assert_eq!(
        signature(Kind::Freeze, &input),
        "freeze in mistercleaner::registry::issue_list"
    );
    let t = text(&input, &account(r"C:\Users\Someone"));
    assert!(t.contains("---- Mister Cleaner crash report ----"), "{t}");
    assert!(t.contains("-- Window thread (frozen): main (1) --"));
    assert!(t.contains("at crates/app/src/registry.rs:2088"));
    assert!(t.contains(r"Program: ~\AppData\Local\Mister Cleaner\mistercleaner.exe"));
    assert!(!t.contains("Someone"));
    // 2026-11-01T04:00:00Z, started at 03:50:00.
    assert!(t.contains("Running for: 10 min 0 s"), "{t}");
    // The watchdog's thread is listed among the others.
    assert!(t.contains("-- Thread watchdog (2) --"));
}

/// A source's path is shown from the folder that is known: the repository, a crate, Rust itself. Of
/// any other only the file's name, whatever folder it lies in.
#[test]
fn a_source_path_shows_known_folders_only() {
    for (path, shown) in [
        (
            r"D:\build\mcl\crates\app\src\pages\tools.rs",
            "crates/app/src/pages/tools.rs",
        ),
        // As a build that hides its folders writes it.
        (r"crates\app\src\crash.rs", "crates/app/src/crash.rs"),
        (
            r"D:\crates\work\src\mcl\crates\crash\examples\crashy.rs",
            "crates/crash/examples/crashy.rs",
        ),
        (
            r"C:\Homes\Ann\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\a-0.1.0\src\lib.rs",
            "registry/src/index.crates.io-1949cf8c6b5b557f/a-0.1.0/src/lib.rs",
        ),
        (
            r"C:\Homes\Ann\.cargo\git\checkouts\egui-9f\0a1b2c3\crates\egui\src\lib.rs",
            "git/checkouts/egui-9f/0a1b2c3/crates/egui/src/lib.rs",
        ),
        (
            "/rustc/4a4ef493e3a1488c6e321570238084b38948f6db/library/std/src/rt.rs",
            "library/std/src/rt.rs",
        ),
        // Not known: the name alone.
        (
            r"C:\Homes\Ann\target\debug\build\x-1f\out\made.rs",
            "made.rs",
        ),
        (
            r"D:\a\_work\1\s\src\vctools\crt\exe_common.inl",
            "exe_common.inl",
        ),
        (r"D:\crates\Ann\made.rs", "made.rs"),
        (r"D:\library\Ann\src\made.rs", "made.rs"),
        (r"D:\registry\src\Ann\made.rs", "made.rs"),
        ("made.rs", "made.rs"),
    ] {
        assert_eq!(short_path(path), shown, "{path}");
    }
}

/// Every account's folder is hidden, wherever the report quotes one (a panic's message, the
/// log, the program's path): this account's home as `~`, its short (8.3) form too, another
/// account's name as `<user>`. (Accounts' folders in `C:\Homes`: the log's own tests do the
/// same, so no path here looks like a real account's.)
#[test]
fn every_accounts_folder_is_hidden() {
    let homes = Homes::from_vars(|k| match k {
        "USERPROFILE" => Some(r"C:\Homes\Ann Lee".into()),
        "TEMP" => Some(r"C:\Homes\ANNLEE~1\AppData\Local\Temp".into()),
        _ => None,
    });
    let input = Input {
        kind: Some(Kind::Panic),
        time: "2026-12-17T10:00:00Z".into(),
        notes: Notes {
            panic: Some(Panic {
                message: r"no access to C:\Homes\Bob\AppData\Local\Temp\x.tmp".into(),
                location: r"crates\app\src\clean.rs:12:5".into(),
                thread: "cleaner".into(),
                backtrace: r"   0: at C:\Homes\Ann Lee\.cargo\registry\src\x.rs:1".into(),
            }),
            session: Some(Session {
                exe: r"C:\Homes\Ann Lee\Desktop\mistercleaner.exe".into(),
                ..Default::default()
            }),
            ..Default::default()
        },
        log_tail: vec![r"cleaning C:\Homes\ANNLEE~1\AppData\Local\Temp: 3 files".into()],
        ..Default::default()
    };
    let t = text(&input, &homes);
    assert!(
        t.contains(r"no access to C:\Homes\<user>\AppData\Local\Temp\x.tmp"),
        "{t}"
    );
    assert!(t.contains(r"at ~\.cargo\registry\src\x.rs:1"), "{t}");
    assert!(t.contains(r"Program: ~\Desktop\mistercleaner.exe"), "{t}");
    assert!(t.contains(r"cleaning ~\AppData\Local\Temp: 3 files"), "{t}");
    for name in ["Ann Lee", "ANNLEE~1", "Bob"] {
        assert!(!t.contains(name), "{name} in {t}");
    }
}

/// A crash's crashed thread is the one its dump was taken for; a freeze has none.
#[test]
fn a_crash_names_the_crashed_thread() {
    let made = Made {
        kind: Kind::Crash,
        text: String::new(),
        signature: String::new(),
        path: std::path::PathBuf::new(),
        dump: None,
        analysis: Some(frozen()),
        notes: Notes::default(),
    };
    assert_eq!(made.crashed_thread().map(|t| t.id), Some(2));
    assert_eq!(made.frozen_window_thread(), None);
    let freeze = Made {
        kind: Kind::Freeze,
        ..made.clone()
    };
    assert_eq!(freeze.crashed_thread(), None);
    let panic = Made {
        kind: Kind::Panic,
        ..made
    };
    assert_eq!(panic.crashed_thread(), None);
}

/// What drew is in the report's head, before the stack and the log: a report cut to fit an
/// issue still says it.
#[test]
fn the_renderer_is_named_at_the_top() {
    let a = frozen();
    let drawing = "OpenGL on Intel(R) UHD Graphics 620 (4.6.0 - Build 31.0.101.2125)";
    let input = Input {
        kind: Some(Kind::Freeze),
        time: "2026-11-07T15:13:03Z".into(),
        notes: Notes {
            session: Some(Session {
                renderer: drawing.into(),
                ..Default::default()
            }),
            ..Default::default()
        },
        analysis: Some(&a),
        log_tail: vec!["a log line".into()],
        dump: Some("x-freeze.dmp".into()),
    };
    let t = text(&input, &nobody());
    let line = format!("Drawing with: {drawing}");
    let at = t.find(&line).expect("named");
    assert_eq!(t.matches(&line).count(), 1, "once");
    assert!(at < t.find("a log line").unwrap());
    assert!(at < t.find("-- System details --").unwrap());
    // Nothing to say when the window never started.
    let mut none = input.clone();
    none.notes.session = Some(Session::default());
    assert!(!text(&none, &nobody()).contains("Drawing with"));
    // A session that doesn't say when it started says nothing of how long it ran.
    assert!(!text(&none, &nobody()).contains("Running for"));
}

/// Windows' own kind and the program's are two facts: the 32-bit program runs on a 64-bit Windows
/// too (#244).
#[test]
fn the_report_says_which_program_it_was_beside_its_own_facts() {
    let system = "Windows 11 Pro 64-bit (24H2, build 26100)";
    let said = |arch: &str| {
        let session = Session {
            version: "0.1.0".into(),
            commit: "abc123".into(),
            os_version: system.into(),
            arch: arch.into(),
            ..Default::default()
        };
        let notes = Notes {
            session: Some(session),
            ..Default::default()
        };
        text(
            &Input {
                kind: Some(Kind::Exit),
                notes,
                ..Default::default()
            },
            &nobody(),
        )
    };
    for (arch, program) in [
        ("x86", "0.1.0 (abc123), 32-bit program (x86)"),
        ("x86_64", "0.1.0 (abc123), 64-bit program (x86_64)"),
        ("aarch64", "0.1.0 (abc123), 64-bit program (aarch64)"),
        ("", "0.1.0 (abc123)"),
    ] {
        let t = said(arch);
        assert!(t.contains(&format!("\nMister Cleaner: {program}\n")), "{t}");
        assert!(t.contains(&format!("\nSystem: {system}\n")), "{t}");
    }
}

/// Mister Cleaner's state is ids and counts only.
#[test]
fn the_state_is_ids_and_counts() {
    let input = Input {
        kind: Some(Kind::Crash),
        notes: Notes {
            state: Some(crate::protocol::AppState {
                section: "registry".into(),
                task: "registry-scan".into(),
                found: 73,
                windows: vec!["main".into(), "options".into()],
                scale: 1.25,
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    let t = text(&input, &nobody());
    for line in [
        "Section open: registry",
        "Running: registry-scan",
        "Items found: 73",
        "Windows open: main, options",
        "Display scale: 1.25",
    ] {
        assert!(t.contains(line), "{line} in {t}");
    }
    let mut idle = input.clone();
    idle.notes.state.as_mut().unwrap().task.clear();
    assert!(text(&idle, &nobody()).contains("Running: none"));
}

fn freeze_with(a: &Analysis, cpu_ms: u64) -> Input<'_> {
    Input {
        kind: Some(Kind::Freeze),
        notes: Notes {
            freeze: Some(Freeze {
                ui_thread: 1,
                main: false,
                seconds: 8,
                busy: Some(crate::protocol::Busy {
                    wall_ms: 7_500,
                    cpu_ms,
                    faults: Some(12_000),
                }),
                step: String::new(),
            }),
            ..Default::default()
        },
        analysis: Some(a),
        ..Default::default()
    }
}

/// The window thread stopped in ordinary code of Mister Cleaner's.
fn stopped_in_own_code() -> Analysis {
    let mut a = frozen();
    a.threads[0].frames = vec![
        frame("mistercleaner::app::App::dialogs"),
        frame("mistercleaner::app::impl$2::ui"),
    ];
    a
}

fn verdict_of(kind: Kind, input: &Input) -> Verdict {
    let made = Made {
        kind,
        text: String::new(),
        signature: String::new(),
        path: std::path::PathBuf::new(),
        dump: None,
        analysis: input.analysis.cloned(),
        notes: input.notes.clone(),
    };
    assert_eq!(made.freeze_verdict(), verdict(kind, input));
    made.freeze_verdict()
}

#[test]
fn a_freeze_that_hardly_ran_in_own_code_is_a_busy_computer() {
    let a = stopped_in_own_code();
    let input = freeze_with(&a, 400);
    assert_eq!(
        signature(Kind::Freeze, &input),
        "freeze while the computer was busy"
    );
    assert_eq!(verdict_of(Kind::Freeze, &input), Verdict::Starved);
    let t = text(&input, &nobody());
    assert!(t.contains("Its thread ran only 0.4 of 7.5 s, and not in a wait"));
    assert!(t.contains("(12000 page faults meanwhile)"));
    assert!(t.contains("Most likely not a bug in Mister Cleaner."));
    // Without symbols, Mister Cleaner's own module counts as ordinary code, a system one as a
    // wait.
    let mut bare = stopped_in_own_code();
    bare.modules = vec![crate::analyze::ModuleInfo {
        name: "mistercleaner.exe".into(),
        ..Default::default()
    }];
    bare.threads[0].frames[0].function = None;
    let f = freeze_with(&bare, 400).notes.freeze.unwrap();
    let main = Some("mistercleaner.exe");
    assert_eq!(
        stuck(&f, bare.threads[0].frames.first(), main),
        Some(Stuck::Starved)
    );
    bare.threads[0].frames[0].module = Some("ntdll.dll".into());
    assert_eq!(
        stuck(&f, bare.threads[0].frames.first(), main),
        Some(Stuck::Waiting)
    );
    // In the C runtime's memcmp, under Mister Cleaner's own code: no wait there, so starved.
    bare.threads[0].frames[0].module = Some("VCRUNTIME140.dll".into());
    assert_eq!(
        stuck(&f, bare.threads[0].frames.first(), main),
        Some(Stuck::Starved)
    );
    assert_eq!(
        signature(Kind::Freeze, &freeze_with(&bare, 100)),
        "freeze while the computer was busy"
    );
}

/// The dump was written seconds after it was asked for, when the window thread was back in the
/// event loop: not a deadlock, not "in mistercleaner::app".
#[test]
fn a_freeze_over_before_the_snapshot_says_so() {
    let mut a = frozen();
    a.threads[0].frames = vec![
        Frame {
            function: None,
            file: None,
            line: None,
            module: Some("win32u.dll".into()),
            offset: 0xa124,
        },
        frame(
            "winit::platform_impl::windows::event_loop::EventLoop::wait_for_messages<enum2$<eframe::native::winit_integration::UserEvent> >",
        ),
        frame("eframe::run_native"),
        frame("mistercleaner::app"),
        frame("mistercleaner::main"),
    ];
    let input = freeze_with(&a, 0);
    assert_eq!(
        signature(Kind::Freeze, &input),
        "freeze over before the snapshot"
    );
    assert_eq!(verdict_of(Kind::Freeze, &input), Verdict::Over);
    let t = text(&input, &nobody());
    assert!(
        t.contains("back to waiting for events when this snapshot was taken"),
        "{t}"
    );
    assert!(t.contains("Its thread ran 0.0 of 7.5 s"), "{t}");
    assert!(!t.contains("deadlock"), "{t}");
    assert!(!t.contains("one frame never finished"), "{t}");
}

/// On Windows a frame runs inside winit's wait (the window's messages are handled from it): a
/// window thread stuck in a lock in its own frame has `wait_for_messages` far below, and that is
/// still a deadlock in the frame, not a frame that ended (as Mister Cleaner's own freeze test
/// showed: a lock taken twice in the frame's logic).
#[test]
fn a_frame_stuck_inside_the_event_loops_wait_is_still_a_freeze() {
    let system = |name: &str| Frame {
        function: Some(name.into()),
        file: None,
        line: None,
        module: Some("ntdll.dll".into()),
        offset: 0x1000,
    };
    let mut a = frozen();
    a.threads[0].frames = vec![
        system("NtWaitForAlertByThreadId"),
        system("WaitOnAddress"),
        frame("std::sys::sync::futex::windows::futex_wait()"),
        frame("std::sys::sync::mutex::futex::Mutex::lock_contended()"),
        frame("mistercleaner::crash::test_freeze()"),
        frame("mistercleaner::instance::impl$3::logic(mistercleaner::instance::Shell*)"),
        frame("eframe::native::glow_integration::GlowWinitRunning::run_ui_and_paint()"),
        frame(
            "winit::platform_impl::windows::event_loop::EventLoop<enum2$<eframe::native::winit_integration::UserEvent> >::wait_for_messages<enum2$<eframe::native::winit_integration::UserEvent> >(enum2$<core::option::Option<core::time::Duration> >)",
        ),
        frame("eframe::run_native()"),
        frame("mistercleaner::main()"),
    ];
    let input = freeze_with(&a, 0);
    assert_ne!(verdict_of(Kind::Freeze, &input), Verdict::Over);
    assert_eq!(
        signature(Kind::Freeze, &input),
        "freeze in mistercleaner::crash::test_freeze"
    );
    let t = text(&input, &nobody());
    assert!(!t.contains("back to waiting for events"), "{t}");
    assert!(t.contains("one frame never finished"), "{t}");
}

/// The dump came when the window answered again, and found its thread in eframe's 10 ms pause
/// after the frame: not "a deadlock in mistercleaner::app" nor "in ntdll.dll".
#[test]
fn a_freeze_whose_snapshot_found_the_pause_after_a_frame_says_so() {
    let system = |module: &str, offset: u64| Frame {
        function: None,
        file: None,
        line: None,
        module: Some(module.into()),
        offset,
    };
    let mut a = frozen();
    a.threads[0].frames = vec![
        system("ntdll.dll", 0x166464),
        system("KERNELBASE.dll", 0x1427e),
        frame("std::thread::functions::sleep()"),
        frame("eframe::native::glow_integration::impl$3::run_ui_and_paint()"),
        frame(
            "eframe::native::run::WinitAppWrapper::check_redraw_requests<eframe::native::glow_integration::GlowWinitApp>()",
        ),
        frame("eframe::run_native()"),
        frame("mistercleaner::app()"),
        frame("mistercleaner::main()"),
    ];
    let mut input = freeze_with(&a, 0);
    input.notes.freeze.as_mut().unwrap().step = "the registry scan's list".into();
    assert_eq!(
        signature(Kind::Freeze, &input),
        "freeze over before the snapshot"
    );
    let t = text(&input, &nobody());
    assert!(
        t.contains("done with that frame when this snapshot was taken"),
        "{t}"
    );
    assert!(
        t.contains("the window was at: the registry scan's list."),
        "{t}"
    );
    assert!(!t.contains("deadlock"), "{t}");

    // Debug builds keep eframe's helper.
    a.threads[0].frames = vec![
        frame("std::thread::sleep"),
        frame("eframe::native::winit_integration::sleep_if_invisible_or_minimized"),
        frame("eframe::native::glow_integration::GlowWinitRunning::run_ui_and_paint"),
    ];
    assert_eq!(
        signature(Kind::Freeze, &freeze_with(&a, 0)),
        "freeze over before the snapshot"
    );

    // A sleep of Mister Cleaner's own, inside a frame, is the frame's: still a freeze in it.
    a.threads[0].frames = vec![
        frame("std::thread::functions::sleep()"),
        frame("mistercleaner::app::App::tick()"),
        frame("eframe::native::glow_integration::impl$3::run_ui_and_paint()"),
    ];
    assert_eq!(
        signature(Kind::Freeze, &freeze_with(&a, 0)),
        "freeze in mistercleaner::app::App::tick"
    );
}

#[test]
fn a_freeze_in_a_lock_is_a_wait_and_keeps_its_place() {
    let a = frozen();
    let input = freeze_with(&a, 10);
    assert_eq!(
        signature(Kind::Freeze, &input),
        "freeze in mistercleaner::registry::issue_list"
    );
    assert_eq!(verdict_of(Kind::Freeze, &input), Verdict::Waiting);
    assert!(
        text(&input, &nobody())
            .contains("Its thread was waiting (it ran 0.0 of 7.5 s): a deadlock")
    );
}

/// Only the system's waits and the standard library's or parking_lot's locks are waits: a
/// function of Mister Cleaner's own whose name only sounds like one (`select_all`,
/// `poll_results`) is ordinary code, so a thread that hardly ran there was starved.
#[test]
fn own_code_named_like_a_wait_is_not_a_wait() {
    for own in [
        "mistercleaner::custom::Tree::select_all",
        "mcl_cleaners::analyze::Scan::poll_results",
        "mistercleaner::app::App::wait_list_row",
    ] {
        let mut a = stopped_in_own_code();
        a.threads[0].frames[0] = frame(own);
        let input = freeze_with(&a, 400);
        assert_eq!(verdict_of(Kind::Freeze, &input), Verdict::Starved, "{own}");
    }
    // The standard library's and parking_lot's waits, and the system's, still are.
    let system = |f: &str, module: &str| Frame {
        function: Some(f.to_owned()),
        file: None,
        line: None,
        module: Some(module.to_owned()),
        offset: 0x10,
    };
    for top in [
        frame("std::sys::sync::mutex::futex::Mutex::lock_contended"),
        frame("std::thread::park"),
        frame("std::sync::mpmc::list::Channel<T>::recv"),
        frame("parking_lot_core::parking_lot::park"),
        frame("parking_lot::raw_mutex::RawMutex::lock_slow"),
        system("NtWaitForSingleObject", "ntdll.dll"),
        system("ZwDelayExecution", "ntdll.dll"),
        system("SleepEx", "KERNELBASE.dll"),
        system("NtUserMsgWaitForMultipleObjectsEx", "win32u.dll"),
        system("recv", "WS2_32.dll"),
    ] {
        let mut a = stopped_in_own_code();
        a.threads[0].frames.insert(0, top.clone());
        let input = freeze_with(&a, 400);
        assert_eq!(
            verdict_of(Kind::Freeze, &input),
            Verdict::Waiting,
            "{top:?}"
        );
    }
    // A system-sounding name in Mister Cleaner's own module is still its own code.
    let mut a = stopped_in_own_code();
    a.threads[0]
        .frames
        .insert(0, system("WaitForWork", "mistercleaner.exe"));
    assert_eq!(
        verdict_of(Kind::Freeze, &freeze_with(&a, 400)),
        Verdict::Starved
    );
}

#[test]
fn a_freeze_that_ran_all_along_is_a_loop() {
    let a = stopped_in_own_code();
    let input = freeze_with(&a, 7_300);
    assert_eq!(
        signature(Kind::Freeze, &input),
        "freeze in mistercleaner::app::App::dialogs"
    );
    assert_eq!(verdict_of(Kind::Freeze, &input), Verdict::Running);
    assert!(
        text(&input, &nobody())
            .contains("ran all along (7.3 of 7.5 s): an endless or very long loop")
    );
    // In between: no verdict, just the numbers.
    let input = freeze_with(&a, 3_500);
    assert_eq!(verdict_of(Kind::Freeze, &input), Verdict::Unknown);
    let t = text(&input, &nobody());
    assert!(
        t.contains("finished. Its thread ran 3.5 of 7.5 s.\n"),
        "{t}"
    );
    // Not measured: the plain sentence.
    let mut input = freeze_with(&a, 0);
    input.notes.freeze.as_mut().unwrap().busy = None;
    assert_eq!(verdict_of(Kind::Freeze, &input), Verdict::Unknown);
    assert!(text(&input, &nobody()).contains("never finished (a deadlock or an endless loop)."));
}

/// The verdict's words, as an issue or a search names them; anything but a freeze has none.
#[test]
fn verdicts_have_words() {
    let words: Vec<&str> = [
        Verdict::Over,
        Verdict::Running,
        Verdict::Waiting,
        Verdict::Starved,
        Verdict::Unknown,
    ]
    .iter()
    .map(|v| v.word())
    .collect();
    assert_eq!(words, ["over", "running", "waiting", "starved", "unknown"]);
    let a = stopped_in_own_code();
    let input = freeze_with(&a, 7_300);
    assert_eq!(verdict(Kind::Crash, &input), Verdict::Unknown);
}

#[test]
fn a_panic_without_symbols_still_says_where() {
    let input = Input {
        kind: Some(Kind::Panic),
        notes: Notes {
            panic: Some(Panic {
                message: "index out of bounds".into(),
                location: "crates/app/src/list.rs:120:9".into(),
                thread: "main".into(),
                backtrace: String::new(),
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(
        signature(Kind::Panic, &input),
        "panic in crates/app/src/list.rs:120"
    );
}

#[test]
fn function_names_lose_generics_and_closures() {
    assert_eq!(
        trim_function("mistercleaner::registry::issue_list::{{closure}}"),
        "mistercleaner::registry::issue_list"
    );
    assert_eq!(
        trim_function("mcl_cleaners::job::Job<alloc::string::String>::run"),
        "mcl_cleaners::job::Job::run"
    );
}

/// A report with no dump (an exit nothing caught) is written whole beside the others, in the
/// crashes folder, with the log's last lines; no half-written file stays.
#[test]
fn an_exit_report_is_written_whole_with_the_log_tail() {
    let data = tempfile::tempdir().unwrap();
    let logs = crate::logs::dir(data.path());
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(
        logs.join("mcl.log"),
        "first line\nMister Cleaner 0.1.0 starting\n",
    )
    .unwrap();
    let notes = Notes {
        session: Some(Session {
            version: "0.1.0".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let made = make(None, Kind::Exit, notes, data.path(), &[]);
    assert_eq!(made.signature, "exit in unknown");
    assert!(made.path.starts_with(crashes_dir(data.path())));
    assert!(made.path.to_string_lossy().ends_with("-exit.txt"));
    let written = std::fs::read_to_string(&made.path).unwrap();
    assert_eq!(written, made.text);
    assert!(written.contains(
        "-- What Mister Cleaner was doing (its log) --\nfirst line\nMister Cleaner 0.1.0 starting\n"
    ));
    let files: Vec<_> = std::fs::read_dir(crashes_dir(data.path()))
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
}

fn exit_notes() -> Notes {
    Notes {
        session: Some(Session {
            version: "0.1.0".into(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn names(dir: &std::path::Path) -> Vec<String> {
    let mut n: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    n.sort();
    n
}

/// Two reports in the same second each keep their own file: a report never replaces another.
#[test]
fn a_report_never_replaces_another() {
    let data = tempfile::tempdir().unwrap();
    let first = make(None, Kind::Exit, exit_notes(), data.path(), &[]);
    let second = make(None, Kind::Exit, exit_notes(), data.path(), &[]);
    assert_ne!(first.path, second.path);
    assert_eq!(names(&crashes_dir(data.path())).len(), 2);
    assert_eq!(std::fs::read_to_string(&first.path).unwrap(), first.text);
    assert_eq!(std::fs::read_to_string(&second.path).unwrap(), second.text);
}

/// A file already where a report would go (another program's, put there to be overwritten by
/// the monitor, which may run elevated) is left as it is: the report gets a name of its own.
#[test]
fn a_file_in_a_reports_place_is_left_alone() {
    let data = tempfile::tempdir().unwrap();
    let dir = crashes_dir(data.path());
    std::fs::create_dir_all(&dir).unwrap();
    let dump = dir.join("2026-11-01_04-12-09-crash.dmp");
    std::fs::write(&dump, b"not a dump").unwrap();
    let planted = dump.with_extension("txt");
    std::fs::write(&planted, b"planted").unwrap();
    let made = make(Some(&dump), Kind::Crash, Notes::default(), data.path(), &[]);
    assert_eq!(std::fs::read(&planted).unwrap(), b"planted");
    assert_ne!(made.path, planted);
    assert_eq!(std::fs::read_to_string(&made.path).unwrap(), made.text);
    // A dump's file is new too, never one already there.
    let name = "2026-11-01_04-12-10-freeze";
    let taken = dir.join(format!("{name}.dmp.part"));
    std::fs::write(&taken, b"planted").unwrap();
    let (_file, path) = crate::dumpfile::stage(&dir, name, NO_FILES).unwrap();
    assert_eq!(std::fs::read(&taken).unwrap(), b"planted");
    assert_ne!(path, taken);
}

/// Where a staged file can't be linked (a disk without hard links), the report is written straight
/// in its place, whole, under a name nothing has.
#[test]
fn a_report_that_cant_be_linked_is_written_in_place() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("x.txt"), "another").unwrap();
    let path = write_in_place(dir.path(), "x", "the report").unwrap();
    assert_eq!(path, dir.path().join("x-2.txt"));
    assert_eq!(std::fs::read_to_string(path).unwrap(), "the report");
    // A file that isn't there can't be linked either: the same way out.
    let missing = dir.path().join("missing.part");
    let path = link_in_place(&missing, dir.path(), "y", "the report").unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap(), "the report");
    assert_eq!(names(dir.path()), ["x-2.txt", "x.txt", "y.txt"]);
}

/// Joining a thread is a wait; joining two paths is ordinary code.
#[test]
fn joining_a_path_is_no_wait() {
    let named = |f: &str| is_wait(&frame(f), Some("mistercleaner.exe"));
    for wait in [
        "std::thread::JoinHandle<T>::join",
        "std::thread::join_handle::JoinHandle<()>::join",
        "std::sys::thread::windows::Thread::join",
    ] {
        assert!(named(wait), "{wait}");
    }
    for code in ["std::path::Path::join", "std::path::Path::_join"] {
        assert!(!named(code), "{code}");
    }
}

/// `mklink /J link target`, with no window (a junction needs no rights of its own).
#[cfg(windows)]
pub(crate) fn junction(link: &std::path::Path, target: &std::path::Path) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("cmd.exe")
        .args(["/d", "/c", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .unwrap();
    assert!(out.status.success(), "mklink: {out:?}");
}

/// A junction at the crashes folder, or on the way to it, is refused: nothing is written
/// through it (it can lead the monitor, which may run elevated, to any folder at all).
#[cfg(windows)]
#[test]
fn a_junction_on_the_way_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let elsewhere = root.path().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    // At the crashes folder itself.
    let data = root.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    junction(&crashes_dir(&data), &elsewhere);
    make(None, Kind::Exit, exit_notes(), &data, &[]);
    assert!(crate::dumpfile::stage(&crashes_dir(&data), "x-crash", NO_FILES).is_err());
    assert!(names(&elsewhere).is_empty(), "{:?}", names(&elsewhere));
    // On the way: the data folder is one.
    let linked = root.path().join("linked");
    junction(&linked, &elsewhere);
    make(None, Kind::Exit, exit_notes(), &linked.join("data"), &[]);
    assert!(
        crate::dumpfile::stage(&crashes_dir(&linked.join("data")), "x-crash", NO_FILES).is_err()
    );
    assert!(names(&elsewhere).is_empty(), "{:?}", names(&elsewhere));
}

/// Windows' calls for a dump's file, which only the app has: here they fail.
const NO_FILES: crate::dumpfile::ByHandle = crate::dumpfile::ByHandle {
    going: |_, _| Err(std::io::Error::other("not marked, by the test")),
    rename: |_, _| Err(std::io::Error::other("not renamed, by the test")),
};

/// A report of `kind` whose snapshot came without the crash's own record, for thread 2.
fn without_record(kind: Kind, analysis: Option<&Analysis>) -> Input<'_> {
    Input {
        kind: Some(kind),
        notes: Notes {
            exception_lost: Some(2),
            ..Default::default()
        },
        analysis,
        ..Default::default()
    }
}

/// Why there is no snapshot, in plain words, then what the computer says of it (#216), the account's
/// folder hidden there as everywhere. A report without details, as an older version's, has no such
/// line.
#[test]
fn the_details_of_a_lost_snapshot_are_a_line_of_their_own() {
    let homes = Homes::from_vars(|k| (k == "USERPROFILE").then(|| r"C:\Users\Someone".into()));
    let mut old = serde_json::to_value(Notes {
        no_dump: Some("it can't be made".into()),
        ..Default::default()
    })
    .unwrap();
    assert!(
        old.as_object_mut()
            .unwrap()
            .remove("no_dump_details")
            .is_some()
    );
    let mut notes: Notes = serde_json::from_value(old).unwrap();
    assert_eq!(notes.no_dump_details, None);
    let of = |notes: &Notes| {
        let input = Input {
            kind: Some(Kind::Crash),
            notes: notes.clone(),
            ..Default::default()
        };
        text(&input, &homes)
    };
    let old = of(&notes);
    assert!(old.contains("\nNo snapshot: it can't be made\n"), "{old}");
    assert!(!old.contains("Details:"), "{old}");
    notes.no_dump_details =
        Some(r"C:\Users\Someone\x can't be made (Accès refusé. (os error 5))".into());
    let new = of(&notes);
    assert!(
        new.contains("\nNo snapshot: it can't be made\nDetails: "),
        "{new}"
    );
    assert!(
        new.contains(r"\x can't be made (Accès refusé. (os error 5))"),
        "{new}"
    );
    assert!(!new.contains("Someone"), "{new}");
}

/// The stacks are promised only when there are some: the snapshot can be lost as well.
#[test]
fn a_crash_without_its_record_promises_stacks_only_when_it_has_them() {
    let a = frozen();
    for (analysis, promised) in [(Some(&a), true), (None, false)] {
        let t = text(&without_record(Kind::Crash, analysis), &nobody());
        assert!(t.contains("its own record couldn't be read."), "{t}");
        assert_eq!(t.contains("The stacks below could."), promised, "{t}");
    }
}

/// Crashes without their record have one name, not the place in the crash handler where all their
/// stacks start: that would file different crashes under one issue, as if they were the same.
#[test]
fn crashes_without_their_record_are_not_named_after_the_handler() {
    let a = frozen();
    for analysis in [Some(&a), None] {
        assert_eq!(
            signature(Kind::Crash, &without_record(Kind::Crash, analysis)),
            "crash without its record"
        );
    }
}

/// A crash during a freeze keeps the freeze's kind: its report says a record was lost all the same,
/// and so does a panic's.
#[test]
fn a_lost_record_is_said_whatever_the_kind() {
    let a = frozen();
    let says = "The record sent with this report couldn't be read";
    for kind in [Kind::Freeze, Kind::Panic] {
        let lost = without_record(kind, Some(&a));
        assert!(text(&lost, &nobody()).contains(says), "{kind:?}");
        let mut whole = lost.clone();
        whole.notes.exception_lost = None;
        assert!(!text(&whole, &nobody()).contains(says), "{kind:?}");
    }
}
