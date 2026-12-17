//! Releases on GitHub, from its API, or from github.com's own pages when the API refuses for its
//! rate limit (Mister Download Manager's #1337).
//!
//! GitHub's API answers 60 requests an hour for each internet address without an account. On a
//! network many people share (a mobile carrier's or an internet provider's shared address, a
//! campus, an office), others use them up, and the API refuses: "403 rate limit exceeded".
//! github.com's own pages aren't limited that way: `<repo>/releases/latest` redirects to the
//! latest release's page (`<repo>/releases/tag/<tag>`), and each of its files is at
//! `<repo>/releases/download/<tag>/<name>`. The API is asked first (it lists the files); the
//! pages only when it refuses for its limit. Only where a file's name and address come from
//! changes: what is downloaded is checked as it is from the API's (the signed checksum list,
//! then the file's checksum).
//!
//! Ported from Mister Download Manager's `crates/tools/src/github.rs` (ATTRIBUTION.md), without
//! its helpers' `latest_release` (Mister Cleaner's check is [`crate::check`]).

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

use crate::Error;

/// GitHub's own pages.
pub const WEB: &str = "https://github.com";
/// GitHub's server of a repository's files as they are at a tag or a branch.
pub const RAW: &str = "https://raw.githubusercontent.com";

/// What a path segment keeps as it is (RFC 3986's unreserved characters).
const SEGMENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

/// How many redirects [`latest_tag`] follows before the release's page (a repository renamed
/// redirects to its new name first).
const HOPS: usize = 5;

/// Whether an answer of GitHub's API (its `status`, its `x-ratelimit-remaining` header, its body)
/// is its refusal for the rate limit: 403 or 429 with none of the hour's requests left, or saying
/// so in its body (also the secondary limit's "You have exceeded a secondary rate limit").
pub fn rate_limited(status: u16, remaining: Option<&str>, body: &str) -> bool {
    matches!(status, 403 | 429)
        && (remaining.is_some_and(|r| r.trim() == "0")
            || body.to_ascii_lowercase().contains("rate limit"))
}

/// The tag of the release page `location` (`…/releases/tag/<tag>`, an address or a path, as a
/// redirect's `Location` or the address a request ended at), decoded. None for any other page (a
/// repository without releases redirects to its `releases` page) and for a tag that couldn't be
/// a folder's name.
pub fn tag_from(location: &str) -> Option<String> {
    let path = location.split(['?', '#']).next()?;
    let (_, tag) = path.rsplit_once("/releases/tag/")?;
    let tag = percent_encoding::percent_decode_str(tag)
        .decode_utf8()
        .ok()?;
    let fine = !tag.is_empty()
        && tag != "."
        && tag != ".."
        && !tag.contains(['/', '\\', ':'])
        && !tag.chars().any(char::is_control);
    fine.then(|| tag.into_owned())
}

/// `<web>/<repo>/releases/latest` (`repo`: `owner/name`), which redirects to the latest
/// release's page.
pub fn latest_page(web: &str, repo: &str) -> String {
    format!("{}/{repo}/releases/latest", web.trim_end_matches('/'))
}

/// `<web>/<repo>/releases/tag/<tag>`: the release's page.
pub fn release_page(web: &str, repo: &str, tag: &str) -> String {
    format!(
        "{}/{repo}/releases/tag/{}",
        web.trim_end_matches('/'),
        utf8_percent_encode(tag, SEGMENT)
    )
}

/// `<web>/<repo>/releases/download/<tag>/<name>`: release file `name`'s address (GitHub sends it
/// on to where the file is kept).
pub fn download_url(web: &str, repo: &str, tag: &str, name: &str) -> String {
    format!(
        "{}/{repo}/releases/download/{}/{}",
        web.trim_end_matches('/'),
        utf8_percent_encode(tag, SEGMENT),
        utf8_percent_encode(name, SEGMENT)
    )
}

/// `<raw>/<repo>/<tag>/<path>`: a file of the repository as it is at `tag` (`raw`:
/// [`RAW`], GitHub's server of them).
pub fn file_at(raw: &str, repo: &str, tag: &str, path: &str) -> String {
    format!(
        "{}/{repo}/{}/{path}",
        raw.trim_end_matches('/'),
        utf8_percent_encode(tag, SEGMENT)
    )
}

/// The latest release's tag of `repo` on GitHub's pages at `web`: where `releases/latest`
/// redirects. `client` follows no redirect ([`crate::Net`]'s `hops`): each hop is read here, up
/// to [`HOPS`], on `web`'s server only, so the release's page itself is never downloaded. A
/// client that follows them works too (the tag is then read from where it ended).
pub async fn latest_tag(client: &reqwest::Client, web: &str, repo: &str) -> Result<String, Error> {
    let start = latest_page(web, repo);
    let mut at = reqwest::Url::parse(&start).map_err(|e| Error::BadRelease(e.to_string()))?;
    for _ in 0..HOPS {
        let resp = client.get(at.clone()).send().await?;
        if resp.status().is_redirection() {
            let next = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|l| l.to_str().ok())
                .and_then(|l| at.join(l).ok())
                .ok_or_else(|| Error::BadRelease(format!("{at} redirects nowhere")))?;
            if next.host_str() != at.host_str() {
                return Err(Error::BadRelease(format!("{start} leads to {next}")));
            }
            if let Some(tag) = tag_from(next.as_str()) {
                return Ok(tag);
            }
            at = next;
            continue;
        }
        let resp = resp.error_for_status()?;
        return tag_from(resp.url().as_str())
            .ok_or_else(|| Error::BadRelease(format!("{start} names no release")));
    }
    Err(Error::BadRelease(format!("{start}: too many redirects")))
}

/// What GitHub's API answered: its body, or its refusal for the rate limit (the request's error,
/// as it would have been returned without a way around it).
pub enum Api {
    Answer(Vec<u8>),
    RateLimited(reqwest::Error),
}

/// `url` (an address of GitHub's API) asked with `client`. Any other refusal is an error.
pub async fn api_get(client: &reqwest::Client, url: &str) -> Result<Api, Error> {
    let resp = client
        .get(url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await?;
    let Err(refusal) = resp.error_for_status_ref() else {
        return Ok(Api::Answer(
            crate::fetch::body(resp, crate::fetch::MAX_TEXT).await?,
        ));
    };
    let status = resp.status().as_u16();
    let remaining = resp
        .headers()
        .get("x-ratelimit-remaining")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let body = crate::fetch::body(resp, crate::fetch::MAX_TEXT)
        .await
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    if rate_limited(status, remaining.as_deref(), &body) {
        tracing::warn!("{url}: GitHub's API refused the request ({status}) for its rate limit");
        return Ok(Api::RateLimited(refusal));
    }
    Err(Error::Http(refusal))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rate_limit_is_told_from_other_refusals() {
        // GitHub's primary limit: no request left this hour.
        assert!(rate_limited(403, Some("0"), ""));
        assert!(rate_limited(429, Some(" 0 "), ""));
        // Its words, with or without the header (the secondary limit).
        assert!(rate_limited(
            403,
            None,
            r#"{"message":"API rate limit exceeded for 203.0.113.7."}"#
        ));
        assert!(rate_limited(
            403,
            Some("12"),
            "You have exceeded a secondary rate limit"
        ));
        // Any other refusal isn't: a blocked repository, a server error, a missing release.
        assert!(!rate_limited(
            403,
            Some("59"),
            r#"{"message":"Repository access blocked"}"#
        ));
        assert!(!rate_limited(403, None, ""));
        assert!(!rate_limited(404, Some("0"), "rate limit"));
        assert!(!rate_limited(500, Some("0"), "rate limit"));
    }

    #[test]
    fn the_tag_is_read_from_the_release_page_address() {
        assert_eq!(
            tag_from("https://github.com/anefzaoui/mistercleaner/releases/tag/v0.1.0"),
            Some("v0.1.0".into())
        );
        // A path, a query or an anchor, an encoded character.
        assert_eq!(
            tag_from("/x/y/releases/tag/v1.0.0-rc.1?a=b#c"),
            Some("v1.0.0-rc.1".into())
        );
        assert_eq!(tag_from("/x/y/releases/tag/v1%2B2"), Some("v1+2".into()));
        // No release yet (GitHub redirects to the list), or anything else.
        for none in [
            "https://github.com/x/y/releases",
            "https://github.com/x/y/releases/latest",
            "https://github.com/x/y/releases/tag/",
            "https://github.com/x/y/releases/tag/a/b",
            "https://github.com/x/y/releases/tag/..",
            "https://github.com/x/y/releases/tag/%2E%2E",
            "https://github.com/x/y/releases/tag/a%2Fb",
            "https://github.com/x/y/releases/tag/a%5Cb",
            "https://github.com/x/y/releases/tag/c%3A",
            "https://github.com/x/y/releases/tag/a%0Ab",
            "https://github.com/login",
            "",
        ] {
            assert_eq!(tag_from(none), None, "{none}");
        }
    }

    #[test]
    fn release_addresses_are_built_from_the_tag_and_the_name() {
        assert_eq!(
            latest_page(WEB, crate::REPO),
            "https://github.com/anefzaoui/mistercleaner/releases/latest"
        );
        assert_eq!(
            release_page("http://127.0.0.1:9/gh/", "x/y", "v0.6.0"),
            "http://127.0.0.1:9/gh/x/y/releases/tag/v0.6.0"
        );
        assert_eq!(
            download_url(
                WEB,
                crate::REPO,
                "v0.1.0",
                "MisterCleaner-0.1.0-setup-x86.exe"
            ),
            "https://github.com/anefzaoui/mistercleaner/releases/download/v0.1.0/MisterCleaner-0.1.0-setup-x86.exe"
        );
        // Whatever a name holds stays in its segment.
        assert_eq!(
            download_url(WEB, "x/y", "v1 2", "a/b?.zip"),
            "https://github.com/x/y/releases/download/v1%202/a%2Fb%3F.zip"
        );
        assert_eq!(
            file_at(RAW, "x/y", "v0.6.0", "CHANGELOG.md"),
            "https://raw.githubusercontent.com/x/y/v0.6.0/CHANGELOG.md"
        );
        // Built and read back, a tag is the same.
        for tag in ["v0.5.2", "2026.10.26.1", "v1+2", "release 1"] {
            assert_eq!(
                tag_from(&release_page(WEB, "x/y", tag)).as_deref(),
                Some(tag)
            );
        }
    }
}
