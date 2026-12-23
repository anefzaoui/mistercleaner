//! What a shortcut (`.lnk`) starts, read from its bytes by the format Microsoft publishes
//! ([MS-SHLLINK]). The shell isn't asked: it would resolve the shortcut, which may be anyone's
//! and may lead to another computer. Every length in the file is checked against what is there.

/// The largest shortcut read: real ones are a few KiB.
pub const MOST_BYTES: u64 = 1 << 20;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shortcut {
    /// The file it starts, as written (it may hold `%Variables%`, or name another computer); none
    /// when it only names a thing of the shell's.
    pub target: Option<String>,
    /// The target is written with variables (`%ProgramFiles%\...`). Without, a `%` in it is part of
    /// the path.
    pub variables: bool,
    pub arguments: String,
    /// The file its own icon is in, as written (it may hold variables); none: the target's icon.
    pub icon: Option<String>,
    /// Which icon of that file, or of the target (negative: by its resource's number).
    pub icon_index: i32,
    /// Windows Installer picks the program when it is started.
    pub installer: bool,
}

const HAS_ID_LIST: u32 = 1;
const HAS_LINK_INFO: u32 = 1 << 1;
const HAS_NAME: u32 = 1 << 2;
const HAS_RELATIVE_PATH: u32 = 1 << 3;
const HAS_WORKING_DIR: u32 = 1 << 4;
const HAS_ARGUMENTS: u32 = 1 << 5;
const HAS_ICON: u32 = 1 << 6;
const IS_UNICODE: u32 = 1 << 7;
const HAS_DARWIN_ID: u32 = 1 << 12;

/// The blocks that hold a path written with variables: the target's and the icon's.
const TARGET_BLOCK: usize = 0xA000_0001;
const ICON_BLOCK: usize = 0xA000_0007;

/// The start of every shortcut: the header's size and the shell link's class id.
const START: [u8; 20] = [
    0x4C, 0, 0, 0, 0x01, 0x14, 0x02, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46,
];

fn u16_at(b: &[u8], at: usize) -> Option<usize> {
    let b = b.get(at..at.checked_add(2)?)?;
    Some(u16::from_le_bytes(b.try_into().ok()?).into())
}

fn u32_at(b: &[u8], at: usize) -> Option<usize> {
    let b = b.get(at..at.checked_add(4)?)?;
    usize::try_from(u32::from_le_bytes(b.try_into().ok()?)).ok()
}

/// UTF-16 up to its NUL, or to the end.
fn wide(b: &[u8]) -> String {
    let units: Vec<u16> = b
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|u| *u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// Bytes up to their NUL, or to the end.
fn narrow(b: &[u8]) -> &[u8] {
    b.split(|c| *c == 0).next().unwrap_or(b)
}

/// Reads a shortcut; none when it isn't one, or is cut short before what it starts. `ansi` reads
/// text in the PC's own code page.
pub fn parse(b: &[u8], ansi: &dyn Fn(&[u8]) -> String) -> Option<Shortcut> {
    if b.get(..START.len())? != START {
        return None;
    }
    let flags = u32::try_from(u32_at(b, 20)?).ok()?;
    let mut at = 0x4C;
    if flags & HAS_ID_LIST != 0 {
        at += 2 + u16_at(b, at)?;
    }
    let mut out = Shortcut {
        installer: flags & HAS_DARWIN_ID != 0,
        icon_index: i32::from_le_bytes(b.get(56..60)?.try_into().ok()?),
        ..Shortcut::default()
    };
    if flags & HAS_LINK_INFO != 0 {
        let size = u32_at(b, at)?;
        let end = at.checked_add(size.max(4))?;
        out.target = link_info(b.get(at..end)?, ansi);
        at = end;
    }
    for flag in [
        HAS_NAME,
        HAS_RELATIVE_PATH,
        HAS_WORKING_DIR,
        HAS_ARGUMENTS,
        HAS_ICON,
    ] {
        if flags & flag == 0 {
            continue;
        }
        let n = u16_at(b, at)?;
        let len = if flags & IS_UNICODE != 0 { n * 2 } else { n };
        let text = b.get(at + 2..at + 2 + len)?;
        let text = || {
            if flags & IS_UNICODE != 0 {
                wide(text)
            } else {
                ansi(narrow(text))
            }
        };
        match flag {
            HAS_ARGUMENTS => out.arguments = text(),
            HAS_ICON => out.icon = Some(text()).filter(|s| !s.is_empty()),
            _ => {}
        }
        at += 2 + len;
    }
    // The blocks after it: one names the target with its variables, which is what is started, one
    // the icon's file.
    while let (Some(size), Some(kind)) = (u32_at(b, at), u32_at(b, at + 4)) {
        if size < 8 {
            break;
        }
        let Some(block) = at.checked_add(size).and_then(|end| b.get(at..end)) else {
            break;
        };
        if kind == TARGET_BLOCK || kind == ICON_BLOCK {
            let unicode = block.get(268..788).map(wide).filter(|s| !s.is_empty());
            let plain = || block.get(8..268).map(|t| ansi(narrow(t)));
            if let Some(t) = unicode.or_else(plain).filter(|s| !s.is_empty()) {
                if kind == TARGET_BLOCK {
                    (out.target, out.variables) = (Some(t), true);
                } else {
                    out.icon = Some(t);
                }
            }
        }
        at += size;
    }
    Some(out)
}

/// The path a LinkInfo structure holds: a local one, or a share's name and what follows it.
fn link_info(b: &[u8], ansi: &dyn Fn(&[u8]) -> String) -> Option<String> {
    let header = u32_at(b, 4)?;
    let flags = u32_at(b, 8)?;
    let from = |field: usize| u32_at(b, field).filter(|o| *o != 0);
    let bytes = |at: usize| b.get(at..).map(|t| ansi(narrow(t)));
    // The Unicode copies are there only with the longer header.
    let long = header >= 0x24;
    let text = |plain: usize, unicode: usize| -> Option<String> {
        let u = long
            .then(|| from(unicode))
            .flatten()
            .and_then(|at| b.get(at..))
            .map(wide)
            .filter(|s| !s.is_empty());
        u.or_else(|| from(plain).and_then(bytes))
    };
    let suffix = text(24, 32).unwrap_or_default();
    let base = if flags & 1 != 0 {
        text(16, 28)?
    } else if flags & 2 != 0 {
        let net = from(20)?;
        let name = net.checked_add(from(net.checked_add(8)?)?)?;
        let mut share = bytes(name)?;
        if !share.ends_with('\\') {
            share.push('\\');
        }
        share
    } else {
        return None;
    };
    Some(base + &suffix).filter(|s| !s.is_empty())
}

/// The bytes of a shortcut, for the tests: `target` in its LinkInfo, or in a variables block.
#[cfg(test)]
pub fn made(target: &str, arguments: &str) -> Vec<u8> {
    made_with(target, target.contains('%'), arguments, None)
}

/// [`made`], with where the target is written and an icon's file and index.
#[cfg(test)]
pub fn made_with(
    target: &str,
    variables: bool,
    arguments: &str,
    icon: Option<(&str, i32)>,
) -> Vec<u8> {
    let u16s = |s: &str| -> Vec<u8> { s.encode_utf16().flat_map(u16::to_le_bytes).collect() };
    let mut b = START.to_vec();
    let mut flags = IS_UNICODE | HAS_ARGUMENTS | if variables { 0 } else { HAS_LINK_INFO };
    if icon.is_some() {
        flags |= HAS_ICON;
    }
    b.extend(flags.to_le_bytes());
    b.resize(56, 0);
    b.extend(icon.map_or(0, |i| i.1).to_le_bytes());
    b.resize(0x4C, 0);
    if !variables {
        let mut path = u16s(target);
        path.extend([0, 0]);
        let mut info = Vec::new();
        for field in [
            0x24 + 2 + path.len() as u32,
            0x24,
            1,
            0,
            0x24,
            0,
            // What follows it: nothing, the NUL after the "?".
            0x25,
            0x26,
            0,
        ] {
            info.extend(field.to_le_bytes());
        }
        info.extend([b'?', 0]);
        info.extend(path);
        b.extend(info);
    }
    b.extend((arguments.encode_utf16().count() as u16).to_le_bytes());
    b.extend(u16s(arguments));
    if let Some((file, _)) = icon {
        b.extend((file.encode_utf16().count() as u16).to_le_bytes());
        b.extend(u16s(file));
    }
    if variables {
        let mut block = Vec::new();
        block.extend(0x314u32.to_le_bytes());
        block.extend(0xA000_0001u32.to_le_bytes());
        block.resize(268, 0);
        block.extend(u16s(target));
        block.resize(0x314, 0);
        b.extend(block);
    }
    b.extend([0; 4]);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ansi(b: &[u8]) -> String {
        b.iter().map(|c| *c as char).collect()
    }

    #[test]
    fn a_shortcuts_target_and_arguments() {
        let s = parse(
            &made(r"C:\Program Files\Exämple\a.exe", "-tray \"x y\""),
            &ansi,
        )
        .unwrap();
        assert_eq!(s.target.as_deref(), Some(r"C:\Program Files\Exämple\a.exe"));
        assert_eq!(s.arguments, "-tray \"x y\"");
        assert!(!s.installer);
        let s = parse(&made(r"%ProgramFiles%\a.exe", ""), &ansi).unwrap();
        assert_eq!(s.target.as_deref(), Some(r"%ProgramFiles%\a.exe"));
        assert!(s.variables);
        assert_eq!((s.icon, s.icon_index), (None, 0));
    }

    /// The icon Explorer shows for it, with its number; the block's path before the plain one.
    #[test]
    fn a_shortcuts_own_icon() {
        let icon = Some((r"%SystemRoot%\web.dll", -107));
        let mut b = made_with(r"C:\100%\a.exe", false, "", icon);
        let s = parse(&b, &ansi).unwrap();
        assert_eq!(s.target.as_deref(), Some(r"C:\100%\a.exe"));
        assert!(!s.variables, "its % is part of the path");
        assert_eq!(s.icon.as_deref(), Some(r"%SystemRoot%\web.dll"));
        assert_eq!(s.icon_index, -107);
        b.truncate(b.len() - 4);
        b.extend(0x314u32.to_le_bytes());
        b.extend(0xA000_0007u32.to_le_bytes());
        let mut path = br"%windir%\b.ico".to_vec();
        path.resize(0x314 - 8, 0);
        b.extend(path);
        b.extend([0; 4]);
        let s = parse(&b, &ansi).unwrap();
        assert_eq!(s.icon.as_deref(), Some(r"%windir%\b.ico"));
        assert!(!s.variables);
    }

    /// A share's name and the rest of the path, as a shortcut to another computer has them.
    #[test]
    fn a_target_on_another_computer_is_told() {
        let mut info: Vec<u8> = Vec::new();
        let net = 0x1Cu32;
        let name = b"\\\\server\\share\0";
        let suffix = net + 20 + name.len() as u32;
        let tail = b"app.exe\0";
        for f in [suffix + tail.len() as u32, 0x1C, 2, 0, 0, net, suffix] {
            info.extend(f.to_le_bytes());
        }
        for f in [20 + name.len() as u32, 2, 20, 0, 0] {
            info.extend(f.to_le_bytes());
        }
        info.extend(name);
        info.extend(tail);
        assert_eq!(
            link_info(&info, &ansi).as_deref(),
            Some(r"\\server\share\app.exe")
        );
    }

    #[test]
    fn what_isnt_a_shortcut_is_none() {
        for b in [&b""[..], b"MZ", &[0x4C, 0, 0, 0], &[0; 200]] {
            assert_eq!(parse(b, &ansi), None);
        }
    }

    /// Cut anywhere, or with any one byte wrong: an answer or none, never a panic.
    #[test]
    fn a_broken_shortcut_breaks_nothing() {
        for whole in [
            made(r"C:\a\b.exe", "x"),
            made(r"%SystemRoot%\b.exe", "x"),
            made_with(r"C:\a\b.exe", false, "x", Some((r"C:\i.ico", 1))),
        ] {
            for end in 0..whole.len() {
                parse(&whole[..end], &ansi);
            }
            for at in 0..whole.len() {
                for v in [0, 1, 0x7F, 0x80, 0xFF] {
                    let mut b = whole.clone();
                    b[at] = v;
                    parse(&b, &ansi);
                }
            }
        }
    }
}
