//! Mister Cleaner's program, as a library: [`main`] reads the command line and runs the role it
//! asks for (the app's window, a developer's measurement, the crash monitor), as Mister Download
//! Manager's does. `main.rs` only calls it.

mod abilities;
mod app;
mod appicons;
mod bottom_bar;
mod caught;
mod cleaning;
#[cfg(windows)]
mod crash;
mod crashui;
mod facts;
#[cfg(windows)]
mod fit;
mod icons;
mod instance;
mod list;
mod metrics;
mod nav;
mod navlist;
mod notice;
mod nowindow;
mod own_changes;
mod own_places;
mod pages;
mod prefs;
mod registry;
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
    let mut args = std::env::args().skip(1);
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

/// The switch that runs the program as the change engine's restore point helper (never a window;
/// win32/changes.rs), where [`restore_points`] says so.
const RESTORE_POINT: &str = "--restore-point";

/// The developer's switch that writes System Info's pages as text (pages/sysinfo.rs `dump`).
const DUMP_SYSINFO: &str = "--dump-sysinfo";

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
    /// `--restore-point` in a Mister Cleaner that answers it to nobody: no act that takes a
    /// restore point first is there yet. Ends at once, never a window.
    Closed,
    /// The app's window (its own options: `--section`, `--theme`, `MCL_POS`, `MCL_THEME`,
    /// `MCL_SIZE`).
    App,
}

/// The role `args` (the whole command line, the program first) asks for: chosen by the first
/// argument alone, so what follows it (a restore point's description, say) never picks
/// another. The crash monitor is always started with its switch first (`mcl_crash`'s client).
fn role(args: &[String]) -> Role {
    role_with(args, restore_points())
}

/// Whether the restore point helper answers: while an act that asks for one is there for people.
/// A debug or `dev` build has it for the tests in test machines.
const fn restore_points() -> bool {
    abilities::RESTORE_POINT || cfg!(any(debug_assertions, feature = "dev"))
}

/// [`role`], in a Mister Cleaner whose restore point helper answers or not.
fn role_with(args: &[String], restore_points: bool) -> Role {
    match args.get(1).map(String::as_str) {
        Some("--measure") if cfg!(windows) && args.len() >= 6 => Role::Measure,
        Some(CRASH_MONITOR) => Role::CrashMonitor,
        Some(RESTORE_POINT) if cfg!(windows) && restore_points => Role::RestorePoint,
        Some(RESTORE_POINT) if cfg!(windows) => Role::Closed,
        Some(DUMP_ICONS)
            if cfg!(all(windows, any(debug_assertions, feature = "dev"))) && args.len() >= 3 =>
        {
            Role::DumpIcons
        }
        Some(DUMP_SYSINFO)
            if cfg!(all(windows, any(debug_assertions, feature = "dev"))) && args.len() >= 3 =>
        {
            Role::DumpSysinfo
        }
        _ => Role::App,
    }
}

/// The desktop program (`main.rs`).
pub fn main() -> std::process::ExitCode {
    // Before anything else, whatever this start is.
    #[cfg(windows)]
    win32::first::step();
    #[cfg(windows)]
    let may_start = win32::first::may_start();
    let args: Vec<String> = std::env::args().collect();
    #[cfg(windows)]
    if let Err(no) = may_start {
        return refused(&no, role(&args));
    }
    match role(&args) {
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
        // As for a command line the helper doesn't take.
        Role::Closed => std::process::ExitCode::from(2),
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

/// A start that doesn't go on (win32/first.rs): the app says why in a plain message, a helper only
/// fails. Nothing was opened or written yet, so there is no log to name either.
#[cfg(windows)]
fn refused(no: &nowindow::NoWindow, role: Role) -> std::process::ExitCode {
    eprintln!("Error: {}", no.why);
    if role == Role::App
        && let Some(message) = show_message(nowindow::TITLE, &nowindow::words(no.cause, None))
    {
        message.wait();
    }
    std::process::ExitCode::FAILURE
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

/// Puts the new window inside its screen (#335). The zoom to draw with: `zoom`, or less where a page
/// wouldn't fit. Done once, at the start: a window that goes to another screen isn't fitted again.
#[cfg(windows)]
fn fitted(cc: &eframe::CreationContext<'_>, zoom: f32) -> f32 {
    win32::fit_to_screen(cc);
    let scale = cc.egui_ctx.native_pixels_per_point().unwrap_or(1.0) * zoom;
    let shrink = win32::client_size(cc).map_or(1.0, |s| fit::shrink(s.map(|n| n / scale)));
    if shrink < 1.0 {
        tracing::info!("a small screen: everything is drawn at {shrink:.2} of its size");
    }
    zoom * shrink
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
    let args: Vec<String> = std::env::args().skip(1).collect();
    let choice = theme::start_choice(&args, std::env::var("MCL_THEME").ok().as_deref())
        .or_else(|| prefs.theme())
        .unwrap_or_default();
    // Crash reports: the monitor beside this copy, and the report a crash left last time.
    #[cfg(windows)]
    if let Some(data) = &data {
        let started = crash::start(data, choice.dark(app::system_dark()));
        startup::tell_crash_reports(&mut prefs.bar, data, &started, !instance.denied());
    }
    // Taken by the window once it is made; still here for the message when it isn't.
    let inbox = Rc::new(RefCell::new(Some(instance.serve())));
    let asked = start_section().or_else(|| instance.start());
    let zoom = zoom();
    let (size, min) = window_size(size_switch(std::env::var("MCL_SIZE").ok().as_deref()));
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title(elevated()))
        .with_icon(Arc::new(window_icon()))
        .with_inner_size([size[0] * zoom, size[1] * zoom])
        .with_min_inner_size([min[0] * zoom, min[1] * zoom]);
    #[cfg_attr(not(windows), allow(unused))]
    let mut placed = false;
    // MCL_POS=x,y: where a test copy's window opens (tools/dev/shot.ps1 opens it off every
    // screen, not activated, so screenshots never disturb the desktop).
    if let Some((x, y)) = std::env::var("MCL_POS").ok().and_then(|v| {
        let (x, y) = v.split_once(',')?;
        Some((x.trim().parse::<f32>().ok()?, y.trim().parse::<f32>().ok()?))
    }) {
        viewport = viewport.with_position([x, y]).with_active(false);
        placed = true;
    }
    let options = eframe::NativeOptions {
        viewport,
        // Flat colours stay flat: dithering would change single pixels of every fill.
        dithering: false,
        // Windows' own OpenGL, which it has loaded by now (win32/first.rs).
        wgl_only: true,
        ..Default::default()
    };
    #[cfg(windows)]
    let ready = win32::first::before_the_window();
    #[cfg(not(windows))]
    let ready = Ok(());
    let (for_window, running) = (inbox.clone(), &instance);
    let make = move |up: nowindow::Up| {
        let create: eframe::AppCreator<'_> = Box::new(move |cc| {
            #[cfg(windows)]
            win32::title_bar(cc, choice.dark(app::system_dark()));
            cc.egui_ctx.set_fonts(fonts());
            // A test copy opens off every screen on purpose, at the size it was asked for.
            #[cfg(windows)]
            let zoom = if placed { zoom } else { fitted(cc, zoom) };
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
            #[cfg(windows)]
            win32::first::log_the_window_s();
            Ok(Box::new(shell))
        });
        eframe::run_native("Mister Cleaner", options, create)
    };
    let result = ready.and_then(|()| nowindow::open(make));
    if let Err(no) = &result {
        tracing::error!("the window ended with an error: {}", no.why);
        eprintln!("Error: {}", no.why);
    }
    // The window closed normally, or a message says why there is none: the crash monitor leaves
    // without a report.
    #[cfg(windows)]
    crash::clean_exit();
    prefs::after_the_window();
    #[cfg(windows)]
    if let Err(no) = &result {
        // The log is whole before the message names it.
        mcl_crash::logs::flush(startup::LOG_AT_THE_END);
        // A window that was up closed its inbox as it went.
        let inbox = inbox.take().unwrap_or_else(|| instance.serve());
        nowindow::tell(no, log.as_deref(), &inbox, |title, text| {
            show_message(title, text, win32::message::Icon::Error)
        });
    }
    (result, Some(instance))
}

/// The window's title: a copy started as administrator says so in front, as Windows' own command
/// windows do, so that it can be told from a normal one beside it.
fn title(elevated: bool) -> &'static str {
    match elevated {
        true => "Administrator: Mister Cleaner",
        false => "Mister Cleaner",
    }
}

fn elevated() -> bool {
    #[cfg(windows)]
    let elevated = win32::is_elevated() == Some(true);
    #[cfg(not(windows))]
    let elevated = false;
    elevated
}

/// The message on the screen (win32/message.rs), when somebody can see it there. A test copy
/// (`MCL_NO_FOREGROUND`) only logs its text: it opens nothing in front of the person at the
/// computer.
#[cfg(windows)]
fn show_message(
    title: &str,
    text: &str,
    icon: win32::message::Icon,
) -> Option<win32::message::MessageBox> {
    if !instance::foreground_allowed() {
        tracing::info!("a message left out (MCL_NO_FOREGROUND, a test copy): {text:?}");
        return None;
    }
    if !win32::message::can_be_seen() {
        tracing::warn!("no message: this copy runs where nobody sees a window (a service?)");
        return None;
    }
    tracing::info!("a message says why there is no window");
    win32::message::open(title, text, icon)
        .inspect_err(|e| tracing::error!("the message can't be shown ({e})"))
        .ok()
}

/// Say `text` in a message, for a launch that ends without a window (instance.rs), and wait until
/// it is closed.
fn say(text: &str) {
    // For the tests, which see no box.
    #[cfg(test)]
    println!("@@SAYS:{text:?}");
    #[cfg(windows)]
    nowindow::say(text, |title, text| {
        show_message(title, text, win32::message::Icon::Information)
    });
    #[cfg(not(windows))]
    eprintln!("{text}");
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
/// offered before; or, for `MCL_CRASH_TEST=report` or `report-admin`, a made-up one.
fn report_to_offer(data: &std::path::Path) -> Option<crashui::Offer> {
    let crashes = mcl_crash::report::crashes_dir(data);
    #[cfg(windows)]
    if let Some(test @ (crash::Test::Report | crash::Test::ReportAdmin)) = crash::test() {
        let closed = test == crash::Test::ReportAdmin;
        return Some(crashui::example(&crashes, closed));
    }
    crashui::take_offer(&crashes).map(|(report, more)| crashui::Offer::new(report, more))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two kinds of copy can run side by side: which is which is in the title.
    #[test]
    fn the_title_says_which_copy_runs_as_administrator() {
        assert_eq!(title(false), "Mister Cleaner");
        assert_eq!(title(true), "Administrator: Mister Cleaner");
    }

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
    }

    /// Typed by somebody, the helper would make a restore point, and Windows may drop the oldest one
    /// for it: not in a Mister Cleaner that has nothing to take one for.
    #[test]
    fn a_restore_point_is_made_for_nobody_until_an_act_needs_one() {
        let line = |s: &str| -> Vec<String> {
            let mut args = vec!["mistercleaner.exe".to_string()];
            args.extend(s.split(' ').map(str::to_string));
            args
        };
        let (closed, open) = if cfg!(windows) {
            (Role::Closed, Role::RestorePoint)
        } else {
            (Role::App, Role::App)
        };
        for text in ["--restore-point Mister Cleaner", "--restore-point"] {
            assert_eq!(role_with(&line(text), false), closed, "{text}");
            assert_eq!(role_with(&line(text), true), open, "{text}");
        }
        // Nothing else depends on it.
        assert_eq!(
            role_with(&line("--crash-monitor"), false),
            Role::CrashMonitor
        );
        assert_eq!(role_with(&line("--section custom"), false), Role::App);
        // What a build people get does.
        use abilities::{CLEAN, FIX_REGISTRY, UNINSTALL};
        let acts = CLEAN || FIX_REGISTRY || UNINSTALL;
        let tests = cfg!(any(debug_assertions, feature = "dev"));
        assert_eq!(restore_points(), acts || tests);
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
