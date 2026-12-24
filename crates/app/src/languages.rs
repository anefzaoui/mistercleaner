//! The window's language (#45): the one saved, else Windows'; its fonts; and the change of it in
//! Options > Settings, at once. The texts and their files are crates/language.

use std::path::Path;
use std::sync::Arc;

use egui::{FontData, FontDefinitions, FontFamily};
use mcl_language::Choice;

use crate::prefs::Prefs;

/// The choice that follows Windows' display languages, as the settings keep it.
pub const FOLLOW: &str = "system";

/// Options > Settings' language: what is chosen, and what was just picked, for app.rs to use and
/// save.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    /// A code of [`choices`], or [`FOLLOW`].
    pub chosen: String,
    pub picked: Option<String>,
}

impl Default for State {
    fn default() -> State {
        State {
            chosen: FOLLOW.to_owned(),
            picked: None,
        }
    }
}

/// Development only (debug and `dev` builds): `MCL_LANGUAGE=<code>` shows a test copy in that
/// language, also one that isn't offered yet, and offers every one in Options; `all` only offers
/// them. `en-xa` is the made-up language whose texts are 40 % longer.
fn tried_out() -> Option<String> {
    #[cfg(test)]
    {
        TRIED.get().map(str::to_owned)
    }
    #[cfg(not(test))]
    {
        if !cfg!(any(debug_assertions, feature = "dev")) {
            return None;
        }
        std::env::var("MCL_LANGUAGE").ok().filter(|c| !c.is_empty())
    }
}

/// Tests ask nothing of Windows, and change the language of their own thread only: English is what
/// "Follow Windows" finds there.
#[cfg(test)]
fn choose(code: &str) {
    mcl_language::stay_with(if code == FOLLOW { "en" } else { code });
}

/// Uses `code`, or follows Windows with [`FOLLOW`].
#[cfg(not(test))]
fn choose(code: &str) {
    #[cfg(any(debug_assertions, feature = "dev"))]
    if tried_out().is_some() && mcl_language::try_out(code) {
        return;
    }
    mcl_language::choose((code != FOLLOW).then_some(code));
}

/// The language this run starts in, before anything is shown.
pub fn start(prefs: &Prefs) {
    choose(&state(prefs).chosen);
}

/// What Options shows as chosen. A saved language this version doesn't offer follows Windows.
pub fn state(prefs: &Prefs) -> State {
    let asked = tried_out().filter(|c| c != "all");
    let wanted = asked.or_else(|| prefs.language().map(str::to_owned));
    let mut offered = choices().into_iter().map(|c| c.code);
    let chosen = wanted.and_then(|w| offered.find(|c| c.eq_ignore_ascii_case(&w)));
    State {
        chosen: chosen.unwrap_or(FOLLOW).to_owned(),
        picked: None,
    }
}

/// The person picked `code` in Options: used from this frame on.
pub fn switch(ctx: &egui::Context, code: &str) {
    choose(code);
    #[cfg(windows)]
    crate::crash::language_changed();
    ctx.set_fonts(crate::fonts());
    ctx.request_repaint();
}

/// The languages Options offers. Only English until a speaker has reviewed another one's file:
/// then there is nothing to choose, and Options doesn't ask.
pub fn choices() -> Vec<Choice> {
    #[cfg(any(debug_assertions, feature = "dev"))]
    if tried_out().is_some() {
        return mcl_language::all_choices();
    }
    mcl_language::choices()
}

/// Puts the fonts of the language's own scripts (mcl-language's list) behind the interface font,
/// from Windows' Fonts folder `dir`, for the texts egui draws. What Windows draws itself (text.rs)
/// finds its fonts alone.
pub fn add_fonts(defs: &mut FontDefinitions, dir: &Path) {
    for files in mcl_language::fonts(mcl_language::code()) {
        let found = files
            .iter()
            .find_map(|f| std::fs::read(dir.join(f)).ok().map(|bytes| (*f, bytes)));
        let Some((name, bytes)) = found else {
            tracing::warn!("none of the fonts {files:?} is here");
            continue;
        };
        let data = Arc::new(FontData::from_owned(bytes));
        defs.font_data.insert(name.into(), data);
        if let Some(family) = defs.families.get_mut(&FontFamily::Proportional) {
            let behind = family.iter().position(|f| f == "ui").map_or(0, |at| at + 1);
            family.insert(behind, name.into());
        }
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::TRIED;
