//! What Debloat > Apps knows of this account's apps: the list, read on a thread of its own once
//! per visit, then each app's size, measured after the list is shown. Only reads.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use mcl_debloat::apps::{Apps, Found, NoList, Package, Size};

use mcl_sysinfo::summary::Got;

use crate::pages::sysinfo::{Once, Slot};

/// How long the list may take before the page says Windows didn't answer.
pub const LIST_LIMIT: Duration = Duration::from_secs(20);
/// How long all the sizes together may take; the apps left then have none.
const SIZES_LIMIT: Duration = Duration::from_secs(120);
/// New sizes are shown this often, not one frame for each.
const SHOW_EVERY: Duration = Duration::from_millis(150);

/// The account's packages.
pub type ReadList = fn() -> Result<Found, NoList>;
/// One package's size; unknown when it can't be measured before the time given.
pub type ReadSize = fn(&Package, Instant) -> Size;

/// Where the page's facts come from: this PC, or made-up ones.
#[derive(Clone, Copy)]
pub struct Source {
    pub list: ReadList,
    pub size: ReadSize,
}

impl Default for Source {
    fn default() -> Self {
        if let Some(demo) = super::demo::source() {
            return demo;
        }
        // A test never reads the PC it runs on: it gives its own source.
        #[cfg(all(windows, not(test)))]
        {
            Source {
                list: crate::win32::apps::packages,
                size: folder_size,
            }
        }
        #[cfg(any(not(windows), test))]
        {
            Source {
                list: || Err(NoList::NoStore),
                size: |_, _| Size::Unknown,
            }
        }
    }
}

/// The sizes measured so far, by the packages' full names, and how often they changed.
#[derive(Default)]
struct Sizes {
    known: HashMap<String, Size>,
    changes: u64,
}

/// The page's facts.
pub struct Facts {
    source: Source,
    list: Once<Result<Apps, NoList>>,
    sizes: Arc<Mutex<Sizes>>,
    /// The list the sizes are of, and the number of its measuring: an older one stops.
    measured: Option<Arc<Result<Apps, NoList>>>,
    measuring: Arc<AtomicU64>,
    /// The window's frame the page was last in. A later one without it: the page was left, and
    /// the next time is a new visit. Never told by the clock: a window nothing happens in isn't
    /// drawn, and the list would go at the first move of the mouse after a pause.
    drawn: Option<u64>,
}

impl Default for Facts {
    fn default() -> Self {
        Facts {
            source: Source::default(),
            list: Once::default(),
            sizes: Arc::default(),
            measured: None,
            measuring: Arc::default(),
            drawn: None,
        }
    }
}

/// The list as the page takes it.
#[derive(Clone)]
pub enum Now {
    Reading,
    Apps(Arc<Result<Apps, NoList>>),
    TimedOut,
    /// Its reader broke; the log says why.
    Failed,
}

impl Facts {
    #[cfg(test)]
    pub fn from(source: Source) -> Facts {
        Facts {
            source,
            ..Facts::default()
        }
    }

    /// The page is drawn now: reads what isn't read yet on this visit, and says what is.
    pub fn now(&mut self, ctx: &egui::Context) -> Now {
        let frame = ctx.cumulative_pass_nr();
        if self.drawn.is_some_and(|last| frame > last + 1) {
            self.list.forget(LIST_LIMIT);
        }
        self.drawn = Some(frame);
        let list = self.source.list;
        self.list.start(ctx, "Store apps", move || {
            let read = list();
            if let Err(NoList::Failed(why)) = &read {
                tracing::warn!("Debloat: Windows gave no list of apps: {why}");
            }
            read.map(Apps::new)
        });
        let slot = self.list.now();
        match slot.got(LIST_LIMIT) {
            Got::Reading => {
                // The limit passes without anything else to wake the window.
                ctx.request_repaint_after(Duration::from_secs(1));
                Now::Reading
            }
            Got::TimedOut => Now::TimedOut,
            Got::Failed => Now::Failed,
            Got::Read(_) => {
                let Slot::Read(apps) = &slot else {
                    return Now::Failed;
                };
                self.measure(ctx, apps);
                Now::Apps(apps.clone())
            }
        }
    }

    /// Measures the apps of a list just read, in its order.
    fn measure(&mut self, ctx: &egui::Context, list: &Arc<Result<Apps, NoList>>) {
        if self.measured.as_ref().is_some_and(|m| Arc::ptr_eq(m, list)) {
            return;
        }
        self.measured = Some(list.clone());
        let number = self.measuring.fetch_add(1, Ordering::SeqCst) + 1;
        let newest = self.measuring.clone();
        let (list, sizes, ctx) = (list.clone(), self.sizes.clone(), ctx.clone());
        let size = self.source.size;
        let end = Instant::now() + SIZES_LIMIT;
        let spawned = std::thread::Builder::new()
            .name("debloat-sizes".into())
            .spawn(move || {
                #[cfg(windows)]
                crate::win32::quiet_thread_errors();
                let Ok(apps) = &*list else { return };
                let mut shown = Instant::now();
                for app in &apps.apps {
                    let p = &app.package;
                    // A package that can't be measured, or breaks the measuring, has no size.
                    let got = if Instant::now() < end {
                        crate::caught::catch(|| size(p, end)).unwrap_or(Size::Unknown)
                    } else {
                        Size::Unknown
                    };
                    let mut s = sizes.lock().unwrap_or_else(|e| e.into_inner());
                    if newest.load(Ordering::SeqCst) != number {
                        return;
                    }
                    s.known.insert(p.full_name.clone(), got);
                    s.changes += 1;
                    drop(s);
                    if shown.elapsed() > SHOW_EVERY {
                        shown = Instant::now();
                        ctx.request_repaint();
                    }
                }
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            tracing::warn!("Debloat couldn't start measuring the apps: {e}");
            let mut s = self.sizes.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(Ok(apps)) = self.measured.as_deref() {
                for a in &apps.apps {
                    s.known.insert(a.package.full_name.clone(), Size::Unknown);
                }
            }
            s.changes += 1;
        }
    }

    /// The size of the package `full_name`, as far as it is known.
    pub fn size(&self, full_name: &str) -> Size {
        let s = self.sizes.lock().unwrap_or_else(|e| e.into_inner());
        s.known.get(full_name).copied().unwrap_or_default()
    }

    /// Goes up with each new size: what was worked out from the sizes is out of date then.
    pub fn sizes_changed(&self) -> u64 {
        let s = self.sizes.lock().unwrap_or_else(|e| e.into_inner());
        s.changes
    }
}

/// The bytes of the files in a package's folder and the folders in it. Unknown when a part can't
/// be read (a sum without it would be wrong), the folder isn't on a drive of this PC, or `end`
/// has passed.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn folder_size(p: &Package, end: Instant) -> Size {
    let local = |f: &&Path| crate::appicons::is_local(f, &crate::appicons::Live);
    let Some(folder) = p.folder.as_deref().filter(local) else {
        return Size::Unknown;
    };
    match size_of(folder, end) {
        None => Size::Unknown,
        Some(n) if only_an_entry(folder) => Size::Entry(n),
        Some(n) => Size::Bytes(n),
    }
}

/// Whether the package in `folder` is only an app's entry in Windows: its manifest names the
/// programs it starts, and none of them is in the folder. Its size isn't the app's then.
fn only_an_entry(folder: &Path) -> bool {
    let xml = crate::appicons::Root::new(folder)
        .and_then(|root| root.manifest(&folder.join("AppxManifest.xml")));
    let programs = xml.map(|xml| programs(&xml)).unwrap_or_default();
    // A program that can't be looked for counts as there: nothing is claimed of it.
    !programs.is_empty()
        && programs.iter().all(|p| {
            crate::appicons::inside(folder, p).is_some_and(|p| matches!(p.try_exists(), Ok(false)))
        })
}

/// The programs a package's manifest starts: each `Application`'s `Executable`. None for a web
/// app, which names no program.
fn programs(xml: &str) -> Vec<String> {
    let mut found = Vec::new();
    for tag in xml.split("<Application ").skip(1) {
        let tag = tag.split('>').next().unwrap_or_default();
        if let Some(p) = crate::appicons::attribute(tag, "Executable") {
            found.push(p.trim().to_owned());
        }
    }
    found.retain(|p| !p.is_empty());
    found
}

/// [`folder_size`] of `folder`. A link below it isn't followed: what it leads to is elsewhere.
fn size_of(folder: &Path, end: Instant) -> Option<u64> {
    let mut total = 0u64;
    let mut left = vec![folder.to_path_buf()];
    while let Some(dir) = left.pop() {
        for entry in std::fs::read_dir(dir).ok()? {
            if Instant::now() > end {
                return None;
            }
            let entry = entry.ok()?;
            // Of the entry itself, never of what a link leads to.
            let about = entry.metadata().ok()?;
            if is_link(&about) {
                continue;
            }
            if about.is_dir() {
                left.push(entry.path());
            } else {
                total = total.saturating_add(about.len());
            }
        }
    }
    Some(total)
}

/// A link of any kind that leads elsewhere: a symbolic link or a junction. Other reparse points
/// (a compressed file's) are the file itself.
fn is_link(about: &std::fs::Metadata) -> bool {
    about.file_type().is_symlink()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(60)
    }

    #[test]
    fn a_folders_size_is_its_files_and_its_folders_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a"), [0; 1000]).unwrap();
        std::fs::create_dir_all(dir.path().join("b/c")).unwrap();
        std::fs::write(dir.path().join("b/c/d"), [0; 234]).unwrap();
        assert_eq!(size_of(dir.path(), soon()), Some(1234));
        assert_eq!(size_of(&dir.path().join("b/c"), soon()), Some(234));
        assert_eq!(size_of(&dir.path().join("none"), soon()), None);
        // Out of time: no size, never a part of one.
        let past = Instant::now() - Duration::from_millis(1);
        assert_eq!(size_of(dir.path(), past), None);
    }

    /// A junction inside the folder leads elsewhere: its files aren't the app's.
    #[cfg(windows)]
    #[test]
    fn a_link_inside_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let (app, other) = (dir.path().join("app"), dir.path().join("other"));
        std::fs::create_dir_all(&app).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(app.join("own"), [0; 10]).unwrap();
        std::fs::write(other.join("big"), [0; 5000]).unwrap();
        crate::appicons::tests::junction(&app.join("link"), &other);
        assert_eq!(std::fs::read(app.join("link/big")).unwrap().len(), 5000);
        assert_eq!(size_of(&app, soon()), Some(10));
    }

    /// Edge's package holds its entry and pictures; the program is under Program Files.
    #[cfg(windows)]
    #[test]
    fn a_package_without_its_program_is_only_an_entry() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let folder = PathBuf::from(folder.to_string_lossy().trim_start_matches(r"\\?\"));
        let manifest = |apps: &str| {
            let xml = format!("<Package><Applications>{apps}</Applications></Package>");
            std::fs::write(folder.join("AppxManifest.xml"), xml).unwrap();
        };
        manifest(r#"<Application Id="App" Executable="browser.exe" EntryPoint="X">"#);
        let p = Package {
            folder: Some(folder.clone()),
            ..Package::default()
        };
        assert!(matches!(folder_size(&p, soon()), Size::Entry(n) if n > 0));
        std::fs::write(folder.join("browser.exe"), [0; 10]).unwrap();
        assert!(matches!(folder_size(&p, soon()), Size::Bytes(_)));
        // One of two is there; a web app names none; a path out of the folder isn't looked at.
        manifest(
            r#"<Application Id="A" Executable="a.exe"/><Application Id="B" Executable="browser.exe"/>"#,
        );
        assert!(!only_an_entry(&folder));
        manifest(r#"<Application Id="A" StartPage="https://example.com/">"#);
        assert!(!only_an_entry(&folder));
        manifest(r#"<Application Id="A" Executable="..\none.exe">"#);
        assert!(!only_an_entry(&folder));
    }

    fn two() -> Result<Found, NoList> {
        Ok(["One", "Two"]
            .map(|n| Package {
                name: n.into(),
                full_name: format!("{n}_1"),
                ..Package::default()
            })
            .to_vec()
            .into())
    }

    /// Asks until `done`, as the window's frames do.
    fn until(f: &mut Facts, what: &str, done: impl Fn(&Now, &Facts) -> bool) -> Now {
        let ctx = egui::Context::default();
        let end = soon();
        loop {
            let now = f.now(&ctx);
            if done(&now, f) {
                return now;
            }
            assert!(Instant::now() < end, "never {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_list_comes_first_then_each_size() {
        let size: ReadSize = |p, _| match p.name.as_str() {
            "One" => Size::Bytes(7),
            _ => Size::Unknown,
        };
        let mut f = Facts::from(Source { list: two, size });
        assert_eq!(f.size("One_1"), Size::Measuring);
        let now = until(&mut f, "measured", |_, f| f.sizes_changed() == 2);
        let Now::Apps(list) = now else {
            panic!("no list")
        };
        assert_eq!(list.as_ref().as_ref().unwrap().apps.len(), 2);
        assert_eq!(f.size("One_1"), Size::Bytes(7));
        assert_eq!(f.size("Two_1"), Size::Unknown);
    }

    #[test]
    fn a_reader_that_breaks_is_told_from_no_store() {
        let size: ReadSize = |_, _| Size::Unknown;
        let broken: ReadList = || panic!("made up");
        let mut f = Facts::from(Source { list: broken, size });
        until(&mut f, "failed", |n, _| matches!(n, Now::Failed));
        let none: ReadList = || Err(NoList::NoStore);
        let mut f = Facts::from(Source { list: none, size });
        let now = until(&mut f, "read", |n, _| matches!(n, Now::Apps(_)));
        assert!(matches!(now, Now::Apps(l) if *l == Err(NoList::NoStore)));
    }

    #[test]
    fn a_measuring_that_breaks_leaves_that_app_without_a_size() {
        let size: ReadSize = |p, _| {
            if p.name == "One" {
                panic!("made up")
            } else {
                Size::Bytes(3)
            }
        };
        let mut f = Facts::from(Source { list: two, size });
        until(&mut f, "measured", |_, f| f.sizes_changed() == 2);
        assert_eq!(f.size("One_1"), Size::Unknown);
        assert_eq!(f.size("Two_1"), Size::Bytes(3));
    }

    /// One of the window's frames.
    fn frame(ctx: &egui::Context, ui: impl FnMut(&mut egui::Ui)) {
        let mut out = ctx.run_ui(egui::RawInput::default(), ui);
        out.textures_delta.clear();
    }

    /// The list in the window's next frame that has it, one at a time as the window draws them.
    fn frames(ctx: &egui::Context, f: &mut Facts) -> Arc<Result<Apps, NoList>> {
        let end = soon();
        loop {
            let mut now = Now::Reading;
            frame(ctx, |ui| now = f.now(ui.ctx()));
            if let Now::Apps(list) = now {
                return list;
            }
            assert!(Instant::now() < end, "never read");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The list stays while the page does, however long nothing is drawn; a frame without the
    /// page ends the visit.
    #[test]
    fn a_new_visit_reads_the_list_again_and_a_pause_does_not() {
        let size: ReadSize = |_, _| Size::Bytes(1);
        let mut f = Facts::from(Source { list: two, size });
        let ctx = egui::Context::default();
        let first = frames(&ctx, &mut f);
        // Longer than System Info's visits last (2 s): nothing was drawn, so nobody left.
        std::thread::sleep(Duration::from_millis(2100));
        assert!(Arc::ptr_eq(&first, &frames(&ctx, &mut f)));
        // Another page's frame.
        frame(&ctx, |_| {});
        let again = frames(&ctx, &mut f);
        assert!(!Arc::ptr_eq(&first, &again));
        assert!(Arc::ptr_eq(&again, &frames(&ctx, &mut f)));
    }
}
