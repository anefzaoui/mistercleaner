//! `mcl-symbolicate` run as a person runs it.
#![cfg(windows)]

use std::io::Write;
use std::os::windows::process::CommandExt;

/// It takes away the folder it unpacked the symbols in when it fails too (here on a file that is
/// no dump, and on a second zip that is none).
#[test]
fn nothing_is_left_in_the_temporary_folder_when_it_fails() {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let dir = tempfile::tempdir().unwrap();
    let temp = dir.path().join("temp");
    std::fs::create_dir(&temp).unwrap();
    let symbols = dir.path().join("symbols.zip");
    let mut zip = zip::ZipWriter::new(std::fs::File::create(&symbols).unwrap());
    zip.start_file("a.pdb/0/a.sym", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(b"MODULE windows x86_64 0 a.pdb\n").unwrap();
    zip.finish().unwrap();
    let not = dir.path().join("not.zip");
    std::fs::write(&not, b"neither a dump nor a zip").unwrap();
    for more in [vec![], vec![&not]] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_mcl-symbolicate"))
            .arg(&not)
            .arg(&symbols)
            .args(more)
            .env("TMP", &temp)
            .env("TEMP", &temp)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let left: Vec<_> = std::fs::read_dir(&temp)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert!(left.is_empty(), "left behind: {left:?}");
    }
}
