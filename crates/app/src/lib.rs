//! Mister Cleaner's program, as a library: [`main`] reads the command line and runs the role it
//! asks for (the app's window, a developer's measurement, the crash monitor), as Mister Download
//! Manager's does. `main.rs` only calls it.

// Nothing asks for a job yet.
#[allow(dead_code)]
mod adminjob;
mod app;
mod appicons;
mod bottom_bar;
mod caught;
mod cleaning;
#[cfg(windows)]
mod crash;
mod crashui;
mod facts;
mod icons;
mod instance;
mod list;
mod metrics;
mod nav;
mod notice;
mod nowindow;
mod pages;
mod prefs;
mod startup;
mod text;
mod theme;
mod tools;
mod widgets;
#[cfg(windows)]
mod win32;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily};

/// `--section <id>` or `--section <id>/<page>`: open on that section (verify skill, shots).
fn start_section() -> Option<(nav::Section, Option<String>)> {
    let mut args = args().into_iter().skip(1);
    while let Some(a) = args.next() {
        if a == "--section" {
            return nav::target(&args.next()?);
        }
    }
    None
}

/// The system's UI font (Segoe UI, Windows 7 and later), read from the Fonts folder, not shipped.
fn fonts() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let dir = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| "C:\\Windows".into())
        .join("Fonts");
    let mut add = |name: &str, file: &str| -> bool {
        match std::fs::read(dir.join(file)) {
            Ok(bytes) => {
                defs.font_data
                    .insert(name.into(), Arc::new(FontData::from_owned(bytes)));
                true
            }
            Err(_) => false,
        }
    };
    let regular = add("ui", "segoeui.ttf");
    let bold = add("ui-bold", "segoeuib.ttf");
    if regular {
        defs.families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .insert(0, "ui".into());
    }
    let mut bold_list = defs.families[&FontFamily::Proportional].clone();
    if bold {
        bold_list.insert(0, "ui-bold".into());
    }
    defs.families
        .insert(FontFamily::Name("bold".into()), bold_list);
    defs
}

/// The window's icon (title bar, taskbar, Alt+Tab), from the built icon set.
fn window_icon() -> egui::IconData {
    let im = image::load_from_memory(include_bytes!("../assets/icons/app/mcl-256.png"))
        .expect("the bundled icon is a valid PNG")
        .to_rgba8();
    egui::IconData {
        width: im.width(),
        height: im.height(),
        rgba: im.into_raw(),
    }
}

/// The argument that starts this program as the crash monitor beside the app
/// (`--crash-monitor --data <dir> --parent <pid>`, crash.rs).
pub const CRASH_MONITOR: &str = mcl_crash::MONITOR_ARG;

/// The developer's switch that writes the icons of a fixed list of sources (appicons.rs `dump`).
const DUMP_ICONS: &str = "--dump-icons";

/// The switch that runs the program as the change engine's restore point helper (any build, never
/// a window; win32/changes.rs).
const RESTORE_POINT: &str = "--restore-point";

/// The developer's switch that writes System Info's pages as text (pages/sysinfo.rs `dump`).
const DUMP_SYSINFO: &str = "--dump-sysinfo";

/// The switch that tries out the prompt for administrator rights in a test machine
/// (win32/adminjob.rs `try_out`).
const ASK_ADMIN_JOB: &str = "--ask-admin-job";

/// What a run of the program is, chosen from its command line before anything else starts.
#[derive(Debug, PartialEq)]
enum Role {
    /// `--measure <face> <px> <bold 0|1> <text>` (Windows): prints a string's ink box (docs/spec/).
    Measure,
    /// `--crash-monitor ...`: the crash monitor; never becomes the app.
    CrashMonitor,
    /// `--dump-icons <folder>` (Windows; debug and `dev` builds): writes the icons of a fixed
    /// list of programs and Windows items as PNG files, at 100 % to 200 % (appicons.rs). No
    /// window.
    DumpIcons,
    /// `--restore-point <description>` (Windows): asks System Restore for a restore point and
    /// says what happened, a line at a time (win32/changes.rs `restore_point_main`), for the
    /// change engine in the app's own process. Never a window.
    RestorePoint,
    /// `--dump-sysinfo <folder>` (Windows; debug and `dev` builds): reads System Info's
    /// Operating System, RAM, Motherboard and Storage facts as the pages do and writes each
    /// page as the text "Copy page" gives, identifying details hidden: to check the readers on a
    /// Windows with no screen to look at (a test VM). No window.
    DumpSysinfo,
    /// A job with administrator rights (adminjob.rs): one job, no window, then its end.
    AdminJob,
    /// `--ask-admin-job <how many> [<made up>]` (Windows; debug and `dev` builds): asks for the
    /// counting job, which changes nothing, through Windows' prompt. For a test machine.
    AskAdminJob,
    /// The app's window (its own options: `--section`, `--theme`, `MCL_POS`, `MCL_THEME`,
    /// `MCL_SIZE`).
    App,
}

/// The role `args` (the whole command line, the program first) asks for: chosen by the first
/// argument alone, so what follows it (a restore point's description, say) never picks
/// another. The crash monitor is always started with its switch first (`mcl_crash`'s client).
fn role(args: &[String]) -> Role {
    role_as(args, adminjob::FOR_TESTS)
}

/// [`role`], in a build that has the developer's switches (`for_tests`) or in one that hasn't.
fn role_as(args: &[String], for_tests: bool) -> Role {
    match args.get(1).map(String::as_str) {
        Some("--measure") if cfg!(windows) && args.len() >= 6 => Role::Measure,
        Some(CRASH_MONITOR) => Role::CrashMonitor,
        // On every system and in every build, whatever follows: never the app.
        Some(adminjob::SWITCH) => Role::AdminJob,
        Some(RESTORE_POINT) if cfg!(windows) => Role::RestorePoint,
        Some(DUMP_ICONS) if cfg!(windows) && for_tests && args.len() >= 3 => Role::DumpIcons,
        Some(DUMP_SYSINFO) if cfg!(windows) && for_tests && args.len() >= 3 => Role::DumpSysinfo,
        Some(ASK_ADMIN_JOB) if cfg!(windows) && for_tests && args.len() >= 3 => Role::AskAdminJob,
        _ => Role::App,
    }
}

/// The command line, the program first. Text that isn't valid Unicode is no option of ours: it has
/// a mark in its place (`std::env::args` would end the program).
fn args() -> Vec<String> {
    std::env::args_os()
        .map(|word| word.to_string_lossy().into_owned())
        .collect()
}

/// The desktop program (`main.rs`).
pub fn main() -> std::process::ExitCode {
    let args = args();
    let role = role(&args);
    #[cfg(windows)]
    if matches!(
        role,
        Role::CrashMonitor | Role::RestorePoint | Role::AdminJob
    ) {
        win32::own::system_dlls_only();
    }
    match role {
        Role::Measure => {
            #[cfg(windows)]
            text::measure(
                &args[2],
                args[3].parse().unwrap_or(11),
                args[4] == "1",
                &args[5..].join(" "),
            );
            std::process::ExitCode::SUCCESS
        }
        Role::DumpIcons => {
            #[cfg(windows)]
            if appicons::dump(std::path::Path::new(&args[2])).is_err() {
                return std::process::ExitCode::FAILURE;
            }
            std::process::ExitCode::SUCCESS
        }
        Role::DumpSysinfo => {
            #[cfg(windows)]
            if pages::sysinfo::dump(std::path::Path::new(&args[2])).is_err() {
                return std::process::ExitCode::FAILURE;
            }
            std::process::ExitCode::SUCCESS
        }
        // The crash monitor beside the app: no window, no console (a windowed program).
        #[cfg(windows)]
        Role::CrashMonitor => crash::monitor_main(&args),
        // Crash reports are Windows' for now.
        #[cfg(not(windows))]
        Role::CrashMonitor => std::process::ExitCode::FAILURE,
        #[cfg(windows)]
        Role::RestorePoint => win32::changes::restore_point_main(&args),
        #[cfg(not(windows))]
        Role::RestorePoint => std::process::ExitCode::FAILURE,
        #[cfg(windows)]
        Role::AdminJob => win32::adminjob::main(std::env::args_os().skip(2).collect()),
        #[cfg(not(windows))]
        Role::AdminJob => std::process::ExitCode::FAILURE,
        #[cfg(all(windows, any(debug_assertions, feature = "dev")))]
        Role::AskAdminJob => win32::adminjob::try_out(&args),
        #[cfg(not(all(windows, any(debug_assertions, feature = "dev"))))]
        Role::AskAdminJob => std::process::ExitCode::FAILURE,
        Role::App => {
            // The running copy's lock is let go of last, after the log's last line: the next
            // copy, which takes the lock, never writes to the log while this one still does.
            let (result, instance) = app();
            let code = match result {
                Ok(()) => std::process::ExitCode::SUCCESS,
                // `app` has said why.
                Err(_) => std::process::ExitCode::FAILURE,
            };
            startup::end();
            drop(instance);
            code
        }
    }
}

/// Debug builds only: `MCL_ZOOM=1.5` (or 2...) draws the whole window that much larger, as a
/// display at 150 % (200 %...) would, so screenshots show the high-DPI drawing on any screen.
/// Release builds follow the display's own scale only.
fn zoom() -> f32 {
    if !cfg!(debug_assertions) {
        return 1.0;
    }
    std::env::var("MCL_ZOOM")
        .ok()
        .and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|z| (0.5..=4.0).contains(z))
        .unwrap_or(1.0)
}

/// `MCL_SIZE=WxH` (debug and `dev` builds): the window's client size at 100 %, in points, for
/// shots of the pages at another size than the default one: from the reference screen's 1008x669
/// (below it a page's content is cut off) to 4000 a side. Anything else is ignored.
fn size_switch(v: Option<&str>) -> Option<[f32; 2]> {
    if !cfg!(any(debug_assertions, feature = "dev")) {
        return None;
    }
    let (w, h) = v?.trim().split_once(['x', 'X'])?;
    let side = |s: &str, least: f32| {
        s.trim()
            .parse::<f32>()
            .ok()
            .filter(|n| (least..=4000.0).contains(n))
    };
    Some([
        side(w, metrics::REF_CLIENT_W)?,
        side(h, metrics::REF_CLIENT_H)?,
    ])
}

/// The window's client size and its smallest size, at 100 %: the default one, or `asked`
/// (`MCL_SIZE`). A size under the default lowers the smallest size to it, for that run only, so
/// a test copy can show the reference screen's size.
fn window_size(asked: Option<[f32; 2]>) -> ([f32; 2], [f32; 2]) {
    let default = [metrics::CLIENT_W, metrics::CLIENT_H];
    let size = asked.unwrap_or(default);
    (size, [default[0].min(size[0]), default[1].min(size[1])])
}

/// The main window, unless another copy runs: then this launch hands it its command line
/// (instance.rs) and ends. When the window can't be made, a message says so (nowindow.rs). With the
/// running copy's lock, for the caller to let go of.
fn app() -> (Result<(), nowindow::NoWindow>, Option<instance::Instance>) {
    startup::harden();
    let instance::Claim::Runs(instance) = instance::claim() else {
        return (Ok(()), None);
    };
    let startup::Begun {
        data,
        log,
        sweep: _sweep,
    } = startup::begin(instance.alone());
    let mut prefs = startup::options(&instance);
    prefs.demo();
    prefs.save_at_session_end();
    // `--theme light|dark|system`, else MCL_THEME (shots take both), else the theme picked in
    // Options: the theme this run starts with.
    let args: Vec<String> = args().into_iter().skip(1).collect();
    let choice = theme::start_choice(&args, std::env::var("MCL_THEME").ok().as_deref())
        .or_else(|| prefs.theme())
        .unwrap_or_default();
    // Crash reports: the monitor beside this copy, and the report a crash left last time.
    #[cfg(windows)]
    if let Some(data) = &data {
        crash::start(data, choice.dark(app::system_dark()));
    }
    // Taken by the window once it is made; still here for the message when it isn't.
    let inbox = Rc::new(RefCell::new(Some(instance.serve())));
    let asked = start_section().or_else(|| instance.start());
    let zoom = zoom();
    let (size, min) = window_size(size_switch(std::env::var("MCL_SIZE").ok().as_deref()));
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Mister Cleaner")
        .with_icon(Arc::new(window_icon()))
        .with_inner_size([size[0] * zoom, size[1] * zoom])
        .with_min_inner_size([min[0] * zoom, min[1] * zoom]);
    // MCL_POS=x,y: where a test copy's window opens (tools/dev/shot.ps1 opens it off every
    // screen, not activated, so screenshots never disturb the desktop).
    if let Some((x, y)) = std::env::var("MCL_POS").ok().and_then(|v| {
        let (x, y) = v.split_once(',')?;
        Some((x.trim().parse::<f32>().ok()?, y.trim().parse::<f32>().ok()?))
    }) {
        viewport = viewport.with_position([x, y]).with_active(false);
    }
    let options = eframe::NativeOptions {
        viewport,
        // Flat colours stay flat: dithering would change single pixels of every fill.
        dithering: false,
        ..Default::default()
    };
    let (for_window, running) = (inbox.clone(), &instance);
    let make = move |up: nowindow::Up| {
        let create: eframe::AppCreator<'_> = Box::new(move |cc| {
            #[cfg(windows)]
            win32::title_bar(cc, choice.dark(app::system_dark()));
            cc.egui_ctx.set_fonts(fonts());
            cc.egui_ctx.set_zoom_factor(zoom);
            cc.egui_ctx.set_visuals(egui::Visuals::light());
            let inbox = for_window.take().ok_or("the window was made twice")?;
            inbox.window_is(&cc.egui_ctx);
            // Asked for only now: a report counts as offered once it is taken.
            let (report, crashed) = crash_report(running, data.as_deref());
            // Asked for on the command line, else where the person last went (not after a crash).
            let last = prefs.section(crashed);
            let mut app = app::App::new(asked.or(last), choice);
            app.crash_report = report;
            prefs.window_is(&cc.egui_ctx);
            app.keep_in(prefs);
            let shell = instance::Shell::new(app, inbox);
            up.made();
            Ok(Box::new(shell))
        });
        eframe::run_native("Mister Cleaner", options, create)
    };
    let result = nowindow::open(make);
    if let Err(no) = &result {
        tracing::error!("the window ended with an error: {}", no.why);
        eprintln!("Error: {}", no.why);
    }
    // The window closed normally, or a message says why there is none: the crash monitor leaves
    // without a report.
    #[cfg(windows)]
    crash::clean_exit();
    #[cfg(windows)]
    if let Err(no) = &result {
        // The log is whole before the message names it.
        mcl_crash::logs::flush(startup::LOG_AT_THE_END);
        // A window that was up closed its inbox as it went.
        let inbox = inbox.take().unwrap_or_else(|| instance.serve());
        nowindow::tell(no, log.as_deref(), &inbox, show_message);
    }
    (result, Some(instance))
}

/// The message on the screen (win32/message.rs), when somebody can see it there. A test copy
/// (`MCL_NO_FOREGROUND`) only logs its text: it opens nothing in front of the person at the
/// computer.
#[cfg(windows)]
fn show_message(title: &str, text: &str) -> Option<win32::message::MessageBox> {
    if !instance::foreground_allowed() {
        tracing::info!("a message left out (MCL_NO_FOREGROUND, a test copy): {text:?}");
        return None;
    }
    if !win32::message::can_be_seen() {
        tracing::warn!("no message: this copy runs where nobody sees a window (a service?)");
        return None;
    }
    tracing::info!("a message says why there is no window");
    win32::message::open(title, text)
        .inspect_err(|e| tracing::error!("the message can't be shown ({e})"))
        .ok()
}

/// The crash report this start offers, and whether one waits (the last section isn't reopened
/// then). A copy that couldn't mark a report as offered leaves it to one that can.
fn crash_report(
    instance: &instance::Instance,
    data: Option<&std::path::Path>,
) -> (Option<crashui::Offer>, bool) {
    let Some(data) = data else {
        return (None, false);
    };
    if instance.denied() {
        let waits = crashui::waits(&mcl_crash::report::crashes_dir(data));
        return (None, waits);
    }
    let report = report_to_offer(data);
    let crashed = report.is_some();
    (report, crashed)
}

/// The report a crash, a freeze or an unexplained exit left in the data folder `data`, not
/// offered before; or, for `MCL_CRASH_TEST=report`, a made-up one.
fn report_to_offer(data: &std::path::Path) -> Option<crashui::Offer> {
    let crashes = mcl_crash::report::crashes_dir(data);
    #[cfg(windows)]
    if crash::test() == Some(crash::Test::Report) {
        return Some(crashui::example(&crashes));
    }
    crashui::take_offer(&crashes).map(|(report, more)| crashui::Offer::new(report, more))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(s: &str) -> Vec<String> {
        std::iter::once("mistercleaner")
            .chain(s.split_whitespace())
            .map(String::from)
            .collect()
    }

    #[test]
    fn the_command_line_picks_the_role() {
        assert_eq!(role(&line("")), Role::App);
        assert_eq!(role(&line("--section tools/startup")), Role::App);
        let measure = if cfg!(windows) {
            Role::Measure
        } else {
            Role::App
        };
        assert_eq!(role(&line("--measure Segoe 11 0 Custom Clean")), measure);
        // Too few arguments to measure: the app, as before.
        assert_eq!(role(&line("--measure Segoe 11 0")), Role::App);
        assert_eq!(
            role(&line("--crash-monitor s --data d --parent 42")),
            Role::CrashMonitor
        );
        // Only in the first place: the monitor is always started so.
        assert_eq!(role(&line("--section custom --crash-monitor")), Role::App);
        // The icon dump: a developer's switch, in the first place, with its folder.
        let dump = if cfg!(all(windows, any(debug_assertions, feature = "dev"))) {
            Role::DumpIcons
        } else {
            Role::App
        };
        assert_eq!(role(&line("--dump-icons out")), dump);
        assert_eq!(role(&line("--dump-icons")), Role::App);
        assert_eq!(role(&line("--section custom --dump-icons out")), Role::App);
        // The System Info dump: the same, with its folder.
        let dump = if cfg!(all(windows, any(debug_assertions, feature = "dev"))) {
            Role::DumpSysinfo
        } else {
            Role::App
        };
        assert_eq!(role(&line("--dump-sysinfo out")), dump);
        assert_eq!(role(&line("--dump-sysinfo")), Role::App);
        // The program's own name is never an argument.
        assert_eq!(role(&["--crash-monitor".to_string()]), Role::App);
        // The restore point helper: in the first place, whatever follows (a command line it
        // doesn't take ends the helper, never opens the window).
        let helper = if cfg!(windows) {
            Role::RestorePoint
        } else {
            Role::App
        };
        assert_eq!(role(&line("--restore-point Mister Cleaner")), helper);
        assert_eq!(role(&line("--restore-point")), helper);
        assert_eq!(role(&line("--section custom --restore-point x")), Role::App);
        // A description that is another role's switch stays the helper's description.
        assert_eq!(role(&line("--restore-point --crash-monitor")), helper);
        assert_eq!(role(&line("--restore-point --dump-icons out")), helper);
        // A job with administrator rights: in the first place, on every system, whatever follows.
        assert_eq!(role(&line("--admin-job")), Role::AdminJob);
        assert_eq!(role(&line("--admin-job --section custom")), Role::AdminJob);
        assert_eq!(role(&line("--admin-job unknown")), Role::AdminJob);
        assert_eq!(role(&line("--section custom --admin-job")), Role::App);
    }

    /// A plain release is the app whatever developer's switch it is given.
    #[test]
    fn a_plain_release_has_no_switch_for_tests() {
        let switches = [
            ("--dump-icons out", Role::DumpIcons),
            ("--dump-sysinfo out", Role::DumpSysinfo),
            ("--ask-admin-job 3", Role::AskAdminJob),
        ];
        for (words, there) in switches {
            assert_eq!(role_as(&line(words), false), Role::App, "{words}");
            let there = if cfg!(windows) { there } else { Role::App };
            assert_eq!(role_as(&line(words), true), there, "{words}");
        }
    }

    #[test]
    fn the_size_switch_reads_width_by_height() {
        if !cfg!(any(debug_assertions, feature = "dev")) {
            assert_eq!(size_switch(Some("1008x669")), None);
            return;
        }
        assert_eq!(size_switch(Some("1008x669")), Some([1008.0, 669.0]));
        assert_eq!(size_switch(Some(" 1400 X 900 ")), Some([1400.0, 900.0]));
        for bad in ["", "1008", "1008x", "x669", "wide", "100x669", "1008x5000"] {
            assert_eq!(size_switch(Some(bad)), None, "{bad:?}");
        }
        // Smaller than the reference screen, a page's content is cut off.
        for small in ["1007x669", "1008x668", "200x200"] {
            assert_eq!(size_switch(Some(small)), None, "{small:?}");
        }
        assert_eq!(size_switch(None), None);
    }

    #[test]
    fn the_smallest_size_stays_unless_a_smaller_one_is_asked() {
        let default = [metrics::CLIENT_W, metrics::CLIENT_H];
        assert_eq!(window_size(None), (default, default));
        assert_eq!(
            window_size(Some([1400.0, 900.0])),
            ([1400.0, 900.0], default)
        );
        assert_eq!(
            window_size(Some([1008.0, 669.0])),
            ([1008.0, 669.0], [1008.0, 669.0])
        );
    }
}
