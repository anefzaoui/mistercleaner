//! A release file fetched and checked: the release's `SHA256SUMS.txt`, accepted only with a
//! valid signature by the release key, then the file, downloaded under a name of its own
//! (`<name>.download`) with its SHA-256 computed as it arrives, renamed to its name when it
//! matches the list and deleted when it doesn't.
//!
//! Ported from Mister Download Manager's `crates/tools/src/update.rs` (`fetch`) and `lib.rs`
//! (`signed_list`, `sum_for`) (ATTRIBUTION.md); MDM's download engine is replaced by one
//! streamed request, without resuming.
//!
//! A release file's name holds its version, and its checksum is looked up by that name in the
//! signed list: a list of an older release, signed as it is, names no file of a newer one, so a
//! server can't pass an old release off as a new one.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use aws_lc_rs::digest;
use tokio::io::AsyncWriteExt;

use crate::release::{SUMS, SUMS_SIG};
use crate::{Error, Net, PART_SUFFIX};

/// The most an API answer, a checksum list, its signature or a changelog may be (4 MiB).
pub(crate) const MAX_TEXT: usize = 4 << 20;
/// The most a release file may be (1 GiB): a server that sends more is cut off.
pub(crate) const MAX_FILE: u64 = 1 << 30;

/// How far a download is: bytes so far, and of how many (0 while unknown).
#[derive(Default, Debug)]
pub struct Progress {
    pub got: AtomicU64,
    pub total: AtomicU64,
}

impl Progress {
    pub fn fraction(&self) -> Option<f32> {
        let total = self.total.load(Ordering::Relaxed);
        // As a share for a progress bar, where f32's precision is plenty.
        #[allow(clippy::cast_precision_loss)]
        (total > 0).then(|| self.got.load(Ordering::Relaxed) as f32 / total as f32)
    }
}

/// The body of `resp`, refused past `max` bytes.
pub(crate) async fn body(mut resp: reqwest::Response, max: usize) -> Result<Vec<u8>, Error> {
    let url = resp.url().to_string();
    let too_large = || Error::TooLarge(url.clone());
    if resp.content_length().is_some_and(|len| len > max as u64) {
        return Err(too_large());
    }
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        if out.len() + chunk.len() > max {
            return Err(too_large());
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// `url`'s body, at most [`MAX_TEXT`].
pub(crate) async fn get_text(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, Error> {
    let resp = client.get(url).send().await?.error_for_status()?;
    body(resp, MAX_TEXT).await
}

/// A release's checksum list (`hash  name` lines), fetched with its detached signature and
/// accepted only when `signed` (the publisher's key) says so.
pub(crate) async fn signed_list(
    client: &reqwest::Client,
    sums_url: &str,
    sig_url: &str,
    signed: &(dyn Fn(&[u8], &[u8]) -> bool + Sync),
) -> Result<String, Error> {
    let sums = get_text(client, sums_url).await?;
    let sig = get_text(client, sig_url).await?;
    if !signed(&sums, &sig) {
        return Err(Error::BadSignature);
    }
    Ok(String::from_utf8_lossy(&sums).into_owned())
}

/// The SHA-256 a `hash  name` list gives for `name` (`*name`, a binary mark, too).
pub fn sum_for(sums: &str, name: &str) -> Option<[u8; 32]> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.trim().split_once(char::is_whitespace)?;
        if file.trim().trim_start_matches('*') != name {
            return None;
        }
        unhex(hash)
    })
}

/// 64 hexadecimal digits as 32 bytes.
fn unhex(hex: &str) -> Option<[u8; 32]> {
    let hex = hex.as_bytes();
    if hex.len() != 64 {
        return None;
    }
    let digit = |c: u8| {
        char::from(c)
            .to_digit(16)
            .and_then(|d| u8::try_from(d).ok())
    };
    let mut out = [0; 32];
    for (byte, pair) in out.iter_mut().zip(hex.as_chunks::<2>().0) {
        *byte = digit(pair[0])? << 4 | digit(pair[1])?;
    }
    Some(out)
}

/// Whether `name` is a file's name alone (nothing that climbs out of the folder it goes into).
fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
}

/// Fetch release file `name` from `assets` (name, download address) into `dir`, after checking
/// the release's [`SUMS`] is signed by Mister Cleaner's release key ([`crate::signed_by_mcl`]),
/// and check the file against it. Returns the file. While [`crate::RELEASE_KEY`] is the
/// placeholder, every list fails ([`Error::BadSignature`]) and nothing is downloaded.
pub async fn fetch(
    net: &Net,
    assets: &[(String, String)],
    name: &str,
    dir: &Path,
    progress: &Progress,
) -> Result<PathBuf, Error> {
    fetch_with(net, assets, name, dir, progress, &crate::signed_by_mcl).await
}

/// [`fetch`], with the list's signature checked by `signed`.
pub(crate) async fn fetch_with(
    net: &Net,
    assets: &[(String, String)],
    name: &str,
    dir: &Path,
    progress: &Progress,
    signed: &(dyn Fn(&[u8], &[u8]) -> bool + Sync),
) -> Result<PathBuf, Error> {
    if !plain_name(name) {
        return Err(Error::BadRelease(format!("{name:?} isn't a file's name")));
    }
    let url = |file: &str| {
        assets
            .iter()
            .find(|(n, _)| n == file)
            .map(|(_, u)| u.clone())
            .ok_or_else(|| Error::Missing(file.to_owned()))
    };
    let sums = signed_list(&net.client, &url(SUMS)?, &url(SUMS_SIG)?, signed).await?;
    let expected =
        sum_for(&sums, name).ok_or_else(|| Error::Missing(format!("checksum for {name}")))?;
    let from = url(name)?;
    tokio::fs::create_dir_all(dir).await?;
    let file = dir.join(name);
    // Downloaded under a name of its own, renamed once it checks out.
    let part = dir.join(format!("{name}{PART_SUFFIX}"));
    download_checked(&net.client, &from, &part, expected, progress).await?;
    tokio::fs::rename(&part, &file).await?;
    Ok(file)
}

/// Removes its file when dropped, unless kept: a download that failed, was refused or was
/// cancelled (its future dropped) leaves nothing behind.
struct Part<'a> {
    path: &'a Path,
    keep: bool,
}

impl Drop for Part<'_> {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(self.path);
        }
    }
}

/// Download `url` into `part`, counting into `progress`, and keep it only when its SHA-256,
/// computed as it arrives, is `expected`; otherwise it is deleted ([`Error::BadChecksum`]).
async fn download_checked(
    client: &reqwest::Client,
    url: &str,
    part: &Path,
    expected: [u8; 32],
    progress: &Progress,
) -> Result<(), Error> {
    let mut guard = Part {
        path: part,
        keep: false,
    };
    let mut resp = client.get(url).send().await?.error_for_status()?;
    let total = resp.content_length();
    if total.is_some_and(|t| t > MAX_FILE) {
        return Err(Error::TooLarge(url.to_owned()));
    }
    progress.total.store(total.unwrap_or(0), Ordering::Relaxed);
    progress.got.store(0, Ordering::Relaxed);
    let mut hash = digest::Context::new(&digest::SHA256);
    let mut got = 0u64;
    {
        let mut out = tokio::fs::File::create(part).await?;
        while let Some(chunk) = resp.chunk().await? {
            got += chunk.len() as u64;
            if got > MAX_FILE {
                return Err(Error::TooLarge(url.to_owned()));
            }
            hash.update(&chunk);
            out.write_all(&chunk).await?;
            progress.got.store(got, Ordering::Relaxed);
        }
        out.flush().await?;
        out.sync_all().await?;
    }
    if hash.finish().as_ref() != expected {
        tracing::warn!("{url}: not the file the signed checksum list names; deleted");
        return Err(Error::BadChecksum);
    }
    guard.keep = true;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_files_checksum_is_read_from_the_list() {
        let a = "ab".repeat(32);
        let b = "CD".repeat(32);
        let sums = format!(
            "{a}  MisterCleaner-1.0.0-setup.exe\n{b} *MisterCleaner-1.0.0-x64.zip\r\nnot a line\n"
        );
        assert_eq!(
            sum_for(&sums, "MisterCleaner-1.0.0-setup.exe"),
            Some([0xab; 32])
        );
        assert_eq!(
            sum_for(&sums, "MisterCleaner-1.0.0-x64.zip"),
            Some([0xcd; 32])
        );
        assert_eq!(sum_for(&sums, "MisterCleaner-1.0.0-x86.zip"), None);
        // A name is matched whole, and a hash must be 64 hex digits.
        assert_eq!(sum_for(&sums, "MisterCleaner-1.0.0-setup"), None);
        assert_eq!(sum_for(&format!("{}  a", &a[..62]), "a"), None);
        assert_eq!(sum_for(&format!("{}zz  a", &a[..62]), "a"), None);
    }

    #[test]
    fn only_a_files_own_name_is_downloaded_into_the_folder() {
        for bad in [
            "", ".", "..", "../x.zip", "a/b.zip", "a\\b.zip", "C:x.zip", "a\nb",
        ] {
            assert!(!plain_name(bad), "{bad:?}");
        }
        assert!(plain_name("MisterCleaner-1.0.0-portable-x86.zip"));
    }

    #[test]
    fn progress_is_a_share_once_the_size_is_known() {
        let p = Progress::default();
        assert_eq!(p.fraction(), None);
        p.total.store(200, Ordering::Relaxed);
        p.got.store(50, Ordering::Relaxed);
        assert_eq!(p.fraction(), Some(0.25));
    }
}
