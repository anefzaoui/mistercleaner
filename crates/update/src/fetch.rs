//! A release file fetched and checked: the release's `SHA256SUMS.txt`, accepted only with a
//! valid signature by the release key, then the file, downloaded under a name of its own
//! (`<name>.download`) with its SHA-256 computed as it arrives, renamed to its name when it
//! matches the list and deleted when it doesn't.
//!
//! Ported from Mister Download Manager's `crates/tools/src/update.rs` (`fetch`) and `lib.rs`
//! (`signed_list`, `sum_for`) (ATTRIBUTION.md); MDM's download engine is replaced by one
//! streamed request. What a lost connection leaves of a file stays, and the next fetch asks for the
//! rest only ([`download_checked`]); the SHA-256 is always the whole file's, so what was there before
//! is checked like the rest.
//!
//! A release file's name holds its version, and its checksum is looked up by that name in the
//! signed list: a list of an older release, signed as it is, names no file of a newer one, so a
//! server can't pass an old release off as a new one.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use aws_lc_rs::digest;
use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, RANGE};
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};

use crate::release::{SUMS, SUMS_SIG};
use crate::{Error, Net, PART_SUFFIX, Route};

/// The most an API answer, a checksum list, its signature or a changelog may be (4 MiB).
pub(crate) const MAX_TEXT: usize = 4 << 20;
/// The most a release file may be (1 GiB): a server that sends more is cut off.
pub(crate) const MAX_FILE: u64 = 1 << 30;

/// How far a download is: bytes so far, and of how many (0 while unknown).
#[derive(Default, Debug)]
pub struct Progress {
    pub got: AtomicU64,
    pub total: AtomicU64,
    /// The file is here, and is being checked and made ready.
    pub arrived: AtomicBool,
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
pub(crate) async fn get_text(route: &Route, url: &str) -> Result<Vec<u8>, Error> {
    let resp = route.to(url).get(url).send().await?.error_for_status()?;
    body(resp, MAX_TEXT).await
}

/// A release's checksum list (`hash  name` lines), fetched with its detached signature and
/// accepted only when `signed` (the publisher's key) says so.
pub(crate) async fn signed_list(
    route: &Route,
    sums_url: &str,
    sig_url: &str,
    signed: &(dyn Fn(&[u8], &[u8]) -> bool + Sync),
) -> Result<String, Error> {
    let sums = get_text(route, sums_url).await?;
    let sig = get_text(route, sig_url).await?;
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

/// A release file that is what the signed list says, open so that no other program can write,
/// rename or remove it while this lives (on Windows): what was checked is what is used.
#[derive(Debug)]
pub struct Checked {
    path: PathBuf,
    file: File,
    sum: [u8; 32],
}

impl Checked {
    /// Open the file at `path` and take it only if its SHA-256 is `sum`.
    fn open(path: &Path, sum: [u8; 32]) -> Result<Checked, Error> {
        let mut how = std::fs::OpenOptions::new();
        how.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_SHARE_READ alone.
            how.share_mode(1);
        }
        let checked = Checked {
            file: how.open(path)?,
            path: path.to_owned(),
            sum,
        };
        checked.check()?;
        Ok(checked)
    }

    /// Whether it is still the file that was checked, read again from its start.
    pub fn check(&self) -> Result<(), Error> {
        let mut file = &self.file;
        file.seek(SeekFrom::Start(0))?;
        let mut hash = digest::Context::new(&digest::SHA256);
        let mut buf = vec![0; 256 * 1024];
        loop {
            match file.read(&mut buf)? {
                0 => break,
                n => hash.update(&buf[..n]),
            }
        }
        if hash.finish().as_ref() == self.sum {
            Ok(())
        } else {
            Err(Error::BadChecksum)
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn file(&self) -> &File {
        &self.file
    }
}

/// Fetch release file `name` from `assets` (name, download address) into `dir`, after checking
/// the release's [`SUMS`] is signed by Mister Cleaner's release key ([`crate::signed_by_mcl`]),
/// and check the file against it. A program without a release key asks no server for anything
/// ([`Error::NoKey`]).
pub async fn fetch(
    net: &Net,
    assets: &[(String, String)],
    name: &str,
    dir: &Path,
    progress: &Progress,
) -> Result<Checked, Error> {
    if !crate::has_release_key() {
        return Err(Error::NoKey);
    }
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
) -> Result<Checked, Error> {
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
    // Here already, from a try that ended later.
    if let Ok(checked) = Checked::open(&file, expected) {
        return Ok(checked);
    }
    // Downloaded under a name of its own, renamed once it checks out.
    let part = part_of(dir, name);
    download_checked(&net.client, &from, &part, expected, progress).await?;
    progress.arrived.store(true, Ordering::Relaxed);
    tokio::fs::rename(&part, &file).await?;
    // Another program could have changed it since it was written.
    Checked::open(&file, expected).inspect_err(|e| {
        if matches!(e, Error::BadChecksum) {
            let _ = std::fs::remove_file(&file);
        }
    })
}

fn part_of(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}{PART_SUFFIX}"))
}

/// Remove what a fetch of `name` left in `dir`: the person cancelled it.
pub fn discard(dir: &Path, name: &str) {
    if !plain_name(name) {
        return;
    }
    for file in [part_of(dir, name), dir.join(name)] {
        if let Err(e) = std::fs::remove_file(&file)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("{}: not removed ({e})", file.display());
        }
    }
}

/// Remove the release files in `dir` that no copy of version `current` needs any more: its own
/// version's and older ones, whole or in part. Anything else there stays.
pub fn tidy(dir: &Path, current: &str) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let whole = name.strip_suffix(PART_SUFFIX).unwrap_or(name);
        let over = crate::release::version_in(whole)
            .is_some_and(|version| !mcl_version::newer(version, current));
        if over && entry.file_type().is_ok_and(|t| t.is_file()) {
            discard(dir, whole);
        }
    }
}

/// Download `url` into `part`, counting into `progress`; there when this returns, its SHA-256 is
/// `expected`. What an earlier try left in `part` is gone on from, when the server can. A lost
/// connection (or this future dropped) leaves what has arrived for the next try. A file that isn't
/// the right one is deleted, and so is one the disk has no room for.
async fn download_checked(
    route: &Route,
    url: &str,
    part: &Path,
    expected: [u8; 32],
    progress: &Progress,
) -> Result<(), Error> {
    let had = tokio::fs::metadata(part).await.map_or(0, |m| m.len());
    let mut done = download(route, url, part, expected, progress).await;
    if had > 0 && matches!(done, Err(Error::BadChecksum)) {
        // What was there may have been the damaged part: once more, from the start.
        tracing::info!("{url}: started over, as the file that was gone on with is damaged");
        remove(part).await;
        done = download(route, url, part, expected, progress).await;
    }
    let spoilt = match &done {
        Err(Error::BadChecksum) => {
            tracing::warn!("{url}: not the file the signed checksum list names; deleted");
            true
        }
        Err(Error::TooLarge(_)) => true,
        Err(e) => e.disk_full(),
        Ok(()) => false,
    };
    if spoilt {
        remove(part).await;
    }
    done
}

async fn remove(part: &Path) {
    let _ = tokio::fs::remove_file(part).await;
}

/// One try of [`download_checked`].
async fn download(
    route: &Route,
    url: &str,
    part: &Path,
    expected: [u8; 32],
    progress: &Progress,
) -> Result<(), Error> {
    let mut out = tokio::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(part)
        .await?;
    // What is there counts for the checksum like the rest.
    let mut hash = digest::Context::new(&digest::SHA256);
    let mut got = 0u64;
    let mut buf = vec![0; 256 * 1024];
    loop {
        let n = out.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        got += n as u64;
    }
    let right = |hash: digest::Context| hash.finish().as_ref() == expected;
    if got > 0 && right(hash.clone()) {
        return Ok(());
    }

    let mut ask = route.to(url).get(url);
    if got > 0 {
        ask = ask.header(RANGE, format!("bytes={got}-"));
    }
    let mut resp = ask.send().await?;
    // The server has no more than what is there: that isn't the file, or not all of it is good.
    if got > 0 && resp.status() == StatusCode::RANGE_NOT_SATISFIABLE {
        return Err(Error::BadChecksum);
    }
    resp = resp.error_for_status()?;
    let goes_on = resp.status() == StatusCode::PARTIAL_CONTENT && got > 0;
    if goes_on && !starts_at(&resp, got) {
        tracing::warn!("{url}: the server sent another part than the one asked for");
        return Err(Error::BadChecksum);
    }
    if !goes_on {
        // The whole file, whatever was asked for.
        out.set_len(0).await?;
        out.seek(SeekFrom::Start(0)).await?;
        hash = digest::Context::new(&digest::SHA256);
        got = 0;
    }
    let total = resp.content_length().map(|rest| rest.saturating_add(got));
    if total.is_some_and(|t| t > MAX_FILE) {
        return Err(Error::TooLarge(url.to_owned()));
    }
    progress.total.store(total.unwrap_or(0), Ordering::Relaxed);
    progress.got.store(got, Ordering::Relaxed);
    loop {
        let chunk = match resp.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(e) => {
                // What has arrived stays: the next try goes on from there.
                out.flush().await?;
                return Err(e.into());
            }
        };
        if got + chunk.len() as u64 > MAX_FILE {
            return Err(Error::TooLarge(url.to_owned()));
        }
        crate::exchange::disk::before("download", part)?;
        out.write_all(&chunk).await?;
        hash.update(&chunk);
        got += chunk.len() as u64;
        progress.got.store(got, Ordering::Relaxed);
    }
    out.flush().await?;
    out.sync_all().await?;
    if right(hash) {
        Ok(())
    } else {
        Err(Error::BadChecksum)
    }
}

/// Whether a partial answer starts at byte `at` (`Content-Range: bytes 100-199/200`).
fn starts_at(resp: &reqwest::Response, at: u64) -> bool {
    resp.headers()
        .get(CONTENT_RANGE)
        .and_then(|v| v.to_str().ok()?.strip_prefix("bytes "))
        .and_then(|v| v.split_once('-')?.0.trim().parse::<u64>().ok())
        == Some(at)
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
