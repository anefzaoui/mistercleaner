//! What Debloat > Windows components knows of this Windows: its features and capabilities, read
//! on a thread of its own once per visit. Only reads.

use std::sync::Arc;
use std::time::Duration;

use mcl_debloat::components::{Components, Found};
use mcl_sysinfo::summary::Got;

use crate::pages::sysinfo::{Once, Slot};

/// How long the reading may take before the page says Windows didn't answer. The reader gives
/// each list less, so the one that came is shown.
pub const LIMIT: Duration = Duration::from_secs(60);

/// Where the page's facts come from: this PC, or made-up ones.
pub type Source = fn() -> Found;

fn source() -> Source {
    super::demo::source().unwrap_or(this_pc())
}

fn this_pc() -> Source {
    // A test never reads the PC it runs on: it gives its own source.
    #[cfg(all(windows, not(test)))]
    {
        crate::win32::components::found
    }
    #[cfg(any(not(windows), test))]
    {
        use mcl_debloat::components::Why;
        || Found {
            build: 0,
            edition: None,
            restart: false,
            features: Err(Why::Missing),
            packages: Err(Why::Missing),
        }
    }
}

/// The page's facts.
pub struct Facts {
    source: Source,
    list: Once<Arc<Components>>,
    /// The window's frame the page was last in: a later one without it means the page was left,
    /// and the next time is a new visit.
    drawn: Option<u64>,
}

impl Default for Facts {
    fn default() -> Self {
        Facts::from(source())
    }
}

/// The list as the page takes it.
#[derive(Clone)]
pub enum Now {
    Reading,
    Read(Arc<Components>),
    TimedOut,
    /// Its reader broke; the log says why.
    Failed,
}

impl Facts {
    pub fn from(source: Source) -> Facts {
        Facts {
            source,
            list: Once::default(),
            drawn: None,
        }
    }

    /// The page is drawn now: reads what isn't read yet on this visit, and says what is.
    pub fn now(&mut self, ctx: &egui::Context) -> Now {
        let frame = ctx.cumulative_pass_nr();
        if self.drawn.is_some_and(|last| frame > last + 1) {
            self.list.forget(LIMIT);
        }
        self.drawn = Some(frame);
        let source = self.source;
        self.list.start(ctx, "Windows components", move || {
            Arc::new(Components::new(source()))
        });
        let slot = self.list.now();
        match slot.got(LIMIT) {
            Got::Reading => {
                // The limit passes without anything else to wake the window.
                ctx.request_repaint_after(Duration::from_secs(1));
                Now::Reading
            }
            Got::TimedOut => Now::TimedOut,
            Got::Failed => Now::Failed,
            Got::Read(_) => match &slot {
                Slot::Read(list) => Now::Read(list.as_ref().clone()),
                _ => Now::Failed,
            },
        }
    }
}
