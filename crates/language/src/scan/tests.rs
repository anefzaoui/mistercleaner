use super::*;

fn used(source: &str) -> Vec<Key> {
    read("a.rs", source, true).used.into_keys().collect()
}

fn direct(source: &str) -> Vec<String> {
    let found = read("a.rs", source, false).direct;
    found.into_iter().map(|d| d.text).collect()
}

fn key(context: &str, source: &str) -> Key {
    (context.into(), source.into())
}

#[test]
fn a_call_gives_its_text() {
    let source = r##"
        let a = t("Theme");
        let b = mcl_language::t("Light \u{2026}\n\"two\"");
        const C: &str = mark("Not saved");
        p("about", mark_in("options", "About"));
        tc("unit", UNITS[n]);
        tn(files.len(), "{n} file", "{n} files");
        t(LABEL);
        t(r#"a "raw" one"#);
        t("one that goes \
           on");
    "##;
    let wanted = [
        key("", "Light …\n\"two\""),
        key("", "Not saved"),
        key("", "Theme"),
        key("", "a \"raw\" one"),
        key("", "one that goes on"),
        key("@plural", "{n} file|{n} files"),
        key("options", "About"),
    ];
    assert_eq!(used(source), wanted);
}

#[test]
fn a_call_in_a_comment_a_string_or_a_test_is_none() {
    let source = r##"
        // t("a comment")
        /* t("a /* longer */ comment") */
        let s = "t(\"a string\")";
        let c = ['"', '\'', '\\', '\u{22}'];
        fn t(source: &str) {}
        x.t("a method");
        #[test]
        fn one() { t("a test"); }
        #[cfg(test)]
        mod tests { fn f<'a>(x: &'a str) { t("in tests"); } }
        #[cfg(any(test, debug_assertions))]
        t("a statement");
        t("Seen");
    "##;
    assert_eq!(used(source), [key("", "Seen")]);
    assert!(used("#![cfg(test)]\nt(\"a whole file\");").is_empty());
}

#[test]
fn calls_count_only_where_the_crate_is_named() {
    let call = "fn f() { t(\"Theme\") }";
    assert!(read("a.rs", call, false).used.is_empty());
    let named = format!("use mcl_language::t;\n{call}");
    assert_eq!(read("a.rs", &named, false).used.len(), 1);
}

#[test]
fn a_text_that_cant_be_read_is_a_problem() {
    for source in ["tn(1, one, other)", "tc(section, \"About\")"] {
        assert_eq!(read("a.rs", source, true).problems.len(), 1, "{source}");
    }
}

#[test]
fn a_note_belongs_to_the_text_below_it() {
    let source = "
        // For translators: the look of the window,
        // light or dark
        let a = t(\"Theme\");
        let b = t(\"Light\");
    ";
    let found = read("a.rs", source, true).used;
    let notes = |s: &str| found[&key("", s)].notes.iter().cloned().collect::<Vec<_>>();
    assert_eq!(notes("Theme"), ["the look of the window, light or dark"]);
    assert_eq!(notes("Light"), [""; 0]);
}

#[test]
fn direct_texts_are_the_ones_for_people() {
    let source = r#"
        draw("Nothing starts with Windows.");
        button("Startup");
        format!("{n} files, {size}");
        let key = "theme"; let s = "custom_ticks";
        let path = "SOFTWARE\\Microsoft Windows";
        let url = "https://example.com/some page";
        tracing::info!("the page is read");
        assert!(ok, "never seen");
        std::env::var("Some Thing");
        x.expect("a value is there");
        #[expect(dead_code, reason = "a later step")]
        let n = "{n} {m}";
        #[cfg(test)]
        draw("only in tests");
    "#;
    let wanted = [
        "Nothing starts with Windows.",
        "Startup",
        "{n} files, {size}",
    ];
    assert_eq!(direct(source), wanted);
}

fn two_texts() -> BTreeMap<Key, About> {
    let source = "t(\"Theme: {name}\"); tn(n, \"{n} file\", \"{n} files\");";
    read("a.rs", source, true).used
}

const FRENCH: &str = "\
# Mister Cleaner in French
# Not reviewed by a speaker
@id\tlanguage.name\tFrançais
\tTheme: {name}\tThème : {name}
@plural\t{n} file|{n} files\t{n} fichier|{n} fichiers
";

#[test]
fn a_whole_file_has_no_problem() {
    assert_eq!(check("fr", FRENCH, &two_texts()), [""; 0]);
    let reviewed = FRENCH.replace("# Not reviewed by a speaker", "# Reviewed by: A. Speaker");
    assert_eq!(check("fr", &reviewed, &two_texts()), [""; 0]);
}

#[test]
fn whatever_is_out_of_step_is_named() {
    let cases = [
        // A missing row; one too many; a place that differs; a form too few.
        ("\tTheme: {name}\tThème : {name}\n", "", "missing"),
        ("@id", "\tGone\tParti\n@id", "no text of the program"),
        ("Thème : {name}", "Thème : {nom}", "placeholders differ"),
        ("{n} fichier|{n} fichiers", "{n} fichiers", "plural forms"),
        ("@id\tlanguage.name\tFrançais\n", "", "the language's name"),
        ("# Not reviewed by a speaker\n", "", "its heading"),
        ("# Not", "# Reviewed by: A.\n# Not", "its heading"),
        ("@id", "#? \tTheme: {name}\n@id", "still waiting"),
    ];
    for (from, to, says) in cases {
        let changed = FRENCH.replacen(from, to, 1);
        assert_ne!(changed, FRENCH, "{says}");
        let problems = check("fr", &changed, &two_texts());
        assert!(
            problems.iter().any(|p| p.contains(says)),
            "{says}: {problems:?}"
        );
    }
}

#[test]
fn an_update_keeps_translations_and_lists_what_waits() {
    let mut used = two_texts();
    used.extend(read("b.rs", "t(\"New one\");", true).used);
    used.remove(&key("@plural", "{n} file|{n} files"));
    let new = update("fr", FRENCH, &used).unwrap();
    assert!(new.starts_with("# Mister Cleaner in French\n# Not reviewed by a speaker\n@id"));
    assert!(new.contains("\n\tTheme: {name}\tThème : {name}\n"), "{new}");
    assert!(new.contains("\n#? \tNew one\n"), "{new}");
    assert!(!new.contains("fichier"), "{new}");
    assert_eq!(check("fr", &new, &used), [""; 0]);
    // Done twice, nothing changes.
    assert_eq!(update("fr", &new, &used).unwrap(), new);
}

#[test]
fn an_update_never_drops_a_row_it_cant_read() {
    let broken = FRENCH.replace("Thème : {name}", "Thème");
    let problems = update("fr", &broken, &two_texts()).unwrap_err();
    assert!(problems[0].contains("line 4"), "{problems:?}");
}

#[test]
fn the_english_file_reads_back_as_the_code_has_it() {
    let used = two_texts();
    let (rows, waiting, problems) = rows("en", &english(&used));
    assert_eq!((waiting.len(), problems.len()), (0, 0));
    let mut keys: Vec<Key> = rows.into_keys().filter(|k| *k != name_row()).collect();
    keys.sort();
    assert_eq!(keys, used.into_keys().collect::<Vec<_>>());
}
