//! Mister Cleaner's signed updates, ported from Mister Download Manager (#17, part of #5):
//!
//! - [`check`]: the latest release on GitHub (`anefzaoui/mistercleaner`), from its API, or from
//!   github.com's pages when the API refuses for its rate limit ([`github`]);
//! - [`release`]: the names a release's files have, and which one updates this copy;
//! - [`fetch`]: the release's `SHA256SUMS.txt`, accepted only with a valid signature by the
//!   release key built into the program ([`RELEASE_KEY`], checked by [`openpgp`]), then one file
//!   downloaded into `<name>.download` with its SHA-256 computed as it arrives, renamed to its
//!   name when it matches the list and deleted when it doesn't;
//! - [`exchange`]: the files of a zip copy exchanged for the new ones, and back;
//! - [`job`]: the way from "Update now" to an update that is ready, on a thread of its own;
//! - [`notes`] and [`say`]: what is new, and what went wrong, in words for the window;
//! - [`when`]: when to look for a new version without being asked.
//!
//! Nothing here contacts a server on its own: the app calls [`check`] when the user asks, or when
//! [`when::due`] says so and the user's setting allows it, and starts a [`job`] only when the user
//! presses "Update now". The window, the helper and the restart are the app's
//! (`crates/app/src/selfupdate.rs`).
//!
//! A cleaner must never clean its own update: the app downloads into [`UPDATES_FOLDER`] of its
//! data folder, and the cleaners leave that folder (and any `*`[`PART_SUFFIX`] file in it) alone.

pub mod check;
pub mod exchange;
pub mod fetch;
pub mod github;
pub mod job;
pub mod notes;
pub mod openpgp;
pub mod release;
pub mod say;
mod unpack;
pub mod when;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use reqwest::redirect::Policy;

pub use check::{Found, Release, Sources, check};
pub use fetch::{Checked, Progress, fetch, sum_for};
pub use release::{Arch, Install};

/// The repository on GitHub (`owner/name`): its releases, its pages, its files.
pub const REPO: &str = "anefzaoui/mistercleaner";

/// The folder of the data folder updates are downloaded into (`<data>\updates`). The cleaners
/// never touch it.
pub const UPDATES_FOLDER: &str = "updates";

/// What a file being downloaded is called until it checks out (`<name>.download`).
pub const PART_SUFFIX: &str = ".download";

/// Mister Cleaner's own name, sent with every request it makes for its updates.
pub const USER_AGENT: &str = concat!("MisterCleaner/", env!("CARGO_PKG_VERSION"));

/// How long a connection, and then each read, may take before the request fails.
const TIMEOUT: Duration = Duration::from_secs(20);

/// Mister Cleaner's release signing key: OpenPGP v4, Ed25519 (GnuPG's default `ed25519` primary
/// key, with the "sign" capability), ASCII-armored. The release workflow signs each release's
/// `SHA256SUMS.txt` with its private half, and Mister Cleaner updates itself only from a list it
/// signed.
///
/// **PLACEHOLDER: the maintainer's release key goes here.** Only the maintainer creates it (never
/// a contributor or an agent, and never in this repository's history as a private key); its
/// public half replaces this empty text, with its fingerprint in this comment. Until then no
/// signature verifies against it, nothing is downloaded ([`Error::NoKey`]), and every update offers
/// the release's page instead of installing itself ([`has_release_key`]).
pub const RELEASE_KEY: &str = "";

/// Whether [`RELEASE_KEY`] holds a key yet; without one, no update can be checked, so none is
/// offered for installing (the release's page is).
pub fn has_release_key() -> bool {
    !RELEASE_KEY.trim().is_empty()
}

/// Whether `data` carries a valid detached signature `sig` (binary or armored OpenPGP) by the
/// armored public `key` or one of its subkeys.
pub fn signed_by(key: &str, data: &[u8], sig: &[u8]) -> bool {
    openpgp::verify(key.as_bytes(), data, sig)
}

/// Whether `sums` (a release's `SHA256SUMS.txt`) carries a valid signature `sig` by Mister
/// Cleaner's release key.
pub fn signed_by_mcl(sums: &[u8], sig: &[u8]) -> bool {
    signed_by(RELEASE_KEY, sums, sig)
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("network: {0}")]
    Http(#[from] reqwest::Error),
    #[error("disk: {0}")]
    Io(#[from] std::io::Error),
    /// GitHub's API refused for its rate limit, and its pages didn't give the release either:
    /// the API's refusal.
    #[error("GitHub refused too many requests from this network for now: {0}")]
    RateLimited(reqwest::Error),
    #[error("this program has no release key to check an update with")]
    NoKey,
    /// The path of a file beside the program that isn't Mister Cleaner's.
    #[error("{0} is somebody's own file, and the release has one of that name")]
    NameTaken(String),
    /// The release offered, and the running version.
    #[error("version {0} is not a release newer than {1}")]
    NotNewer(String, String),
    #[error("the release's checksum list is not signed by Mister Cleaner's release key")]
    BadSignature,
    #[error("the downloaded file doesn't match its signed checksum")]
    BadChecksum,
    #[error("the release has no {0}")]
    Missing(String),
    #[error("unexpected release data: {0}")]
    BadRelease(String),
    /// A server sent more than such a file can be (`fetch::MAX_TEXT`, `fetch::MAX_FILE`).
    #[error("{0} is larger than it can be")]
    TooLarge(String),
}

impl Error {
    /// Whether a disk had no room (or an account's share of it).
    pub fn disk_full(&self) -> bool {
        use std::io::ErrorKind::{QuotaExceeded, StorageFull};
        matches!(self, Error::Io(e) if matches!(e.kind(), StorageFull | QuotaExceeded))
    }
}

/// The connections updates are checked and downloaded with: through the system's proxy, except to
/// this computer itself ([`Route`]), over https alone, with [`USER_AGENT`], 20 s to connect and 20 s
/// for each read.
pub struct Net {
    /// Follows redirects (GitHub sends a release file on to where it is kept).
    pub(crate) client: Route,
    /// Follows none: GitHub's pages are read hop by hop ([`github::latest_tag`]).
    pub(crate) hops: Route,
}

/// The two ways out: a request to this computer goes direct and never leaves it, any other goes
/// through the system's proxy, if there is one. (A proxy asked for a loopback address would look
/// for it on its own computer.)
pub(crate) struct Route {
    direct: reqwest::Client,
    proxied: reqwest::Client,
}

impl Route {
    /// The client that asks `url`.
    pub(crate) fn to(&self, url: &str) -> &reqwest::Client {
        if reqwest::Url::parse(url).is_ok_and(|url| on_this_computer(&url)) {
            &self.direct
        } else {
            &self.proxied
        }
    }
}

/// Whether `url`'s host is this computer: an address of the loopback network (127.0.0.0/8, ::1)
/// or the name `localhost` (with or without the dot that ends a full name), which the direct client
/// takes for those without a lookup. Any other name is not, `app.localhost` neither, wherever it
/// leads: only a lookup would tell, and that already leaves.
fn on_this_computer(url: &reqwest::Url) -> bool {
    url.host_str().is_some_and(|host| {
        let address = host.trim_start_matches('[').trim_end_matches(']');
        host.strip_suffix('.').unwrap_or(host) == "localhost"
            || address
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip.to_canonical().is_loopback())
    })
}

/// Follows redirects as reqwest does, but none between this computer and the network: a redirect
/// is asked by the same client, so it would go to the proxy, or past it, against [`Route`]. Nor from
/// https to http.
fn redirects() -> Policy {
    Policy::custom(|attempt| {
        let from = attempt.previous().last();
        if let Some(why) = from.and_then(|from| refused(from, attempt.url())) {
            return attempt.error(why);
        }
        Policy::default().redirect(attempt)
    })
}

/// Why a redirect between these two isn't followed, if it isn't.
fn refused(from: &reqwest::Url, to: &reqwest::Url) -> Option<&'static str> {
    if on_this_computer(from) != on_this_computer(to) {
        Some("a redirect between this computer and the network")
    } else if from.scheme() == "https" && to.scheme() != "https" {
        Some("a redirect from https to a connection that isn't encrypted")
    } else {
        None
    }
}

/// What may be asked of the network. This computer itself may always be asked without encryption.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ask {
    /// https alone, redirects included.
    Https,
    /// http too: tests, whose proxy on this computer answers for the network.
    #[cfg(test)]
    Any,
}

impl Net {
    pub fn new() -> Result<Net, Error> {
        Net::build(None, Ask::Https)
    }

    /// Through `proxy` instead of the system's (tests).
    pub(crate) fn build(proxy: Option<reqwest::Proxy>, ask: Ask) -> Result<Net, Error> {
        let localhost = [
            SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            SocketAddr::from((Ipv6Addr::LOCALHOST, 0)),
        ];
        let route = |redirects: fn() -> Policy| -> Result<Route, Error> {
            let builder = || {
                reqwest::Client::builder()
                    .user_agent(USER_AGENT)
                    .connect_timeout(TIMEOUT)
                    .read_timeout(TIMEOUT)
                    .redirect(redirects())
            };
            let proxied = match &proxy {
                Some(proxy) => builder().proxy(proxy.clone()),
                None => builder(),
            };
            Ok(Route {
                direct: builder()
                    .no_proxy()
                    .resolve_to_addrs("localhost", &localhost)
                    .resolve_to_addrs("localhost.", &localhost)
                    .build()?,
                proxied: proxied.https_only(ask == Ask::Https).build()?,
            })
        };
        Ok(Net {
            client: route(redirects)?,
            hops: route(Policy::none)?,
        })
    }
}

#[cfg(test)]
mod tests;
