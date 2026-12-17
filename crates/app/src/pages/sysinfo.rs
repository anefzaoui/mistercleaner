//! System Info (#77): the app's own sub-page list on the left (as Tools and Options), the
//! picked category on the right, drawn by the one facts view (facts.rs) from the page
//! mcl-sysinfo builds. Its colours and fonts are the rest of the app's; it is checked against
//! our own design, not against a reference screen.
//!
//! Facts are read when System Info first opens: the quick ones at once (registry, one call
//! each), the CPU's on a thread of its own (pinning a thread to each processor and sampling the
//! clocks take a few hundred milliseconds), so the window never waits.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use egui::{Rect, Ui};
use mcl_sysinfo::Page;
use mcl_sysinfo::cpu::{self, CpuFacts};
use mcl_sysinfo::summary::{self, Basics};

use super::PageState;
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
    pub view: facts::View,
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
        let cpu = self.cpu.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if cpu.is_some() && !self.cpu_in_pages {
            self.pages.clear();
            self.cpu_in_pages = true;
        }
        let basics = self.basics.clone().unwrap_or_default();
        self.pages
            .entry(id.to_string())
            .or_insert_with(|| {
                Arc::new(match id {
                    "summary" => summary::page(&basics, cpu.as_ref()),
                    "cpu" => match &cpu {
                        Some(f) => cpu::page(f),
                        None => reading("cpu", "CPU"),
                    },
                    other => summary::interim_page(other, &basics),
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
    let icon = |id: &str| {
        SYSINFO
            .iter()
            .position(|p| p.id == id)
            .and_then(|i| crate::icons::page(Section::SysInfo, i))
    };
    match facts::show(ui, body, &model, &mut st.sysinfo.view, &icon) {
        Some(Asked::Open(id)) => SYSINFO.iter().position(|p| p.id == id).or(picked),
        None => picked,
    }
}
