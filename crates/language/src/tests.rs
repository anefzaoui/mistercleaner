use craft_i18n::{CalendarDate, DateStyle, DateTime};

use super::*;

fn plain(s: &str) -> String {
    // CLDR writes narrow and plain no-break spaces; a test reads them as spaces.
    craft_i18n::strip_isolates(s).replace(['\u{a0}', '\u{202f}'], " ")
}

#[test]
fn english_is_the_language_until_one_is_chosen() {
    assert_eq!((code(), rtl()), ("en", false));
    assert_eq!(t("Theme"), "Theme");
    assert_eq!(english_name(), "English");
}

#[test]
fn a_text_without_a_translation_shows_in_english() {
    for code in ["fr", "ar"] {
        with(code, || {
            assert_eq!(t("No file has this text"), "No file has this text");
            assert_eq!(
                tn(1, "{n} moon", "{n} moons"),
                tn(1, "{n} moon", "{n} moons")
            );
            assert!(tn(2, "{n} moon", "{n} moons").contains("moons"));
        });
    }
}

#[test]
fn a_language_chosen_for_one_thread_ends_there() {
    with("fr", || {
        assert_eq!(code(), "fr");
        with("ar", || assert!(rtl()));
        assert_eq!((code(), english_name()), ("fr", "French"));
        let elsewhere = std::thread::spawn(code).join().unwrap();
        assert_eq!(elsewhere, "en");
    });
    assert_eq!(code(), "en");
}

#[test]
fn sizes_are_custom_cleans_in_english() {
    for (bytes, shown) in [
        (0, "0 bytes"),
        (1, "1 byte"),
        (512, "512 bytes"),
        (1024, "1.0 KB"),
        (4300, "4.1 KB"),
        (10 * 1024 - 1, "9.9 KB"),
        (10 * 1024, "10 KB"),
        (35 * 1024 * 1024 + 900_000, "35 MB"),
        (1_395_864_371, "1.2 GB"),
        (5 << 40, "5.0 TB"),
        (u64::MAX, "16,777,215 TB"),
    ] {
        assert_eq!(size(bytes), shown);
    }
}

#[test]
fn values_are_written_as_each_language_writes_them() {
    assert_eq!(integer(1_234_567), "1,234,567");
    assert_eq!(decimal(1234.5, 1), "1,234.5");
    assert_eq!(percent(0.135, 1), "13.5%");
    with("fr", || {
        assert_eq!(plain(&integer(1_234_567)), "1 234 567");
        assert_eq!(plain(&decimal(1234.5, 1)), "1 234,5");
        assert_eq!(plain(&percent(0.135, 1)), "13,5 %");
        assert_eq!(plain(&size(4300)), "4,1 Ko");
        // French counts 0 with one, English with many.
        assert_eq!(plain(&size(0)), "0 octet");
        assert_eq!(plain(&size(2)), "2 octets");
    });
}

#[test]
fn a_date_is_written_as_the_language_writes_it() {
    let day = CalendarDate::new(2026, 12, 24).unwrap();
    let at = DateTime::from_unix(day.days() * 86_400, craft_i18n::TimeZone::Utc);
    let shown = || plain(&values::written(at, DateStyle::DATE));
    assert_eq!(shown(), "Dec 24, 2026");
    assert_eq!(with("fr", shown), "24 déc. 2026");
    assert_ne!(with("ar", shown), shown());
}

#[test]
fn a_value_keeps_its_direction_in_a_right_to_left_text() {
    let version = |code| {
        with(code, || {
            fill(t("Version {version} is available"), &[("version", "1.2")])
        })
    };
    assert_eq!(version("en"), "Version 1.2 is available");
    let arabic = version("ar");
    assert!(arabic.contains("\u{2068}1.2\u{2069}"), "{arabic:?}");
    assert!(!with("ar", || for_classic(&arabic).into_owned()).contains('\u{2068}'));
}

#[test]
fn only_a_reviewed_file_is_offered() {
    assert!(reviewed(
        "# In French\n# Reviewed by: A. Speaker, 2027\n@id\tx\ty\n"
    ));
    for not in [
        "# In French\n# Not reviewed by a speaker\n",
        "# In French\n# Reviewed by: \n",
        "",
        // Not in the heading: a note or a text can say anything.
        "@id\tx\ty\n# Reviewed by: A. Speaker\n",
    ] {
        assert!(!reviewed(not), "{not:?}");
    }
    let offered = offered();
    for f in FILES {
        assert_eq!(offered.contains(&f.code), reviewed(f.text), "{}", f.code);
    }
    let codes: Vec<_> = choices().iter().map(|c| c.code).collect();
    assert_eq!(codes[0], "en");
    assert_eq!(codes[1..], offered);
}

#[test]
fn windows_languages_pick_the_first_that_is_offered() {
    let pick = |offered: &[&'static str], tags: &[&str]| {
        match_offered(offered, tags.iter().map(|t| t.to_string()))
    };
    assert_eq!(pick(&["fr", "ar"], &["fr-CA", "en-US"]), "fr");
    assert_eq!(pick(&["fr", "ar"], &["de-DE", "ar-EG", "fr-FR"]), "ar");
    assert_eq!(pick(&["fr"], &["en-GB", "fr-FR"]), "en");
    // One that isn't offered is passed over.
    assert_eq!(pick(&["fr"], &["ar-EG", "fr-FR"]), "fr");
    assert_eq!(pick(&[], &["fr-FR"]), "en");
    assert_eq!(pick(&["fr"], &[]), "en");
    // The made-up language is nobody's.
    assert_eq!(pick(&["fr"], &["en-XA"]), "en");
}

#[test]
fn a_saved_language_that_isnt_offered_isnt_used() {
    assert_eq!(offers(&["fr"], "FR"), Some("fr"));
    assert_eq!(offers(&["fr"], "en"), Some("en"));
    for not in ["ar", "xx", "", "en-xa"] {
        assert_eq!(offers(&["fr"], not), None, "{not:?}");
    }
}

#[test]
fn windows_region_counts_only_in_its_own_language() {
    let swiss = Region::from_tag("fr-CH");
    assert_eq!(region_for("fr", &swiss), swiss);
    assert_eq!(region_for("ar", &swiss), Region::from_tag("ar"));
}

#[test]
fn every_choice_has_its_own_name() {
    let names: Vec<_> = all_choices().iter().map(|c| c.name).collect();
    assert_eq!(names[..3], ["English", "العربية", "Français"]);
}

/// Every file in the folder is in the program, and the other way round.
#[test]
fn every_file_is_built_in() {
    let on_disk = scan::files(&scan::crates()).unwrap();
    let on_disk: Vec<&str> = on_disk.iter().map(|(code, _)| code.as_str()).collect();
    let built_in: Vec<&str> = FILES.iter().map(|f| f.code).collect();
    assert_eq!(on_disk, built_in);
}
