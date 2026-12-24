//! The vendored definitions: every file reads, every file gives Windows items, and the counts.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use mcl_cleaners::sources::{FILES, Source};
use mcl_cleaners::{Rule, cleanerml, definitions, winapp2};

#[test]
fn every_vendored_file_reads_without_problems() {
    let defs = definitions();
    assert!(defs.problems.is_empty(), "{:#?}", defs.problems);
}

#[test]
fn every_vendored_file_has_windows_items() {
    let mut empty = Vec::new();
    for f in FILES {
        let n = match f.source {
            Source::Winapp2 => winapp2::parse(f.path, f.text).items.len(),
            _ => cleanerml::parse(f.source, f.path, f.text)
                .unwrap()
                .items
                .len(),
        };
        if n == 0 {
            empty.push(f.path);
        }
    }
    assert!(empty.is_empty(), "files with no Windows item: {empty:?}");
}

#[test]
fn counts_per_source() {
    let defs = definitions();
    let counts = defs.counts();
    for s in Source::ALL {
        let files = FILES.iter().filter(|f| f.source == s).count();
        let items = counts.get(&s).copied().unwrap_or(0);
        let apps: BTreeSet<&str> = defs
            .items
            .iter()
            .filter(|i| i.source == s)
            .map(|i| i.application.as_str())
            .collect();
        println!(
            "{}: {files} files, {} applications, {items} items",
            s.id(),
            apps.len()
        );
    }
    let rules = |f: fn(&Rule) -> bool| {
        defs.items
            .iter()
            .flat_map(|i| &i.rules)
            .filter(|r| f(r))
            .count()
    };
    println!(
        "rules: {} file, {} registry, {} in-file",
        rules(|r| matches!(r, Rule::Files(_))),
        rules(|r| matches!(r, Rule::Registry { .. })),
        rules(|r| matches!(r, Rule::InFile { .. }))
    );
    // All that was parsed, offered or not.
    let mut counts = counts;
    for i in &defs.not_offered {
        *counts.entry(i.source).or_default() += 1;
    }
    assert!(counts[&Source::BleachBit] > 100);
    assert!(counts[&Source::CleanerMl] > 10);
    assert!(counts[&Source::Winapp2] > 3500);
}

/// BleachBit's files name the programs to close first (`<running>`): every item of such a file
/// has them, and only Windows' names. Winapp2 names none; our own list does, for some of its entries.
#[test]
fn the_programs_to_close_first_are_read() {
    let defs = definitions();
    let of = |id: &str| -> Vec<&str> {
        let all = defs.items.iter().chain(&defs.not_offered);
        let item = all.into_iter().find(|i| i.id == id);
        let item = item.unwrap_or_else(|| panic!("{id}"));
        item.close_first.iter().map(String::as_str).collect()
    };
    assert_eq!(of("bleachbit/firefox/cache"), ["firefox.exe"]);
    assert_eq!(
        of("bleachbit/openoffice/cache"),
        ["soffice.exe", "soffice.bin"]
    );
    assert_eq!(of("bleachbit/discord/cache").len(), 4);
    assert_eq!(of("winapp2/Mozilla Firefox Caches"), ["firefox.exe"]);
    assert_eq!(of("winapp2/Discord"), of("bleachbit/discord/cache"));
    assert!(of("winapp2/Evernote").is_empty());
    let mut files = BTreeSet::new();
    for i in defs.items.iter().chain(&defs.not_offered) {
        for name in &i.close_first {
            files.insert(i.file);
            assert!(name.ends_with(".exe") || name.ends_with(".bin"), "{name}");
        }
    }
    assert_eq!(files.len(), 30, "{files:?}");
}

#[test]
fn ids_are_unique() {
    let mut seen = BTreeSet::new();
    let dup: Vec<&str> = definitions()
        .items
        .iter()
        .map(|i| i.id.as_str())
        .filter(|id| !seen.insert(*id))
        .collect();
    assert!(dup.is_empty(), "{dup:?}");
}

/// An environment with every documented variable, pointing into a folder that doesn't exist.
fn full_env() -> mcl_cleaners::Env {
    let mut env = mcl_cleaners::Env::new();
    for (name, _) in mcl_cleaners::env::VARIABLES {
        env.set(name, [format!(r"C:\nowhere\{name}")]);
    }
    // A user name is a name, not a folder (a `:` in it is refused as a reserved character).
    env.set("UserName", ["user".to_string()]);
    env
}

#[test]
fn every_path_expands_with_the_documented_variables() {
    use mcl_cleaners::pattern::{Dialect, expand};
    let env = full_env();
    let mut bad = Vec::new();
    for item in &definitions().items {
        for rule in &item.rules {
            if let Rule::Files(r) = rule
                && let Err(e) = expand(&r.folder, &env, r.dialect)
            {
                bad.push(format!("{}: {e}", item.id));
            }
        }
        for d in &item.detect {
            if let mcl_cleaners::Detect::Path(p) = d
                && let Err(e) = expand(p, &env, Dialect::Winapp2)
            {
                bad.push(format!("{} (detect): {e}", item.id));
            }
        }
    }
    // Upstream's own mistakes: Analyze reports these paths as unusable and lists nothing for
    // them.
    const UPSTREAM_TYPOS: &[&str] = &[
        r"winapp2/Dolby Access: not a local absolute path: %Package\LocalCache",
        r"winapp2/Samsung Live Wallpaper: not a local absolute path: %Package\LiveWallpaperData\Log",
        r"winapp2/Samsung Live Wallpaper: not a local absolute path: %Package\LiveWallpaperData\Temporary",
        // A `folder|file` mask written in a detect path, where only a path belongs: refused, so
        // the item is not detected, as before (no name on disk holds a `|`).
        r"winapp2/Windows Signature Verification (detect): a reserved character in a name in %WinDir%|SIGVERIF.TXT",
    ];
    bad.retain(|b| !UPSTREAM_TYPOS.contains(&b.as_str()));
    assert!(bad.is_empty(), "{} paths:\n{}", bad.len(), bad.join("\n"));
}

#[test]
fn every_regular_expression_compiles() {
    let mut bad = Vec::new();
    for item in &definitions().items {
        for rule in &item.rules {
            if let Rule::Files(r) = rule {
                for re in r.filter.patterns() {
                    if let Err(e) = regex::Regex::new(re) {
                        bad.push(format!("{}: {re}: {e}", item.id));
                    }
                }
            }
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn the_pages_items_map_onto_existing_definitions() {
    use mcl_cleaners::page::{PAGE_ITEMS, Tab};
    let defs = definitions();
    let missing: Vec<&str> = PAGE_ITEMS
        .iter()
        .flat_map(|p| p.definitions.iter().copied())
        .filter(|id| defs.get(id).is_none())
        .collect();
    assert!(missing.is_empty(), "{missing:?}");
    let mapped = PAGE_ITEMS
        .iter()
        .filter(|p| !p.definitions.is_empty())
        .count();
    println!(
        "page items: {} ({} Windows, {} Applications), {mapped} mapped onto definitions",
        PAGE_ITEMS.len(),
        PAGE_ITEMS.iter().filter(|p| p.tab == Tab::Windows).count(),
        PAGE_ITEMS
            .iter()
            .filter(|p| p.tab == Tab::Applications)
            .count(),
    );
}

#[test]
fn the_applications_tabs_groups_have_their_detecting_headings() {
    use mcl_cleaners::page::{APP_GROUPS, PAGE_ITEMS, Tab};
    let defs = definitions();
    for (group, heading) in APP_GROUPS {
        let detecting: Vec<_> = defs
            .items
            .iter()
            .filter(|i| i.application == *heading)
            .collect();
        assert!(!detecting.is_empty(), "no entries under {heading}");
        assert!(
            detecting.iter().all(|i| !i.detect.is_empty()),
            "{heading}: an entry without detection would show {group} on every PC"
        );
        assert!(
            PAGE_ITEMS
                .iter()
                .any(|p| p.tab == Tab::Applications && p.group == *group),
            "{group} has no items"
        );
    }
}

/// The vendored data of the checkout under test. Cargo names that checkout when it runs a test.
/// `env!` alone names the one the test was compiled in: checkouts that share a target folder share
/// the compiled test too, so it would read another checkout's files, or a removed one's (#119).
fn data_dir() -> PathBuf {
    let built_in = Path::new(env!("CARGO_MANIFEST_DIR")).join("data");
    // Unset when the test program is started without Cargo.
    std::env::var_os("CARGO_MANIFEST_DIR").map_or(built_in, |dir| Path::new(&dir).join("data"))
}

/// The bytes of a vendored file; a failure says which file and what the system answered.
fn read(path: &Path) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

/// What `dir` holds: each path, and whether it is a folder.
fn entries(dir: &Path) -> std::io::Result<Vec<(PathBuf, bool)>> {
    std::fs::read_dir(dir)?
        .map(|e| e.and_then(|e| Ok((e.path(), e.file_type()?.is_dir()))))
        .collect()
}

/// Every file under `data`, as the manifest writes its path.
fn files_under(data: &Path) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut stack = vec![data.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries =
            entries(&dir).unwrap_or_else(|e| panic!("cannot list {}: {e}", dir.display()));
        for (path, is_dir) in entries {
            if is_dir {
                stack.push(path);
            } else {
                let rel = path.strip_prefix(data).expect("listed under data");
                found.insert(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    found
}

/// Every vendored file's SHA-256 is the one `data/SHA256SUMS` records (upstream's bytes at the
/// pinned commit), and the manifest names every file in `data/`.
#[test]
fn vendored_files_match_their_manifest() {
    use sha2::{Digest, Sha256};
    use std::collections::BTreeMap;
    let data = data_dir();
    let manifest = String::from_utf8(read(&data.join("SHA256SUMS"))).expect("UTF-8");
    let listed: BTreeMap<&str, &str> = manifest
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| {
            let (sum, path) = l.split_once("  ").expect("<sum>  <path>");
            (path, sum)
        })
        .collect();
    let mut on_disk = files_under(&data);
    on_disk.remove("SHA256SUMS");
    let names: BTreeSet<String> = listed.keys().map(|k| k.to_string()).collect();
    assert_eq!(
        names, on_disk,
        "the manifest names every vendored file, and only those"
    );
    let mut wrong = Vec::new();
    for (path, sum) in &listed {
        let bytes = read(&data.join(path));
        let got: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if got != *sum {
            wrong.push(format!("{path}: {got}"));
        }
    }
    assert!(wrong.is_empty(), "changed since vendoring: {wrong:?}");
    // Every data file the program builds in is one the manifest covers.
    for f in FILES {
        assert!(
            listed.contains_key(f.path),
            "{} is not in the manifest",
            f.path
        );
    }
}
