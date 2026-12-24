use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::PathBuf;

use mcl_language::scan;
use skrifa::{FontRef, MetadataProvider};

thread_local! {
    /// `MCL_LANGUAGE`, for the test on this thread.
    pub static TRIED: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// The texts in the code and the languages' files say the same: none missing, none left over, no
/// `{name}` that differs. Here and not in crates/language, as a change to a page runs these tests.
#[test]
fn the_languages_files_are_in_step_with_the_code() {
    let problems = scan::out_of_step(&scan::crates()).unwrap();
    assert!(
        problems.is_empty(),
        "{}\n{}",
        problems.join("\n"),
        scan::HOW
    );
}

/// Only the program speaks a language: the crash report, the log and the change journal are the
/// same everywhere, so their crates don't have the texts.
#[test]
fn only_the_program_has_the_texts() {
    let mut with_them = Vec::new();
    for dir in std::fs::read_dir(scan::crates()).unwrap().flatten() {
        let Ok(manifest) = std::fs::read_to_string(dir.path().join("Cargo.toml")) else {
            continue;
        };
        if manifest.lines().any(|l| l.starts_with("mcl-language")) {
            with_them.push(dir.file_name().into_string().unwrap());
        }
    }
    assert_eq!(with_them, ["app"]);
}

/// The letters of `wanted` that none of the fonts `files` has.
fn missing(wanted: &BTreeSet<char>, files: &[PathBuf]) -> BTreeSet<char> {
    let mut missing = wanted.clone();
    // Marks that only say a direction show nothing.
    missing.retain(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{2066}'..='\u{2069}'));
    for file in files {
        let bytes = std::fs::read(file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
        let font = FontRef::from_index(&bytes, 0).unwrap();
        let letters = font.charmap();
        missing.retain(|c| letters.map(*c).is_none());
    }
    missing
}

fn windows_fonts() -> PathBuf {
    let windows = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    PathBuf::from(windows).join("Fonts")
}

/// Every letter of every language is in the fonts it is drawn with: Segoe UI for what egui draws,
/// Tahoma for what Windows draws, each with the language's own fonts behind it.
#[cfg(windows)]
#[test]
fn every_letter_has_a_font() {
    let dir = windows_fonts();
    for (code, path) in scan::files(&scan::crates()).unwrap() {
        let letters = scan::letters(&code, &std::fs::read_to_string(path).unwrap());
        assert!(!letters.is_empty(), "{code}");
        for first in ["segoeui.ttf", "tahoma.ttf"] {
            let mut files = vec![dir.join(first)];
            for script in mcl_language::fonts(&code) {
                files.extend(script.iter().map(|f| dir.join(f)).find(|f| f.exists()));
            }
            let missing = missing(&letters, &files);
            assert!(
                missing.is_empty(),
                "{code}, {first}: no font has {missing:?}"
            );
        }
    }
}

/// The check above sees a letter no font has.
#[cfg(windows)]
#[test]
fn a_letter_without_a_font_is_found() {
    let wanted = BTreeSet::from(['a', 'é', 'ش', '漢']);
    let tahoma = windows_fonts().join("tahoma.ttf");
    assert_eq!(missing(&wanted, &[tahoma]), BTreeSet::from(['漢']));
}

/// An Arabic window gets the fonts of its script behind the interface font, and an English one
/// none.
#[cfg(windows)]
#[test]
fn a_languages_fonts_come_behind_the_interface_font() {
    let family = |code| {
        mcl_language::with(code, || {
            crate::fonts().families[&egui::FontFamily::Proportional].clone()
        })
    };
    assert_eq!(family("ar")[..2], ["ui", "tahoma.ttf"]);
    assert_eq!(family("en")[0], "ui");
    assert!(!family("en").contains(&"tahoma.ttf".to_owned()));
}

/// A text looked up by its name needs its `mark`: without one no file has it, and a test says so.
#[test]
#[should_panic(expected = "not in languages/en.tsv")]
fn a_text_nobody_marked_is_noticed() {
    const NAME: &str = "A name without its mark";
    mcl_language::t(NAME);
}
