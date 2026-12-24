//! The settings the app keeps between runs (#16), in mcl-settings' store: the theme picked in
//! Options > Settings, the section last gone to and Custom Clean's ticks. Each frame hands over
//! what changed; the store writes it on its own thread. What the person has to know about the file
//! goes to the bar above the page (notice.rs).
//!
//! What a run was started with (`--section`, `--theme`, `MCL_THEME`) is that run's, never saved:
//! only what the person picks is.
//!
//! A copy started as administrator has settings of its own, where the person's programs can't change
//! them (#177). An option never changed there is the person's ([`Prefs::follow`]): read again at each
//! start, and never written down as its own.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use mcl_lists::schedule::Plan;
use mcl_lists::{List, Lists};
use mcl_settings::{Document, LastCall, MOST_TICKS, NoTicks, Object, Settings, Store, carry};

use crate::cleaning::ticks;
use crate::instance::Instance;
use crate::nav;
use crate::notice::{About, Act, Asked, Bar, Notice};
use crate::pages::options;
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

/// How long Windows' question before the session's end waits for the settings, and how long the end
/// itself does; a disk that takes longer is not waited for. Windows gives a window five seconds for
/// each of the two. Both together stay under five, with time left for the word to the crash monitor
/// that follows each: a question is to be answered soon, and what it started is written meanwhile.
#[cfg(windows)]
const AT_THE_QUESTION: Duration = Duration::from_secs(1);
#[cfg(windows)]
const AT_THE_END: Duration = Duration::from_secs(3);

/// The running copy's settings, for [`session_ends`].
static LAST_CALL: Mutex<Option<LastCall>> = Mutex::new(None);

/// Windows ends the session (win32.rs): what waits to be saved is saved now, since Windows ends the
/// process without closing the window first.
#[cfg(windows)]
fn session_ends(said: crate::win32::SessionEnd) {
    use crate::win32::SessionEnd;
    let limit = match said {
        SessionEnd::Asked => AT_THE_QUESTION,
        SessionEnd::Now => AT_THE_END,
        SessionEnd::CalledOff => return,
    };
    let last = LAST_CALL.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(last) = last
        && !last.save(limit)
    {
        tracing::warn!("the last changes to the settings aren't saved yet ({said:?})");
    }
}

/// What "Start with new settings" does, under a notice that has it.
const WAY_OUT: &str = "Or start with new settings: the old files are kept, under other names.";

/// The person's settings file, as a copy started as administrator found it: a file any of their
/// programs could have written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PersonsFile {
    /// There is none.
    None,
    Read(Vec<u8>),
    /// There is one that wasn't read: why, for the log ("the file is a link").
    Left(String),
}

#[derive(Default)]
pub struct Prefs {
    /// None in a copy that may not be the only one running, and in tests that need none.
    store: Option<Store<Settings>>,
    /// Without a store: the settings as another copy saved them, to use and never to save.
    looked: Option<Settings>,
    /// Custom Clean's ticks in the file are left as they are, whatever is ticked in this run.
    ticks_stay: bool,
    /// In a copy started as administrator: the person's options that do no harm, for those never
    /// changed here ([`Prefs::follow`]).
    persons: Settings,
    /// The settings in use are an earlier copy's: the newest entries of Options' lists may be missing.
    earlier: bool,
    /// Settings may be saved that this run couldn't read: Options' lists may miss anything.
    unread: bool,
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
            && !mcl_ipc::in_elevated_place()
            && let Some(data) = mcl_ipc::data_dir()
        {
            return Prefs::without_rights(&data);
        }
        if mcl_ipc::in_elevated_place() && mcl_ipc::data_dir().is_none() {
            return Prefs::without_a_place(&mcl_ipc::data_dir_refused().join("; "));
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
        let report = store.report();
        let earlier = report.source.is_earlier(store.path());
        prefs.unread = report.source == mcl_settings::Source::Defaults && !report.first_start;
        let path = store.path().to_path_buf();
        let mut store = store;
        if (earlier || prefs.unread) && !store.report().read_only {
            // The next save writes a whole file: the next start has to know it all the same.
            store.get_mut().lists_unsure = true;
        }
        prefs.store = Some(store);
        prefs.check_ticks(earlier, &path);
        prefs
    }

    fn without_store() -> Prefs {
        Prefs::not_kept(
            "Mister Cleaner can't use its data folder, or can't make sure that no other copy of it is \
             running. The settings are the defaults, and changes to them aren't kept in this run. The \
             log says why."
                .to_owned(),
        )
    }

    /// A copy started as administrator with no folder to keep anything in (`why`). It has no log to
    /// say it in, and uses no other place: the person's programs could change what is kept there.
    fn without_a_place(why: &str) -> Prefs {
        Prefs::not_kept(format!(
            "Mister Cleaner runs as administrator and can't have the folder it keeps its things in \
             then: changes to the options aren't kept in this run, and there is no log and no crash \
             report. The reason: {why}"
        ))
    }

    /// In a data folder this copy may only read: the settings saved there are used, none is saved.
    fn without_rights(data: &Path) -> Prefs {
        let path = data.join(Settings::FILE);
        let (looked, earlier) = match Store::<Settings>::look_where(data) {
            Some((looked, source)) => (Some(looked), source.is_earlier(&path)),
            None => (None, false),
        };
        let used = match looked {
            Some(_) => " Your saved options are safe, and in use.",
            None => "",
        };
        let unread = looked.is_none();
        let mut prefs = Prefs {
            looked,
            unread,
            ..Prefs::not_kept(format!(
                "Mister Cleaner may only read its folder, {}, so changes to its options aren't \
                 kept.{used} To keep them, let your account write in that folder, or give the folder \
                 another name: a new one is made at the next start.",
                data.display()
            ))
        };
        prefs.check_ticks(earlier, &path);
        prefs
    }

    /// Nothing is saved in this run, for the reason the bar says (`text`).
    fn not_kept(text: String) -> Prefs {
        let mut prefs = Prefs {
            without: true,
            unread: true,
            ..Prefs::default()
        };
        prefs.bar.put(Notice {
            about: About::Found,
            text,
            hint: None,
            act: None,
        });
        prefs
    }

    /// Use the person's options, from their own copy's `file`, wherever none was picked in this one,
    /// which was started as administrator (#177). Any program could have written that file: only the
    /// options that do no harm are looked at, and only values this version knows are used. Whether
    /// updates are looked for is not one of them: this copy's own answer counts. Nothing is saved.
    /// What was found, for the log.
    pub fn follow(&mut self, file: &PersonsFile) -> String {
        let bytes = match file {
            PersonsFile::None => return "none are saved".to_owned(),
            PersonsFile::Left(why) => return format!("not used: {why}"),
            PersonsFile::Read(bytes) => bytes,
        };
        let Some(theirs) = carry::old(bytes) else {
            return "not used: the file is damaged".to_owned();
        };
        // As this version writes them, whatever the file has.
        self.persons = Settings {
            theme: theirs
                .theme
                .as_deref()
                .and_then(Choice::from_id)
                .map(|t| t.id().to_owned()),
            language: theirs.language.filter(|l| is_language(l)),
            last_section: theirs.last_section.filter(|s| nav::reopened(s).is_some()),
            ..Settings::default()
        };
        "used where this copy has none of its own".to_owned()
    }

    /// The settings to go by: this run's, or those another copy saved.
    fn own(&self) -> Option<&Settings> {
        self.store.as_ref().map(Store::get).or(self.looked.as_ref())
    }

    /// The theme picked in an earlier run, if any.
    pub fn theme(&self) -> Option<Choice> {
        let own = self.own().and_then(|s| s.theme.as_deref());
        Choice::from_id(own.or(self.persons.theme.as_deref())?)
    }

    /// The section last gone to in an earlier run, if this version has it and may open it by
    /// itself ([`nav::reopened`]). None after a crash or a freeze (`crashed`), and it is forgotten:
    /// the section may be what did it, and would at every start. The person's own, which this copy
    /// [follows](Self::follow), stays in their file: the section the window opens on instead is
    /// written down as this copy's, so theirs isn't followed at the next start.
    pub fn section(&mut self, crashed: bool) -> Option<(nav::Section, Option<String>)> {
        if crashed {
            let theirs = self.persons.last_section.take();
            let instead = theirs.map(|_| nav::Section::Health.id().to_owned());
            if let Some(store) = self.store.as_mut()
                && store.get().last_section != instead
            {
                store.get_mut().last_section = instead;
            }
            return None;
        }
        let own = self.own().and_then(|s| s.last_section.as_deref());
        nav::reopened(own.or(self.persons.last_section.as_deref())?)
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

    /// Options' lists and its plan for a clean by itself, as saved: this copy's own, never the
    /// person's file (a copy started as administrator doesn't delete by what another program can
    /// write).
    pub fn lists(&self) -> options::Saved {
        let Some(own) = self.own() else {
            let mut none = options::Saved::default();
            none.lists.unsure = self.unread;
            return none;
        };
        options::Saved {
            lists: Lists {
                exclude: List::read(&own.exclude),
                include: List::read(&own.include),
                cookies: List::read(&own.kept_cookies),
                unsure: self.unread || self.earlier || own.lists_unsure,
            },
            plan: Plan::read(&own.schedule),
            plan_unread: Plan::is_unknown(&own.schedule),
        }
    }

    /// Options' lists changed: [`Prefs::keep`] saves them, in the same frame.
    pub fn keep_lists(&mut self, lists: &Lists) {
        if let Some(store) = &mut self.store {
            let s = store.get_mut();
            s.exclude = lists.exclude.write();
            s.include = lists.include.write();
            s.kept_cookies = lists.cookies.write();
            s.lists_unsure = lists.unsure;
        }
    }

    /// The plan for a clean by itself changed.
    pub fn keep_plan(&mut self, plan: Plan) {
        if let Some(store) = &mut self.store {
            store.get_mut().schedule = plan.write();
        }
    }

    /// Whether the saved ticks can be used, once at start; the bar says so when not. `earlier`: the
    /// settings are an earlier copy's, taken as the file at `path` is damaged or gone. The person may
    /// have taken a tick away since, so none of its ticks is used, nor saved again.
    fn check_ticks(&mut self, earlier: bool, path: &Path) {
        self.earlier = earlier;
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
                let closed = self.bar.close(about);
                match (about, closed) {
                    (About::DataFolder, _) => crate::startup::note_shown(),
                    #[cfg(windows)]
                    (About::CrashReports, Some(text)) => crate::startup::crash_note_shown(text),
                    _ => {}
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
    /// the lock. `rights`: a folder this copy may only read. `place`: a copy started as administrator
    /// that can't have its folder.
    pub fn demo(&mut self) {
        if !cfg!(any(debug_assertions, feature = "dev")) {
            return;
        }
        match std::env::var("MCL_SETTINGS_BAR").as_deref() {
            Ok("unsaved") => self.failed("There is not enough space on the disk. (os error 112)"),
            Ok("fresh") => self.asked(Asked::Do(Act::StartFresh)),
            Ok("alone") => *self = Prefs::without_store(),
            Ok("rights") => {
                if let Some(data) = mcl_ipc::data_dir() {
                    *self = Prefs::without_rights(&data);
                }
            }
            Ok("place") => {
                *self = Prefs::without_a_place("the disk is full (os error 112)");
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

    fn read(json: &str) -> PersonsFile {
        PersonsFile::Read(json.as_bytes().to_vec())
    }

    /// The person's options are used and never written down here; one picked here is this copy's
    /// from then on, and the others still follow theirs.
    #[test]
    fn the_persons_options_are_used_until_one_is_picked_here() {
        let tmp = tempfile::tempdir().unwrap();
        let start = |theirs: &PersonsFile| {
            let mut prefs = Prefs::with(Store::open(tmp.path()));
            prefs.follow(theirs);
            prefs
        };
        let theirs = read(
            r#"{ "version": 1, "theme": "Dark", "last_section": "tools/startup",
                 "check_updates_at_start": false, "exclude": ["x"] }"#,
        );
        let startup = Some((nav::Section::Tools, Some("startup".to_owned())));
        let registry = Some((nav::Section::Registry, None));
        let mut prefs = start(&theirs);
        assert_eq!(prefs.theme(), Some(Choice::Dark));
        assert_eq!(prefs.section(false), startup);
        prefs.begin("tools/startup".into());
        prefs.keep(None, "tools/startup");
        prefs.finish();
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 0, "saved");

        // Theirs changed since: followed.
        let theirs = read(r#"{ "theme": "light", "last_section": "registry" }"#);
        let mut prefs = start(&theirs);
        assert_eq!(prefs.theme(), Some(Choice::Light));
        assert_eq!(prefs.section(false), registry);
        // The theme picked here, though it is the one in use: this copy's own now.
        prefs.begin("registry".into());
        prefs.keep(Some(Choice::Light), "registry");
        prefs.finish();
        let saved = Store::<Settings>::look(tmp.path()).unwrap();
        assert_eq!(saved.theme.as_deref(), Some("light"));
        assert_eq!(saved.last_section, None);
        assert!(saved.check_updates_at_start && saved.extra.is_empty());

        let theirs = read(r#"{ "theme": "dark", "last_section": "tools/startup" }"#);
        let mut prefs = start(&theirs);
        assert_eq!(prefs.theme(), Some(Choice::Light), "its own");
        assert_eq!(prefs.section(false), startup, "still theirs");
        prefs.finish();
    }

    /// Settings that couldn't be read, or an earlier copy's, may miss an exclusion: nothing is analyzed
    /// until the person says that the lists are right, also at the next start.
    #[test]
    fn lists_that_may_miss_something_are_unsure_until_the_person_looked() {
        let tmp = tempfile::tempdir().unwrap();
        let open = || Prefs::with(Store::open(tmp.path()));
        let file = tmp.path().join("settings.json");
        assert!(!open().lists().lists.unsure, "a first start");
        let good = r#"{ "version": 1, "exclude": [{ "type": "folder", "path": "D:\\Work" }] }"#;
        std::fs::write(&file, good).unwrap();
        let lists = open().lists().lists;
        assert!(!lists.unsure && lists.check().is_ok());

        // Damaged, and nothing to take in its place.
        std::fs::write(&file, b"{ damaged").unwrap();
        let mut prefs = open();
        let lists = prefs.lists().lists;
        assert!(lists.exclude.0.is_empty());
        assert_eq!(lists.check().unwrap_err().0, mcl_lists::UNSURE);
        prefs.begin("health".into());
        prefs.keep(Some(Choice::Dark), "health");
        prefs.finish();
        drop(prefs);
        // The file is whole again, and the exclusion is still missing.
        let mut prefs = open();
        assert_eq!(prefs.theme(), Some(Choice::Dark));
        let mut lists = prefs.lists().lists;
        assert!(lists.unsure);
        lists.unsure = false;
        prefs.keep_lists(&lists);
        prefs.keep(None, "health");
        prefs.finish();
        drop(prefs);
        assert!(!open().lists().lists.unsure);

        // An earlier copy, and no settings at all.
        std::fs::remove_file(&file).unwrap();
        std::fs::write(tmp.path().join("settings.json.bak"), good).unwrap();
        assert!(open().lists().lists.unsure);
        assert!(Prefs::without_store().lists().lists.unsure);
        let none = tempfile::tempdir().unwrap();
        assert!(Prefs::without_rights(none.path()).lists().lists.unsure);
    }

    /// After a crash the person's section isn't opened, nor at any start after: this copy has the one
    /// the window opened on instead. With none of theirs, or no crash, nothing is written down.
    #[test]
    fn after_a_crash_the_persons_section_stays_forgotten() {
        let first = crate::app::App::new(None, Choice::Light);
        let first = first.section_id();
        for (own, theirs, crashed, then) in [
            (None, Some("registry"), true, Some(first.as_str())),
            (Some("custom"), Some("registry"), true, Some(&first)),
            (Some("custom"), None, true, None),
            (None, None, true, None),
            (None, Some("registry"), false, Some("registry")),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let file = tmp.path().join("settings.json");
            if let Some(own) = own {
                let json = format!(r#"{{ "version": 1, "last_section": "{own}" }}"#);
                std::fs::write(&file, json).unwrap();
            }
            let theirs = theirs.map_or(PersonsFile::None, |s| {
                read(&format!(r#"{{ "last_section": "{s}" }}"#))
            });
            let start = || {
                let mut prefs = Prefs::with(Store::open(tmp.path()));
                prefs.follow(&theirs);
                prefs
            };
            let mut prefs = start();
            assert_eq!(prefs.section(crashed).is_none(), crashed);
            prefs.begin(first.clone());
            prefs.keep(None, &first);
            prefs.finish();
            for _ in 0..2 {
                let mut prefs = start();
                assert_eq!(prefs.section(false), then.and_then(nav::target), "{own:?}");
                prefs.finish();
            }
            assert!(crashed || !file.exists(), "saved without a crash");
        }
    }

    /// The person's ticks decide what is cleaned: a copy started as administrator uses its own.
    #[test]
    fn the_persons_ticks_are_never_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let theirs = read(
            r#"{ "version": 1, "theme": "dark",
                 "custom_ticks": { "winapp2/Some App": "on:0123456789abcdef" } }"#,
        );
        let start = || {
            let mut prefs = Prefs::with(Store::open(tmp.path()));
            prefs.follow(&theirs);
            prefs
        };
        let mut prefs = start();
        assert_eq!(prefs.theme(), Some(Choice::Dark), "followed");
        assert!(prefs.ticks().is_empty());
        let own = serde_json::json!({ "mcl/edge/cookies": "on:fedcba9876543210" });
        let own = own.as_object().unwrap();
        prefs.keep_ticks(own.clone());
        prefs.finish();
        let mut prefs = start();
        assert_eq!(prefs.ticks(), *own);
        prefs.finish();
    }

    /// Only the values this version has: not a theme or a section it doesn't know, a section that
    /// asks the drives, a language that can't be one. A file that isn't there, wasn't read or is
    /// damaged gives none, and the log a reason.
    #[test]
    fn what_this_version_doesnt_have_is_not_used() {
        for json in [
            r#"{ "theme": "neon" }"#,
            r#"{ "last_section": "sysinfo/storage" }"#,
            r#"{ "last_section": "../x" }"#,
            r#"{ "language": "x/../y" }"#,
            r#"{ "language": "p" }"#,
            r#"{ "language": "pt--br" }"#,
        ] {
            let mut prefs = Prefs::default();
            prefs.follow(&read(json));
            assert_eq!(prefs.persons, Settings::default(), "{json}");
        }
        let mut prefs = Prefs::default();
        prefs.follow(&read(r#"{ "language": "pt-br" }"#));
        assert_eq!(prefs.persons.language.as_deref(), Some("pt-br"));
        for (file, says) in [
            (PersonsFile::None, "none are saved"),
            (PersonsFile::Left("it is a link".into()), "it is a link"),
            (read("{ cut off"), "damaged"),
        ] {
            let mut prefs = Prefs::default();
            let said = prefs.follow(&file);
            assert!(said.contains(says), "{said}");
            assert_eq!(prefs.persons, Settings::default());
        }
    }

    /// A copy started as administrator that can't have its folder: the person's options are used,
    /// nothing is kept, and the bar says so and why.
    #[test]
    fn without_a_place_the_persons_options_are_used_and_the_bar_says_why() {
        let mut prefs = Prefs::without_a_place("the disk is full");
        prefs.follow(&read(r#"{ "theme": "dark" }"#));
        assert_eq!(prefs.theme(), Some(Choice::Dark));
        assert_eq!(prefs.kept(), Kept::No);
        let said = &prefs.bar.waiting()[0].text;
        assert!(said.contains("runs as administrator"), "{said}");
        assert!(said.contains("no log") && said.contains("the disk is full"));
    }

    /// A copy that may only read its folder uses what is saved there, changes nothing, and says
    /// which folder it is and how to have changes kept.
    #[test]
    fn a_copy_without_rights_uses_the_saved_settings_and_says_what_to_do() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("settings.json");
        let json = r#"{ "version": 1, "theme": "dark", "last_section": "registry",
                        "custom_ticks": { "mcl/edge/cookies": "on:0" } }"#;
        std::fs::write(&file, json).unwrap();
        let mut prefs = Prefs::without_rights(tmp.path());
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
        assert!(said.contains(&tmp.path().display().to_string()), "{said}");
        assert!(said.contains("saved options"), "{said}");
        prefs.finish();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), json);
        assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
        std::fs::remove_file(&file).unwrap();
        let prefs = Prefs::without_rights(tmp.path());
        let said = &prefs.bar.waiting()[0].text;
        assert!(!said.contains("saved options"), "none are: {said}");
        // An earlier copy's ticks aren't used here either.
        std::fs::write(tmp.path().join("settings.json.bak"), json).unwrap();
        let prefs = Prefs::without_rights(tmp.path());
        assert_eq!(prefs.theme(), Some(Choice::Dark));
        assert!(prefs.ticks().is_empty());
        let said = &prefs.bar.waiting()[0].text;
        assert!(
            said.starts_with("Your ticks on Custom Clean have"),
            "{said}"
        );
    }
}
