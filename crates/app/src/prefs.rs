//! The settings the app keeps between runs (#16), in mcl-settings' store: the theme picked in
//! Options > Settings and the section last gone to. Each frame hands over what changed; the store
//! writes it on its own thread. What the person has to know about the file goes to the bar above
//! the page (notice.rs).
//!
//! What a run was started with (`--section`, `--theme`, `MCL_THEME`) is that run's, never saved:
//! only what the person picks is.

use mcl_settings::{Settings, Store};

use crate::instance::Instance;
use crate::nav;
use crate::notice::{About, Act, Asked, Bar, Notice};
use crate::theme::Choice;

/// Whether changes are kept, for the controls to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    Yes,
    /// Not in this run, or not until a save works again.
    No,
}

#[derive(Default)]
pub struct Prefs {
    /// None in a copy that may not be the only one running, and in tests that need none.
    store: Option<Store<Settings>>,
    /// The bar above the page.
    pub bar: Bar,
    /// The theme and the section as last seen: a change of either is the person's.
    seen: Option<(Choice, String)>,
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
        let only = instance.alone().is_none();
        match only.then(mcl_ipc::data_dir).flatten() {
            Some(data) => Prefs::with(Store::open(&data)),
            None => Prefs::without_store(),
        }
    }

    /// The settings `store` holds (tests hand over one on a folder of theirs).
    pub fn with(store: Store<Settings>) -> Prefs {
        let mut prefs = Prefs::default();
        if let Some(mut text) = store.report().notice(store.path()) {
            let act = store.report().read_only.then_some(Act::StartFresh);
            if act.is_some() {
                text += " Or start with new settings: the old files are kept, under other names.";
            }
            prefs.bar.put(Notice {
                about: About::Found,
                text,
                act,
            });
        }
        prefs.store = Some(store);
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
            act: None,
        });
        prefs
    }

    /// The theme picked in an earlier run, if any.
    pub fn theme(&self) -> Option<Choice> {
        Choice::from_id(self.store.as_ref()?.get().theme.as_deref()?)
    }

    /// The section last gone to in an earlier run, if this version has it.
    pub fn section(&self) -> Option<(nav::Section, Option<String>)> {
        nav::target(self.store.as_ref()?.get().last_section.as_deref()?)
    }

    /// The window exists: it is woken when a save ends, to show one that failed.
    pub fn window_is(&self, ctx: &egui::Context) {
        if let Some(store) = &self.store {
            let ctx = ctx.clone();
            store.on_outcome(move || ctx.request_repaint());
        }
    }

    /// What the window opens with: nothing the person picked.
    pub fn begin(&mut self, theme: Choice, section: String) {
        self.seen = Some((theme, section));
    }

    /// Whether changes are kept.
    pub fn kept(&self) -> Kept {
        let read_only = self.store.as_ref().map(|s| s.report().read_only);
        if self.unsaved || read_only.unwrap_or(self.without) {
            Kept::No
        } else {
            Kept::Yes
        }
    }

    /// Once per frame: hand over what the person changed, and take how the last save went.
    pub fn keep(&mut self, theme: Choice, section: &str) {
        let Some(store) = &mut self.store else {
            return;
        };
        if let Some((seen_theme, seen_section)) = &mut self.seen {
            if *seen_theme != theme {
                *seen_theme = theme;
                store.get_mut().theme = Some(theme.id().to_owned());
            }
            if seen_section != section {
                *seen_section = section.to_owned();
                store.get_mut().last_section = Some(section.to_owned());
            }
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
                    act: None,
                });
            }
            Some(Err(why)) => self.bar.put(Notice {
                about: About::Found,
                text: format!(
                    "Mister Cleaner couldn't start new settings. The old ones are as they were, and \
                     changes aren't kept for now. The reason: {why}"
                ),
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
    /// the lock.
    pub fn demo(&mut self) {
        if !cfg!(any(debug_assertions, feature = "dev")) {
            return;
        }
        match std::env::var("MCL_SETTINGS_BAR").as_deref() {
            Ok("unsaved") => self.failed("There is not enough space on the disk. (os error 112)"),
            Ok("fresh") => self.asked(Asked::Do(Act::StartFresh)),
            Ok("alone") => *self = Prefs::without_store(),
            _ => {}
        }
    }
}
