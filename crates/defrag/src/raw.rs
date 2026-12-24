//! The answers of Windows' calls, as bytes, decoded. The layouts are winioctl.h's. None of it is
//! trusted: what doesn't fit together is [`Odd`], never a guess.

/// An answer that can't be right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Odd {
    /// Shorter than what it says it holds.
    Short,
    /// A negative place or length, or one that doesn't fit in a number.
    Number,
    /// It starts after the place it was asked for, or where no answer starts.
    Start,
    /// A file's next extent starts before the one before it ends, or is empty.
    Order,
    /// A place outside the drive.
    Outside,
    /// There is more, but asking again gets no further.
    Stuck,
    /// The drive has another size than a moment ago.
    Changed,
    /// More extents than a file is read with.
    TooMany,
}

fn number(buf: &[u8], at: usize) -> Result<i64, Odd> {
    let b = buf.get(at..at + 8).ok_or(Odd::Short)?;
    Ok(i64::from_le_bytes(b.try_into().map_err(|_| Odd::Short)?))
}

fn count(buf: &[u8], at: usize) -> Result<u64, Odd> {
    u64::try_from(number(buf, at)?).map_err(|_| Odd::Number)
}

fn small(buf: &[u8], at: usize) -> Result<u32, Odd> {
    let b = buf.get(at..at + 4).ok_or(Odd::Short)?;
    Ok(u32::from_le_bytes(b.try_into().map_err(|_| Odd::Short)?))
}

/// `VOLUME_BITMAP_BUFFER`: a part of the bitmap.
#[derive(Debug, PartialEq, Eq)]
pub struct BitmapPart<'a> {
    /// Its first cluster; Windows may start before the one asked for.
    pub start: u64,
    /// The clusters from there to the drive's end, also those that aren't in this part.
    pub left: u64,
    pub bits: &'a [u8],
}

pub fn bitmap(buf: &[u8]) -> Result<BitmapPart<'_>, Odd> {
    let (start, left) = (count(buf, 0)?, count(buf, 8)?);
    start.checked_add(left).ok_or(Odd::Number)?;
    Ok(BitmapPart {
        start,
        left,
        bits: &buf[16..],
    })
}

/// A part of a file that lies in one piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Extent {
    /// Its first cluster within the file.
    pub vcn: u64,
    /// Its first cluster on the drive; none for a hole, which has no place there.
    pub lcn: Option<u64>,
    /// How many clusters.
    pub len: u64,
}

/// `RETRIEVAL_POINTERS_BUFFER`: the extents from the one that holds the VCN asked for.
/// `clusters` is the drive's size.
pub fn extents(buf: &[u8], clusters: u64) -> Result<Vec<Extent>, Odd> {
    let n = small(buf, 0)? as usize;
    // Four bytes of nothing after the count: the next number stands on eight.
    let mut vcn = count(buf, 8)?;
    let body = &buf[16..];
    if n > body.len() / 16 {
        return Err(Odd::Short);
    }
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let next = count(body, i * 16)?;
        let len = next
            .checked_sub(vcn)
            .filter(|l| *l > 0)
            .ok_or(Odd::Order)?;
        let lcn = match number(body, i * 16 + 8)? {
            -1 => None,
            l => {
                let l = u64::try_from(l).map_err(|_| Odd::Number)?;
                if l.checked_add(len).is_none_or(|end| end > clusters) {
                    return Err(Odd::Outside);
                }
                Some(l)
            }
        };
        out.push(Extent { vcn, lcn, len });
        vcn = next;
    }
    Ok(out)
}

/// `NTFS_VOLUME_DATA_BUFFER`, as far as it is needed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ntfs {
    pub clusters: u64,
    /// The free clusters NTFS keeps for its file table to grow into, from and to; the end isn't in it.
    pub zone: (u64, u64),
}

pub fn ntfs(buf: &[u8]) -> Result<Ntfs, Odd> {
    let clusters = count(buf, 16)?;
    let zone = (count(buf, 80)?, count(buf, 88)?);
    if zone.0 > zone.1 {
        return Err(Odd::Order);
    }
    if zone.1 > clusters {
        return Err(Odd::Outside);
    }
    Ok(Ntfs { clusters, zone })
}
