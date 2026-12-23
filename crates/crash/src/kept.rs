//! A report read with the `.pdb` that was kept when its program was built: the report's places in
//! that program (`mistercleaner.exe + 0x43de28`) get their function, file and line. For whoever
//! built a copy for others: a tester sends the report's text, never the dump, which can hold
//! private data. Works for the 32-bit program's reports too: no dump is read, so no stack is walked.

use std::path::Path;

use pdb_addr2line::pdb::PDB;

use crate::analyze::Frame;

/// `report` with its places in the program `pdb` was made with named. An error when `pdb` is of no
/// program in the report (another build's names would be wrong ones), or names no place in it.
pub fn name(report: &str, pdb: &Path) -> Result<String, String> {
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
    Ok(out)
}

/// The program whose debug file has `id`, by the report's list of modules: `<address>  <name>
/// <version> <id>`.
fn program_of<'a>(report: &'a str, id: &str) -> Option<&'a str> {
    let (_, modules) = report.split_once("-- Modules --")?;
    modules.lines().find_map(|l| {
        let mut words = l.split_whitespace();
        let name = words.nth(1)?;
        // A module without an id ends in its version: an id is 32 hex digits and the age.
        let last = words.next_back().filter(|w| w.len() > 32)?;
        last.eq_ignore_ascii_case(id).then_some(name)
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
}
