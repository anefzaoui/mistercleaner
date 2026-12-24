//! Mister Cleaner's texts in the person's language (#45).
//!
//! The English text is the key, and it is in the program: a text without a translation shows in
//! English. Each language is one file in `languages/` (craft-i18n's format), which a translator can
//! change without knowing Rust; docs/translations.md says how, and how a page's texts are moved
//! here.
//!
//! - [`t`] for a text, [`tc`] where the same English can mean two things, [`tn`] for a count, and
//!   [`fill`] for the `{name}` places in one.
//! - [`mark`] and [`mark_in`] for a text that is written in one place and looked up in another.
//! - [`integer`], [`decimal`], [`percent`], [`size`], [`date`] and [`date_time`] write values.
//!
//! Never translated: names of files, paths, registry keys, the log, and a crash report's fields.
//!
//! Until [`choose`] is called the language is English, whatever Windows' is: a test reads the same
//! texts on every PC.

mod fonts;
mod place;
#[cfg(any(test, debug_assertions, feature = "dev", feature = "tools"))]
mod pseudo;
#[cfg(any(test, feature = "tools"))]
pub mod scan;
mod values;

use std::sync::{Mutex, OnceLock, RwLock};

use craft_i18n::{Digits, I18n, Lang, Region};

pub use craft_i18n::ltr;
pub use fonts::fonts;
pub use place::for_classic;
pub use values::{date, date_time, decimal, integer, percent, size};

/// A language's file.
struct File {
    code: &'static str,
    /// Its name in English, for a crash report.
    english: &'static str,
    text: &'static str,
}

/// Every translation, by code. A file is offered in Options once a speaker reviewed it
/// ([`reviewed`]).
const FILES: &[File] = &[
    File {
        code: "ar",
        english: "Arabic",
        text: include_str!("../languages/ar.tsv"),
    },
    File {
        code: "fr",
        english: "French",
        text: include_str!("../languages/fr.tsv"),
    },
];

/// Every English text, with its notes for translators. The program itself doesn't need it.
#[cfg(any(test, debug_assertions, feature = "dev", feature = "tools"))]
const ENGLISH: &str = include_str!("../languages/en.tsv");

/// The line that names who read a whole file and stands by it.
const REVIEWED_BY: &str = "# Reviewed by: ";

/// Whether the file `text` names the speaker who reviewed it, in its heading.
fn reviewed(text: &str) -> bool {
    text.lines()
        .take_while(|l| l.starts_with('#') || l.is_empty())
        .filter_map(|l| l.strip_prefix(REVIEWED_BY))
        .any(|who| !who.trim().is_empty())
}

/// The languages a person can choose, by code; English, which is always there, isn't among them.
fn offered() -> Vec<&'static str> {
    let files = FILES.iter().filter(|f| reviewed(f.text));
    files.map(|f| f.code).collect()
}

/// One language, ready for lookups. Its number and date formats are its own, so a test that uses
/// one language never changes another's.
struct Language {
    code: &'static str,
    lang: Lang,
    i18n: I18n,
}

impl Language {
    fn make(code: &'static str) -> Option<Language> {
        let mut files: Vec<(String, String, String)> = Vec::new();
        for f in FILES {
            files.push((f.code.to_owned(), String::new(), f.text.to_owned()));
        }
        #[cfg(any(test, debug_assertions, feature = "dev", feature = "tools"))]
        if code == pseudo::CODE {
            files.push((code.to_owned(), String::new(), pseudo::catalog(ENGLISH)));
        }
        let (i18n, _) = I18n::from_owned(files, &[code]);
        let lang = i18n.from_code(code)?;
        i18n.set_region(&Region::from_tag(code), Digits::Locale);
        Some(Language { code, lang, i18n })
    }

    /// The language `code` (any case), made once and kept.
    fn of(code: &str) -> Option<&'static Language> {
        static MADE: Mutex<Vec<&'static Language>> = Mutex::new(Vec::new());
        let known = known().into_iter().find(|c| c.eq_ignore_ascii_case(code))?;
        let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(l) = made.iter().copied().find(|l| l.code == known) {
            return Some(l);
        }
        let new: &'static Language = Box::leak(Box::new(Language::make(known)?));
        made.push(new);
        Some(new)
    }

    fn english() -> &'static Language {
        static ENGLISH: OnceLock<&'static Language> = OnceLock::new();
        ENGLISH.get_or_init(|| Language::of("en").expect("English is always there"))
    }
}

/// Every code there is, offered or not, English first.
fn known() -> Vec<&'static str> {
    let mut all = vec!["en"];
    all.extend(FILES.iter().map(|f| f.code));
    #[cfg(any(test, debug_assertions, feature = "dev", feature = "tools"))]
    all.push(pseudo::CODE);
    all
}

static CURRENT: RwLock<Option<&'static Language>> = RwLock::new(None);

#[cfg(any(test, feature = "tools"))]
thread_local! {
    static HERE: std::cell::Cell<Option<&'static Language>> = const { std::cell::Cell::new(None) };
}

/// The language in use.
fn now() -> &'static Language {
    #[cfg(any(test, feature = "tools"))]
    if let Some(l) = HERE.get() {
        return l;
    }
    let current = *CURRENT.read().unwrap_or_else(|e| e.into_inner());
    current.unwrap_or_else(Language::english)
}

/// Tests: runs `f` with the language `code` on this thread only, offered or not (`en-xa` is the
/// made-up one that makes texts longer).
#[cfg(any(test, feature = "tools"))]
pub fn with<R>(code: &str, f: impl FnOnce() -> R) -> R {
    struct Back(Option<&'static Language>);
    impl Drop for Back {
        fn drop(&mut self) {
            HERE.set(self.0);
        }
    }
    let language = Language::of(code).unwrap_or_else(|| panic!("no language {code:?}"));
    let _back = Back(HERE.replace(Some(language)));
    f()
}

/// Tests: uses the language `code` on this thread from now on, until the [`with`] around it ends.
#[cfg(any(test, feature = "tools"))]
pub fn stay_with(code: &str) {
    let language = Language::of(code).unwrap_or_else(|| panic!("no language {code:?}"));
    HERE.set(Some(language));
}

/// Uses the language `code` from now on. With none, or a code that isn't offered here (from
/// another version's settings), it follows Windows' display languages. Numbers and dates are
/// written as Windows' region says when the region is in that language, else as the language
/// usually writes them.
pub fn choose(code: Option<&str>) {
    let offered = offered();
    let code = code
        .and_then(|c| offers(&offered, c))
        .unwrap_or_else(|| match_offered(&offered, sys_locale::get_locales()));
    apply(code, &Region::system());
}

/// Test copies (debug and `dev` builds): uses `code`, offered or not. False when there is no such
/// language.
#[cfg(any(test, debug_assertions, feature = "dev"))]
pub fn try_out(code: &str) -> bool {
    let known = known().into_iter().find(|c| c.eq_ignore_ascii_case(code));
    if let Some(code) = known {
        apply(code, &Region::system());
    }
    known.is_some()
}

fn apply(code: &str, system: &Region) {
    let Some(language) = Language::of(code) else {
        return;
    };
    let region = region_for(language.code, system);
    language.i18n.set_region(&region, Digits::Locale);
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(language);
}

/// The region values are written for: Windows' own (`system`) when it is in the language `code`
/// (a Swiss region with a German window), else the language's usual one.
fn region_for(code: &str, system: &Region) -> Region {
    let language = |tag: &str| tag.split(['-', '_']).next().map(str::to_ascii_lowercase);
    if language(&system.numbers) == language(code) {
        system.clone()
    } else {
        Region::from_tag(code)
    }
}

/// `code` as it is offered (English or one of `offered`), whatever its case.
fn offers(offered: &[&'static str], code: &str) -> Option<&'static str> {
    let mut all = std::iter::once("en").chain(offered.iter().copied());
    all.find(|c| c.eq_ignore_ascii_case(code))
}

/// The first of `tags` (Windows' display languages, the most wanted first) that is offered, else
/// English. `pt-PT` finds `pt-br` when that is the only Portuguese; Latin Serbian never finds
/// Cyrillic (craft-i18n's rules).
fn match_offered(offered: &[&'static str], tags: impl IntoIterator<Item = String>) -> &'static str {
    let files = offered
        .iter()
        .map(|c| (c.to_string(), String::new(), String::new()));
    let (i18n, _) = I18n::from_owned(files, offered);
    let tags: Vec<String> = tags.into_iter().collect();
    let found = i18n.match_tags(tags.iter().map(String::as_str));
    offers(offered, i18n.code(found)).unwrap_or("en")
}

/// A language to choose: its code and its name in itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub code: &'static str,
    pub name: &'static str,
}

/// The languages to choose from, English first. Only English while no file was reviewed: then
/// there is nothing to choose.
pub fn choices() -> Vec<Choice> {
    choices_of(&offered())
}

/// Every language there is, offered or not, for test copies.
#[cfg(any(test, debug_assertions, feature = "dev", feature = "tools"))]
pub fn all_choices() -> Vec<Choice> {
    choices_of(&known()[1..])
}

fn choices_of(codes: &[&'static str]) -> Vec<Choice> {
    let all = std::iter::once("en").chain(codes.iter().copied());
    all.filter_map(Language::of)
        .map(|l| Choice {
            code: l.code,
            name: l.i18n.name(l.lang),
        })
        .collect()
}

/// The code of the language in use (`en`, `fr`).
pub fn code() -> &'static str {
    now().code
}

/// The language's English name, for a crash report, whose text stays English.
pub fn english_name() -> &'static str {
    let code = code();
    let file = FILES.iter().find(|f| f.code == code);
    file.map_or("English", |f| f.english)
}

/// Whether the language is written from right to left.
pub fn rtl() -> bool {
    let l = now();
    l.i18n.rtl(l.lang)
}

/// The app's tests and its debug builds made with them: panics when no key of `any` is in the
/// English file. A text written in one place and looked up in another (`t(NAME)`) without its
/// [`mark`] is in no language's file, and the tool can't see it: it would stay English unnoticed.
#[cfg(all(feature = "tools", debug_assertions, not(test)))]
fn has_a_row(any: &[(&str, &str)]) {
    use std::collections::HashSet;
    static ROWS: OnceLock<HashSet<(String, String)>> = OnceLock::new();
    let rows = ROWS.get_or_init(|| {
        let forms = craft_i18n::plural_forms("en");
        let (rows, _) = craft_i18n::catalog::parse(ENGLISH, forms);
        rows.into_iter().map(|r| (r.context, r.source)).collect()
    });
    let known = any
        .iter()
        .any(|(context, source)| rows.contains(&(context.to_string(), source.to_string())));
    assert!(
        known,
        "not in languages/en.tsv: {any:?}; mark() it where it is written, then {}",
        scan::HOW
    );
}

#[cfg(not(all(feature = "tools", debug_assertions, not(test))))]
fn has_a_row(_any: &[(&str, &str)]) {}

/// `source` in the language in use.
pub fn t(source: &'static str) -> &'static str {
    has_a_row(&[("", source)]);
    let l = now();
    l.i18n.t(l.lang, source)
}

/// `source` in the language in use, for the meaning `context` names ("options": a page of
/// Options): its own row first, then the plain one.
pub fn tc(context: &str, source: &'static str) -> &'static str {
    has_a_row(&[(context, source), ("", source)]);
    let l = now();
    l.i18n.tc(l.lang, context, source)
}

/// A count in words: `one` and `other` are the English forms, with `{n}` for the number, which is
/// written as [`integer`] writes it. Other `{name}` places are left for [`fill`].
pub fn tn(n: u64, one: &'static str, other: &'static str) -> String {
    #[cfg(all(feature = "tools", debug_assertions, not(test)))]
    has_a_row(&[("@plural", &format!("{one}|{other}"))]);
    let l = now();
    l.i18n.trn(l.lang, n, one, other)
}

/// Puts `values` in the `{name}` places of the translated text `template`. In a text that reads
/// from right to left each value keeps its own direction.
pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
    craft_i18n::fmt(template, values)
}

/// Marks `source` as a text to translate, where it is written; it is looked up with [`t`] where it
/// is shown. Gives it back as it is.
pub const fn mark(source: &'static str) -> &'static str {
    source
}

/// [`mark`] for a text looked up with [`tc`], in the same `context`.
pub const fn mark_in(_context: &'static str, source: &'static str) -> &'static str {
    source
}

#[cfg(test)]
mod tests;
