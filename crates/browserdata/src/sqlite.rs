//! An [`Edit`] applied to a copy of a database, and the proof that it did nothing else.
//!
//! The file comes from a browser and may be damaged or made up by somebody: SQLite runs nothing the
//! file brings (no triggers, no functions in its schema) and checks its structure first.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use rusqlite::config::DbConfig;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, ErrorCode, OpenFlags};
use sha2::{Digest, Sha256};

use crate::Stays;
use crate::edits::Edit;

impl From<rusqlite::Error> for Stays {
    fn from(e: rusqlite::Error) -> Stays {
        match e.sqlite_error_code() {
            Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) => Stays::Damaged,
            // SQLite's own words for the code, without the statement or a path.
            Some(code) => Stays::Failed(format!("SQLite: {code:?}")),
            None => Stays::Failed("SQLite: an unexpected answer".into()),
        }
    }
}

/// How many rows a table has, and a sum over all of them that doesn't depend on their order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Sum {
    rows: u64,
    sum: u128,
}

/// Applies `edit` to the database `copy` and gives the number of entries that went. On an error the
/// copy is worth nothing: the caller throws it away.
pub(crate) fn apply(copy: &Path, edit: &Edit) -> Result<u64, Stays> {
    let db = open(copy)?;
    sound(&db)?;
    let tables = tables(&db)?;
    known(&db, edit, &tables)?;
    let shape = shape(&db)?;
    let broken_links = broken_links(&db)?;

    for sql in edit.before {
        db.execute_batch(sql)?;
    }
    let cuts: Vec<_> = edit
        .cuts
        .iter()
        .filter(|c| tables.contains_key(c.table))
        .collect();
    let updates: Vec<_> = edit
        .updates
        .iter()
        .filter(|u| tables.get(u.table).is_some_and(|t| t.contains(u.column)))
        .collect();
    let (mut entries, mut rows) = (0, 0);
    for cut in &cuts {
        let sql = format!(
            "SELECT COUNT(*) FROM main.{} WHERE ({}) IS TRUE",
            quoted(cut.table),
            cut.goes
        );
        let n = number(&db, &sql)?;
        rows += n;
        entries += if cut.counts { n } else { 0 };
    }
    if rows == 0 && !edit.vacuum {
        return Err(Stays::Nothing);
    }

    // What has to read the same afterwards: every table without the rows that go, and without the
    // columns that are brought up to date.
    let sums = |stays: bool| -> Result<BTreeMap<&str, Sum>, Stays> {
        let mut sums = BTreeMap::new();
        for (table, columns) in &tables {
            let columns: Vec<String> = columns
                .iter()
                .filter(|c| !updates.iter().any(|u| u.table == table && u.column == *c))
                .map(|c| quoted(c))
                .collect();
            let goes = cuts.iter().find(|c| c.table == table);
            let only = match goes {
                Some(cut) if stays => format!(" WHERE ({}) IS NOT TRUE", cut.goes),
                _ => String::new(),
            };
            let sql = format!(
                "SELECT {} FROM main.{}{only}",
                columns.join(", "),
                quoted(table)
            );
            sums.insert(table.as_str(), sum(&db, &sql)?);
        }
        Ok(sums)
    };
    let before = sums(true)?;

    db.execute_batch("BEGIN IMMEDIATE")?;
    for cut in &cuts {
        db.execute_batch(&format!(
            "DELETE FROM main.{} WHERE ({}) IS TRUE",
            quoted(cut.table),
            cut.goes
        ))?;
    }
    for u in &updates {
        db.execute_batch(&format!(
            "UPDATE main.{} SET {} = {} WHERE {}",
            quoted(u.table),
            quoted(u.column),
            u.value,
            u.rows
        ))?;
    }
    db.execute_batch("COMMIT")?;
    if edit.vacuum {
        db.execute_batch("VACUUM main")?;
    }

    let after = sums(false)?;
    if let Some((table, _)) = before.iter().find(|(t, sum)| after.get(*t) != Some(*sum)) {
        return Err(Stays::Differs(format!("the table {table}")));
    }
    if self::shape(&db)? != shape {
        return Err(Stays::Differs("its structure".into()));
    }
    if self::broken_links(&db)? > broken_links {
        return Err(Stays::Differs("what its tables say of each other".into()));
    }
    sound(&db)?;
    close(db)?;
    Ok(entries)
}

fn open(copy: &Path) -> Result<Connection, Stays> {
    // Never made anew, and a name that looks like an address is still a name.
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = Connection::open_with_flags(copy, flags)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_DEFENSIVE, true)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false)?;
    db.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false)?;
    // What is deleted is overwritten, so that it can't be read in the file any more.
    let _: i64 = db.query_row("PRAGMA secure_delete = ON", [], |r| r.get(0))?;
    db.execute_batch("PRAGMA foreign_keys = ON")?;
    Ok(db)
}

/// Whole again in one file: SQLite puts the `-wal` into it and removes it as the last one to close.
fn close(db: Connection) -> Result<(), Stays> {
    let busy: i64 = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
    if busy != 0 {
        return Err(Stays::Failed("SQLite: busy".into()));
    }
    db.close().map_err(|(_, e)| Stays::from(e))
}

fn sound(db: &Connection) -> Result<(), Stays> {
    let answer: String = db.query_row("PRAGMA integrity_check(1)", [], |r| r.get(0))?;
    if answer == "ok" {
        Ok(())
    } else {
        Err(Stays::Damaged)
    }
}

/// Each table with its columns, SQLite's own bookkeeping aside. A virtual table is left out: it keeps
/// what it holds in ordinary ones beside it.
fn tables(db: &Connection) -> Result<BTreeMap<String, BTreeSet<String>>, Stays> {
    let names = strings(
        db,
        "SELECT name FROM main.sqlite_schema WHERE type = 'table'
           AND name NOT LIKE 'sqlite\\_stat%' ESCAPE '\\' AND sql NOT LIKE 'CREATE VIRTUAL%'",
    )?;
    let mut tables = BTreeMap::new();
    for name in names {
        let mut columns = db.prepare("SELECT name FROM pragma_table_info(?1, 'main')")?;
        let columns = columns.query_map([&name], |r| r.get(0))?;
        let columns = columns.collect::<Result<BTreeSet<String>, _>>()?;
        tables.insert(name, columns);
    }
    Ok(tables)
}

/// Whether the file is laid out the way `edit` was written for.
fn known(
    db: &Connection,
    edit: &Edit,
    tables: &BTreeMap<String, BTreeSet<String>>,
) -> Result<(), Stays> {
    for (table, columns) in edit.needs {
        let Some(has) = tables.get(*table) else {
            return Err(Stays::Unknown(format!("no table {table}")));
        };
        if let Some(column) = columns.iter().find(|c| !has.contains(**c)) {
            return Err(Stays::Unknown(format!("no {column} in {table}")));
        }
    }
    let triggers = "SELECT COUNT(*) FROM main.sqlite_schema WHERE type = 'trigger'";
    if !edit.cuts.is_empty() && number(db, triggers)? > 0 {
        // The browser would run it with each row, and here it doesn't run.
        return Err(Stays::Unknown("a trigger".into()));
    }
    if edit.knows > 0 {
        let sql =
            "SELECT CAST(value AS INTEGER) FROM main.meta WHERE key = 'last_compatible_version'";
        let oldest = match tables.contains_key("meta") {
            true => db
                .query_row(sql, [], |r| r.get::<_, Option<i64>>(0))
                .ok()
                .flatten(),
            false => None,
        };
        match oldest {
            Some(v) if v <= edit.knows => {}
            Some(v) => return Err(Stays::Unknown(format!("version {v}"))),
            None => return Err(Stays::Unknown("no version".into())),
        }
    }
    if edit.knows_user_version > 0 {
        let v: i64 = db.query_row("PRAGMA main.user_version", [], |r| r.get(0))?;
        if v > edit.knows_user_version {
            return Err(Stays::Unknown(format!("version {v}")));
        }
    }
    if let Some((table, synced)) = edit.synced
        && tables.contains_key(table)
        && number(
            db,
            &format!("SELECT COUNT(*) FROM main.{table} WHERE {synced}"),
        )? > 0
    {
        return Err(Stays::Synced);
    }
    Ok(())
}

/// What the file is besides its rows: its schema, and the settings kept in its header.
fn shape(db: &Connection) -> Result<Vec<String>, Stays> {
    let mut shape = strings(
        db,
        "SELECT type || ' ' || name || ' ' || tbl_name || ' ' || ifnull(sql, '')
           FROM main.sqlite_schema ORDER BY 1",
    )?;
    for pragma in [
        "user_version",
        "application_id",
        "encoding",
        "auto_vacuum",
        "page_size",
        "journal_mode",
    ] {
        let mut q = db.prepare(&format!("PRAGMA main.{pragma}"))?;
        let value = q.query_row([], |r| Ok(format!("{:?}", r.get_ref(0)?)))?;
        shape.push(format!("{pragma} {value}"));
    }
    Ok(shape)
}

/// Rows that name one that isn't there. A browser's file can have some already.
fn broken_links(db: &Connection) -> Result<u64, Stays> {
    number(db, "SELECT COUNT(*) FROM pragma_foreign_key_check")
}

fn sum(db: &Connection, sql: &str) -> Result<Sum, Stays> {
    let mut q = db.prepare(sql)?;
    let columns = q.column_count();
    let mut rows = q.query([])?;
    let mut out = Sum::default();
    while let Some(row) = rows.next()? {
        let mut hash = Sha256::new();
        for i in 0..columns {
            let mut put = |kind: u8, bytes: &[u8]| {
                hash.update([kind]);
                hash.update((bytes.len() as u64).to_le_bytes());
                hash.update(bytes);
            };
            match row.get_ref(i)? {
                ValueRef::Null => put(0, &[]),
                ValueRef::Integer(n) => put(1, &n.to_le_bytes()),
                ValueRef::Real(x) => put(2, &x.to_bits().to_le_bytes()),
                ValueRef::Text(t) => put(3, t),
                ValueRef::Blob(b) => put(4, b),
            }
        }
        let hash = hash.finalize();
        let mut half = [0; 16];
        half.copy_from_slice(&hash[..16]);
        out.rows += 1;
        out.sum = out.sum.wrapping_add(u128::from_le_bytes(half));
    }
    Ok(out)
}

fn number(db: &Connection, sql: &str) -> Result<u64, Stays> {
    let n: i64 = db.query_row(sql, [], |r| r.get(0))?;
    Ok(n.max(0) as u64)
}

fn strings(db: &Connection, sql: &str) -> Result<Vec<String>, Stays> {
    let mut q = db.prepare(sql)?;
    let rows = q.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}
