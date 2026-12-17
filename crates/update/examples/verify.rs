//! Checks a detached OpenPGP signature the way Mister Cleaner checks a release's
//! `SHA256SUMS.txt`, with the same code ([`mcl_update::signed_by`]):
//!
//! ```text
//! cargo run -p mcl-update --example verify -- <public key .asc> <file> <signature>
//! ```
//!
//! It prints `accepted` (exit code 0) or `refused` (exit code 1). The maintainer can check a
//! release's list with it before publishing; the verifier is checked against GnuPG with it.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [key, file, sig] = &args[..] else {
        eprintln!("usage: verify <public key .asc> <file> <signature>");
        return ExitCode::from(2);
    };
    let read = |path: &str| {
        std::fs::read(path).unwrap_or_else(|e| {
            eprintln!("{path}: {e}");
            std::process::exit(2)
        })
    };
    let key = String::from_utf8_lossy(&read(key)).into_owned();
    if mcl_update::signed_by(&key, &read(file), &read(sig)) {
        println!("accepted");
        ExitCode::SUCCESS
    } else {
        println!("refused");
        ExitCode::FAILURE
    }
}
