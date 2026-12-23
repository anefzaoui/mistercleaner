//! Entries as a `.reg` file, for the person to keep: Windows' own format, which its Registry
//! Editor and `reg.exe` read. Mister Cleaner never reads one back in, as any program could have
//! changed it; its own undo is the change engine's.
//!
//! A key's access rights, its class, and that a key is only in memory have no place in this format.
//! A text without its end (its last NUL) gets one when Windows reads it in.

use mcl_changes::{NamedValue, RegKey, RegRoot, RegTree, RegValue, RegView};

use crate::Entry;

/// A name in an entry can't be written so that Windows reads it back the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CantWrite;

/// Bytes of a value on one line.
const ON_A_LINE: usize = 24;

/// The bytes of a file with `entries`, all of them or none. `about` is written on top, one comment
/// a line.
pub fn file(entries: &[&Entry], about: &[&str]) -> Result<Vec<u8>, CantWrite> {
    let mut out = String::from("Windows Registry Editor Version 5.00\r\n\r\n");
    for line in about {
        out += "; ";
        out.extend(line.chars().map(|c| if c.is_control() { ' ' } else { c }));
        out += "\r\n";
    }
    for entry in entries {
        match entry {
            Entry::Value { key, name, value } => {
                head(&mut out, &place(key)?);
                line(&mut out, name, value)?;
            }
            Entry::Key { key, tree } => whole(&mut out, &place(key)?, tree)?,
        }
    }
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(out.encode_utf16().flat_map(u16::to_le_bytes));
    Ok(bytes)
}

/// The key's name in full, as the format has it. The 32-bit view's keys have another name in
/// there, which only the change engine works out: those of everyone's come with their fix.
fn place(key: &RegKey) -> Result<String, CantWrite> {
    let root = match (key.root, key.view) {
        (RegRoot::CurrentUser, RegView::Native) => "HKEY_CURRENT_USER",
        (RegRoot::LocalMachine, RegView::Native) => "HKEY_LOCAL_MACHINE",
        _ => return Err(CantWrite),
    };
    readable(&key.path)?;
    Ok(format!(r"{root}\{}", key.path))
}

/// A name on a line of its own: a line's end in it would cut it.
fn readable(name: &str) -> Result<(), CantWrite> {
    match name.contains(['\r', '\n', '\0']) {
        true => Err(CantWrite),
        false => Ok(()),
    }
}

fn head(out: &mut String, key: &str) {
    *out += &format!("\r\n[{key}]\r\n");
}

fn whole(out: &mut String, key: &str, tree: &RegTree) -> Result<(), CantWrite> {
    head(out, key);
    for NamedValue { name, value } in &tree.values {
        line(out, name, value)?;
    }
    for sub in &tree.subkeys {
        readable(&sub.name)?;
        whole(out, &format!(r"{key}\{}", sub.name), sub)?;
    }
    Ok(())
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', r"\\").replace('"', "\\\""))
}

/// The text of a value that is nothing but text on one line and the NUL that ends it.
fn plain(value: &RegValue) -> Option<String> {
    let (units, half) = value.data.as_chunks::<2>();
    let units: Vec<u16> = units.iter().map(|c| u16::from_le_bytes(*c)).collect();
    let (end, text) = units.split_last()?;
    let text = String::from_utf16(text).ok()?;
    (value.kind == RegValue::SZ && half.is_empty() && *end == 0 && !text.contains(char::is_control))
        .then_some(text)
}

fn line(out: &mut String, name: &str, value: &RegValue) -> Result<(), CantWrite> {
    readable(name)?;
    *out += &match name {
        "" => "@=".to_owned(),
        name => format!("{}=", quoted(name)),
    };
    if let Some(text) = plain(value) {
        *out += &quoted(&text);
    } else if let (RegValue::DWORD, &[a, b, c, d]) = (value.kind, &value.data[..]) {
        *out += &format!("dword:{:08x}", u32::from_le_bytes([a, b, c, d]));
    } else {
        *out += &match value.kind {
            RegValue::BINARY => "hex:".to_owned(),
            kind => format!("hex({kind:x}):"),
        };
        for (n, bytes) in value.data.chunks(ON_A_LINE).enumerate() {
            if n > 0 {
                *out += ",\\\r\n  ";
            }
            let bytes: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
            *out += &bytes.join(",");
        }
    }
    *out += "\r\n";
    Ok(())
}

#[cfg(test)]
mod tests;
