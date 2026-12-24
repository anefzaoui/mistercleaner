//! The tool for the texts (docs/translations.md):
//!
//! ```text
//! cargo run -p mcl-language --features tools --example texts -- update
//! cargo run -p mcl-language --features tools --example texts -- check
//! cargo run -p mcl-language --features tools --example texts -- count [part of a file's name]
//! ```
//!
//! `update` brings the files in `languages/` in step with the source code. `check` says what is
//! out of step, as the tests do. `count` counts the texts still written directly in each source
//! file; with a part of a file's name it lists those files' texts, with their lines.

use std::collections::BTreeMap;
use std::process::ExitCode;

use mcl_language::scan;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.first().map(String::as_str) {
        Some("update") => update(),
        Some("check") => check(),
        Some("count") => count(args.get(1).map(String::as_str)),
        _ => Err("texts update | check | count [part of a file's name]".into()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

type Done = Result<(), Box<dyn std::error::Error>>;

fn update() -> Done {
    let crates = scan::crates();
    let found = scan::read_program(&crates)?;
    if !found.problems.is_empty() {
        return Err(found.problems.join("\n").into());
    }
    // Every file is worked out before the first is written.
    let mut new = vec![(
        crates.join("language/languages/en.tsv"),
        scan::english(&found.used),
    )];
    for (code, path) in scan::files(&crates)? {
        let text = std::fs::read_to_string(&path)?;
        let text = scan::update(&code, &text, &found.used).map_err(|p| p.join("\n"))?;
        let waiting = text.lines().filter(|l| l.starts_with("#? ")).count();
        println!("{code}: {waiting} of {} texts wait", found.used.len());
        new.push((path, text));
    }
    for (path, text) in new {
        std::fs::write(path, text)?;
    }
    Ok(())
}

fn check() -> Done {
    let problems = scan::out_of_step(&scan::crates())?;
    if problems.is_empty() {
        println!("in step");
        return Ok(());
    }
    Err(problems.join("\n").into())
}

fn count(only: Option<&str>) -> Done {
    let found = scan::read_program(&scan::crates())?;
    if let Some(only) = only {
        for d in found.direct.iter().filter(|d| d.file.contains(only)) {
            println!("{}:{}: {:?}", d.file, d.line, d.text);
        }
        return Ok(());
    }
    let mut files: BTreeMap<&str, usize> = BTreeMap::new();
    for d in &found.direct {
        *files.entry(&d.file).or_default() += 1;
    }
    let mut files: Vec<_> = files.into_iter().collect();
    files.sort_by_key(|(file, n)| (std::cmp::Reverse(*n), *file));
    for (file, n) in files {
        println!("{n:5}  {file}");
    }
    println!(
        "{:5}  written directly (an estimate); {} go through the files",
        found.direct.len(),
        found.used.len()
    );
    Ok(())
}
