//! For whoever reads a crash report: a `.dmp` attached to an issue, made readable with that
//! release's symbols (the `MisterCleaner-<version>-symbols-<platform>.zip` beside its downloads,
//! or a folder it was unzipped to), or with the program's own debug info when it was built from
//! source (`--native-debug-info`). Adapted from Mister Download Manager's `mdm-symbolicate`.
//!
//!     cargo run -p mcl-crash --bin mcl-symbolicate -- [--native-debug-info] <file.dmp> [<symbols.zip | folder> ...]
//!
//! Prints the report: every thread with function, file and line.
//!
//! A report's text (`.txt`) with the `.pdb` that was kept when its program was built, for a copy
//! that has no symbols zip (a tester sends the text, never the dump):
//!
//!     cargo run -p mcl-crash --bin mcl-symbolicate -- <report.txt> <mistercleaner.pdb>
//!
//! Prints the text with the program's own places named. A `.pdb` of another build is refused.
//!
//! A dump is read with the given symbols only. The files the dump names (each module's program
//! and its PDB) are opened only with `--native-debug-info`, and only on a local drive: a dump is
//! anyone's to write, and a path to a share in it would have Windows sign in there with your
//! account. Use it for a dump of a build of your own, on the computer it was built on.

use std::path::PathBuf;

/// Read the modules' own files (on a local drive) as well as the symbols given.
const NATIVE: &str = "--native-debug-info";

fn main() {
    // What went wrong is said here, once everything `run` made is taken away again.
    if let Err(e) = run() {
        eprintln!("mcl-symbolicate: {e}");
        std::process::exit(1);
    }
}

/// The folder the symbol zips are unpacked in, removed when dropped.
struct Unpacked(PathBuf);

impl Drop for Unpacked {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ends_in(path: &str, extension: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

#[cfg(feature = "native-symbols")]
fn named(report: &str, pdb: &str) -> Result<String, String> {
    mcl_crash::kept::name(report, std::path::Path::new(pdb))
}

#[cfg(not(feature = "native-symbols"))]
fn named(_: &str, _: &str) -> Result<String, String> {
    Err("built without `native-symbols`, which reads a .pdb".to_owned())
}

fn run() -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let native = args.iter().any(|a| a == NATIVE);
    args.retain(|a| a != NATIVE);
    let Some(dump) = args.first() else {
        eprintln!("usage: mcl-symbolicate [{NATIVE}] <file.dmp> [<symbols.zip | folder> ...]");
        eprintln!("       mcl-symbolicate <report.txt> <kept .pdb>");
        std::process::exit(2);
    };
    if ends_in(dump, "txt") {
        let [_, pdb] = args.as_slice() else {
            return Err(format!("{dump}: a report's text is read with one .pdb"));
        };
        let text = std::fs::read_to_string(dump).map_err(|e| format!("{dump}: {e}"))?;
        print!("{}", named(&text, pdb)?);
        return Ok(());
    }
    let tmp =
        Unpacked(std::env::temp_dir().join(format!("mcl-symbolicate-{}", std::process::id())));
    let mut stores: Vec<PathBuf> = Vec::new();
    for (i, s) in args[1..].iter().enumerate() {
        let p = PathBuf::from(s);
        if ends_in(s, "zip") {
            let dir = tmp.0.join(i.to_string());
            let bytes = std::fs::read(&p).map_err(|e| format!("{s}: {e}"))?;
            mcl_crash::symbols::extract(&bytes, &dir).map_err(|e| format!("{s}: {e}"))?;
            stores.push(dir);
        } else if p.is_dir() {
            stores.push(p);
        } else {
            // A path that is neither would be dropped silently by analyze, and every frame
            // would read as unsymbolicated.
            return Err(format!("{s}: not a symbols zip or a folder"));
        }
    }
    let a = mcl_crash::analyze::analyze_with(std::path::Path::new(dump), &stores, native)
        .map_err(|e| format!("{dump}: {e}"))?;
    // A dump asked for is a panic's or a freeze's: the main (window) thread first.
    let (kind, notes) = if a.requested {
        (
            mcl_crash::protocol::Kind::Freeze,
            mcl_crash::protocol::Notes {
                freeze: Some(mcl_crash::protocol::Freeze {
                    main: true,
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
    } else {
        (mcl_crash::protocol::Kind::Crash, Default::default())
    };
    let input = mcl_crash::report::Input {
        kind: Some(kind),
        notes,
        analysis: Some(&a),
        dump: Some(dump.clone()),
        ..Default::default()
    };
    println!(
        "{}",
        mcl_crash::report::text(&input, &mcl_crash::logs::Homes::of_this_account())
    );
    Ok(())
}
