//! Reads the program's source code for its texts: the ones that go through this crate, which the
//! files in `languages/` have to carry, and the ones still written directly in a page.
//!
//! It knows Rust's comments, strings and brackets, not its grammar, which is enough here: a text to
//! translate is written as a string in the call itself.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use craft_i18n::catalog;

use crate::REVIEWED_BY;

/// The heading line of a file nobody has read yet.
pub const NOT_REVIEWED: &str = "# Not reviewed by a speaker";
/// Starts the line of a text that waits for its translation, in a language's file.
const WAITING: &str = "#? ";
/// Starts a comment above a text that tells translators what it is.
const NOTE: &str = "For translators:";
/// How to put right what the checks find.
pub const HOW: &str = "run: cargo run -p mcl-language --features tools --example texts -- update";

/// A text the program shows through this crate: its context (empty, one of the code's, or
/// `@plural`) and its English, as a row of the files has them.
pub type Key = (String, String);

/// What is said about a text to translators: the notes, and the source files that show it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub notes: BTreeSet<String>,
    pub files: BTreeSet<String>,
}

/// A text written directly in the code.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Direct {
    pub file: String,
    pub line: usize,
    pub text: String,
}

/// What the source code has.
#[derive(Debug, Default)]
pub struct Found {
    pub used: BTreeMap<Key, About>,
    pub direct: Vec<Direct>,
    /// Calls whose text can't be read from the code.
    pub problems: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Word(String),
    Text(String),
    Comment(String),
    /// A number, a single character or a lifetime.
    Other,
    Sign(char),
}

type Tokens = Vec<(Token, usize)>;

/// `source` cut into tokens, each with its line.
fn tokens(source: &str) -> Tokens {
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let (mut i, mut line) = (0, 1);
    let at = |i: usize| chars.get(i).copied().unwrap_or('\0');
    let word = |c: char| c.is_alphanumeric() || c == '_';
    while i < chars.len() {
        let (c, first_line) = (chars[i], line);
        let start = i;
        let token = if c.is_whitespace() {
            i += 1;
            None
        } else if c == '/' && at(i + 1) == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            let text: String = chars[start..i].iter().collect();
            Some(Token::Comment(text.trim_start_matches('/').trim().into()))
        } else if c == '/' && at(i + 1) == '*' {
            let mut depth = 0;
            loop {
                match (at(i), at(i + 1)) {
                    ('/', '*') => (depth, i) = (depth + 1, i + 2),
                    ('*', '/') => (depth, i) = (depth - 1, i + 2),
                    _ => i += 1,
                }
                if depth == 0 || i >= chars.len() {
                    break;
                }
            }
            Some(Token::Comment(String::new()))
        } else if let Some((text, end)) = string(&chars, i) {
            i = end;
            Some(Token::Text(text))
        } else if c == '\'' {
            // A character ('a', '\n', '\u{a0}') or a lifetime ('a).
            if at(i + 1) == '\\' {
                i += 3;
                while i < chars.len() && chars[i] != '\'' {
                    i += 1;
                }
                i += 1;
            } else if at(i + 2) == '\'' {
                i += 3;
            } else {
                i += 1;
                while word(at(i)) {
                    i += 1;
                }
            }
            Some(Token::Other)
        } else if word(c) {
            while word(at(i)) {
                i += 1;
            }
            Some(match c.is_ascii_digit() {
                true => Token::Other,
                false => Token::Word(chars[start..i].iter().collect()),
            })
        } else {
            i += 1;
            Some(Token::Sign(c))
        };
        i = i.min(chars.len());
        line += chars[start..i].iter().filter(|c| **c == '\n').count();
        out.extend(token.map(|t| (t, first_line)));
    }
    out
}

/// The string that starts at `i` (`"…"`, `r#"…"#`, `b"…"`), as the program has it, and where it
/// ends.
fn string(chars: &[char], i: usize) -> Option<(String, usize)> {
    let at = |i: usize| chars.get(i).copied().unwrap_or('\0');
    let mut i = i;
    if matches!(at(i), 'b' | 'c') && matches!(at(i + 1), '"' | 'r') {
        i += 1;
    }
    let mut hashes = 0;
    let raw = at(i) == 'r' && matches!(at(i + 1), '"' | '#');
    if raw {
        i += 1;
        while at(i) == '#' {
            (hashes, i) = (hashes + 1, i + 1);
        }
    }
    if at(i) != '"' {
        return None;
    }
    i += 1;
    let mut text = String::new();
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        if raw {
            if c == '"' && (0..hashes).all(|h| at(i + h) == '#') {
                return Some((text, i + hashes));
            }
            text.push(c);
            continue;
        }
        match c {
            '"' => return Some((text, i)),
            '\\' => {
                let escaped = at(i);
                i += 1;
                match escaped {
                    'n' => text.push('\n'),
                    't' => text.push('\t'),
                    'r' => text.push('\r'),
                    '0' => text.push('\0'),
                    // The line goes on at the next one's first letter.
                    '\n' | '\r' => {
                        while at(i).is_whitespace() {
                            i += 1;
                        }
                    }
                    'x' => {
                        let hex: String = chars[i.min(chars.len())..(i + 2).min(chars.len())]
                            .iter()
                            .collect();
                        text.extend(u8::from_str_radix(&hex, 16).ok().map(char::from));
                        i += 2;
                    }
                    'u' => {
                        let hex: String = chars[i.min(chars.len())..]
                            .iter()
                            .take_while(|c| **c != '}')
                            .collect();
                        i += hex.chars().count() + 1;
                        let hex = hex.trim_start_matches('{').replace('_', "");
                        let code = u32::from_str_radix(&hex, 16).ok();
                        text.extend(code.and_then(char::from_u32));
                    }
                    c => text.push(c),
                }
            }
            c => text.push(c),
        }
    }
    Some((text, i))
}

fn sign(tokens: &Tokens, i: usize) -> Option<char> {
    match tokens.get(i) {
        Some((Token::Sign(c), _)) => Some(*c),
        _ => None,
    }
}

fn word(tokens: &Tokens, i: usize) -> Option<&str> {
    match tokens.get(i) {
        Some((Token::Word(w), _)) => Some(w),
        _ => None,
    }
}

/// How far a bracket opens or closes.
fn turn(t: &Token) -> i32 {
    match t {
        Token::Sign('(' | '[' | '{') => 1,
        Token::Sign(')' | ']' | '}') => -1,
        _ => 0,
    }
}

/// The place after the bracket that closes the one at `open`.
fn closed(tokens: &Tokens, open: usize) -> usize {
    let mut depth = 0;
    for (i, (t, _)) in tokens.iter().enumerate().skip(open) {
        depth += turn(t);
        if depth == 0 {
            return i + 1;
        }
    }
    tokens.len()
}

/// The place after the item, statement or field that starts at `i`.
fn after_item(tokens: &Tokens, mut i: usize) -> usize {
    while sign(tokens, i) == Some('#') && sign(tokens, i + 1) == Some('[') {
        i = closed(tokens, i + 1);
    }
    const ITEMS: [&str; 15] = [
        "pub",
        "fn",
        "mod",
        "struct",
        "enum",
        "impl",
        "const",
        "static",
        "use",
        "type",
        "trait",
        "async",
        "unsafe",
        "let",
        "thread_local",
    ];
    let item = word(tokens, i).is_some_and(|w| ITEMS.contains(&w));
    while i < tokens.len() {
        match sign(tokens, i) {
            Some(';') => return i + 1,
            Some(',') if !item => return i + 1,
            Some('{') => return closed(tokens, i),
            Some('(' | '[') => i = closed(tokens, i),
            // The end of what the item is in.
            Some(')' | ']' | '}') => return i,
            _ => i += 1,
        }
    }
    i
}

/// Whether the attribute's words keep what follows out of the program people get: `test`,
/// `cfg(test)`, `cfg(any(test, debug_assertions, …))`.
fn for_tests(attribute: &[(Token, usize)]) -> bool {
    let words = attribute.iter().filter_map(|(t, _)| match t {
        Token::Word(w) => Some(w.as_str()),
        _ => None,
    });
    let words: Vec<&str> = words.collect();
    match words.first() {
        Some(&"test") => true,
        Some(&"cfg") => {
            !words.contains(&"not")
                && (words.contains(&"test") || words.contains(&"debug_assertions"))
        }
        _ => false,
    }
}

/// Macros whose words go to the log, a panic or the compiler.
const SILENT: [&str; 24] = [
    "trace",
    "debug",
    "info",
    "warn",
    "error",
    "panic",
    "unreachable",
    "todo",
    "unimplemented",
    "assert",
    "assert_eq",
    "assert_ne",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "eprintln",
    "println",
    "print",
    "eprint",
    "include_str",
    "include_bytes",
    "env",
    "option_env",
    "concat",
];
/// Functions whose words nobody reads: a panic's, a variable's name.
const QUIET: [&str; 4] = ["expect", "expect_err", "var", "var_os"];

/// Reads one source file, called `file` in what is found. Texts go through this crate where the
/// file names it (`mcl_language`), or in the crate itself (`own`).
pub fn read(file: &str, source: &str, own: bool) -> Found {
    let all = tokens(source);
    let mut found = Found::default();
    let through = own
        || all
            .iter()
            .any(|(t, _)| *t == Token::Word("mcl_language".into()));
    // Notes are read from the comments; the rest is read without them.
    let mut notes: Vec<(usize, String)> = Vec::new();
    let mut code: Tokens = Vec::new();
    for (t, line) in all {
        match t {
            Token::Comment(c) => {
                if let Some(note) = c.strip_prefix(NOTE) {
                    notes.push((line, note.trim().to_owned()));
                } else if let Some((last, note)) = notes.last_mut()
                    && *last + 1 == line
                    && code.last().is_none_or(|(_, at)| *at < *last)
                {
                    (*last, *note) = (line, format!("{note} {c}"));
                }
            }
            t => code.push((t, line)),
        }
    }
    let mut i = 0;
    while i < code.len() {
        if sign(&code, i) == Some('#') {
            let inner = usize::from(sign(&code, i + 1) == Some('!'));
            if sign(&code, i + 1 + inner) == Some('[') {
                let end = closed(&code, i + 1 + inner);
                let tests = for_tests(&code[i + 2 + inner..end]);
                i = match (tests, inner) {
                    (true, 1) => code.len(),
                    (true, _) => after_item(&code, end),
                    _ => end,
                };
                continue;
            }
        }
        if let Some(name) = word(&code, i) {
            let line = code[i].1;
            let called = sign(&code, i + 1) == Some('(');
            let before = i.checked_sub(1).map(|b| &code[b].0);
            let defined = before == Some(&Token::Word("fn".into()));
            let method = before == Some(&Token::Sign('.'));
            if sign(&code, i + 1) == Some('!') && SILENT.contains(&name) {
                i = closed(&code, i + 2);
                continue;
            }
            if called && !defined && QUIET.contains(&name) {
                i = closed(&code, i + 1);
                continue;
            }
            if through && called && !defined && !method {
                let end = closed(&code, i + 1);
                match call(name, &code[i + 2..end.max(i + 3) - 1]) {
                    Call::None => {}
                    Call::Unread(why) => found.problems.push(format!("{file}:{line}: {why}")),
                    Call::Text(key) => {
                        let about = found.used.entry(key).or_default();
                        about.files.insert(file.to_owned());
                        // The note right above the call, or above the line it starts on: one
                        // note is for one text.
                        let near = |at: usize| at < line && line - at <= 2;
                        let note = notes.iter().rposition(|(at, _)| near(*at));
                        about.notes.extend(note.map(|n| notes.remove(n).1));
                        i = end;
                        continue;
                    }
                }
            }
        }
        if let (Token::Text(text), line) = &code[i]
            && for_people(text)
        {
            found.direct.push(Direct {
                file: file.to_owned(),
                line: *line,
                text: text.clone(),
            });
        }
        i += 1;
    }
    found
}

enum Call {
    /// Not one of this crate's, or its text is a variable: marked where it is written.
    None,
    Unread(&'static str),
    Text(Key),
}

fn call(name: &str, inside: &[(Token, usize)]) -> Call {
    if !["t", "tc", "tn", "mark", "mark_in"].contains(&name) {
        return Call::None;
    }
    // The arguments: the text of each that is only a string.
    let mut depth = 0;
    let mut arguments: Vec<Vec<&Token>> = vec![Vec::new()];
    for (t, _) in inside {
        depth += turn(t);
        if depth == 0 && *t == Token::Sign(',') {
            arguments.push(Vec::new());
        } else if let Some(last) = arguments.last_mut() {
            last.push(t);
        }
    }
    let text = |n: usize| match arguments.get(n).map(Vec::as_slice) {
        Some([Token::Text(s)]) => Some(s.clone()),
        _ => None,
    };
    match name {
        "t" | "mark" => match text(0) {
            Some(s) => Call::Text((String::new(), s)),
            None => Call::None,
        },
        "tc" | "mark_in" => match (text(0), text(1)) {
            (Some(context), Some(s)) => Call::Text((context, s)),
            (None, Some(_)) => Call::Unread("the context has to be written in the call"),
            _ => Call::None,
        },
        _ => match (text(1), text(2)) {
            (Some(one), Some(other)) => Call::Text(("@plural".into(), format!("{one}|{other}"))),
            _ => Call::Unread("both forms of a count have to be written in the call"),
        },
    }
}

/// Whether `text` looks like words for people: two words or more, or one that starts with a
/// capital ("Startup") or is beside a value ("{n} files"). Paths, keys, addresses and ids don't. A
/// guess, for counting.
fn for_people(text: &str) -> bool {
    let odd = [
        "\\", "::", "HKEY", "HKLM", "HKCU", "</", "=\"", "%", "://", "SELECT ",
    ];
    if odd.iter().any(|o| text.contains(o)) {
        return false;
    }
    let mut bare = String::new();
    let mut inside = false;
    for c in text.chars() {
        inside |= c == '{';
        if !inside {
            bare.push(c);
        }
        inside &= c != '}';
    }
    let is_word = |w: &&str| w.chars().filter(|c| c.is_alphabetic()).count() >= 2;
    let words: Vec<&str> = bare.split_whitespace().filter(is_word).collect();
    match words.as_slice() {
        [] => false,
        [one] => {
            let one = one.trim_end_matches(['.', ':', ',', '…', '?', '!']);
            // "{n} files": a word beside a value.
            if text.contains('{') && text.contains(' ') {
                return one.chars().all(char::is_alphabetic);
            }
            let mut letters = one.chars();
            letters.next().is_some_and(char::is_uppercase)
                && one.chars().count() >= 3
                && letters.all(char::is_lowercase)
        }
        _ => true,
    }
}

/// The `crates` folder of the source code.
pub fn crates() -> PathBuf {
    let own = Path::new(env!("CARGO_MANIFEST_DIR"));
    own.parent().unwrap_or(own).to_owned()
}

/// Reads the program (`app/src`) and this crate, in the `crates` folder.
pub fn read_program(crates: &Path) -> std::io::Result<Found> {
    let mut all = Found::default();
    for (folder, own) in [("app/src", false), ("language/src", true)] {
        let root = crates.join(folder);
        let mut files = Vec::new();
        source_files(&root, &mut files)?;
        files.sort();
        for path in files {
            let inside = path.strip_prefix(&root).unwrap_or(&path);
            let name = inside.to_string_lossy().replace('\\', "/");
            let name = if own {
                format!("language/{name}")
            } else {
                name
            };
            let one = read(&name, &std::fs::read_to_string(&path)?, own);
            for (key, about) in one.used {
                let known = all.used.entry(key).or_default();
                known.notes.extend(about.notes);
                known.files.extend(about.files);
            }
            all.problems.extend(one.problems);
            if !own && shows_texts(&name) {
                all.direct.extend(one.direct);
            }
        }
    }
    Ok(all)
}

/// The Rust files of the folder `at`, without the tests'.
fn source_files(at: &Path, files: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(at)? {
        let path = entry?.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if path.is_dir() {
            if name != "tests" {
                source_files(&path, files)?;
            }
        } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
            files.push(path);
        }
    }
    Ok(())
}

/// Whether the source file's words are for people: not made-up data for pictures, nor what asks
/// Windows, whose strings are nearly all names of Windows' own.
fn shows_texts(file: &str) -> bool {
    let last = file.rsplit('/').next().unwrap_or(file);
    !(file.starts_with("win32") || last.ends_with("demo.rs") || last == "fake.rs")
}

const HEADING: &str = "\
# Mister Cleaner in English: every text the program shows through crates/language.
# Made from the source code by the `texts` tool (docs/translations.md); not changed by hand.
# Each row: context, English text, translation, with a tab between them. A '#.' line is a note for
# translators on the row below it, a '#:' line names the source files that show it.
";

/// The English file, `languages/en.tsv`.
pub fn english(used: &BTreeMap<Key, About>) -> String {
    let mut out = format!("{HEADING}@id\tlanguage.name\tEnglish\n");
    for (key, about) in used {
        explain(&mut out, about);
        row(&mut out, "", key, Some(&key.1));
    }
    out
}

fn explain(out: &mut String, about: &About) {
    for note in &about.notes {
        out.push_str(&format!("#. {note}\n"));
    }
    let files: Vec<&str> = about.files.iter().map(String::as_str).collect();
    out.push_str(&format!("#: {}\n", files.join(", ")));
}

fn row(out: &mut String, start: &str, (context, source): &Key, translation: Option<&str>) {
    let columns = [Some(context.as_str()), Some(source), translation];
    let columns = columns.into_iter().flatten().map(catalog::escape);
    out.push_str(start);
    out.push_str(&columns.collect::<Vec<_>>().join("\t"));
    out.push('\n');
}

/// The rows of the file `text` of the language `code`, and the texts it says are waiting.
fn rows(code: &str, text: &str) -> (HashMap<Key, String>, BTreeSet<Key>, Vec<String>) {
    let (entries, mut problems) = catalog::parse(text, craft_i18n::plural_forms(code));
    let rows = entries
        .into_iter()
        .map(|e| ((e.context, e.source), e.translation));
    let mut waiting = BTreeSet::new();
    for (n, line) in text.lines().enumerate() {
        let Some(line) = line.strip_prefix(WAITING) else {
            continue;
        };
        let columns: Vec<_> = line.split('\t').map(catalog::unescape).collect();
        match columns.as_slice() {
            [Ok(context), Ok(source)] => {
                waiting.insert((context.clone(), source.clone()));
            }
            _ => problems.push(format!("line {}: not a waiting text", n + 1)),
        }
    }
    (rows.collect(), waiting, problems)
}

fn name_row() -> Key {
    ("@id".into(), "language.name".into())
}

/// What is wrong with the file `text` of the language `code`, given every text the program shows.
pub fn check(code: &str, text: &str, used: &BTreeMap<Key, About>) -> Vec<String> {
    let (rows, waiting, mut problems) = rows(code, text);
    for key in used.keys() {
        match (rows.contains_key(key), waiting.contains(key)) {
            (false, false) => problems.push(format!("missing: {key:?}")),
            (true, true) => problems.push(format!("translated, and still waiting: {key:?}")),
            _ => {}
        }
    }
    let name = name_row();
    for key in rows.keys().chain(&waiting) {
        if *key != name && !used.contains_key(key) {
            problems.push(format!("no text of the program: {key:?}"));
        }
    }
    if !rows.contains_key(&name) {
        problems.push("no row with the language's name".into());
    }
    if crate::reviewed(text) == text.lines().any(|l| l == NOT_REVIEWED) {
        problems.push(format!(
            "its heading has to say {NOT_REVIEWED:?}, or {REVIEWED_BY:?} and who"
        ));
    }
    problems.sort();
    problems
        .into_iter()
        .map(|p| format!("{code}.tsv: {p}"))
        .collect()
}

/// The file `text` of the language `code` brought in step with the program: its heading and
/// translations as they were, rows no text uses any more gone, new texts listed as waiting. Not
/// while a row can't be read, which would be lost.
pub fn update(code: &str, text: &str, used: &BTreeMap<Key, About>) -> Result<String, Vec<String>> {
    let (rows, _, problems) = rows(code, text);
    if !problems.is_empty() {
        let named = problems.iter().map(|p| format!("{code}.tsv: {p}"));
        return Err(named.collect());
    }
    let notes = ["#.", "#:", WAITING];
    let mut out: String = text
        .lines()
        .take_while(|l| l.starts_with('#') && !notes.iter().any(|n| l.starts_with(n)))
        .map(|l| format!("{l}\n"))
        .collect();
    let name = name_row();
    let called = rows.get(&name).map_or(code, String::as_str);
    row(&mut out, "", &name, Some(called));
    for (key, about) in used {
        explain(&mut out, about);
        match rows.get(key) {
            Some(translation) => row(&mut out, "", key, Some(translation)),
            None => row(&mut out, WAITING, key, None),
        }
    }
    Ok(out)
}

/// The languages' files in the `crates` folder, by code, English not among them.
pub fn files(crates: &Path) -> std::io::Result<Vec<(String, PathBuf)>> {
    let mut all = Vec::new();
    for entry in std::fs::read_dir(crates.join("language/languages"))? {
        let path = entry?.path();
        let code = path.file_stem().unwrap_or_default().to_string_lossy();
        if path.extension().is_some_and(|e| e == "tsv") && code != "en" {
            all.push((code.into_owned(), path));
        }
    }
    all.sort();
    Ok(all)
}

/// Everything that is out of step: texts the code hides from the tool, the English file, each
/// language's. Empty when all is well.
pub fn out_of_step(crates: &Path) -> std::io::Result<Vec<String>> {
    let found = read_program(crates)?;
    let mut problems = found.problems;
    let read = |p: PathBuf| std::fs::read_to_string(p).map(|t| t.replace("\r\n", "\n"));
    let (is, wanted) = (
        read(crates.join("language/languages/en.tsv"))?,
        english(&found.used),
    );
    if is != wanted {
        let has: BTreeSet<&str> = is.lines().collect();
        let wants: BTreeSet<&str> = wanted.lines().collect();
        problems.push(format!("en.tsv isn't what the code says; {HOW}"));
        problems.extend(wants.difference(&has).map(|l| format!("en.tsv lacks: {l}")));
        problems.extend(has.difference(&wants).map(|l| format!("en.tsv has: {l}")));
    }
    for (code, path) in files(crates)? {
        problems.extend(check(&code, &read(path)?, &found.used));
    }
    Ok(problems)
}

/// Every letter the file `text` of the language `code` shows.
pub fn letters(code: &str, text: &str) -> BTreeSet<char> {
    let (rows, _, _) = rows(code, text);
    let shown = rows.values().flat_map(|t| t.chars());
    shown.filter(|c| !c.is_whitespace()).collect()
}

#[cfg(test)]
mod tests;
