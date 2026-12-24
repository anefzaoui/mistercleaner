//! What the page knows of the drives, and the reading of one on a thread of its own.
//!
//! The drives are made up ([`mcl_defrag::made_up`]): a real one is read by the app's helper for jobs
//! that need an administrator, once there is one. Then this file asks it, and nothing else changes.

use std::sync::Arc;
use std::time::{Duration, Instant};

use mcl_defrag::made_up;
use mcl_defrag::{Analysis, Drive, No, Plan, Progress, Stay, Stop, analyze, plan};

use crate::appicons::{Kind, Known};
use crate::tools::reading::{News, Reading, Stands, THREADS};

/// A drive that was read.
pub struct Done {
    pub analysis: Analysis,
    pub plan: Result<Plan, No>,
    /// What the plan has for each fragmented file: none when it would be joined.
    pub stays: Vec<Option<Stay>>,
    /// Each fragmented file's icon.
    pub icons: Vec<Known>,
    /// The largest fragmented file, in bytes.
    pub largest: u64,
}

impl Done {
    pub fn new(drive: &Drive, analysis: Analysis) -> Done {
        let plan = plan(drive, &analysis);
        let mut stays = vec![None; analysis.fragmented.len()];
        if let Ok(p) = &plan {
            for (i, why) in &p.stay {
                stays[*i] = Some(*why);
            }
        }
        let files = &analysis.fragmented;
        Done {
            icons: files.iter().map(|f| icon(&f.path)).collect(),
            largest: files.iter().map(|f| f.size).max().unwrap_or(0),
            plan,
            stays,
            analysis,
        }
    }
}

/// A made-up file's icon, ours for its kind: there is no file whose own could be read, and nothing on
/// this PC is looked at for it.
fn icon(path: &str) -> Known {
    let name = path.rsplit('\\').next().unwrap_or(path);
    let ending = name.rsplit('.').next().unwrap_or_default();
    Known {
        name: name.to_owned(),
        kind: match ending {
            "mp4" | "mkv" | "wav" | "flac" | "tif" | "raw" => Kind::MediaPlayer,
            "pak" => Kind::GameLauncher,
            "zip" | "7z" | "tar" => Kind::Archiver,
            "pdf" | "xlsx" | "docx" | "pst" => Kind::Office,
            "csv" | "step" | "db" => Kind::Developer,
            "sys" | "vhdx" | "img" => Kind::SystemTool,
            _ => Kind::App,
        },
        ..Known::default()
    }
}

/// How a drive stands.
#[derive(Clone, Default)]
pub enum Look {
    #[default]
    NotYet,
    Reading(Progress),
    /// The person ended it.
    Stopped,
    Failed(Why),
    Done(Arc<Done>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    Late,
    Stop(Stop),
    /// A fault of ours; the log has it.
    Ours,
}

/// What a thread has to tell.
enum Found {
    Drives(Vec<Drive>),
    Read(Result<Box<Done>, Stop>),
}

type Work = Reading<Found, Progress>;

#[derive(Default)]
pub struct Drives {
    pub list: Vec<Drive>,
    pub looks: Vec<Look>,
    /// Whether the list was asked for, and whether it came.
    asked: bool,
    listing: Option<Work>,
    /// The drive being read, by its place.
    reading: Option<(usize, Work)>,
}

impl Drives {
    /// Whether the list is still to come.
    pub fn waiting(&self) -> bool {
        self.listing.is_some()
    }

    /// The drive being read.
    pub fn busy(&self) -> Option<usize> {
        self.reading.as_ref().map(|r| r.0)
    }

    /// Asks for the list the first time, and takes in what the threads have told. Whether something
    /// changed.
    pub fn update(&mut self, ctx: &egui::Context) -> bool {
        if !self.asked {
            self.asked = true;
            let list = |tell: &dyn Fn(News<Found, Progress>) -> bool| {
                let drives = made_up::drives().iter().map(|m| m.drive.clone());
                tell(News::Rows(Found::Drives(drives.collect())));
            };
            self.listing = Reading::start(&THREADS, Instant::now(), list, wake(ctx));
        }
        let mut changed = false;
        if let Some(work) = &mut self.listing {
            let (news, stands) = work.look(Instant::now());
            for n in news {
                if let News::Rows(Found::Drives(list)) = n {
                    self.set(list);
                    changed = true;
                }
            }
            if stands != Stands::Reading {
                self.listing = None;
            }
        }
        if let Some((at, work)) = &mut self.reading {
            let (news, stands) = work.look(Instant::now());
            let look = &mut self.looks[*at];
            for n in news {
                changed = true;
                *look = match n {
                    News::Detail(_, p) => Look::Reading(p),
                    News::Rows(Found::Read(Ok(done))) => Look::Done(Arc::from(done)),
                    News::Rows(Found::Read(Err(why))) => Look::Failed(Why::Stop(why)),
                    News::Rows(Found::Drives(_)) => continue,
                };
            }
            if stands != Stands::Reading {
                // It ended without a result.
                if matches!(look, Look::Reading(_)) {
                    changed = true;
                    *look = Look::Failed(if stands == Stands::Late {
                        Why::Late
                    } else {
                        Why::Ours
                    });
                }
                self.reading = None;
            }
        }
        if self.listing.is_some() || self.reading.is_some() {
            // The limit passes without news to wake the window.
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        changed
    }

    pub fn set(&mut self, list: Vec<Drive>) {
        self.looks = vec![Look::NotYet; list.len()];
        self.list = list;
        self.asked = true;
    }

    /// Reads drive `at`, unless another one is being read.
    pub fn read(&mut self, at: usize, ctx: &egui::Context) {
        let Some(drive) = self.list.get(at).cloned() else {
            return;
        };
        if self.reading.is_some() {
            return;
        }
        let work = move |tell: &dyn Fn(News<Found, Progress>) -> bool| {
            let read = read(&drive, &mut |p| tell(News::Detail(at, p)));
            // Nobody listens to one that was cancelled.
            tell(News::Rows(Found::Read(read.map(Box::new))));
        };
        let start = Progress {
            files: 0,
            clusters: 0,
            of: 0,
        };
        self.reading =
            Reading::start(&THREADS, Instant::now(), work, wake(ctx)).map(|work| (at, work));
        self.looks[at] = if self.reading.is_some() {
            Look::Reading(start)
        } else {
            Look::Failed(Why::Late)
        };
    }

    /// Ends the reading: its thread hears it at its next step, since nobody listens any more.
    pub fn cancel(&mut self) {
        if let Some((at, _)) = self.reading.take() {
            self.looks[at] = Look::Stopped;
        }
    }
}

fn wake(ctx: &egui::Context) -> impl Fn() + Send + 'static {
    let ctx = ctx.clone();
    move || ctx.request_repaint()
}

/// Reads a made-up drive.
pub fn read(drive: &Drive, go_on: &mut dyn FnMut(Progress) -> bool) -> Result<Done, Stop> {
    let made = made_up::drives()
        .iter()
        .find(|m| m.drive.name == drive.name);
    // ERROR_FILE_NOT_FOUND: no such drive.
    let made = made.ok_or(Stop::Windows(2))?;
    Ok(Done::new(drive, analyze(&*made.disk, go_on)?))
}
