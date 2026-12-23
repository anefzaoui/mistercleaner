//! A report read with the `.pdb` that was kept when its program was built: the report's places in
//! that program (`mistercleaner.exe + 0x43de28`) get their function, file and line. For whoever
//! built a copy for others: a tester sends the report's text, never the dump, which can hold
//! private data. Works for the 32-bit program's reports too: no dump is read, so no stack is walked.

use std::io::Read as _;
use std::path::Path;

use pdb_addr2line::pdb::PDB;

use crate::analyze::Frame;
use crate::logs::Homes;

/// The largest report read, in bytes: a report is other people's text, and one place in it can
/// become many lines. A real one is well below this.
pub const LIMIT: u64 = 4 << 20;

/// The report `report` with its places named by the .pdb `pdb` ([`name`]).
pub fn read(report: &Path, pdb: &Path, homes: &Homes) -> Result<String, String> {
    name(&text_of(report)?, pdb, homes)
}

/// A report's text; an error when it is larger than [`LIMIT`], found while reading: no more than
/// that is ever held.
fn text_of(report: &Path) -> Result<String, String> {
    let said = |e: &dyn std::fmt::Display| format!("{}: {e}", report.display());
    let file = std::fs::File::open(report).map_err(|e| said(&e))?;
    let mut bytes = Vec::new();
    file.take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| said(&e))?;
    if bytes.len() as u64 > LIMIT {
        let most = format!("larger than {} MB, no report is", LIMIT >> 20);
        return Err(said(&most));
    }
    String::from_utf8(bytes).map_err(|e| said(&e))
}

/// `text` as it can be pasted into an issue and shown in a terminal: accounts' folders hidden, as
/// in every report, and no control characters but line ends and tabs.
fn to_share(text: &str, homes: &Homes) -> String {
    let plain: String = text
        .replace("\r\n", "\n")
        .chars()
        .map(|c| match c {
            '\n' | '\t' => c,
            c if c.is_control() => char::REPLACEMENT_CHARACTER,
            c => c,
        })
        .collect();
    homes.scrub(&plain)
}

/// `report` with its places in the program `pdb` was made with named. An error when `pdb` is of no
/// program in the report (another build's names would be wrong ones), or names no place in it.
fn name(report: &str, pdb: &Path, homes: &Homes) -> Result<String, String> {
    let said = |e: &dyn std::fmt::Display| format!("{}: {e}", pdb.display());
    let file = std::fs::File::open(pdb).map_err(|e| said(&e))?;
    let mut read = PDB::open(file).map_err(|e| said(&e))?;
    let guid = read.pdb_information().map_err(|e| said(&e))?.guid;
    let age = read.debug_information().map_err(|e| said(&e))?.age();
    let id = format!("{:X}{:x}", guid.simple(), age.unwrap_or(1));
    let program = program_of(report, &id)
        .ok_or_else(|| said(&"not of a program in this report (its build is another)"))?;

    let data = pdb_addr2line::ContextPdbData::try_from_pdb(read).map_err(|e| said(&e))?;
    let context = data.make_context().map_err(|e| said(&e))?;
    let mut out = String::with_capacity(report.len() * 2);
    let mut named = 0;
    for line in report.split_inclusive('\n') {
        let frames = place(line, program)
            .and_then(|(_, offset)| context.find_frames(offset).ok().flatten())
            .map(|f| f.frames)
            .unwrap_or_default();
        // A place without a file or line is only the nearest name the .pdb has: a wrong one, when it
        // was made without line information.
        if !frames.iter().any(|f| f.line.is_some()) {
            out.push_str(line);
            continue;
        }
        named += 1;
        let number = place(line, program).map_or(0, |(n, _)| n);
        // Inlined calls first (innermost), then the function they are in: one place, one number.
        for (i, f) in frames.into_iter().enumerate() {
            let frame = Frame {
                function: Some(f.function.unwrap_or_else(|| "?".to_owned())),
                file: f.file.map(|p| p.into_owned()),
                line: f.line,
                ..Frame::default()
            };
            crate::report::write_frame(&mut out, (i == 0).then_some(number), &frame);
        }
    }
    if named == 0 {
        return Err(said(
            &"names no place in this report (made without line information?)",
        ));
    }
    Ok(to_share(&out, homes))
}

/// The program whose debug file has `id`, by the report's list of modules: `<address>  <name>
/// <version> <id>`. A name can have spaces (`mistercleaner (1).exe`), and a version can be missing.
fn program_of<'a>(report: &'a str, id: &str) -> Option<&'a str> {
    let (_, modules) = report.split_once("-- Modules --")?;
    modules.lines().find_map(|l| {
        let (_, rest) = l.trim().split_once("  ")?;
        let (rest, last) = rest.rsplit_once(' ')?;
        // A module without an id ends in its version: an id is 32 hex digits and the age.
        if last.len() <= 32 || !last.eq_ignore_ascii_case(id) {
            return None;
        }
        let rest = rest.trim();
        let version =
            |w: &str| w.contains('.') && w.bytes().all(|b| b == b'.' || b.is_ascii_digit());
        Some(match rest.rsplit_once(' ') {
            Some((name, last)) if version(last) => name.trim_end(),
            _ => rest,
        })
    })
}

/// A stack's line that is a place in `program` without a name (`  3: mistercleaner.exe + 0x142ddd`):
/// its number and its place.
fn place(line: &str, program: &str) -> Option<(usize, u32)> {
    let (number, at) = line.split_once(": ")?;
    let at = at.strip_prefix(program)?.strip_prefix(" + 0x")?;
    Some((
        number.trim().parse().ok()?,
        u32::from_str_radix(at.trim_end(), 16).ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT: &str = "\
-- Thread that crashed: main (1) --
  0: app.exe + 0x43de28
  1: ntdll.dll + 0x10
 12: some::function

-- Modules --
0x7ff730820000  app.exe                          0.1.0            C8B6572EEBDC47F78A4C294371CDEF6C1
0x7ff730820000  app (1).exe                      0.1.0            A8B6572EEBDC47F78A4C294371CDEF6C1
0x7ff730820000  app - Copy.exe                                    B8B6572EEBDC47F78A4C294371CDEF6C1
0x7ff730820000  wow64cpu.dll                     10.0.26100.9444  \n";

    #[test]
    fn a_reports_places_and_programs_are_read() {
        assert_eq!(
            place("  0: app.exe + 0x43de28\n", "app.exe"),
            Some((0, 0x43de28))
        );
        assert_eq!(place("  1: ntdll.dll + 0x10\n", "app.exe"), None);
        assert_eq!(place(" 12: some::function\n", "app.exe"), None);
        assert_eq!(place("Time: app.exe + 0x1\n", "app.exe"), None);
        let id = "c8b6572eebdc47f78a4c294371cdef6c1";
        assert_eq!(program_of(REPORT, id), Some("app.exe"));
        assert_eq!(
            program_of(REPORT, "c8b6572eebdc47f78a4c294371cdef6c2"),
            None
        );
        assert_eq!(
            program_of(REPORT, "10.0.26100.9444"),
            None,
            "a version is no id"
        );
        assert_eq!(program_of("no list", id), None);
    }

    /// Testers rename a program they unpacked.
    #[test]
    fn a_program_with_a_space_in_its_name_is_found() {
        let id = "a8b6572eebdc47f78a4c294371cdef6c1";
        assert_eq!(program_of(REPORT, id), Some("app (1).exe"));
        assert_eq!(
            place("  3: app (1).exe + 0x1f\n", "app (1).exe"),
            Some((3, 0x1f))
        );
        let without_version = "b8b6572eebdc47f78a4c294371cdef6c1";
        assert_eq!(program_of(REPORT, without_version), Some("app - Copy.exe"));
    }

    #[test]
    fn what_is_shared_names_no_account_and_steers_no_terminal() {
        let homes = Homes::from_vars(|k| (k == "USERPROFILE").then(|| r"C:\Homes\Ann".into()));
        assert_eq!(
            to_share("at C:/Homes/Ann/x.rs and C:\\Homes\\Bob\\y.rs\r\n", &homes),
            "at ~/x.rs and C:\\Homes\\<user>\\y.rs\n"
        );
        assert_eq!(
            to_share("a\u{1b}[2Jb\u{9b}c\u{7}\td\re\n", &homes),
            "a\u{fffd}[2Jb\u{fffd}c\u{fffd}\td\u{fffd}e\n"
        );
    }

    #[test]
    fn a_report_above_the_limit_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let report = folder.path().join("report.txt");
        std::fs::write(&report, vec![b'x'; LIMIT as usize]).unwrap();
        let read = || text_of(&report).map(|t| t.len() as u64);
        assert_eq!(read(), Ok(LIMIT));
        std::fs::write(&report, vec![b'x'; LIMIT as usize + 1]).unwrap();
        let said = read().unwrap_err();
        assert!(said.contains("larger than 4 MB"), "{said}");
    }
}
