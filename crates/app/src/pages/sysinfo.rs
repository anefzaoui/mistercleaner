//! System Info (#77): the app's own sub-page list on the left (as Tools and Options), the
//! picked category on the right, drawn by the one facts view (facts.rs) from the page
//! mcl-sysinfo builds. Its colours and fonts are the rest of the app's; it is checked against
//! our own design, not against a reference screen.
//!
//! Facts are read when System Info first opens: the quick ones at once (registry, one call
//! each), the CPU's on a thread of its own (pinning a thread to each processor and sampling the
//! clocks take a few hundred milliseconds), so the window never waits.
//!
//! Each item's values (a drive's free space, memory in use, the cores' clocks and loads, an
//! adapter's load and memory, a connection's rates) are read again about once a second by a
//! thread of their own, only while System Info is on screen, and the pages are built again from
//! each sample.
//!
//! Every item the pages list (a drive, an adapter, the processor) shows its own icon as Windows
//! has it (#87), read off the UI thread at the display's pixel size and kept.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Rect, Ui};
use mcl_sysinfo::Page;
use mcl_sysinfo::cpu::{self, CpuFacts};
use mcl_sysinfo::live::Live;
use mcl_sysinfo::summary::{self, Basics};

use super::PageState;
use crate::appicons::{Known, Stock};
use crate::facts::{self, Asked};
use crate::nav::{SYSINFO, Section};

/// What System Info has read, its pages, and its view.
#[derive(Default)]
pub struct State {
    basics: Option<Basics>,
    cpu: Arc<Mutex<Option<CpuFacts>>>,
    cpu_started: bool,
    /// Pages built from what has been read, by category id; built again when the CPU's facts
    /// arrive.
    pages: HashMap<String, Arc<Page>>,
    cpu_in_pages: bool,
    live: Sampler,
    /// The live sample the pages were built from.
    live_in_pages: u64,
    icons: ItemIcons,
    pub view: facts::View,
}

/// An icon's key and its size in pixels.
type IconKey = (String, u32);
/// The icons the reader threads have read: the pixels, or `None` when Windows has no icon.
type IconsRead = Arc<Mutex<HashMap<IconKey, Option<egui::ColorImage>>>>;

/// The listed items' own icons, by key and pixel size.
#[derive(Default)]
struct ItemIcons {
    read: IconsRead,
    asked: HashSet<IconKey>,
    textures: HashMap<IconKey, Option<egui::TextureHandle>>,
    /// The one thread that reads them, one after another (with a thread per icon, drives'
    /// icons went missing now and then).
    reader: Option<std::sync::mpsc::Sender<IconKey>>,
}

impl ItemIcons {
    /// Item `key`'s icon at 16 points on this display: once read, else asks for it.
    fn get(&mut self, ctx: &egui::Context, key: &str) -> Option<egui::TextureHandle> {
        let px = (16.0 * ctx.pixels_per_point()).round().max(1.0) as u32;
        let k = (key.to_string(), px);
        if let Some(t) = self.textures.get(&k) {
            return t.clone();
        }
        let ready = self
            .read
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&k);
        if let Some(image) = ready {
            let t = image.map(|i| {
                ctx.load_texture(
                    format!("item-icon:{key}:{px}"),
                    i,
                    egui::TextureOptions::LINEAR,
                )
            });
            self.textures.insert(k, t.clone());
            return t;
        }
        if self.asked.insert(k.clone()) {
            #[cfg(windows)]
            {
                if self.reader.is_none() {
                    self.reader = self.start_reader(ctx);
                }
                if let Some(tx) = &self.reader {
                    // The thread only ends with the window, when nothing asks any more.
                    let _ = tx.send(k);
                }
            }
        }
        None
    }

    /// Starts the thread that reads the icons asked for.
    #[cfg(windows)]
    fn start_reader(&self, ctx: &egui::Context) -> Option<std::sync::mpsc::Sender<IconKey>> {
        let (tx, rx) = std::sync::mpsc::channel::<IconKey>();
        let slot = self.read.clone();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("sysinfo-icons".into())
            .spawn(move || {
                for k in rx {
                    let image = crate::win32::device_icon(&k.0, k.1).map(|(w, h, rgba)| {
                        egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba)
                    });
                    slot.lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .insert(k, image);
                    ctx.request_repaint();
                }
            });
        match spawned {
            Ok(_) => Some(tx),
            Err(e) => {
                tracing::warn!("System Info couldn't start reading icons: {e}");
                None
            }
        }
    }
}

/// How often the live values are read, and how long after System Info was last drawn their
/// thread stops.
const SAMPLE_EVERY: Duration = Duration::from_secs(1);
const STOP_AFTER: Duration = Duration::from_secs(2);

/// What the live values' thread and the window share.
struct LiveShared {
    /// The latest sample, and its number (0: none yet).
    latest: Mutex<(u64, Option<Live>)>,
    /// When System Info was last drawn.
    seen: Mutex<Instant>,
    running: AtomicBool,
}

impl Default for LiveShared {
    fn default() -> Self {
        LiveShared {
            latest: Mutex::new((0, None)),
            seen: Mutex::new(Instant::now()),
            running: AtomicBool::new(false),
        }
    }
}

/// The live values' thread: started when System Info is drawn, stopped once it is not.
#[derive(Default)]
struct Sampler {
    shared: Arc<LiveShared>,
}

impl Sampler {
    /// System Info is on screen: keeps the thread going (starts it if it stopped).
    fn seen(&self, ctx: &egui::Context) {
        *self.shared.seen.lock().unwrap_or_else(|e| e.into_inner()) = Instant::now();
        // Drawn again within a second even when nothing else asks, so a thread that stopped
        // just before is started again.
        ctx.request_repaint_after(SAMPLE_EVERY);
        if self.shared.running.swap(true, Ordering::AcqRel) {
            return;
        }
        #[cfg(windows)]
        {
            let shared = self.shared.clone();
            let ctx = ctx.clone();
            let spawned = std::thread::Builder::new()
                .name("sysinfo-live".into())
                .spawn(move || {
                    let mut reader = crate::win32::LiveReader::new();
                    loop {
                        let idle = shared
                            .seen
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .elapsed();
                        if idle > STOP_AFTER {
                            shared.running.store(false, Ordering::Release);
                            break;
                        }
                        let now = reader.sample();
                        {
                            let mut l = shared.latest.lock().unwrap_or_else(|e| e.into_inner());
                            l.0 += 1;
                            l.1 = Some(now);
                        }
                        ctx.request_repaint();
                        std::thread::sleep(SAMPLE_EVERY);
                    }
                });
            if let Err(e) = spawned {
                self.shared.running.store(false, Ordering::Release);
                tracing::warn!("System Info couldn't start reading its live values: {e}");
            }
        }
    }

    /// The latest sample and its number.
    fn latest(&self) -> (u64, Option<Live>) {
        self.shared
            .latest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl State {
    /// Starts reading, once.
    fn start(&mut self, ctx: &egui::Context) {
        if self.basics.is_none() {
            #[cfg(windows)]
            {
                self.basics = Some(crate::win32::basics());
            }
            #[cfg(not(windows))]
            {
                // Mister Cleaner reads Windows only.
                self.basics = Some(Basics::default());
            }
        }
        if !self.cpu_started {
            self.cpu_started = true;
            #[cfg(windows)]
            {
                let slot = self.cpu.clone();
                let ctx = ctx.clone();
                let spawned = std::thread::Builder::new()
                    .name("sysinfo-cpu".into())
                    .spawn(move || {
                        let f = cpu::read(&crate::win32::CpuWin, &mcl_sysinfo::cpuid::Native);
                        *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
                        ctx.request_repaint();
                    });
                if let Err(e) = spawned {
                    tracing::warn!("System Info couldn't start reading the CPU: {e}");
                }
            }
            #[cfg(not(windows))]
            let _ = ctx;
        }
    }

    /// Category `id`'s page, from what has been read so far.
    fn page(&mut self, ctx: &egui::Context, id: &str) -> Arc<Page> {
        self.start(ctx);
        self.live.seen(ctx);
        let mut cpu = self.cpu.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if cpu.is_some() && !self.cpu_in_pages {
            self.pages.clear();
            self.cpu_in_pages = true;
        }
        let (n, live) = self.live.latest();
        if n != self.live_in_pages {
            self.pages.clear();
            self.live_in_pages = n;
        }
        if let (Some(f), Some(l)) = (cpu.as_mut(), live.as_ref()) {
            f.apply_live(l);
        }
        let basics = self.basics.clone().unwrap_or_default();
        self.pages
            .entry(id.to_string())
            .or_insert_with(|| {
                Arc::new(match id {
                    "summary" => summary::page(&basics, cpu.as_ref(), live.as_ref()),
                    "cpu" => match &cpu {
                        Some(f) => cpu::page(f),
                        None => reading("cpu", "CPU"),
                    },
                    other => summary::interim_page(other, &basics, cpu.as_ref(), live.as_ref()),
                })
            })
            .clone()
    }
}

/// A page whose facts are still being read.
fn reading(id: &str, title: &str) -> Page {
    Page {
        id: id.into(),
        title: title.into(),
        sections: vec![
            mcl_sysinfo::Section::new("Overview")
                .row(mcl_sysinfo::Row::missing("Processor", summary::READING)),
        ],
    }
}

pub fn sysinfo(ui: &mut Ui, r: Rect, page: usize, st: &mut PageState) -> Option<usize> {
    let (picked, body) = super::subnav(ui, r, Section::SysInfo, page);
    let at = picked.unwrap_or(page);
    let model = st.sysinfo.page(ui.ctx(), SYSINFO[at].id);
    let icon = |id: &str| crate::icons::page(Section::SysInfo, id);
    let ctx = ui.ctx().clone();
    let icons = &mut st.sysinfo.icons;
    let mut item_icon = |key: &str| icons.get(&ctx, key);
    match facts::show(
        ui,
        body,
        &model,
        &mut st.sysinfo.view,
        &icon,
        &mut item_icon,
    ) {
        Some(Asked::Open(id)) => SYSINFO.iter().position(|p| p.id == id).or(picked),
        None => picked,
    }
}

/// What the shared icon layer needs to find a listed item's own icon, from the key mcl-sysinfo
/// gives the item: a device by its instance id (its class's icon when it has none), a device
/// class by its GUID, a drive letter by the shell's fixed-drive icon. A drive's own icon would
/// come from the drive's folder, which its `autorun.inf` may point anywhere; the icon layer never
/// asks the shell for a folder's icon.
fn item_known(key: &str) -> Option<Known> {
    let mut k = Known::default();
    if let Some(id) = key.strip_prefix("device:") {
        k.device = Some(id.to_string());
    } else if let Some(g) = key.strip_prefix("class:") {
        k.device_class = Some(u128::from_str_radix(&g.replace('-', ""), 16).ok()?);
    } else if key.starts_with("volume:") {
        k.stock = Some(Stock::DriveFixed);
    } else {
        return None;
    }
    Some(k)
}
