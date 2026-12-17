//! For whoever reads a crash report: a `.dmp` attached to an issue, made readable with that
//! release's symbols (the `MisterCleaner-<version>-symbols-<platform>.zip` beside its downloads,
//! or a folder it was unzipped to), or with the program's own debug info when it was built from
//! source. Adapted from Mister Download Manager's `mdm-symbolicate`.
//!
//!     cargo run -p mcl-crash --bin mcl-symbolicate -- <file.dmp> [<symbols.zip | folder> ...]
//!
//! Prints the report: every thread with function, file and line.

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(dump) = args.first() else {
        eprintln!("usage: mcl-symbolicate <file.dmp> [<symbols.zip | folder> ...]");
        std::process::exit(2);
    };
    let tmp = std::env::temp_dir().join(format!("mcl-symbolicate-{}", std::process::id()));
    let mut stores: Vec<PathBuf> = Vec::new();
    for (i, s) in args[1..].iter().enumerate() {
        let p = PathBuf::from(s);
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
            let dir = tmp.join(i.to_string());
            let bytes = std::fs::read(&p).unwrap_or_else(|e| fail(&format!("{s}: {e}")));
            mcl_crash::symbols::extract(&bytes, &dir)
                .unwrap_or_else(|e| fail(&format!("{s}: {e}")));
            stores.push(dir);
        } else if p.is_dir() {
            stores.push(p);
        } else {
            // A path that is neither would be dropped silently by analyze, and every frame
            // would read as unsymbolicated.
            fail(&format!("{s}: not a symbols zip or a folder"));
        }
    }
    let a = mcl_crash::analyze::analyze(std::path::Path::new(dump), &stores)
        .unwrap_or_else(|e| fail(&format!("{dump}: {e}")));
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
    let _ = std::fs::remove_dir_all(&tmp);
}

fn fail(msg: &str) -> ! {
    eprintln!("mcl-symbolicate: {msg}");
    std::process::exit(1);
}
