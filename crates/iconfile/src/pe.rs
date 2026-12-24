//! A program's icon resources: which pictures belong to its icon number so and so, and where in
//! the file they are. The layout is Microsoft's published one ("PE Format", the `.rsrc` section:
//! three levels of folders, by kind, by name or number, by language).

use std::collections::HashMap;
use std::io::{Read, Seek};

use super::{Bytes, NoIcon, Place, Res, u16_at, u32_at};

/// The kinds of resource: one picture, and an icon's list of its pictures.
const PICTURE: u32 = 3;
const ICON: u32 = 14;
/// The most entries of one folder read. Windows' own largest icon library has a few hundred.
const MOST_ENTRIES: u64 = 16_384;
/// The most sections a program may have (Windows' own limit).
const MOST_SECTIONS: u64 = 96;
/// In an entry: its name is text, or what it leads to is a folder.
const HIGH: u32 = 0x8000_0000;

/// A stretch of the program: where it is in memory (as resources are addressed) and in the file.
struct Section {
    memory: u64,
    file: u64,
    len: u64,
}

struct Resources<'a, 'b, R> {
    bytes: &'a mut Bytes<'b, R>,
    sections: Vec<Section>,
    /// Where the resources' top folder is in the file.
    top: u64,
}

/// The pictures of icon `index` (see [`super::icon`]).
pub fn sizes<R: Read + Seek>(bytes: &mut Bytes<R>, index: i32) -> Res<Vec<Place>> {
    let mut r = open(bytes)?;
    let top = r.folder(0)?;
    let of_kind = |kind: u32| top.iter().find(|e| e.0 == kind).map(|e| e.1);
    let icons = r.folder(below(of_kind(ICON).ok_or(NoIcon::NotThere)?)?)?;
    let found = match usize::try_from(index) {
        Ok(nth) => icons.get(nth),
        Err(_) => icons.iter().find(|e| e.0 == index.unsigned_abs()),
    };
    let list = r.data(found.ok_or(NoIcon::NotThere)?.1)?;
    let list = r.bytes.at(list.at, list.len)?;
    let pictures: HashMap<u32, u32> = r
        .folder(below(of_kind(PICTURE).ok_or(NoIcon::Broken)?)?)?
        .into_iter()
        .collect();
    let count = usize::from(u16_at(&list, 4)?).min(super::MOST_SIZES);
    let mut out = Vec::new();
    for entry in list.get(6..).unwrap_or_default().as_chunks::<14>().0 {
        if out.len() == count {
            break;
        }
        // One that leads nowhere leaves the others.
        let number = u32::from(u16_at(entry, 12)?);
        if let Some(place) = pictures.get(&number).and_then(|to| r.data(*to).ok()) {
            out.push(place);
        }
    }
    Ok(out)
}

/// An entry's place when it leads to a folder.
fn below(to: u32) -> Res<u32> {
    (to & HIGH != 0).then_some(to & !HIGH).ok_or(NoIcon::Broken)
}

fn open<'a, 'b, R: Read + Seek>(bytes: &'a mut Bytes<'b, R>) -> Res<Resources<'a, 'b, R>> {
    let at = u64::from(u32_at(&bytes.at(0x3c, 4)?, 0)?);
    let head = bytes.up_to(at, 24)?;
    if !head.starts_with(b"PE\0\0") {
        // A program for DOS or 16-bit Windows (an old icon library).
        return Err(NoIcon::OtherKind);
    }
    let (count, optional) = (u16_at(&head, 6)?, u16_at(&head, 20)?);
    let options = bytes.at(at + 24, optional.into())?;
    // The list of tables comes after fields that are wider in a 64-bit program.
    let tables = match u16_at(&options, 0)? {
        0x10b => 96,
        0x20b => 112,
        _ => return Err(NoIcon::Broken),
    };
    if u32_at(&options, tables - 4)? < 3 {
        return Err(NoIcon::NotThere);
    }
    let top = u64::from(u32_at(&options, tables + 16)?);
    if top == 0 {
        return Err(NoIcon::NotThere);
    }
    let count = u64::from(count);
    if count > MOST_SECTIONS {
        return Err(NoIcon::Broken);
    }
    let list = bytes.at(at + 24 + u64::from(optional), count * 40)?;
    let sections = list
        .as_chunks::<40>()
        .0
        .iter()
        .map(|s| {
            Ok(Section {
                memory: u32_at(s, 12)?.into(),
                file: u32_at(s, 20)?.into(),
                len: u32_at(s, 16)?.into(),
            })
        })
        .collect::<Res<Vec<Section>>>()?;
    let mut r = Resources {
        bytes,
        sections,
        top: 0,
    };
    r.top = r.in_file(top)?;
    Ok(r)
}

impl<R: Read + Seek> Resources<'_, '_, R> {
    fn in_file(&self, memory: u64) -> Res<u64> {
        self.sections
            .iter()
            .find_map(|s| {
                let within = memory.checked_sub(s.memory).filter(|w| *w < s.len)?;
                Some(s.file + within)
            })
            .ok_or(NoIcon::Broken)
    }

    /// A folder's entries: its name or number, and what it leads to.
    fn folder(&mut self, at: u32) -> Res<Vec<(u32, u32)>> {
        let at = self.top + u64::from(at);
        let head = self.bytes.at(at, 16)?;
        let count = u64::from(u16_at(&head, 12)?) + u64::from(u16_at(&head, 14)?);
        if count > MOST_ENTRIES {
            return Err(NoIcon::Broken);
        }
        let list = self.bytes.at(at + 16, count * 8)?;
        let entries = list.as_chunks::<8>().0.iter();
        entries
            .map(|e| Ok((u32_at(e, 0)?, u32_at(e, 4)?)))
            .collect()
    }

    /// Where the data is that an entry named or numbered leads to, in its first language.
    fn data(&mut self, to: u32) -> Res<Place> {
        let languages = self.folder(below(to)?)?;
        let to = languages.first().ok_or(NoIcon::Broken)?.1;
        if to & HIGH != 0 {
            return Err(NoIcon::Broken);
        }
        let entry = self.bytes.at(self.top + u64::from(to), 16)?;
        Ok(Place {
            at: self.in_file(u32_at(&entry, 0)?.into())?,
            len: u32_at(&entry, 4)?.into(),
        })
    }
}
