//! One column of one table, read from an SQLite database's bytes: which sites a browser's cookie
//! file has. Written from SQLite's own description of the format
//! (<https://www.sqlite.org/fileformat2.html>); it only reads, and takes no lock.
//!
//! The changes that wait in the write-ahead log (`-wal`) count, as they do for the browser. A
//! database this can't follow to its end is an error, never half an answer: the caller then keeps
//! the file.

use std::collections::{HashMap, HashSet};
use std::fmt;

/// Why a database wasn't read, for the log. It names nothing that is in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Broken(pub &'static str);

impl fmt::Display for Broken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for Broken {}

/// The longest row that is read: cookies have a few KB at most.
const LONGEST_ROW: u64 = 16 << 20;
/// How deep a table's tree may go: SQLite's own are below this with every page there can be.
const DEEPEST: usize = 20;

const MAGIC: &[u8] = b"SQLite format 3\0";

/// Each row's text in `column` of `table`, in the database `db` with its write-ahead log `wal`
/// (empty: none).
pub fn column(db: &[u8], wal: &[u8], table: &str, column: &str) -> Result<Vec<String>, Broken> {
    let file = File::open(db, wal)?;
    // The table of tables: type, name, table's name, first page, the statement that made it.
    let mut found = None;
    file.rows(1, &mut |row| {
        if file.text(row, 0)? == "table" && file.text(row, 1)?.eq_ignore_ascii_case(table) {
            let page = file.number(row, 3)?;
            found = Some((page, file.text(row, 4)?));
        }
        Ok(())
    })?;
    let (page, made_by) = found.ok_or(Broken("the table isn't there"))?;
    let page = u32::try_from(page).map_err(|_| Broken("a page number"))?;
    let place = place_of(&made_by, column)?;
    let mut out = Vec::new();
    file.rows(page, &mut |row| {
        out.push(file.text(row, place)?);
        Ok(())
    })?;
    Ok(out)
}

struct File<'a> {
    db: &'a [u8],
    /// The bytes of the file and its log together.
    size: usize,
    page: usize,
    /// A page without the bytes at its end that SQLite leaves to extensions.
    usable: usize,
    /// The newest copy of each page the log has.
    newer: HashMap<u32, &'a [u8]>,
    coding: u32,
}

fn be16(b: &[u8], at: usize) -> Result<usize, Broken> {
    let b = b.get(at..at + 2).ok_or(Broken("a page ends early"))?;
    Ok(usize::from(u16::from_be_bytes([b[0], b[1]])))
}

fn be32(b: &[u8], at: usize) -> Result<u32, Broken> {
    let b = b.get(at..at + 4).ok_or(Broken("a page ends early"))?;
    Ok(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// SQLite's number of one to nine bytes, and how many it took.
fn varint(b: &[u8], at: usize) -> Result<(u64, usize), Broken> {
    let mut n: u64 = 0;
    for i in 0..9 {
        let byte = *b.get(at + i).ok_or(Broken("a row ends early"))?;
        if i == 8 {
            return Ok((n << 8 | u64::from(byte), 9));
        }
        n = n << 7 | u64::from(byte & 0x7f);
        if byte & 0x80 == 0 {
            return Ok((n, i + 1));
        }
    }
    Err(Broken("a number"))
}

impl<'a> File<'a> {
    fn open(db: &'a [u8], wal: &'a [u8]) -> Result<File<'a>, Broken> {
        if !db.starts_with(MAGIC) {
            return Err(Broken("not an SQLite database"));
        }
        let page = match be16(db, 16)? {
            1 => 65_536,
            n if n >= 512 && n.is_power_of_two() => n,
            _ => return Err(Broken("the size of its pages")),
        };
        let reading = *db.get(19).ok_or(Broken("its header ends early"))?;
        if !(1..=2).contains(&reading) {
            return Err(Broken("a newer format"));
        }
        let kept = usize::from(*db.get(20).ok_or(Broken("its header ends early"))?);
        let usable = page - kept;
        if usable < 480 {
            return Err(Broken("the size of its pages"));
        }
        let mut file = File {
            db,
            size: db.len() + wal.len(),
            page,
            usable,
            newer: log(wal, page)?,
            coding: 0,
        };
        file.coding = be32(file.page(1)?, 56)?;
        if !(1..=3).contains(&file.coding) {
            return Err(Broken("how its text is written"));
        }
        Ok(file)
    }

    fn page(&self, n: u32) -> Result<&'a [u8], Broken> {
        if let Some(page) = self.newer.get(&n) {
            return Ok(page);
        }
        let at = (n as usize)
            .checked_sub(1)
            .and_then(|n| n.checked_mul(self.page))
            .ok_or(Broken("a page number"))?;
        let end = at.checked_add(self.page).ok_or(Broken("a page number"))?;
        self.db.get(at..end).ok_or(Broken("a page isn't there"))
    }

    /// Every row of the table whose tree starts at page `top`.
    fn rows(
        &self,
        top: u32,
        each: &mut dyn FnMut(&[u8]) -> Result<(), Broken>,
    ) -> Result<(), Broken> {
        let mut seen = HashSet::new();
        // Each byte belongs to one row: more than the whole file means that rows share their pages.
        let mut left = self.size;
        let mut open = vec![(top, 0)];
        while let Some((n, depth)) = open.pop() {
            if depth > DEEPEST || !seen.insert(n) {
                return Err(Broken("its pages go round in a circle"));
            }
            let page = self.page(n)?;
            // The file's own header stands before the first page's.
            let head = if n == 1 { 100 } else { 0 };
            let kind = *page.get(head).ok_or(Broken("a page ends early"))?;
            let cells = be16(page, head + 3)?;
            match kind {
                // Pages below it.
                0x05 => {
                    open.push((be32(page, head + 8)?, depth + 1));
                    for i in 0..cells {
                        let cell = be16(page, head + 12 + 2 * i)?;
                        open.push((be32(page, cell)?, depth + 1));
                    }
                }
                // Rows.
                0x0d => {
                    for i in 0..cells {
                        let cell = be16(page, head + 8 + 2 * i)?;
                        let row = self.row(page, cell)?;
                        left = left
                            .checked_sub(row.len())
                            .ok_or(Broken("its rows are larger than the file"))?;
                        each(&row)?;
                    }
                }
                _ => return Err(Broken("a page of another kind")),
            }
        }
        Ok(())
    }

    /// The row whose cell is at `at` of `page`, put together from the pages it goes on.
    fn row(&self, page: &'a [u8], at: usize) -> Result<Vec<u8>, Broken> {
        let (len, a) = varint(page, at)?;
        let (_, b) = varint(page, at + a)?;
        if len > LONGEST_ROW {
            return Err(Broken("a row is too long"));
        }
        let len = len as usize;
        let start = at + a + b;
        let most = self.usable - 35;
        let here = if len <= most {
            len
        } else {
            let least = (self.usable - 12) * 32 / 255 - 23;
            let fits = least + (len - least) % (self.usable - 4);
            if fits <= most { fits } else { least }
        };
        let first = page
            .get(start..start + here)
            .filter(|_| start + here <= self.usable)
            .ok_or(Broken("a row ends early"))?;
        let mut row = first.to_vec();
        if here == len {
            return Ok(row);
        }
        let mut next = be32(page, start + here)?;
        while row.len() < len {
            // Each page brings something, so this ends.
            let page = self.page(next)?;
            let take = (len - row.len()).min(self.usable - 4);
            row.extend_from_slice(&page[4..4 + take]);
            next = be32(page, 0)?;
        }
        Ok(row)
    }

    /// The value in column `n` of `row`: its kind and its bytes.
    fn value<'r>(&self, row: &'r [u8], n: usize) -> Result<(u64, &'r [u8]), Broken> {
        let (head, mut at) = varint(row, 0)?;
        let head = usize::try_from(head)
            .ok()
            .filter(|h| *h <= row.len())
            .ok_or(Broken("a row's header"))?;
        let mut from = head;
        for i in 0.. {
            if at >= head {
                break;
            }
            let (kind, took) = varint(row, at)?;
            at += took;
            let len = match kind {
                0 | 8 | 9 => 0,
                1..=4 => kind as usize,
                5 => 6,
                6 | 7 => 8,
                10 | 11 => return Err(Broken("a value of an unknown kind")),
                n => usize::try_from((n - 12) / 2).map_err(|_| Broken("a value's length"))?,
            };
            let end = from.checked_add(len).ok_or(Broken("a value's length"))?;
            if i == n {
                let bytes = row.get(from..end).ok_or(Broken("a row ends early"))?;
                return Ok((kind, bytes));
            }
            from = end;
        }
        // Added to the table later: the row has its default, which isn't in it.
        Err(Broken("a row without the column"))
    }

    fn text(&self, row: &[u8], n: usize) -> Result<String, Broken> {
        let (kind, bytes) = self.value(row, n)?;
        if kind < 13 || kind % 2 == 0 {
            return Err(Broken("a value that isn't text"));
        }
        if self.coding == 1 {
            return String::from_utf8(bytes.to_vec()).map_err(|_| Broken("a text"));
        }
        let units = bytes.chunks_exact(2).map(|b| match self.coding {
            2 => u16::from_le_bytes([b[0], b[1]]),
            _ => u16::from_be_bytes([b[0], b[1]]),
        });
        char::decode_utf16(units)
            .collect::<Result<String, _>>()
            .map_err(|_| Broken("a text"))
    }

    fn number(&self, row: &[u8], n: usize) -> Result<i64, Broken> {
        let (kind, bytes) = self.value(row, n)?;
        Ok(match kind {
            8 => 0,
            9 => 1,
            1..=6 => {
                let negative = bytes.first().is_some_and(|b| b & 0x80 != 0);
                let start = if negative { -1 } else { 0 };
                bytes.iter().fold(start, |n, b| n << 8 | i64::from(*b))
            }
            _ => return Err(Broken("a value that isn't a number")),
        })
    }
}

/// The pages in the write-ahead log `wal`, the newest of each, up to its last finished change.
fn log(wal: &[u8], page: usize) -> Result<HashMap<u32, &[u8]>, Broken> {
    if wal.is_empty() {
        return Ok(HashMap::new());
    }
    let big = match be32(wal, 0)? {
        0x377f_0682 => false,
        0x377f_0683 => true,
        _ => return Err(Broken("its log")),
    };
    let head = wal.get(..32).ok_or(Broken("its log ends early"))?;
    if be32(wal, 4)? != 3_007_000 || be32(wal, 8)? as usize != page {
        return Err(Broken("its log"));
    }
    let salts = &head[16..24];
    let mut sum = checksum(&head[..24], (0, 0), big);
    if sum != (be32(wal, 24)?, be32(wal, 28)?) {
        return Err(Broken("its log"));
    }
    let (mut out, mut waiting) = (HashMap::new(), Vec::new());
    for frame in wal[32..].chunks_exact(24 + page) {
        let (head, data) = frame.split_at(24);
        sum = checksum(data, checksum(&head[..8], sum, big), big);
        // Left from before the log was last started afresh, or not written whole: the end.
        if &head[8..16] != salts || sum != (be32(head, 16)?, be32(head, 20)?) {
            break;
        }
        waiting.push((be32(head, 0)?, data));
        // The last page of a change says how many pages there are then.
        if be32(head, 4)? != 0 {
            out.extend(waiting.drain(..));
        }
    }
    Ok(out)
}

fn checksum(data: &[u8], (mut a, mut b): (u32, u32), big: bool) -> (u32, u32) {
    let word = |w: &[u8]| {
        let w = [w[0], w[1], w[2], w[3]];
        match big {
            true => u32::from_be_bytes(w),
            false => u32::from_le_bytes(w),
        }
    };
    for two in data.chunks_exact(8) {
        a = a.wrapping_add(word(&two[..4])).wrapping_add(b);
        b = b.wrapping_add(word(&two[4..])).wrapping_add(a);
    }
    (a, b)
}

/// Where `column` stands among the columns of the table that `sql` made.
fn place_of(sql: &str, column: &str) -> Result<usize, Broken> {
    let not_read = Broken("how its table was made");
    let (_, inside) = sql.split_once('(').ok_or(not_read)?;
    let upper = inside.to_ascii_uppercase();
    // Columns that aren't in the rows, rows in another order, and remarks.
    if ["GENERATED", "WITHOUT", "--", "/*"]
        .iter()
        .any(|w| upper.contains(w))
    {
        return Err(not_read);
    }
    let mut parts = vec![String::new()];
    let (mut depth, mut quote) = (0, None);
    for c in inside.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'' | '`') => quote = Some(c),
            (None, '[') => quote = Some(']'),
            (None, '(') => depth += 1,
            (None, ')') if depth == 0 => break,
            (None, ')') => depth -= 1,
            (None, ',') if depth == 0 => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        if let Some(part) = parts.last_mut() {
            part.push(c);
        }
    }
    parts
        .iter()
        .map(|p| p.trim())
        .position(|p| {
            let open = p.chars().next();
            let name = match open {
                Some('"' | '\'' | '`') => p[1..].split(['"', '\'', '`']).next(),
                Some('[') => p[1..].split(']').next(),
                _ => p.split(|c: char| c.is_whitespace() || c == '(').next(),
            };
            name.is_some_and(|n| n.eq_ignore_ascii_case(column))
        })
        .ok_or(not_read)
}
