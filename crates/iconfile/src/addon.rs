//! A browser add-on's own icon: which of its pictures its `manifest.json` names for a size, and
//! that picture out of a Firefox add-on's package (`.xpi`, a zip file).

use std::cmp::Reverse;
use std::io::{Read, Seek};

use super::{Bytes, MOST_PICTURE, MOST_SIZES, NoIcon, Pixels, Res, pixels, u16_at, u32_at};

/// The longest manifest read. Real ones are a few KB.
pub const MOST_MANIFEST: u64 = 1 << 20;
/// The most files looked through for one name.
const MOST_FILES: usize = 65_536;

/// The pictures a manifest names for its add-on, as it writes them, the best for `px` pixels
/// first: the smallest at least that size, then the larger ones, then the smaller ones from the
/// largest down. Its `icons`; without any, its button's. Drawings (`.svg`) are left out: this
/// reader has no way to draw one.
pub fn named(manifest: &str, px: u32) -> Vec<String> {
    let Ok(m) = serde_json::from_str::<serde_json::Value>(manifest.trim_start_matches('\u{feff}'))
    else {
        return Vec::new();
    };
    let sized = |v: &serde_json::Value| -> Vec<(u32, String)> {
        let all = match v {
            serde_json::Value::Object(o) => o
                .iter()
                .filter_map(|(k, v)| Some((k.parse().ok()?, v.as_str()?.to_string())))
                .collect(),
            serde_json::Value::String(s) => vec![(0, s.clone())],
            _ => Vec::new(),
        };
        let drawing = |s: &str| s.to_ascii_lowercase().ends_with(".svg");
        all.into_iter().filter(|(_, s)| !drawing(s)).collect()
    };
    let places = [
        &m["icons"],
        &m["action"]["default_icon"],
        &m["browser_action"]["default_icon"],
        &m["page_action"]["default_icon"],
    ];
    let mut found = places
        .into_iter()
        .map(sized)
        .find(|s| !s.is_empty())
        .unwrap_or_default();
    found.sort_by_key(|(side, _)| (*side < px, if *side < px { u32::MAX - side } else { *side }));
    found.truncate(MOST_SIZES);
    found.into_iter().map(|(_, s)| s).collect()
}

/// The icon of the add-on package `file` that fits `px` pixels, at the size it is stored in.
pub fn icon<R: Read + Seek>(file: &mut R, px: u32) -> Res<Pixels> {
    let mut bytes = Bytes::new(file)?;
    let files = files(&mut bytes)?;
    let manifest = unpack(&mut bytes, &files, "manifest.json", MOST_MANIFEST)?;
    let manifest = String::from_utf8_lossy(&manifest);
    let names = named(&manifest, px);
    let mut why = NoIcon::NotThere;
    for name in &names {
        let name = name.trim_start_matches("./").trim_start_matches('/');
        match unpack(&mut bytes, &files, name, MOST_PICTURE) {
            Ok(data) => match pixels::png(&data).filter(Pixels::shows) {
                Some(p) => return Ok(p),
                None => why = NoIcon::Broken,
            },
            Err(e) => why = e,
        }
    }
    Err(why)
}

/// The list of the files in a zip file.
fn files<R: Read + Seek>(bytes: &mut Bytes<R>) -> Res<Vec<u8>> {
    // It ends with a record that says where the list is, then a comment of 65,535 bytes at most.
    const END: usize = 22;
    let tail = bytes.len.min(END as u64 + 65_535);
    let tail = bytes.at(bytes.len - tail, tail)?;
    let end = tail
        .windows(END)
        .rposition(|w| w.starts_with(b"PK\x05\x06"))
        .ok_or(NoIcon::OtherKind)?;
    let (len, at) = (u32_at(&tail, end + 12)?, u32_at(&tail, end + 16)?);
    bytes.at(at.into(), len.into())
}

/// The file `name` of a zip file, unpacked, of `most` bytes at most.
fn unpack<R: Read + Seek>(
    bytes: &mut Bytes<R>,
    files: &[u8],
    name: &str,
    most: u64,
) -> Res<Vec<u8>> {
    let mut rest = files;
    for _ in 0..MOST_FILES {
        if !rest.starts_with(b"PK\x01\x02") {
            break;
        }
        let part = |at| Ok::<usize, NoIcon>(u16_at(rest, at)?.into());
        let (name_len, more) = (part(28)?, part(30)? + part(32)?);
        if rest.get(46..46 + name_len) != Some(name.as_bytes()) {
            rest = rest.get(46 + name_len + more..).unwrap_or_default();
            continue;
        }
        let (packing, packed) = (part(10)?, u32_at(rest, 20)?);
        // Its own header, before its bytes, may have extras of another length.
        let at = u64::from(u32_at(rest, 42)?);
        let own = bytes.at(at, 30)?;
        if !own.starts_with(b"PK\x03\x04") {
            return Err(NoIcon::Broken);
        }
        let extras = u64::from(u16_at(&own, 26)?) + u64::from(u16_at(&own, 28)?);
        let data = bytes.at(at + 30 + extras, packed.into())?;
        let mut out = Vec::new();
        // However much it says or unpacks to, one byte past the most is where it stops.
        let read = match packing {
            0 => data.as_slice().take(most + 1).read_to_end(&mut out),
            8 => flate2::read::DeflateDecoder::new(data.as_slice())
                .take(most + 1)
                .read_to_end(&mut out),
            _ => return Err(NoIcon::Broken),
        };
        let whole = read.is_ok() && out.len() as u64 <= most;
        return whole.then_some(out).ok_or(NoIcon::Broken);
    }
    Err(NoIcon::NotThere)
}
