//! One running copy (#41), as Mister Download Manager's: a second launch hands its command line
//! (`/show <section>`, `/exit`, or nothing) to the running copy over mcl-ipc's channel and ends;
//! the running copy takes it at its next frame. `/show` selects the section and brings the window
//! forward; a plain second launch brings it forward only; `/exit` closes it.

use std::sync::mpsc::Receiver;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use crate::nav;

/// How long a launch that lost the race to be the running copy keeps handing its command over
/// (the winner opens its channel within it).
const HANDOVER_WAIT: Duration = Duration::from_secs(10);

/// What this launch is.
pub enum Claim {
    /// Another copy runs and was handed this launch's command (or `/exit` found none running):
    /// this launch ends.
    Ends,
    /// This copy is the running one.
    Runs(Instance),
}

/// The running copy: it holds the lock on `instance.lock` for as long as it lives.
pub struct Instance {
    /// None without a data folder (every place refused): no lock and no channel, the app runs on
    /// its own.
    lock: Option<std::fs::File>,
    /// This launch's own command (`/show <section>` or `--section`: where the window opens).
    cmd: Option<mcl_ipc::Command>,
}

/// Become the running copy, or hand this launch's command line to the one that runs.
pub fn claim() -> Claim {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = mcl_ipc::parse_args(&args);
    if mcl_ipc::data_dir().is_none() {
        return Claim::Runs(Instance { lock: None, cmd });
    }
    // A second launch, just started by the user, passes its right to the foreground on to the
    // running copy, so Windows lets that window come forward with no trick.
    #[cfg(windows)]
    if foreground_allowed()
        && let Some(pid) = mcl_ipc::app_pid()
    {
        crate::win32::allow_foreground(pid);
    }
    // Every attempt carries one id: the running copy takes the command once, however many
    // attempts reach it.
    let handover = mcl_ipc::Handover::new(cmd.clone().unwrap_or_default());
    let exit = cmd.as_ref().is_some_and(|c| c.exit);
    if handover.send().is_ok() {
        return Claim::Ends;
    }
    // No copy answered. Only one launch becomes the running copy (two started together both get
    // here); the other hands its command over once the winner listens.
    let Some(lock) = mcl_ipc::instance_lock() else {
        let _ = if exit {
            // Until it has it, or has quit (the lock free again: an earlier attempt reached it,
            // its answer didn't come back).
            handover.send_while(HANDOVER_WAIT, || mcl_ipc::instance_lock().is_none())
        } else {
            handover.send_waiting(HANDOVER_WAIT)
        };
        return Claim::Ends;
    };
    // `/exit` starts nothing when no copy runs.
    if exit {
        return Claim::Ends;
    }
    #[cfg(windows)]
    crate::win32::mark_running();
    Claim::Runs(Instance {
        lock: Some(lock),
        cmd,
    })
}

impl Instance {
    /// The section this launch asked for (`/show <section>`, `--section <section>`), if known.
    pub fn start(&self) -> Option<(nav::Section, Option<String>)> {
        nav::target(self.cmd.as_ref()?.show.as_deref()?)
    }

    /// The command channel, opened before the window: what comes before the first frame waits in
    /// it. The window is woken for each command once it exists ([`Inbox::window_is`]). Without a
    /// channel the app still works; second launches just can't reach it.
    pub fn serve(&self) -> Inbox {
        let (tx, rx) = std::sync::mpsc::channel();
        let ctx: Arc<OnceLock<egui::Context>> = Arc::default();
        if self.lock.is_some() {
            let window = ctx.clone();
            let wake = move || {
                if let Some(ctx) = window.get() {
                    ctx.request_repaint_of(egui::ViewportId::ROOT);
                }
            };
            if let Err(e) = mcl_ipc::serve(tx, wake) {
                tracing::warn!("command channel not opened ({e}): second launches can't reach it");
            }
        }
        Inbox { rx, ctx }
    }
}

/// The commands second launches handed over, for the window.
pub struct Inbox {
    rx: Receiver<mcl_ipc::Incoming>,
    ctx: Arc<OnceLock<egui::Context>>,
}

impl Inbox {
    /// The window exists: each command from now on wakes it.
    pub fn window_is(&self, ctx: &egui::Context) {
        let _ = self.ctx.set(ctx.clone());
    }
}

/// Whether the window may take the foreground for a second launch: always, except in a test
/// copy run with `MCL_NO_FOREGROUND=1` (read in debug builds and with the `dev` feature only),
/// whose hand-overs must not take the focus from the person at the computer.
fn foreground_allowed() -> bool {
    let test_switch = cfg!(any(debug_assertions, feature = "dev"))
        && std::env::var_os("MCL_NO_FOREGROUND").is_some_and(|v| v == "1");
    !test_switch
}

/// The main window with the commands second launches hand over: drained at each frame, before
/// the window is drawn. Everything else is the window's own ([`crate::app::App`]).
pub struct Shell {
    app: crate::app::App,
    inbox: Inbox,
}

impl Shell {
    pub fn new(app: crate::app::App, inbox: Inbox) -> Shell {
        Shell { app, inbox }
    }

    fn take(&mut self, cmd: mcl_ipc::Command, ctx: &egui::Context, frame: &eframe::Frame) {
        if cmd.exit {
            // Nothing of the window's needs saving yet; the settings store saves here once it
            // exists (#5).
            tracing::info!("a second launch asked to exit: closing");
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        match cmd.show.as_deref() {
            Some(asked) => match nav::target(asked) {
                Some((section, page)) => {
                    tracing::info!("a second launch asked for {asked}: shown");
                    self.app.select(section, page.as_deref());
                }
                None => tracing::warn!(
                    "a second launch asked for an unknown section ({:?}): the window comes \
                     forward only",
                    asked.chars().take(40).collect::<String>()
                ),
            },
            None => tracing::info!("a second launch: the window comes forward"),
        }
        if !foreground_allowed() {
            tracing::info!("coming forward left out (MCL_NO_FOREGROUND, a test copy)");
            return;
        }
        #[cfg(windows)]
        if !crate::win32::come_forward(frame) {
            tracing::info!("Windows kept the window in the background: its taskbar button flashes");
        }
        #[cfg(not(windows))]
        let _ = frame;
    }
}

impl eframe::App for Shell {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        while let Ok(inc) = self.inbox.rx.try_recv() {
            self.take(inc.cmd, ctx, frame);
        }
        self.app.logic(ctx, frame);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.app.ui(ui, frame);
    }

    // The rest is the window's, as it says.

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.app.save(storage);
    }

    fn on_exit(&mut self, gl: Option<&eframe::glow::Context>) {
        self.app.on_exit(gl);
    }

    fn auto_save_interval(&self) -> Duration {
        self.app.auto_save_interval()
    }

    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        self.app.clear_color(visuals)
    }

    fn persist_egui_memory(&self) -> bool {
        self.app.persist_egui_memory()
    }

    fn raw_input_hook(&mut self, ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.app.raw_input_hook(ctx, raw_input);
    }
}
