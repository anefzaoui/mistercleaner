//! Whether a program finds the functions it leaves for their first use (build.rs, `LATE`). The
//! linker writes a few instructions for each: they name the function's place in its library's table,
//! and the library's description. A place that isn't in that library's table is looked up wrong,
//! and the program ends at the first use. A library of `LATE` that is loaded at the start is wrong
//! too. tools/release/start_libraries.py checks the same.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// 64-bit: the start of the linker's instructions before its helper, one for each library (`mov
/// [rsp+8], rcx` and the other three arguments, `sub rsp`).
const WIDE: [u8; 23] = [
    0x48, 0x89, 0x4c, 0x24, 0x08, 0x48, 0x89, 0x54, 0x24, 0x10, 0x4c, 0x89, 0x44, 0x24, 0x18, 0x4c,
    0x89, 0x4c, 0x24, 0x20, 0x48, 0x83, 0xec,
];

/// 32-bit: `push ecx`, `push edx`, `push eax`, `push` with the description.
const NARROW: [u8; 4] = [0x51, 0x52, 0x50, 0x68];

struct Program<'a> {
    file: &'a [u8],
    header: usize,
    wide: bool,
}

/// A library's description: its name, its table's place and how many functions the table has.
struct Library {
    name: String,
    table: usize,
    functions: usize,
}

impl Program<'_> {
    fn number(&self, at: usize) -> usize {
        u32::from_le_bytes(self.file[at..at + 4].try_into().unwrap()) as usize
    }

    fn short(&self, at: usize) -> usize {
        usize::from(u16::from_le_bytes([self.file[at], self.file[at + 1]]))
    }

    /// Each part of the program: whether it is code, its place once loaded, its place in the file,
    /// and its length there.
    fn parts(&self) -> Vec<(bool, usize, usize, usize)> {
        let first = self.header + self.short(self.header - 4);
        (0..self.short(self.header - 18))
            .map(|i| first + 40 * i)
            .map(|p| {
                let code = self.number(p + 36) & 0x20 != 0;
                let long = self.number(p + 16);
                (code, self.number(p + 12), self.number(p + 20), long)
            })
            .collect()
    }

    /// Where a place in the loaded program is in the file.
    fn at(&self, place: usize) -> usize {
        self.parts()
            .into_iter()
            .find(|(_, from, _, long)| (*from..from + long).contains(&place))
            .map(|(_, from, there, _)| place - from + there)
            .unwrap()
    }

    /// The described libraries, by their description's place.
    fn libraries(&self) -> BTreeMap<usize, Library> {
        let mut place = self.number(self.header + if self.wide { 112 } else { 96 } + 8 * 13);
        let mut all = BTreeMap::new();
        while place != 0 && self.number(self.at(place) + 4) != 0 {
            let row = self.at(place);
            // The names' table has the functions' number: the other one is filled in memory.
            let names = self.at(self.number(row + 16));
            let long = self.slot();
            let functions = (0..)
                .take_while(|i| {
                    let entry = names + long * i;
                    self.file[entry..entry + long].iter().any(|b| *b != 0)
                })
                .count();
            let library = Library {
                name: self.text(self.number(row + 4)),
                table: self.number(row + 12),
                functions,
            };
            all.insert(place, library);
            place += 32;
        }
        all
    }

    /// The libraries Windows loads before the program's first line.
    fn at_the_start(&self) -> Vec<String> {
        let first = self.number(self.header + if self.wide { 112 } else { 96 } + 8);
        (0..)
            .map(|i| self.at(first) + 20 * i)
            .take_while(|row| self.number(row + 12) != 0)
            .map(|row| self.text(self.number(row + 12)).to_lowercase())
            .collect()
    }

    fn text(&self, place: usize) -> String {
        let text = &self.file[self.at(place)..];
        let text = text.split(|b| *b == 0).next().unwrap();
        String::from_utf8_lossy(text).into_owned()
    }

    fn slot(&self) -> usize {
        if self.wide { 8 } else { 4 }
    }

    /// The function's place and the library's description that each first use names.
    fn uses(&self) -> Vec<(usize, usize)> {
        let base = if self.wide {
            0
        } else {
            self.number(self.header + 28)
        };
        let mut all = Vec::new();
        for (_, from, there, long) in self.parts().into_iter().filter(|p| p.0) {
            let code = &self.file[there..there + long];
            let number = |at: usize| i32::from_le_bytes(code[at..at + 4].try_into().unwrap());
            // A place told by its distance from the end of the instruction.
            let near = |at: usize| (at as i64 + 4 + i64::from(number(at))) as usize;
            // `lea rax, [slot]` or `mov eax, slot`; then `jmp`.
            let load: &[u8] = if self.wide {
                &[0x48, 0x8d, 0x05]
            } else {
                &[0xb8]
            };
            let long = load.len();
            for at in 0..code.len().saturating_sub(long + 9) {
                if !code[at..].starts_with(load) || code[at + long + 4] != 0xe9 {
                    continue;
                }
                let to = near(at + long + 5);
                let Some(helper) = code.get(to..to + 0x60) else {
                    continue;
                };
                if self.wide && helper.starts_with(&WIDE) {
                    // `lea rcx, [description]`; then `call`.
                    let lea = (WIDE.len()..0x60 - 8)
                        .find(|i| helper[*i..].starts_with(&[0x48, 0x8d, 0x0d]))
                        .filter(|i| helper[i + 7] == 0xe8);
                    if let Some(lea) = lea {
                        let place = |at: usize| near(at).wrapping_add(from);
                        all.push((place(at + long), place(to + lea + 3)));
                    }
                } else if !self.wide && helper.starts_with(&NARROW) && helper[8] == 0xe8 {
                    let place = |at: usize| (number(at) as u32 as usize).wrapping_sub(base);
                    all.push((place(at + long), place(to + NARROW.len())));
                }
            }
        }
        all
    }
}

/// How many functions the program at `path` leaves for their first use, and what is wrong with
/// them.
pub fn functions(path: &Path) -> (usize, Vec<String>) {
    let file = std::fs::read(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let mut program = Program {
        file: &file,
        header: 0,
        wide: false,
    };
    program.header = program.number(0x3c) + 24;
    program.wide = program.short(program.header) == 0x20b;
    let libraries = program.libraries();
    let slot = program.slot();
    let start = program.at_the_start();
    let late = env!("MCL_LATE").split(' ').map(|n| format!("{n}.dll"));
    let mut wrong: Vec<String> = late
        .filter(|n| start.contains(n))
        .map(|n| format!("{n}: loaded at the start"))
        .collect();
    let mut met = BTreeSet::new();
    for (place, description) in program.uses() {
        match libraries.get(&description) {
            None => wrong.push(format!("{place:#x}: its library isn't described")),
            Some(l) => {
                let table = l.table..l.table + slot * l.functions;
                if table.contains(&place) && (place - l.table) % slot == 0 {
                    met.insert(place);
                } else {
                    wrong.push(format!("{place:#x}: not in {}'s table", l.name));
                }
            }
        }
    }
    // One nobody uses can't be: then this doesn't know the linker's instructions.
    for l in libraries.values() {
        let places = (0..l.functions).map(|i| l.table + slot * i);
        let unmet = places.filter(|p| !met.contains(p)).count();
        if unmet != 0 {
            wrong.push(format!("{}: no first use found of {unmet}", l.name));
        }
    }
    (met.len(), wrong)
}
