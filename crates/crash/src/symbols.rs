//! A release's symbols: the Breakpad `.sym` files CI makes for each release (too large to ship
//! with it), published as one zip per system beside the release's downloads, and kept unpacked
//! in a symbol store a report is read with. Fetching them is not here yet: a report is made
//! readable with the symbols already in the store, or a zip given to `mcl-symbolicate`.
//!
//! Adapted from Mister Download Manager's `crates/crash/src/symbols.rs`.

use std::io::Read;
use std::path::{Path, PathBuf};

/// This build's system and processor in the zip's name: one zip per build that has programs of
/// its own. A build for Rust's Windows 7 targets has programs of its own, so a zip of its own.
pub fn platform() -> &'static str {
    if cfg!(target_vendor = "win7") {
        if cfg!(target_arch = "x86") {
            "windows-win7-x86"
        } else {
            "windows-win7-x64"
        }
    } else if cfg!(target_arch = "aarch64") {
        "windows-arm64"
    } else if cfg!(target_arch = "x86") {
        "windows-x86"
    } else {
        "windows-x64"
    }
}

/// The release asset holding `version`'s symbols for this system.
pub fn asset_name(version: &str) -> String {
    format!("MisterCleaner-{version}-symbols-{}.zip", platform())
}

/// Where `version`'s symbols are kept (a Breakpad symbol store:
/// `<debug file>/<id>/<name>.sym`).
pub fn store(data: &Path, version: &str) -> PathBuf {
    data.join("symbols").join(version)
}

/// In the store already (any .sym under it)?
pub fn have(data: &Path, version: &str) -> bool {
    fn any_sym(dir: &Path, depth: usize) -> bool {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return false;
        };
        rd.flatten().any(|e| {
            let p = e.path();
            if p.is_dir() {
                depth > 0 && any_sym(&p, depth - 1)
            } else {
                p.extension().is_some_and(|x| x == "sym")
            }
        })
    }
    any_sym(&store(data, version), 3)
}

/// How much a symbols zip may unpack to. A release's `.sym` files are tens of MB each, a few of
/// them; a zip past these is no release's (a zip bomb: a few kB that unpack to gigabytes).
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// The most one entry unpacks to.
    pub entry: u64,
    /// The most all entries unpack to together.
    pub total: u64,
    /// The most entries.
    pub entries: usize,
}

/// The limits a release's symbols zip is unpacked within.
pub const LIMITS: Limits = Limits {
    entry: 1 << 30,
    total: 4 << 30,
    entries: 10_000,
};

/// Unzip `bytes` into `dir`, every entry's path checked to stay inside it, within [`LIMITS`].
pub fn extract(bytes: &[u8], dir: &Path) -> Result<(), String> {
    extract_within(bytes, dir, &LIMITS)
}

/// [`extract`] within `limits`. Each entry is counted as it unpacks, not by the size its header
/// claims; one that passes a limit is removed and the whole zip refused.
pub fn extract_within(bytes: &[u8], dir: &Path, limits: &Limits) -> Result<(), String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    if zip.len() > limits.entries {
        return Err(format!(
            "{} entries in the symbols zip (at most {})",
            zip.len(),
            limits.entries
        ));
    }
    let mut total = 0u64;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let out = dir.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(p) = out.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let room = limits.entry.min(limits.total - total);
        let mut file = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        // One byte past the room tells an entry that is too large from one that just fits.
        let copied = std::io::copy(&mut (&mut entry).take(room + 1), &mut file);
        drop(file);
        let n = match copied {
            Ok(n) if n <= room => n,
            Ok(_) => {
                let _ = std::fs::remove_file(&out);
                return Err(format!(
                    "{} unpacks past the symbols zip's limits",
                    rel.display()
                ));
            }
            Err(e) => {
                let _ = std::fs::remove_file(&out);
                return Err(e.to_string());
            }
        };
        total += n;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_release() {
        assert!(asset_name("0.2.3").starts_with("MisterCleaner-0.2.3-symbols-windows-"));
        assert!(asset_name("0.2.3").ends_with(".zip"));
    }

    fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (name, bytes) in entries {
                w.start_file(*name, o).unwrap();
                std::io::Write::write_all(&mut w, bytes).unwrap();
            }
            w.finish().unwrap();
        }
        buf.into_inner()
    }

    /// A zip that unpacks to more than the store takes (a zip bomb: a few kB that unpack to
    /// gigabytes) is refused once an entry, or all of them together, pass the limits; what
    /// passed them is not left half written.
    #[test]
    fn a_zip_bomb_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let big = vec![0u8; 64 * 1024];
        let limits = Limits {
            entry: 16 * 1024,
            total: 1 << 20,
            entries: 100,
        };
        let one = zip_of(&[("app.pdb/A/app.sym", &big)]);
        assert!(one.len() < 4096, "the bomb is small: {}", one.len());
        let dir = tmp.path().join("one");
        assert!(extract_within(&one, &dir, &limits).is_err());
        assert!(
            !dir.join("app.pdb/A/app.sym").exists(),
            "a cut entry was left"
        );
        // Each entry within its limit, all of them together past the total.
        let small = vec![0u8; 12 * 1024];
        let many: Vec<(String, &[u8])> = (0..100)
            .map(|i| (format!("m{i}.pdb/A/m{i}.sym"), small.as_slice()))
            .collect();
        let refs: Vec<(&str, &[u8])> = many.iter().map(|(n, b)| (n.as_str(), *b)).collect();
        let lots = zip_of(&refs);
        assert!(extract_within(&lots, &tmp.path().join("lots"), &limits).is_err());
        // Too many entries.
        let names: Vec<String> = (0..101).map(|i| format!("e{i}.sym")).collect();
        let refs: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &b""[..])).collect();
        assert!(extract_within(&zip_of(&refs), &tmp.path().join("count"), &limits).is_err());
        // Within every limit: unpacked.
        let fine = zip_of(&[("app.pdb/A/app.sym", &small)]);
        extract_within(&fine, &tmp.path().join("fine"), &limits).unwrap();
        assert_eq!(
            std::fs::read(tmp.path().join("fine/app.pdb/A/app.sym")).unwrap(),
            small
        );
    }

    #[test]
    fn a_zip_lands_in_the_store_and_counts_as_had() {
        let tmp = tempfile::tempdir().unwrap();
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            w.start_file("app.pdb/ABC1/app.sym", o).unwrap();
            std::io::Write::write_all(&mut w, b"MODULE windows x86_64 ABC1 app.pdb\n").unwrap();
            // An entry trying to leave the folder is skipped.
            w.start_file("../evil.sym", o).unwrap();
            w.finish().unwrap();
        }
        extract(buf.get_ref(), &store(tmp.path(), "0.2.3")).unwrap();
        assert!(have(tmp.path(), "0.2.3"));
        assert!(!tmp.path().join("symbols").join("evil.sym").exists());
    }
}
