//! The settings the app keeps between runs (#16), in mcl-settings' store: the theme picked in
//! Options > Settings, the section last gone to and Custom Clean's ticks. Each frame hands over
//! what changed; the store writes it on its own thread. What the person has to know about the file
//! goes to the bar above the page (notice.rs).
//!
//! What a run was started with (`--section`, `--theme`, `MCL_THEME`) is that run's, never saved:
//! only what the person picks is.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use mcl_ipc::OldFile;
use mcl_settings::{Document, LastCall, MOST_TICKS, NoTicks, Object, Settings, Store, carry};

use crate::cleaning::ticks;
use crate::instance::Instance;
use crate::nav;
use crate::notice::{About, Act, Asked, Bar, Notice};
use crate::theme::Choice;

/// Whether changes are kept, for the controls to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    Yes,
    /// Not in this run.
    No,
    /// The last save failed; it is tried again.
    NotYet,
}

/// How long the end of the session waits for the settings, each time Windows tells of it: it gives
/// a window about five seconds in all, and a disk that takes longer is not waited for.
const AT_SESSION_END: Duration = Duration::from_secs(1);

/// The running copy's settings, for [`session_ends`].
static LAST_CALL: Mutex<Option<LastCall>> = Mutex::new(None);

/// Windows ends the session (`true`; win32.rs): what waits to be saved is saved now, since Windows
/// ends the process without closing the window first.
fn session_ends(ending: bool) {
    let last = LAST_CALL.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if ending
        && let Some(last) = last
        && !last.save(AT_SESSION_END)
    {
        tracing::warn!("the last changes to the settings weren't saved before the session's end");
    }
}

/// What "Start with new settings" does, under a notice that has it.
const WAY_OUT: &str = "Or start with new settings: the old files are kept, under other names.";

/// What became of the settings of a data folder set aside ([`Prefs::carry_over`]), for the note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Carried {
    /// It had none.
    None,
    /// Not taken over: the new folder has settings already, which are used.
    Kept,
    /// Not taken over: why.
    Left(String),
    Over {
        /// What was, in the note's words.
        what: Vec<&'static str>,
        /// Looking for updates was off, and is on again.
        updates_on: bool,
        /// It had other settings, or a value this version doesn't have.
        others: bool,
    },
}

/// A developer's copy: it never asks for an administrator's rights.
const FROM_SOURCE: bool = cfg!(any(debug_assertions, feature = "dev"));

fn elevated() -> bool {
    #[cfg(windows)]
    let elevated = crate::win32::is_elevated() == Some(true);
    #[cfg(not(windows))]
    let elevated = false;
    elevated
}

#[derive(Default)]
pub struct Prefs {
    /// None in a copy that may not be the only one running, and in tests that need none.
    store: Option<Store<Settings>>,
    /// Without a store: the settings as another copy saved them, to use and never to save.
    looked: Option<Settings>,
    /// Custom Clean's ticks in the file are left as they are, whatever is ticked in this run.
    ticks_stay: bool,
    /// The bar above the page.
    pub bar: Bar,
    /// The section as last seen: a change of it is the person's.
    seen: Option<String>,
    /// The last save failed, and no later one worked.
    unsaved: bool,
    /// Without a store, whether that is said (not in tests).
    without: bool,
}

impl Prefs {
    /// The settings in the data folder, for `instance`: only the one running copy, which holds
    /// the lock, opens the store (two would write over each other's changes). A second launch
    /// ends before this, a helper process never has an [`Instance`], and a copy that runs without
    /// the lock keeps the defaults and says so.
    pub fn open(instance: &Instance) -> Prefs {
        if instance.denied()
            && !elevated()
            && let Some(data) = mcl_ipc::data_dir()
        {
            return Prefs::without_rights(&data, FROM_SOURCE);
        }
        let only = instance.alone().is_none();
        match only.then(mcl_ipc::data_dir).flatten() {
            Some(data) => Prefs::with(Store::open(&data)),
            None => Prefs::without_store(),
        }
    }

    /// The settings `store` holds (tests hand over one on a folder of theirs).
    pub fn with(store: Store<Settings>) -> Prefs {
        let mut prefs = Prefs::default();
        if let Some(text) = store.report().notice(store.path()) {
            let act = store.report().read_only.then_some(Act::StartFresh);
            prefs.bar.put(Notice {
                about: About::Found,
                text,
                hint: act.map(|_| WAY_OUT),
                act,
            });
        }
        let earlier = store.report().source.is_earlier(store.path());
        let path = store.path().to_path_buf();
        prefs.store = Some(store);
        prefs.check_ticks(earlier, &path);
        prefs
    }

    fn without_store() -> Prefs {
        let mut prefs = Prefs {
            without: true,
            ..Prefs::default()
        };
        prefs.bar.put(Notice {
            about: About::Found,
            text: "Mister Cleaner can't use its data folder, or can't make sure that no other copy \
                   of it is running. The settings are the defaults, and changes to them aren't kept \
                   in this run. The log says why."
                .to_owned(),
            hint: None,
            act: None,
        });
        prefs
    }

    /// In a data folder this copy may not write in, since it doesn't run as administrator and the
    /// one that made it did (#177): the settings saved there are used, none is saved, and the
    /// person is told how to have them saved. `from_source`: a developer's copy, for which that
    /// isn't the way.
    fn without_rights(data: &Path, from_source: bool) -> Prefs {
        let path = data.join(Settings::FILE);
        let (looked, earlier) = match Store::<Settings>::look_where(data) {
            Some((looked, source)) => (Some(looked), source.is_earlier(&path)),
            None => (None, false),
        };
        let used = match looked {
            Some(_) => " Your saved options are safe, and in use.",
            None => "",
        };
        let what = if from_source {
            format!(
                "This copy isn't running as administrator, and one that was made {}, which this one can \
                 only read: changes to the options aren't kept.{used} To keep them, give this copy a \
                 folder of its own with MCL_DATA_DIR.",
                data.display()
            )
        } else {
            format!(
                "Mister Cleaner isn't running as administrator, so changes to its options aren't \
                 kept.{used} Close it, right-click it and choose \"Run as administrator\". If \
                 Windows doesn't offer that, sign in with an administrator's account."
            )
        };
        let mut prefs = Prefs {
            looked,
            without: true,
            ..Prefs::default()
        };
        prefs.bar.put(Notice {
            about: About::Found,
            text: what,
            hint: None,
            act: None,
        });
        prefs.check_ticks(earlier, &path);
        prefs
    }

    /// Take over what does no harm of the settings of a folder set aside (#177): `old` is a file
    /// any program could have written, so only the values this version knows are, and only into
    /// settings that are new.
    pub fn carry_over(&mut self, old: &OldFile) -> Carried {
        let bytes = match old {
            OldFile::None => return Carried::None,
            OldFile::Left(why) => return Carried::Left(why.clone()),
            OldFile::Read(bytes) => bytes,
        };
        let left = |why: &str| Carried::Left(why.to_owned());
        let Some(store) = self.store.as_mut().filter(|s| !s.report().read_only) else {
            return left("this run keeps no settings");
        };
        if !store.report().first_start || *store.get() != Settings::default() {
            return Carried::Kept;
        }
        let Some(old) = carry::old(bytes) else {
            return left("the file is damaged");
        };
        // As this version writes them, whatever the file has.
        let theme = old.theme.as_deref().and_then(Choice::from_id);
        let language = old.language.clone().filter(|l| is_language(l));
        let section = old.last_section.as_deref().and_then(nav::reopened);
        let refused = (theme.is_none() && old.theme.is_some())
            || (language.is_none() && old.language.is_some())
            || (section.is_none() && old.last_section.is_some());
        let what = [
            ("theme", theme.is_some()),
            ("language", language.is_some()),
            ("last section", section.is_some()),
        ];
        let settings = store.get_mut();
        settings.theme = theme.map(|t| t.id().to_owned());
        settings.language = language;
        settings.last_section = section.map(|(s, page)| match page {
            Some(page) => format!("{}/{page}", s.id()),
            None => s.id().to_owned(),
        });
        // Saved now, since the note says they were; a save that fails is said by the bar.
        if store.commit().is_ok() && !store.last_call().save(AT_SESSION_END) {
            tracing::warn!("the settings taken over aren't saved yet");
        }
        Carried::Over {
            what: what.iter().filter(|w| w.1).map(|w| w.0).collect(),
            updates_on: old.updates_off,
            others: old.others || refused,
        }
    }

    /// The theme picked in an earlier run, if any.
    pub fn theme(&self) -> Option<Choice> {
        let settings = match &self.store {
            Some(store) => store.get(),
            None => self.looked.as_ref()?,
        };
        Choice::from_id(settings.theme.as_deref()?)
    }

    /// The section last gone to in an earlier run, if this version has it and may open it by
    /// itself ([`nav::reopened`]). None after a crash or a freeze (`crashed`), and it is forgotten:
    /// the section may be what did it, and would at every start.
    pub fn section(&mut self, crashed: bool) -> Option<(nav::Section, Option<String>)> {
        let Some(store) = self.store.as_mut() else {
            let last = self.looked.as_ref()?.last_section.as_deref()?;
            return nav::reopened(last).filter(|_| !crashed);
        };
        if crashed {
            if store.get().last_section.is_some() {
                store.get_mut().last_section = None;
            }
            return None;
        }
        nav::reopened(store.get().last_section.as_deref()?)
    }

    /// The settings to go by: this run's, or those another copy saved.
    fn own(&self) -> Option<&Settings> {
        self.store.as_ref().map(Store::get).or(self.looked.as_ref())
    }

    /// Custom Clean's ticks of the earlier runs ([`crate::cleaning::ticks`]): this copy's own.
    pub fn ticks(&self) -> Object {
        let ticks = self.own().and_then(|s| s.ticks().ok());
        ticks.cloned().unwrap_or_default()
    }

    /// Custom Clean's ticks changed: [`Prefs::keep`] saves them, in the same frame. Not over a list
    /// that couldn't be used for its length: it stays.
    pub fn keep_ticks(&mut self, ticks: Object) {
        if self.ticks_stay {
            return;
        }
        let Some(store) = &mut self.store else {
            return;
        };
        if ticks.len() > MOST_TICKS {
            let path = store.path().to_path_buf();
            self.too_many_ticks(ticks.len(), &path);
        } else {
            store.get_mut().custom_ticks = ticks.into();
        }
    }

    /// Whether the saved ticks can be used, once at start; the bar says so when not. `earlier`: the
    /// settings are an earlier copy's, taken as the file at `path` is damaged or gone. The person may
    /// have taken a tick away since, so none of its ticks is used, nor saved again.
    fn check_ticks(&mut self, earlier: bool, path: &Path) {
        let Some(own) = self.own() else {
            return;
        };
        let text = match own.ticks() {
            Err(NoTicks::TooMany(n)) => return self.too_many_ticks(n, path),
            Err(NoTicks::NotAList) => {
                "Custom Clean's ticks couldn't be read from the settings file, so they have to be set \
                 again. Your other settings are in use."
            }
            Ok(_) if !earlier => return,
            Ok(ticks) => {
                let left = ticks::of_an_earlier_copy(ticks);
                let own = match &mut self.store {
                    Some(store) => Some(store.get_mut()),
                    None => self.looked.as_mut(),
                };
                if let Some(own) = own {
                    own.custom_ticks = left.into();
                }
                let text = "Your ticks on Custom Clean have to be set again: an earlier copy of your \
                            settings is in use, and you may have taken some away since.";
                if self.bar.say_first(About::Found, text) {
                    return;
                }
                text
            }
        };
        self.bar.put(Notice {
            about: About::Ticks,
            text: text.to_owned(),
            hint: None,
            act: None,
        });
    }

    /// The `n` ticks in the file at `path` are more than there are boxes: they stay there, unused.
    fn too_many_ticks(&mut self, n: usize, path: &Path) {
        self.ticks_stay = true;
        self.bar.put(Notice {
            about: About::Ticks,
            text: format!(
                "Custom Clean's saved ticks couldn't be used: there are {n}, more than there are boxes, so \
                 another program may have written them. They stay in the file, and ticks you set now \
                 aren't kept. To have them kept, close Mister Cleaner and take \"custom_ticks\" out of {}.",
                path.display()
            ),
            hint: None,
            act: None,
        });
    }

    /// What waits to be saved is saved when Windows ends the session ([`session_ends`]).
    pub fn save_at_session_end(&self) {
        let last = self.store.as_ref().map(Store::last_call);
        *LAST_CALL.lock().unwrap_or_else(|e| e.into_inner()) = last;
        #[cfg(windows)]
        crate::win32::on_session_end(session_ends);
    }

    /// The window exists: it is woken when a save ends, to show one that failed.
    pub fn window_is(&self, ctx: &egui::Context) {
        if let Some(store) = &self.store {
            let ctx = ctx.clone();
            store.on_outcome(move || ctx.request_repaint());
        }
    }

    /// The section the window opens with: not one the person went to in this run.
    pub fn begin(&mut self, section: String) {
        self.seen = Some(section);
    }

    /// Whether changes are kept.
    pub fn kept(&self) -> Kept {
        let read_only = self.store.as_ref().map(|s| s.report().read_only);
        if read_only.unwrap_or(self.without) {
            Kept::No
        } else if self.unsaved {
            Kept::NotYet
        } else {
            Kept::Yes
        }
    }

    /// Once per frame: hand over the theme just `picked` and the section gone to, and take how the
    /// last save went.
    pub fn keep(&mut self, picked: Option<Choice>, section: &str) {
        let Some(store) = &mut self.store else {
            return;
        };
        if let Some(theme) = picked {
            store.get_mut().theme = Some(theme.id().to_owned());
        }
        if let Some(seen) = &mut self.seen
            && seen != section
        {
            *seen = section.to_owned();
            store.get_mut().last_section = Some(section.to_owned());
        }
        match store.fresh_outcome() {
            Some(Ok(old)) => {
                self.bar.close(About::Found);
                let old = old.first().map_or(String::new(), |p| {
                    format!(" The old settings are kept as {}.", p.display())
                });
                self.bar.put(Notice {
                    about: About::NewStart,
                    text: format!(
                        "Mister Cleaner started new settings with the choices in use now, and \
                         keeps your changes again.{old}"
                    ),
                    hint: None,
                    act: None,
                });
            }
            Some(Err(why)) => self.bar.put(Notice {
                about: About::Found,
                text: format!(
                    "Mister Cleaner couldn't start new settings. The old ones are all still there, \
                     and changes aren't kept for now. The reason: {why}"
                ),
                hint: None,
                act: Some(Act::StartFresh),
            }),
            None => {}
        }
        // Read-only: already said, and shown on the controls.
        let handed = match store.commit() {
            Err(e) if !store.report().read_only => Some(Err(e.to_string())),
            _ => None,
        };
        match store.outcome().or(handed) {
            Some(Ok(())) => {
                self.unsaved = false;
                self.bar.close(About::Unsaved);
            }
            Some(Err(why)) => self.failed(&why),
            None => {}
        }
    }

    /// A save failed (`why`): said once, until one works again.
    fn failed(&mut self, why: &str) {
        if !std::mem::replace(&mut self.unsaved, true) {
            self.bar.put(Notice {
                about: About::Unsaved,
                text: format!(
                    "Your last change to the settings is in use but couldn't be saved. Mister \
                     Cleaner tries again at your next change and when it closes. The reason: {why}"
                ),
                hint: None,
                act: Some(Act::SaveAgain),
            });
        }
    }

    /// What the person asked of the bar.
    pub fn asked(&mut self, asked: Asked) {
        match asked {
            Asked::Close(about) => {
                self.bar.close(about);
                if about == About::DataFolder {
                    crate::startup::note_shown();
                }
            }
            Asked::Do(act) => {
                let Some(store) = &mut self.store else {
                    return;
                };
                let started = match act {
                    Act::StartFresh => store.start_fresh(),
                    Act::SaveAgain => {
                        // Said again if it fails again: the person asked.
                        self.unsaved = false;
                        self.bar.close(About::Unsaved);
                        store.save_again()
                    }
                };
                if let Err(e) = started {
                    self.failed(&e.to_string());
                }
            }
        }
    }

    /// The window is closing: a save that failed is tried once more, and what waits is written,
    /// before this copy lets go of its lock.
    pub fn finish(&mut self) {
        if let Some(mut store) = self.store.take() {
            if self.unsaved {
                let _ = store.save_again();
            }
            drop(store);
        }
    }

    /// Tests: every save handed over has ended, well or not.
    #[cfg(test)]
    pub fn settled(&self) {
        if let Some(store) = &self.store {
            assert!(store.flush(None));
        }
    }

    /// Development only (`MCL_SETTINGS_BAR`, debug and `dev` builds): what a shot can't bring
    /// about without a click or a second copy. `unsaved`: a save that failed. `fresh`: "Start with
    /// new settings" clicked (it needs a file that is never saved over). `alone`: a copy without
    /// the lock. `rights`, `rights-release`: a folder this copy may only read, as a developer's copy
    /// and as a released one say it.
    pub fn demo(&mut self) {
        if !cfg!(any(debug_assertions, feature = "dev")) {
            return;
        }
        match std::env::var("MCL_SETTINGS_BAR").as_deref() {
            Ok("unsaved") => self.failed("There is not enough space on the disk. (os error 112)"),
            Ok("fresh") => self.asked(Asked::Do(Act::StartFresh)),
            Ok("alone") => *self = Prefs::without_store(),
            Ok(rights @ ("rights" | "rights-release")) => {
                if let Some(data) = mcl_ipc::data_dir() {
                    *self = Prefs::without_rights(&data, rights == "rights");
                }
            }
            _ => {}
        }
    }
}

/// Whether `code` has a translation's form (`de`, `pt-br`): this version has none to compare with.
fn is_language(code: &str) -> bool {
    let mut parts = code.split('-');
    let is = |p: &str, least: usize, most: usize| (least..=most).contains(&p.len());
    parts
        .next()
        .is_some_and(|p| is(p, 2, 3) && p.bytes().all(|b| b.is_ascii_lowercase()))
        && parts.all(|p| is(p, 2, 8) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(json: &str) -> OldFile {
        OldFile::Read(json.as_bytes().into())
    }

    fn over(what: &[&'static str], updates_on: bool, others: bool) -> Carried {
        let what = what.to_vec();
        Carried::Over {
            what,
            updates_on,
            others,
        }
    }

    /// The old folder's theme, language and section, in the new settings and on the disk.
    #[test]
    fn harmless_settings_are_taken_over_and_saved() {
        let tmp = tempfile::tempdir().unwrap();
        let mut prefs = Prefs::with(Store::open(tmp.path()));
        let old = read(
            r#"{ "version": 1, "theme": "Dark", "language": "pt-br", "last_section": "tools/startup",
                 "check_updates_at_start": false, "exclude": ["x"],
                 "custom_ticks": { "mcl/edge/cookies": "on:0" } }"#,
        );
        let wanted = over(&["theme", "language", "last section"], true, true);
        assert_eq!(prefs.carry_over(&old), wanted);
        assert_eq!(prefs.theme(), Some(Choice::Dark));
        let startup = Some((nav::Section::Tools, Some("startup".to_owned())));
        assert_eq!(prefs.section(false), startup);
        // Saved already: a start cut short after the note is written keeps them.
        let file = std::fs::read_to_string(tmp.path().join("settings.json")).unwrap();
        assert!(!file.contains("exclude"), "{file}");
        let saved = Store::<Settings>::look(tmp.path()).unwrap();
        assert_eq!(saved.theme.as_deref(), Some("dark"));
        assert_eq!(saved.language.as_deref(), Some("pt-br"));
        assert_eq!(saved.last_section.as_deref(), Some("tools/startup"));
        assert!(saved.check_updates_at_start);
        assert!(saved.extra.is_empty());
        let ticks = saved.ticks().unwrap();
        assert!(ticks.is_empty(), "they decide what is cleaned");
        // The section is the person's, though the window opens on another.
        prefs.begin("health".into());
        prefs.keep(None, "health");
        prefs.settled();
        assert_eq!(Store::<Settings>::look(tmp.path()), Some(saved));
    }

    /// Only the values this version has: not a theme or a section it doesn't know, a section that
    /// asks the drives, a language that can't be one.
    #[test]
    fn a_value_this_version_doesnt_have_isnt_taken_over() {
        for json in [
            r#"{ "theme": "neon" }"#,
            r#"{ "last_section": "sysinfo/storage" }"#,
            r#"{ "last_section": "../x" }"#,
            r#"{ "language": "x/../y" }"#,
            r#"{ "language": "p" }"#,
            r#"{ "language": "pt--br" }"#,
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let mut prefs = Prefs::with(Store::open(tmp.path()));
            assert_eq!(
                prefs.carry_over(&read(json)),
                over(&[], false, true),
                "{json}"
            );
            assert_eq!((prefs.theme(), prefs.section(false)), (None, None));
            prefs.settled();
            assert!(!tmp.path().join("settings.json").exists(), "{json}");
        }
    }

    #[test]
    fn a_folder_without_settings_changes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let mut prefs = Prefs::with(Store::open(tmp.path()));
        assert_eq!(prefs.carry_over(&OldFile::None), Carried::None);
        let why = OldFile::Left("it is a link".into());
        assert_eq!(prefs.carry_over(&why), Carried::Left("it is a link".into()));
        let left = prefs.carry_over(&read("{ cut off"));
        assert!(
            matches!(&left, Carried::Left(why) if why.contains("damaged")),
            "{left:?}"
        );
        prefs.settled();
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0);
    }

    /// Never over settings that are there: the new folder's own, or those of a folder set aside
    /// before. Nor where nothing is saved.
    #[test]
    fn settings_that_are_there_are_never_taken_over() {
        let tmp = tempfile::tempdir().unwrap();
        let old = |theme: &str| read(&format!(r#"{{ "theme": "{theme}" }}"#));
        let mut prefs = Prefs::with(Store::open(tmp.path()));
        assert_eq!(
            prefs.carry_over(&old("dark")),
            over(&["theme"], false, false)
        );
        assert_eq!(prefs.carry_over(&old("light")), Carried::Kept);
        assert_eq!(prefs.theme(), Some(Choice::Dark));
        prefs.finish();
        let mut prefs = Prefs::with(Store::open(tmp.path()));
        assert_eq!(prefs.carry_over(&old("light")), Carried::Kept);
        assert_eq!(prefs.theme(), Some(Choice::Dark));
        assert!(matches!(
            Prefs::without_store().carry_over(&old("dark")),
            Carried::Left(_)
        ));
    }

    /// A copy that may only read its folder uses what is saved there, changes nothing, and says
    /// how to have changes kept: as administrator, or for a developer's copy a folder of its own.
    #[test]
    fn a_copy_without_rights_uses_the_saved_settings_and_says_what_to_do() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("settings.json");
        let json = r#"{ "version": 1, "theme": "dark", "last_section": "registry",
                        "custom_ticks": { "mcl/edge/cookies": "on:0" } }"#;
        std::fs::write(&file, json).unwrap();
        for from_source in [false, true] {
            let mut prefs = Prefs::without_rights(tmp.path(), from_source);
            assert_eq!(prefs.theme(), Some(Choice::Dark));
            let registry = Some((nav::Section::Registry, None));
            assert_eq!(prefs.section(false), registry);
            assert_eq!(prefs.section(true), None, "not after a crash");
            assert_eq!(prefs.ticks()["mcl/edge/cookies"], "on:0");
            assert_eq!(prefs.kept(), Kept::No);
            prefs.keep_ticks(Object::new());
            prefs.begin("registry".into());
            prefs.keep(Some(Choice::Light), "health");
            let said = prefs.bar.waiting()[0].text.clone();
            assert!(said.contains("aren't kept"), "{said}");
            assert_eq!(
                said.contains("Run as administrator"),
                !from_source,
                "{said}"
            );
            assert_eq!(said.contains("MCL_DATA_DIR"), from_source, "{said}");
            assert!(said.contains("saved options"), "{said}");
            prefs.finish();
            assert_eq!(std::fs::read_to_string(&file).unwrap(), json);
            assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
        }
        std::fs::remove_file(&file).unwrap();
        let prefs = Prefs::without_rights(tmp.path(), false);
        let said = &prefs.bar.waiting()[0].text;
        assert!(!said.contains("saved options"), "none are: {said}");
        // An earlier copy's ticks aren't used here either.
        std::fs::write(tmp.path().join("settings.json.bak"), json).unwrap();
        let prefs = Prefs::without_rights(tmp.path(), false);
        assert_eq!(prefs.theme(), Some(Choice::Dark));
        assert!(prefs.ticks().is_empty());
        let said = &prefs.bar.waiting()[0].text;
        assert!(
            said.starts_with("Your ticks on Custom Clean have"),
            "{said}"
        );
    }
}
