//! The update check: the latest release on GitHub against the running version.
//!
//! GitHub's API first (`releases/latest`: only the latest release that is neither a draft nor a
//! pre-release); when it refuses for its rate limit, github.com's pages: the tag
//! `releases/latest` redirects to, the notes from CHANGELOG.md at that tag, and the files this
//! copy needs, asked for without downloading them. A 404 (no release published yet) is "you
//! have the latest version". What is downloaded afterwards is checked the same way, wherever its
//! address came from ([`crate::fetch`]).
//!
//! The app runs [`check`] in a task of its own and turns a panic there into a failed check, so
//! its window never waits for good (Mister Download Manager's #1123).
//!
//! Ported from Mister Download Manager's `crates/app/src/help.rs` (`latest`, `fetch`,
//! `from_pages`, `changelog_section`, `version_of`, `parse_release`) (ATTRIBUTION.md).

use crate::github::{self, Api};
use crate::release::{Install, SUMS, SUMS_SIG};
use crate::{Error, Net, REPO};
use mcl_version::{newer, tag_version};

/// GitHub's API: the repository's latest release.
pub const LATEST: &str = "https://api.github.com/repos/anefzaoui/mistercleaner/releases/latest";

/// Another address for [`LATEST`] (a test copy's own fake release).
pub const FEED_VAR: &str = "MCL_UPDATE_FEED";
/// Another address for GitHub's pages ([`github::WEB`]), for tests of the way around the API's
/// rate limit.
pub const WEB_VAR: &str = "MCL_UPDATE_WEB";
/// Another address for GitHub's files at a tag ([`github::RAW`]), for the same tests.
pub const RAW_VAR: &str = "MCL_UPDATE_RAW";

/// Where the check reads: GitHub's API (`feed`), else, when it refuses for its rate limit,
/// github.com's release pages (`web`) and the repository's files at the release's tag (`raw`).
/// Whatever they point at, a file is installed only when the release key signed its checksum.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sources {
    pub feed: String,
    pub web: String,
    pub raw: String,
}

impl Sources {
    /// GitHub's own.
    pub fn github() -> Sources {
        Sources {
            feed: LATEST.to_owned(),
            web: github::WEB.to_owned(),
            raw: github::RAW.to_owned(),
        }
    }

    /// GitHub's, each replaced by its variable when it is set ([`FEED_VAR`], [`WEB_VAR`],
    /// [`RAW_VAR`]), as Mister Download Manager's `MDM_UPDATE_*` are: for test copies against
    /// a local fake release.
    pub fn from_env() -> Sources {
        Sources::from_vars(|name| std::env::var(name).ok())
    }

    /// [`Sources::from_env`] with `var` reading the variables.
    pub fn from_vars(var: impl Fn(&str) -> Option<String>) -> Sources {
        let github = Sources::github();
        let pick = |name: &str, default: String| {
            var(name)
                .filter(|v| !v.trim().is_empty())
                .unwrap_or(default)
        };
        Sources {
            feed: pick(FEED_VAR, github.feed),
            web: pick(WEB_VAR, github.web),
            raw: pick(RAW_VAR, github.raw),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    /// `YYYY-MM-DD`, or empty when unknown.
    pub date: String,
    pub notes: String,
    /// The release's page (its files are there too).
    pub page: String,
    /// Its files: (name, download address).
    pub assets: Vec<(String, String)>,
}

impl Release {
    /// The file that updates a copy installed as `install` on this processor, when the release
    /// has it and its signed checksum list ([`SUMS`] and [`SUMS_SIG`]): the window's "Update
    /// now". None: the release's page is offered instead ("Download").
    pub fn update_file(&self, install: Install) -> Option<&str> {
        let has = |name: &str| self.assets.iter().any(|(n, _)| n == name);
        if !has(SUMS) || !has(SUMS_SIG) {
            return None;
        }
        install
            .assets(&self.version)
            .into_iter()
            .find_map(|name| Some(self.assets.iter().find(|(n, _)| *n == name)?.0.as_str()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Latest,
    Newer(Release),
}

/// The latest release against the running `current` version (`mcl_version::VERSION`), with
/// the files a copy installed as `install` updates from: from GitHub's API at `sources.feed`,
/// else, when it refuses for its rate limit, from its pages. When the pages fail too, the check
/// fails as [`Error::RateLimited`].
pub async fn check(
    net: &Net,
    sources: &Sources,
    current: &str,
    install: Install,
) -> Result<Found, Error> {
    let body = match github::api_get(net.client.to(&sources.feed), &sources.feed).await {
        Ok(Api::Answer(body)) => body,
        Ok(Api::RateLimited(refusal)) => {
            return match from_pages(net, sources, current, install).await {
                Ok(found) => Ok(found),
                Err(e) => {
                    tracing::warn!("the update check on GitHub's pages failed too: {e}");
                    Err(Error::RateLimited(refusal))
                }
            };
        }
        // No release published yet: nothing newer than this.
        Err(Error::Http(e)) if e.status() == Some(reqwest::StatusCode::NOT_FOUND) => {
            return Ok(Found::Latest);
        }
        Err(e) => return Err(e),
    };
    parse_release(&String::from_utf8_lossy(&body), current)
}

/// The latest release from GitHub's pages, without its API: its tag from where
/// `releases/latest` redirects, its date and notes from its section of CHANGELOG.md at that tag
/// (none when it can't be read), and of its files the signed checksum list and the ones this
/// copy updates from (`install`), those the release has (asked without downloading them).
async fn from_pages(
    net: &Net,
    sources: &Sources,
    current: &str,
    install: Install,
) -> Result<Found, Error> {
    let tag = github::latest_tag(net.hops.to(&sources.web), &sources.web, REPO).await?;
    tracing::info!("the latest release is {tag}, from GitHub's pages");
    let version = version_of(&tag)?;
    if !offered(version, current) {
        return Ok(Found::Latest);
    }
    let log = github::file_at(&sources.raw, REPO, &tag, "CHANGELOG.md");
    let (date, notes) = match crate::fetch::get_text(&net.hops, &log).await {
        Ok(text) => changelog_section(&String::from_utf8_lossy(&text), version).unwrap_or_default(),
        Err(e) => {
            tracing::warn!("{log}: {e}");
            Default::default()
        }
    };
    let mut names = vec![SUMS.to_owned(), SUMS_SIG.to_owned()];
    names.extend(install.assets(version));
    let mut assets = Vec::new();
    for name in names {
        let url = github::download_url(&sources.web, REPO, &tag, &name);
        let there = net.hops.to(&url).head(&url).send().await.is_ok_and(|r| {
            let s = r.status();
            s.is_success() || s.is_redirection()
        });
        if there {
            assets.push((name, url));
        }
    }
    Ok(Found::Newer(Release {
        version: version.to_owned(),
        date,
        notes,
        page: github::release_page(&sources.web, REPO, &tag),
        assets,
    }))
}

/// `version`'s date and notes in CHANGELOG.md: its section (`## [X.Y.Z] - YYYY-MM-DD` up to the
/// next `## `), as a release's notes are made from it.
fn changelog_section(text: &str, version: &str) -> Option<(String, String)> {
    let head = format!("## [{version}]");
    let mut lines = text.lines();
    let title = lines.by_ref().find(|l| l.starts_with(&head))?;
    let date = title[head.len()..]
        .trim_start_matches([' ', '-', '–'])
        .chars()
        .take(10)
        .collect();
    let notes: Vec<&str> = lines.take_while(|l| !l.starts_with("## ")).collect();
    Some((date, notes.join("\n").trim().to_owned()))
}

/// The version a release's tag names (`v0.5.2` → `0.5.2`), or why there is none: a number this
/// can't read (`next`, `1.x`) would compare as 0 and pass for older, so no answer is better
/// than a wrong one.
fn version_of(tag: &str) -> Result<&str, Error> {
    tag_version(tag).ok_or_else(|| Error::BadRelease(format!("the release {tag:?} has no version")))
}

/// Whether a copy of version `current` is told of the release `version`: a newer one, and never a
/// test version, which is no release (RELEASING.md).
pub(crate) fn offered(version: &str, current: &str) -> bool {
    newer(version, current) && !mcl_version::is_pre(version)
}

/// GitHub's latest-release JSON against the running `current` version.
fn parse_release(json: &str, current: &str) -> Result<Found, Error> {
    let v: serde_json::Value =
        serde_json::from_str(json).map_err(|e| Error::BadRelease(e.to_string()))?;
    let version = version_of(v["tag_name"].as_str().unwrap_or(""))?;
    if !offered(version, current) {
        return Ok(Found::Latest);
    }
    let s = |k: &str| v[k].as_str().unwrap_or("").to_owned();
    Ok(Found::Newer(Release {
        version: version.to_owned(),
        date: s("published_at").chars().take(10).collect(),
        notes: s("body"),
        page: s("html_url"),
        assets: v["assets"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| {
                        Some((
                            x["name"].as_str()?.to_owned(),
                            x["browser_download_url"].as_str()?.to_owned(),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_variables_replace_githubs_addresses() {
        assert_eq!(Sources::from_vars(|_| None), Sources::github());
        assert_eq!(
            Sources::github().feed,
            "https://api.github.com/repos/anefzaoui/mistercleaner/releases/latest"
        );
        let set = Sources::from_vars(|name| match name {
            "MCL_UPDATE_FEED" => Some("http://127.0.0.1:9/latest.json".into()),
            "MCL_UPDATE_WEB" => Some(" ".into()),
            _ => None,
        });
        assert_eq!(set.feed, "http://127.0.0.1:9/latest.json");
        // Set but empty: GitHub's.
        assert_eq!(set.web, github::WEB);
        assert_eq!(set.raw, github::RAW);
    }

    #[test]
    fn a_release_is_read_from_githubs_answer() {
        let json = r#"{"tag_name":"v0.2.0","published_at":"2027-01-02T03:04:05Z","body":"Notes",
            "html_url":"https://github.com/anefzaoui/mistercleaner/releases/tag/v0.2.0",
            "assets":[{"name":"a.zip","browser_download_url":"https://example.invalid/a.zip"},
            {"name":"no address"}]}"#;
        assert_eq!(
            parse_release(json, "0.1.0").unwrap(),
            Found::Newer(Release {
                version: "0.2.0".into(),
                date: "2027-01-02".into(),
                notes: "Notes".into(),
                page: "https://github.com/anefzaoui/mistercleaner/releases/tag/v0.2.0".into(),
                assets: vec![("a.zip".into(), "https://example.invalid/a.zip".into())],
            })
        );
        // The same version, or an older one: the latest.
        assert_eq!(parse_release(json, "0.2.0").unwrap(), Found::Latest);
        assert_eq!(parse_release(json, "0.3.0-pre.1").unwrap(), Found::Latest);
        // A pre-release of it is older.
        assert!(matches!(
            parse_release(json, "0.2.0-pre.4"),
            Ok(Found::Newer(_))
        ));
        // A test version is never offered, whatever the server calls it.
        let test = json.replace("v0.2.0", "v0.3.0-pre.1");
        assert_eq!(parse_release(&test, "0.1.0").unwrap(), Found::Latest);
        // No version, or not JSON: no answer rather than a wrong one.
        for bad in [r#"{"tag_name":"next"}"#, "{}", "<html>"] {
            assert!(
                matches!(parse_release(bad, "0.1.0"), Err(Error::BadRelease(_))),
                "{bad}"
            );
        }
    }

    #[test]
    fn a_versions_notes_are_its_changelog_section() {
        let log = "# Changelog\n\n## [Unreleased]\n\n## [0.2.0] - 2027-01-02\n\n### Added\n\n- A.\n\n## [0.1.0] - 2026-12-30\n\n- B.\n";
        assert_eq!(
            changelog_section(log, "0.2.0"),
            Some(("2027-01-02".into(), "### Added\n\n- A.".into()))
        );
        assert_eq!(
            changelog_section(log, "0.1.0"),
            Some(("2026-12-30".into(), "- B.".into()))
        );
        assert_eq!(changelog_section(log, "0.3.0"), None);
    }

    #[test]
    fn update_now_needs_the_file_for_this_copy_and_the_signed_list() {
        let v = "1.0.0";
        let file = |n: &str| (n.to_owned(), format!("https://example.invalid/{n}"));
        let mine = Install::PlainZip.assets(v);
        let Some(mine) = mine.first() else {
            // A processor nothing is built for never updates itself.
            return;
        };
        let mut release = Release {
            version: v.into(),
            date: String::new(),
            notes: String::new(),
            page: String::new(),
            assets: vec![file(mine), file(SUMS)],
        };
        assert_eq!(release.update_file(Install::PlainZip), None, "no signature");
        release.assets.push(file(SUMS_SIG));
        assert_eq!(release.update_file(Install::PlainZip), Some(mine.as_str()));
        assert_eq!(release.update_file(Install::Installer), None);
        assert_eq!(release.update_file(Install::Source), None);
    }
}
